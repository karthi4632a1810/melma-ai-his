use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

use futures_util::StreamExt;
use redis::{aio::ConnectionManager, AsyncCommands};
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, Mutex};
use uuid::Uuid;

pub const REDIS_CHAT_CHANNEL: &str = "aph_his_chat_events";
const WS_TICKET_TTL_SECS: u64 = 30;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RealtimeEvent {
    pub event: String,
    pub conversation_id: Uuid,
    pub payload: serde_json::Value,
    pub timestamp: String,
}

#[derive(Clone)]
pub struct RealtimeHub {
    pub tx: broadcast::Sender<RealtimeEvent>,
    redis_url: String,
    redis_conn: Option<ConnectionManager>,
    local_ws_tickets: Arc<Mutex<HashMap<String, (Uuid, Instant)>>>,
}

impl RealtimeHub {
    pub async fn new(redis_url: &str) -> Self {
        let (tx, _) = broadcast::channel(512);
        let redis_conn = match redis::Client::open(redis_url) {
            Ok(client) => match ConnectionManager::new(client).await {
                Ok(mgr) => {
                    tracing::info!("connected to Redis Pub/Sub manager");
                    Some(mgr)
                }
                Err(e) => {
                    tracing::warn!(error = %e, "Redis connection manager unavailable; falling back to local broadcast");
                    None
                }
            },
            Err(e) => {
                tracing::warn!(error = %e, "invalid Redis URL; falling back to local broadcast");
                None
            }
        };

        let hub = Self {
            tx,
            redis_url: redis_url.to_string(),
            redis_conn,
            local_ws_tickets: Arc::new(Mutex::new(HashMap::new())),
        };
        hub.spawn_subscriber();
        hub
    }

    fn spawn_subscriber(&self) {
        let redis_url = self.redis_url.clone();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            loop {
                match redis::Client::open(redis_url.as_str()) {
                    Ok(client) => match client.get_async_pubsub().await {
                        Ok(mut pubsub) => {
                            if pubsub.subscribe(REDIS_CHAT_CHANNEL).await.is_ok() {
                                let mut stream = pubsub.on_message();
                                while let Some(msg) = stream.next().await {
                                    if let Ok(payload) = msg.get_payload::<String>() {
                                        if let Ok(evt) = serde_json::from_str::<RealtimeEvent>(&payload) {
                                            let _ = tx.send(evt);
                                        }
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            tracing::debug!(error = %e, "Redis subscriber retry");
                        }
                    },
                    Err(_) => break,
                }
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            }
        });
    }

    pub async fn publish(&self, event: RealtimeEvent) {
        if let Some(mut conn) = self.redis_conn.clone() {
            if let Ok(json) = serde_json::to_string(&event) {
                let res: Result<(), _> = conn.publish(REDIS_CHAT_CHANNEL, json).await;
                if res.is_ok() {
                    return;
                }
            }
        }
        // Fallback when Redis is temporarily unreachable.
        let _ = self.tx.send(event);
    }

    pub async fn ping_redis(&self) -> bool {
        let Some(mut conn) = self.redis_conn.clone() else {
            return false;
        };
        redis::cmd("PING")
            .query_async::<String>(&mut conn)
            .await
            .map(|s| s.eq_ignore_ascii_case("PONG"))
            .unwrap_or(false)
    }

    /// Reads a cached JSON string from Redis; gracefully returns None if Redis is unavailable.
    pub async fn cache_get(&self, key: &str) -> Option<String> {
        let mut conn = self.redis_conn.clone()?;
        conn.get::<_, Option<String>>(key).await.ok().flatten()
    }

    /// Writes a JSON string to Redis with explicit TTL (seconds); ignores cache errors cleanly.
    pub async fn cache_set(&self, key: &str, value: &str, ttl_secs: u64) {
        if let Some(mut conn) = self.redis_conn.clone() {
            let _: Result<(), _> = conn.set_ex(key, value, ttl_secs).await;
        }
    }

    /// Issues a single-use, 30-second WebSocket ticket so JWTs never appear in WS URL query strings.
    pub async fn issue_ws_ticket(&self, user_id: Uuid) -> String {
        let ticket = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let key = format!("aph:ws_ticket:{ticket}");
        if let Some(mut conn) = self.redis_conn.clone() {
            let res: Result<(), _> = conn.set_ex(&key, user_id.to_string(), WS_TICKET_TTL_SECS).await;
            if res.is_ok() {
                return ticket;
            }
        }
        // Fallback when Redis is temporarily unavailable.
        let mut map = self.local_ws_tickets.lock().await;
        let now = Instant::now();
        map.retain(|_, (_, exp)| *exp > now);
        map.insert(ticket.clone(), (user_id, now + Duration::from_secs(WS_TICKET_TTL_SECS)));
        ticket
    }

    /// Atomically consumes a single-use WebSocket ticket (Redis GETDEL or local map removal).
    pub async fn consume_ws_ticket(&self, ticket: &str) -> Option<Uuid> {
        let clean = ticket.trim();
        if clean.len() < 32 || !clean.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let key = format!("aph:ws_ticket:{clean}");
        if let Some(mut conn) = self.redis_conn.clone() {
            let val: Result<Option<String>, _> = redis::cmd("GETDEL")
                .arg(&key)
                .query_async(&mut conn)
                .await;
            if let Ok(Some(uid_s)) = val {
                return Uuid::parse_str(&uid_s).ok();
            }
        }
        let mut map = self.local_ws_tickets.lock().await;
        let (uid, exp) = map.remove(clean)?;
        if exp > Instant::now() {
            Some(uid)
        } else {
            None
        }
    }
}
