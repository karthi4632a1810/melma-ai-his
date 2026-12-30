mod ai;
mod auth;
mod config;
mod db;
mod error;
mod export;
mod his;
mod metrics;
mod realtime;
mod routes;
mod storage;

#[cfg(test)]
mod tests;

use std::net::SocketAddr;

use sqlx::PgPool;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

use crate::{
    ai::provider::LlmRouter,
    config::AppConfig,
    his::service::HisService,
    metrics::AppMetrics,
    realtime::RealtimeHub,
    storage::StorageClient,
};

#[derive(Clone)]
pub struct AppState {
    pub config: AppConfig,
    pub db: PgPool,
    pub realtime: RealtimeHub,
    pub storage: StorageClient,
    pub his: HisService,
    pub llm: LlmRouter,
    pub metrics: AppMetrics,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let _ = dotenvy::dotenv();

    tracing_subscriber::registry()
        .with(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,tower_http=info".into()))
        .with(tracing_subscriber::fmt::layer().json())
        .init();

    let config = AppConfig::from_env().map_err(|e| {
        tracing::error!(error = %e, "invalid configuration; refusing to start");
        e
    })?;
    tracing::info!(
        host = %config.host,
        port = config.port,
        his_base = %config.emr_base_url,
        providers = config.ai_providers.len(),
        local_only = config.ai_local_only_mode,
        "starting APH HIS AI Chat backend"
    );

    let db = db::connect_and_migrate(&config.database_url).await?;
    db::bootstrap_defaults(&db, &config).await?;

    let realtime = RealtimeHub::new(&config.redis_url).await;
    let storage = StorageClient::new(&config);
    storage.ensure_bucket().await;
    db::spawn_retention_reaper(db.clone(), storage.clone());
    let his = HisService::new(&config);
    let metrics = AppMetrics::new();
    let llm = LlmRouter::new(&config, metrics.clone());

    let state = AppState {
        config: config.clone(),
        db,
        realtime,
        storage,
        his,
        llm,
        metrics,
    };

    let app = routes::build_router(state);
    let addr: SocketAddr = format!("{}:{}", config.host, config.port).parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(%addr, "APH HIS AI Chat backend listening");

    axum::serve(listener, app).await?;
    Ok(())
}
