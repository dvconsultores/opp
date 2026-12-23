//! OPP binary: validate configuration, install logging, serve with graceful shutdown.

use std::time::Duration;

use opp_server::config;
use opp_server::logging;
use opp_server::Settings;
use tracing::Level;

/// The only stderr path (S3): a fixed message that names no value, then the exit code.
/// Every caller passes a constant or a `ConfigError` (which never carries a value).
fn fatal(message: &str, code: i32) -> ! {
    eprintln!("{message}");
    std::process::exit(code);
}

fn main() {
    let settings = match config::from_env() {
        Ok(settings) => settings,
        Err(error) => fatal(&error.to_string(), 2),
    };
    if logging::init(settings.log_level).is_err() {
        fatal("opp: logging could not be initialized", 2);
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(_) => fatal("opp: runtime could not start", 1),
    };
    runtime.block_on(async move { run(settings).await });
}

async fn run(settings: Settings) {
    // Register the SIGTERM handler before anything observable happens, so a signal sent
    // right after the startup line is caught and the process exits 0 (T016/T017).
    #[cfg(unix)]
    let term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
    let shutdown_grace = settings
        .upstream_timeout
        .max(settings.transcription_timeout)
        + Duration::from_secs(5);
    let listener = match tokio::net::TcpListener::bind(settings.bind).await {
        Ok(listener) => listener,
        Err(_) => fatal("opp: cannot listen on OPP_BIND", 1),
    };
    let bind = match listener.local_addr() {
        Ok(bind) => bind,
        Err(_) => fatal("opp: cannot listen on OPP_BIND", 1),
    };
    let upstream_host = reqwest::Url::parse(&settings.upstream_base_url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_string))
        .unwrap_or_default();
    logging::log_line(
        Level::INFO,
        &logging::startup_line(
            &bind,
            &upstream_host,
            settings.transcription_host().as_deref(),
            settings.log_level,
        ),
    );
    if !bind.ip().is_loopback() {
        logging::log_line(Level::WARN, &logging::warning_line());
    }
    if settings.transcription_is_external() {
        logging::log_line(Level::WARN, &logging::transcription_warning_line());
    }
    let state = match opp_server::app::AppState::new(settings) {
        Ok(state) => state,
        Err(_) => fatal("opp: upstream client could not be built", 1),
    };
    let router = opp_server::app::router(state);
    let served = axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            #[cfg(unix)]
            {
                let mut term = term;
                if let Some(stream) = term.as_mut() {
                    let _ = stream.recv().await;
                } else {
                    let _ = tokio::signal::ctrl_c().await;
                }
            }
            #[cfg(not(unix))]
            {
                let _ = tokio::signal::ctrl_c().await;
            }
            // S2: in-flight requests get at most the upstream timeout plus 5 s; then
            // the process exits 0 regardless.
            tokio::spawn(async move {
                tokio::time::sleep(shutdown_grace).await;
                std::process::exit(0);
            });
        })
        .await;
    if served.is_err() {
        fatal("opp: server stopped unexpectedly", 1);
    }
}
