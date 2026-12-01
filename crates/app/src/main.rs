//! s3-manager server: loads configuration, prepares the database and
//! instance secrets, and serves the API (and the web UI when configured).

mod maintenance;
mod secrets;

use domain::AppConfig;

fn redact(url: &str) -> String {
    match (url.find("://"), url.rfind('@')) {
        (Some(s), Some(at)) if at > s => format!("{}://***@{}", &url[..s], &url[at + 1..]),
        _ => url.to_owned(),
    }
}

fn init_tracing() {
    use tracing_subscriber::{fmt, EnvFilter};
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    fmt().with_env_filter(filter).init();
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    init_tracing();
    let config = AppConfig::load()?;
    tracing::info!(version = domain::VERSION, "s3-manager starting");

    let default_password = config
        .bootstrap
        .admin_password
        .as_deref()
        .is_none_or(|p| p == storage::DEFAULT_ADMIN_PASSWORD);
    let loopback = config.server.host.starts_with("127.")
        || config.server.host == "::1"
        || config.server.host == "localhost";
    if default_password && !loopback {
        return Err(anyhow::anyhow!(
            "refusing to expose the default admin password on {}: set \
             S3M_BOOTSTRAP__ADMIN_PASSWORD, or bind the server to localhost",
            config.server.host
        ));
    }

    let proxies = api::TrustedProxies::parse(&config.server.trusted_proxies)
        .map_err(|e| anyhow::anyhow!("S3M_SERVER__TRUSTED_PROXIES: {e}"))?;
    tracing::info!(trusted_proxies = ?proxies.nets(), "client address headers believed from loopback and these ranges");

    tracing::info!(url = %redact(&config.database.url), "connecting to database");
    let store = storage::Store::connect(
        &config.database.url,
        config.database.max_connections,
        config.bootstrap.admin_password.as_deref(),
    )
    .await
    .map_err(|e| anyhow::anyhow!("database init failed: {e}"))?;

    let secrets = secrets::load(&config, &store).await?;
    let (audit_log, audit_task) =
        audit::AuditLog::start(store.clone(), audit::ChainKey::new(secrets.chain));
    let sweeper = maintenance::spawn(store.clone());

    let state = api::AppState::new(
        store,
        secrets.vault,
        audit_log,
        secrets.jwt,
        config.jwt.access_expiration,
        config.s3.clone(),
        config.audit.retention_days,
    )
    .with_web_dir(config.web_dir.clone())
    .with_trusted_proxies(proxies);
    let app = api::router(state);

    let addr = format!("{}:{}", config.server.host, config.server.port);
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .map_err(|e| anyhow::anyhow!("failed to bind {addr}: {e}"))?;
    tracing::info!(%addr, web = config.web_dir.is_some(), "listening");

    api::serve(listener, app, shutdown_signal())
        .await
        .map_err(|e| anyhow::anyhow!("server error: {e}"))?;

    sweeper.abort();
    // The router held the last audit sender; the writer flushes and exits.
    if tokio::time::timeout(std::time::Duration::from_secs(10), audit_task)
        .await
        .is_err()
    {
        tracing::warn!("audit writer did not finish in time; some events may be lost");
    }
    tracing::info!("shutdown complete");
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {},
        () = term => {},
    }
    tracing::info!("shutdown signal received");
}
