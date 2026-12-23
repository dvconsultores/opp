//! `opp-vault` binary: `keygen`, or validate configuration, install logging and serve.

use std::io::Write as _;

use opp_vault::config::{self, Config};
use opp_vault::logging;
use tracing::Level;

/// The only stderr path: a fixed message that names no value, then the exit code. Every
/// caller passes a constant or a `ConfigError`, which never carries a value.
fn fatal(message: &str, code: i32) -> ! {
    eprintln!("{message}");
    std::process::exit(code);
}

fn main() {
    let mut arguments = std::env::args_os().skip(1);
    match (arguments.next(), arguments.next()) {
        (None, _) => serve(),
        (Some(command), None) if command == "keygen" => keygen(),
        _ => fatal("opp-vault: usage: opp-vault [keygen]", 2),
    }
}

/// Prints the four keygen lines to stdout and nothing anywhere else.
fn keygen() {
    let Ok(output) = opp_vault::keygen::generate() else {
        fatal("opp-vault: keygen failed", 1);
    };
    let mut stdout = std::io::stdout().lock();
    if stdout
        .write_all(output.as_bytes())
        .and_then(|()| stdout.flush())
        .is_err()
    {
        fatal("opp-vault: keygen failed", 1);
    }
}

fn serve() {
    let config = match config::from_env() {
        Ok(config) => config,
        Err(error) => fatal(&error.to_string(), 2),
    };
    // From here on a panic prints nothing: no payload, no location, no backtrace.
    logging::install_panic_hook();
    if logging::init(config.log_level).is_err() {
        fatal("opp-vault: logging could not be initialized", 2);
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(_) => fatal("opp-vault: runtime could not start", 1),
    };
    runtime.block_on(run(config));
}

async fn run(config: Config) {
    // Register the SIGTERM handler before anything observable happens.
    #[cfg(unix)]
    let term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
    let listener = match tokio::net::TcpListener::bind(config.bind).await {
        Ok(listener) => listener,
        Err(_) => fatal("opp-vault: cannot listen on OPP_VAULT_BIND", 1),
    };
    let bind = match listener.local_addr() {
        Ok(bind) => bind,
        Err(_) => fatal("opp-vault: cannot listen on OPP_VAULT_BIND", 1),
    };
    let log_level = config.log_level;
    let Some(state) = opp_vault::AppState::from_config(config) else {
        fatal(
            "opp-vault: invalid value for OPP_VAULT_ACTIVE_KID: must name a loaded master key",
            2,
        );
    };
    logging::log_line(Level::INFO, &logging::startup_line(&bind, log_level));
    if !bind.ip().is_loopback() {
        logging::log_line(Level::WARN, &logging::warning_line());
    }
    let served = axum::serve(listener, opp_vault::build_router(state))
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
            // In-flight requests get at most 5 s; then the process exits 0 regardless.
            tokio::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                std::process::exit(0);
            });
        })
        .await;
    if served.is_err() {
        fatal("opp-vault: server stopped unexpectedly", 1);
    }
}
