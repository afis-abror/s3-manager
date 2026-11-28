//! Hourly cleanup: expired sessions and zip tickets, and log rows past each
//! server's retention.

use std::time::Duration;
use storage::Store;

const EVERY: Duration = Duration::from_secs(60 * 60);
const DAY_MS: i64 = 86_400_000;

async fn sweep(store: &Store) -> domain::Result<()> {
    let sessions = store.prune_sessions().await?;
    let tickets = store.prune_tickets().await?;
    let mut rows = 0;
    let servers = store.servers_visible_to("", "", true).await?;
    for s in &servers {
        let days = i64::from(s.audit.retention_days.max(1));
        rows += store
            .prune_audit(&s.id, domain::now_ms() - days * DAY_MS)
            .await?;
    }
    tracing::info!(sessions, tickets, audit_rows = rows, "maintenance sweep");
    Ok(())
}

/// Run the sweep now and then every hour.
pub fn spawn(store: Store) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(EVERY);
        loop {
            tick.tick().await;
            if let Err(e) = sweep(&store).await {
                tracing::error!(error = %e, "maintenance sweep failed");
            }
        }
    })
}
