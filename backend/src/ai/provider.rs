use std::{
    collections::HashMap,
    sync::{atomic::Ordering, Arc},
    time::{Duration, Instant},
};

use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::Mutex;

use crate::{
    config::{AppConfig, LlmProviderConfig},
    error::{AppError, AppResult},
    metrics::AppMetrics,
};

const CB_FAILURE_THRESHOLD: u32 = 3;
const CB_COOLDOWN_SECS: u64 = 60;

#[derive(Debug, Default, Clone)]
pub(crate) struct CircuitState {
    pub consecutive_failures: u32,
    pub open_until: Option<Instant>,
}

impl CircuitState {
    pub(crate) fn is_open(&self, now: Instant) -> bool {
        self.open_until.map(|u| u > now).unwrap_or(false)
    }

    pub(crate) fn record_failure(&mut self, now: Instant) {
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        if self.consecutive_failures >= CB_FAILURE_THRESHOLD {
            self.open_until = Some(now + Duration::from_secs(CB_COOLDOWN_SECS));
        }
    }

    pub(crate) fn record_success(&mut self) {
        self.consecutive_failures = 0;
        self.open_until = None;
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolFunctionCall {
    pub name: String,
    pub arguments: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCallItem {
    pub id: String,
    #[serde(rename = "type", default = "default_fn_type")]
    pub kind: String,
    pub function: ToolFunctionCall,
    /// Preserves provider-specific metadata such as Gemini `extra_content.google.thought_signature`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra_content: Option<Value>,
}

fn default_fn_type() -> String {
    "function".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatCompletionMessage {
    pub role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<ToolCallItem>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct LlmTurnResult {
    pub provider_id: String,
    pub provider_name: String,
    pub model: String,
    pub finish_reason: String,
    pub content: Option<String>,
    pub reasoning: Option<String>,
    pub tool_calls: Vec<ToolCallItem>,
    pub prompt_tokens: i32,
    pub completion_tokens: i32,
    pub switched_from: Vec<String>,
}

#[derive(Clone)]
pub struct LlmRouter {
    http: Client,
    pub providers: Vec<LlmProviderConfig>,
    pub temperature: f32,
    pub max_tokens: u32,
    pub redact_phi_for_cloud: bool,
    circuits: Arc<Mutex<HashMap<String, CircuitState>>>,
    metrics: AppMetrics,
}

impl LlmRouter {
    pub fn new(config: &AppConfig, metrics: AppMetrics) -> Self {
        let http = Client::builder()
            .timeout(std::time::Duration::from_secs(config.ai_request_timeout_secs.max(15)))
            .user_agent("APH-HIS-AI/1.0")
            .build()
            .unwrap_or_default();

        Self {
            http,
            providers: config.ai_providers.clone(),
            temperature: config.ai_temperature,
            max_tokens: config.ai_max_tokens,
            redact_phi_for_cloud: config.ai_redact_phi_for_cloud,
            circuits: Arc::new(Mutex::new(HashMap::new())),
            metrics,
        }
    }

    pub fn list_public_providers(&self) -> Vec<Value> {
        self.providers
            .iter()
            .map(|p| {
                json!({
                    "id": p.id,
                    "name": p.name,
                    "model": p.model,
                    "is_local": p.is_local,
                    "supports_tools": p.supports_tools
                })
            })
            .collect()
    }

    pub async fn complete(
        &self,
        messages: &[ChatCompletionMessage],
        tools: &[Value],
        preferred_provider: Option<&str>,
    ) -> AppResult<LlmTurnResult> {
        if self.providers.is_empty() {
            return Err(AppError::ServiceUnavailable(
                "No LLM providers are configured. Check environment variables.".into(),
            ));
        }

        let queue: Vec<&LlmProviderConfig> = if let Some(pref) = preferred_provider.filter(|s| !s.is_empty() && *s != "auto") {
            let mut ordered: Vec<&LlmProviderConfig> = self.providers.iter().filter(|p| p.id == pref).collect();
            if ordered.is_empty() {
                return Err(AppError::Validation(format!("Unknown AI provider '{pref}'.")));
            }
            // Still allow explicit single provider selection.
            ordered.truncate(1);
            ordered
        } else {
            self.providers.iter().collect()
        };

        let mut switched_from = Vec::new();
        let mut errors = Vec::new();

        let explicit_single = preferred_provider
            .filter(|s| !s.is_empty() && *s != "auto")
            .is_some();

        for provider in queue {
            // Skip providers whose circuit breaker is open during automatic failover.
            if !explicit_single {
                let open = self
                    .circuits
                    .lock()
                    .await
                    .get(&provider.id)
                    .map(|c| c.is_open(Instant::now()))
                    .unwrap_or(false);
                if open {
                    self.metrics
                        .llm_circuit_open_skips_total
                        .fetch_add(1, Ordering::Relaxed);
                    errors.push(format!("{}: circuit open (cooldown)", provider.name));
                    switched_from.push(provider.name.clone());
                    continue;
                }
            }

            // Optional cloud-LLM PHI redaction (AI_REDACT_PHI_FOR_CLOUD=true):
            // Masks direct identifiers in outbound tool payloads for non-local providers only; UI cards stay untouched.
            let prepared_msgs: Vec<ChatCompletionMessage> = if self.redact_phi_for_cloud && !provider.is_local {
                messages
                    .iter()
                    .map(|m| {
                        let mut mc = m.clone();
                        if mc.role == "tool" {
                            if let Some(ref raw) = mc.content {
                                mc.content = Some(redact_phi_for_cloud_json(raw));
                            }
                        }
                        mc
                    })
                    .collect()
            } else {
                messages.to_vec()
            };

            // Normalize tool-call history across provider boundaries:
            // 1) Non-Gemini providers: strip provider-specific metadata (e.g. Gemini thought_signature).
            // 2) Gemini: if prior assistant tool_calls came from a non-Gemini provider (missing thought_signature),
            //    flatten those foreign tool_calls + tool results into plain text context so Gemini does not HTTP 400.
            let sanitized_msgs: Vec<ChatCompletionMessage> = if provider.id == "gemini" {
                flatten_foreign_tool_history(&prepared_msgs)
            } else {
                prepared_msgs
                    .into_iter()
                    .map(|mut mc| {
                        if let Some(ref mut tcs) = mc.tool_calls {
                            for tc in tcs {
                                tc.extra_content = None;
                            }
                        }
                        mc
                    })
                    .collect()
            };

            let mut payload = json!({
                "model": provider.model,
                "temperature": self.temperature,
                "max_tokens": self.max_tokens,
                "messages": sanitized_msgs,
            });
            if !tools.is_empty() && provider.supports_tools {
                payload["tools"] = Value::Array(tools.to_vec());
                payload["tool_choice"] = json!("auto");
            }

            let url = format!("{}/chat/completions", provider.base_url);
            // Bounded retry (max 1 retry on transient 502/503/504 or network error; immediate failover on 4xx/429).
            let mut attempt = 0u8;
            let turn_outcome: Result<LlmTurnResult, String> = loop {
                self.metrics.llm_requests_total.fetch_add(1, Ordering::Relaxed);
                match self
                    .http
                    .post(&url)
                    .header("Authorization", format!("Bearer {}", provider.api_key))
                    .header("Content-Type", "application/json")
                    .json(&payload)
                    .send()
                    .await
                {
                    Ok(resp) => {
                        let status = resp.status();
                        let body = resp.text().await.unwrap_or_default();
                        if !status.is_success() {
                            let is_transient = matches!(status.as_u16(), 502 | 503 | 504);
                            if is_transient && attempt == 0 {
                                attempt += 1;
                                tokio::time::sleep(Duration::from_millis(300)).await;
                                continue;
                            }
                            let snippet: String = body.chars().take(220).collect();
                            let clean_snip = sanitize_provider_err(&snippet);
                            tracing::warn!(provider = %provider.id, status = %status, detail = %clean_snip, "LLM provider returned error");
                            break Err(format!("HTTP {} ({clean_snip})", status.as_u16()));
                        }
                        break parse_completion_response(&body, provider, &switched_from);
                    }
                    Err(err) => {
                        if !err.is_timeout() && attempt == 0 {
                            attempt += 1;
                            tokio::time::sleep(Duration::from_millis(300)).await;
                            continue;
                        }
                        let msg = if err.is_timeout() {
                            "request timed out"
                        } else {
                            "network error"
                        };
                        tracing::warn!(provider = %provider.id, error = %err, "LLM provider unreachable");
                        break Err(msg.to_string());
                    }
                }
            };

            match turn_outcome {
                Ok(result) => {
                    self.circuits
                        .lock()
                        .await
                        .entry(provider.id.clone())
                        .or_default()
                        .record_success();
                    return Ok(result);
                }
                Err(reason) => {
                    self.metrics.llm_failures_total.fetch_add(1, Ordering::Relaxed);
                    self.circuits
                        .lock()
                        .await
                        .entry(provider.id.clone())
                        .or_default()
                        .record_failure(Instant::now());
                    errors.push(format!("{}: {reason}", provider.name));
                    switched_from.push(provider.name.clone());
                }
            }
        }

        Err(AppError::ServiceUnavailable(format!(
            "All configured AI providers failed: {}",
            errors.join(" | ")
        )))
    }
}

fn redact_phi_value_in_place(val: &mut Value) {
    const SENSITIVE_KEYS: &[&str] = &[
        "mobile",
        "phone",
        "whatsapp_no",
        "whatsapp",
        "email",
        "address",
        "abha_id",
        "relation_mobile_no",
        "relation_mobile",
        "mlc_record_number",
        "mlc_no",
    ];
    match val {
        Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                let kl = k.to_ascii_lowercase();
                if SENSITIVE_KEYS.iter().any(|s| *s == kl) {
                    let is_empty = v.is_null()
                        || v.as_str().map(|s| s.trim().is_empty()).unwrap_or(false);
                    if !is_empty {
                        *v = Value::String("[REDACTED_FOR_CLOUD]".into());
                    }
                } else {
                    redact_phi_value_in_place(v);
                }
            }
        }
        Value::Array(arr) => {
            for item in arr.iter_mut() {
                redact_phi_value_in_place(item);
            }
        }
        _ => {}
    }
}

pub(crate) fn redact_phi_for_cloud_json(raw: &str) -> String {
    match serde_json::from_str::<Value>(raw) {
        Ok(mut parsed) => {
            redact_phi_value_in_place(&mut parsed);
            serde_json::to_string(&parsed).unwrap_or_else(|_| raw.to_string())
        }
        Err(_) => raw.to_string(),
    }
}

pub(crate) fn flatten_foreign_tool_history(messages: &[ChatCompletionMessage]) -> Vec<ChatCompletionMessage> {
    let mut foreign_call_ids = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(messages.len());

    for m in messages {
        if m.role == "assistant" {
            if let Some(ref tcs) = m.tool_calls {
                let any_missing_sig = tcs.iter().any(|tc| {
                    tc.extra_content
                        .as_ref()
                        .and_then(|e| e.pointer("/google/thought_signature"))
                        .and_then(|v| v.as_str())
                        .map(|s| s.is_empty())
                        .unwrap_or(true)
                });
                if any_missing_sig {
                    let mut summary_lines = Vec::new();
                    if let Some(ref c) = m.content {
                        if !c.is_empty() {
                            summary_lines.push(c.clone());
                        }
                    }
                    for tc in tcs {
                        foreign_call_ids.insert(tc.id.clone());
                        summary_lines.push(format!("[Earlier hospital lookup step {} completed with parameters {}]", tc.id, tc.function.arguments));
                    }
                    out.push(ChatCompletionMessage {
                        role: "assistant".into(),
                        content: Some(summary_lines.join("\n")),
                        tool_calls: None,
                        tool_call_id: None,
                    });
                    continue;
                }
            }
        }
        if m.role == "tool" {
            if let Some(ref cid) = m.tool_call_id {
                if foreign_call_ids.contains(cid) {
                    let content = m.content.clone().unwrap_or_default();
                    out.push(ChatCompletionMessage {
                        role: "user".into(),
                        content: Some(format!("[Hospital data for step {cid}]:\n{content}\nAnswer the user's question accurately from this data. Never mention internal tool names or step IDs.")),
                        tool_calls: None,
                        tool_call_id: None,
                    });
                    continue;
                }
            }
        }
        out.push(m.clone());
    }

    out
}

fn sanitize_provider_err(raw: &str) -> String {
    raw.replace('\n', " ")
        .replace('\r', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn parse_completion_response(
    body: &str,
    provider: &LlmProviderConfig,
    switched_from: &[String],
) -> Result<LlmTurnResult, String> {
    let parsed: Value = serde_json::from_str(body).map_err(|_| "invalid JSON body".to_string())?;
    let choice = parsed
        .get("choices")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .ok_or_else(|| "missing choices[0]".to_string())?;

    let finish_reason = choice
        .get("finish_reason")
        .and_then(|v| v.as_str())
        .unwrap_or("stop")
        .to_string();

    let message = choice
        .get("message")
        .ok_or_else(|| "missing choices[0].message".to_string())?;

    let content = message
        .get("content")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());

    let reasoning = message
        .get("reasoning")
        .or_else(|| message.get("reasoning_content"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());

    let tool_calls: Vec<ToolCallItem> = message
        .get("tool_calls")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();

    if content.is_none() && tool_calls.is_empty() {
        return Err("empty completion content and no tool_calls".into());
    }

    let usage = parsed.get("usage");
    let prompt_tokens = usage
        .and_then(|u| u.get("prompt_tokens"))
        .and_then(|v| v.as_i64())
        .unwrap_or(0) as i32;
    let completion_tokens = usage
        .and_then(|u| u.get("completion_tokens"))
        .and_then(|v| v.as_i64())
        .unwrap_or(0) as i32;

    let resolved_model = parsed
        .get("model")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(&provider.model)
        .to_string();

    Ok(LlmTurnResult {
        provider_id: provider.id.clone(),
        provider_name: provider.name.clone(),
        model: resolved_model,
        finish_reason,
        content,
        reasoning,
        tool_calls,
        prompt_tokens,
        completion_tokens,
        switched_from: switched_from.to_vec(),
    })
}
