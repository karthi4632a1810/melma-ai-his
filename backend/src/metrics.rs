use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};

#[derive(Clone, Default)]
pub struct AppMetrics {
    pub http_requests_total: Arc<AtomicU64>,
    pub http_errors_5xx_total: Arc<AtomicU64>,
    pub llm_requests_total: Arc<AtomicU64>,
    pub llm_failures_total: Arc<AtomicU64>,
    pub llm_circuit_open_skips_total: Arc<AtomicU64>,
    pub sse_client_cancels_total: Arc<AtomicU64>,
    pub ws_connections_active: Arc<AtomicU64>,
}

impl AppMetrics {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn render_prometheus(&self) -> String {
        format!(
            "# HELP aph_http_requests_total Total HTTP requests handled.\n\
             # TYPE aph_http_requests_total counter\n\
             aph_http_requests_total {}\n\
             # HELP aph_http_errors_5xx_total Total HTTP 5xx responses.\n\
             # TYPE aph_http_errors_5xx_total counter\n\
             aph_http_errors_5xx_total {}\n\
             # HELP aph_llm_requests_total Total outbound LLM completion attempts.\n\
             # TYPE aph_llm_requests_total counter\n\
             aph_llm_requests_total {}\n\
             # HELP aph_llm_failures_total Total failed LLM completion attempts.\n\
             # TYPE aph_llm_failures_total counter\n\
             aph_llm_failures_total {}\n\
             # HELP aph_llm_circuit_open_skips_total Total provider skips due to open circuit breaker.\n\
             # TYPE aph_llm_circuit_open_skips_total counter\n\
             aph_llm_circuit_open_skips_total {}\n\
             # HELP aph_sse_client_cancels_total Total SSE AI streams cancelled on client disconnect.\n\
             # TYPE aph_sse_client_cancels_total counter\n\
             aph_sse_client_cancels_total {}\n\
             # HELP aph_ws_connections_active Currently active WebSocket connections.\n\
             # TYPE aph_ws_connections_active gauge\n\
             aph_ws_connections_active {}\n",
            self.http_requests_total.load(Ordering::Relaxed),
            self.http_errors_5xx_total.load(Ordering::Relaxed),
            self.llm_requests_total.load(Ordering::Relaxed),
            self.llm_failures_total.load(Ordering::Relaxed),
            self.llm_circuit_open_skips_total.load(Ordering::Relaxed),
            self.sse_client_cancels_total.load(Ordering::Relaxed),
            self.ws_connections_active.load(Ordering::Relaxed),
        )
    }
}
