//! OPP binary: validate configuration, install logging, serve with graceful shutdown.

use opp_server::config;
use opp_server::logging;
use opp_server::Settings;
use tracing::Level;

fn main() {
    let settings = match config::from_env() {
        Ok(settings) => settings,
        Err(error) => {
            // FR-021: name the variable, never its value; the only allowed stderr print.
            eprintln!("{error}");
            std::process::exit(2);
        }
    };
    if logging::init(settings.log_level).is_err() {
        eprintln!("opp: logging could not be initialized");
        std::process::exit(2);
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(_) => std::process::exit(1),
    };
    runtime.block_on(async move {
        if run(settings).await.is_err() {
            std::process::exit(1);
        }
    });
}

async fn run(settings: Settings) -> std::io::Result<()> {
    // Register the SIGTERM handler before anything observable happens, so a signal sent
    // right after the startup line is caught and the process exits 0 (T016/T017).
    #[cfg(unix)]
    let term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
    let listener = tokio::net::TcpListener::bind(settings.bind).await?;
    let bind = listener.local_addr()?;
    let upstream_host = reqwest::Url::parse(&settings.upstream_base_url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_string))
        .unwrap_or_default();
    logging::log_line(
        Level::INFO,
        &logging::startup_line(&bind, &upstream_host, settings.log_level),
    );
    if !bind.ip().is_loopback() {
        logging::log_line(Level::WARN, &logging::warning_line());
    }
    let state = opp_server::app::AppState::new(settings).map_err(std::io::Error::other)?;
    let router = opp_server::app::router(state);
    axum::serve(listener, router)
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
        })
        .await?;
    Ok(())
}
