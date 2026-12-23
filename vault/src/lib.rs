//! OPP field vault library (spec 006).
//!
//! A stateless service that generates and wraps one data key per tenant, seals and
//! opens single values, and derives deterministic search tokens. It shares a repository
//! and principles with the masking proxy, not a process: it depends on neither `opp`
//! nor `opp-server`.

pub mod app;
pub mod auth;
pub mod config;
pub mod crypto;
pub mod error;
pub mod keygen;
pub mod keys;
pub mod logging;
pub mod request;

pub use app::{handle, AppState};

use std::net::SocketAddr;

use axum::extract::{Request, State};
use axum::response::Response;
use axum::Router;

async fn entry(State(state): State<AppState>, request: Request) -> Response {
    app::handle(&state, request).await
}

/// The router: every request, whatever its path or method, goes through
/// [`app::handle`], which routes, authenticates, limits, contains panics and logs.
pub fn build_router(state: AppState) -> Router {
    Router::new().fallback(entry).with_state(state)
}

/// A running instance: the bound address and the serving task.
pub struct RunningServer {
    /// The address actually bound (useful when the requested port is 0).
    pub addr: SocketAddr,
    handle: tokio::task::JoinHandle<()>,
}

impl RunningServer {
    /// Stops serving. Used by tests; the binary relies on graceful shutdown.
    pub fn abort(&self) {
        self.handle.abort();
    }
}

/// Binds `bind` and serves the router in the background.
pub async fn start(bind: SocketAddr, state: AppState) -> std::io::Result<RunningServer> {
    let listener = tokio::net::TcpListener::bind(bind).await?;
    let addr = listener.local_addr()?;
    let router = build_router(state);
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    Ok(RunningServer { addr, handle })
}
