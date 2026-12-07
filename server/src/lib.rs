//! OPP server library: the HTTP front of the masking core.
//!
//! `start` binds the configured address and serves the router; the binary in
//! `main.rs` validates configuration, installs logging and calls it (T017).

pub mod app;
pub mod audio;
pub mod chat;
pub mod config;
pub mod error;
pub mod logging;
pub mod sse;
pub mod stream;
pub mod upstream;

pub use config::Settings;

use std::net::SocketAddr;

/// A running instance: the bound address and the serving task.
pub struct RunningServer {
    /// The address actually bound (useful when `Settings::bind` uses port 0).
    pub addr: SocketAddr,
    handle: tokio::task::JoinHandle<()>,
}

impl RunningServer {
    /// Stop serving. Used by tests; the binary relies on graceful shutdown (T017).
    pub fn abort(&self) {
        self.handle.abort();
    }
}

/// Binds `settings.bind` and serves the router in the background.
pub async fn start(settings: Settings) -> std::io::Result<RunningServer> {
    let listener = tokio::net::TcpListener::bind(settings.bind).await?;
    let addr = listener.local_addr()?;
    let state = app::AppState::new(settings).map_err(std::io::Error::other)?;
    let router = app::router(state);
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    Ok(RunningServer { addr, handle })
}
