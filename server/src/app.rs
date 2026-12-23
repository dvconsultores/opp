//! Router and application state (D15, FR-001–FR-004).

use axum::body::{Body, HttpBody as _};
use axum::extract::DefaultBodyLimit;
use axum::http::{header, HeaderValue};
use axum::response::Response;

use crate::logging::{RequestLog, RequestMeta, StreamHandover};
use axum::extract::{Request, State};
use axum::middleware::{from_fn_with_state, Next};
use axum::routing::{get, post};
use axum::Router;

/// Shared state of the server.
#[derive(Clone)]
pub struct AppState {
    /// Pooled HTTP client used for the upstream exchange.
    pub client: reqwest::Client,
    /// Validated configuration.
    pub settings: crate::config::Settings,
}

impl AppState {
    /// Builds the state and the upstream client (no redirects, no proxy; D8).
    pub fn new(settings: crate::config::Settings) -> Result<Self, reqwest::Error> {
        // No proxy: proxy environment variables are ignored (D8, verified).
        // reqwest still seeds `accept: */*` at execute time; chat.rs sets Accept itself.
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self { client, settings })
    }
}

/// The router: the two endpoints, 404 and 405 fallbacks, and the body limit (D15).
pub fn router(state: AppState) -> Router {
    let max_body = state.settings.max_body_bytes;
    let max_audio = state.settings.max_audio_bytes;
    let logging_state = state.clone();
    Router::new()
        .route("/v1/chat/completions", post(crate::chat::handler))
        .route(
            "/v1/audio/transcriptions",
            post(crate::audio::handler).layer(DefaultBodyLimit::max(max_audio)),
        )
        .route("/healthz", get(health).head(method_not_allowed))
        .method_not_allowed_fallback(method_not_allowed)
        .fallback(not_found)
        .layer(DefaultBodyLimit::max(max_body))
        .layer(from_fn_with_state(logging_state, request_logging))
        .with_state(state)
}

async fn health() -> Response {
    let mut response = Response::new(Body::from(r#"{"status":"ok"}"#));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response
}

async fn not_found() -> Response {
    crate::error::fixed_response(crate::error::NOT_FOUND)
}

async fn method_not_allowed() -> Response {
    crate::error::fixed_response(crate::error::METHOD_NOT_ALLOWED)
}

/// The D17 log line: one per request received, including fallbacks and rejections.
async fn request_logging(
    State(_state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    // A failed id still produces one line (id all zeros, status 500) and a fixed 500.
    let id = crate::logging::request_id();
    let id_failed = id.is_none();
    let slot = StreamHandover(std::sync::Arc::new(std::sync::Mutex::new(Some(
        RequestLog::new(id.unwrap_or_else(|| crate::logging::FALLBACK_ID.to_string())),
    ))));
    request.extensions_mut().insert(slot.clone());
    let response = if id_failed {
        crate::error::fixed_response(crate::error::MASKING_FAILED)
    } else {
        next.run(request).await
    };
    // `None` means a streaming handler took the guard and owns the line (003 D3).
    let leftover = slot.0.lock().ok().and_then(|mut guard| guard.take());
    if let Some(mut log) = leftover {
        if let Some(meta) = response.extensions().get::<RequestMeta>() {
            log.set_req_bytes(meta.req_bytes);
            if let Some(counts) = meta.counts {
                log.set_counts(counts);
            }
            if let Some(host) = &meta.upstream_host {
                log.set_upstream_host(host);
            }
        }
        let res_bytes = response.body().size_hint().exact().unwrap_or(0) as usize;
        log.set_res_bytes(res_bytes);
        let status = response.status().as_u16();
        log.finish(status);
    }
    response
}
