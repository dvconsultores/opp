//! Router and application state (D15). Routes arrive in T011 (chat) and T019 (health).

use axum::routing::post;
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
    /// Builds the state and the upstream client (no redirects; D8).
    pub fn new(settings: crate::config::Settings) -> Result<Self, reqwest::Error> {
        // No proxy: proxy environment variables are ignored (D8, verified).
        // reqwest still seeds `accept: */*` at execute time; see plan D8 — open item.
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self { client, settings })
    }
}

/// The router: the chat endpoint (T011); health and fallbacks arrive in T019.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/v1/chat/completions", post(crate::chat::handler))
        .with_state(state)
}
