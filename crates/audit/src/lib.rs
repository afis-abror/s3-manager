//! Tamper-evident activity log.
//!
//! Each server has a hash chain: a row's hash is
//! `HMAC-SHA256(key, canonical(row, prev_hash))`, so editing or deleting a row
//! in the database breaks every hash after it. [`AuditLog`] buffers events and
//! writes them in batches from a background task; [`verify`] walks a chain.

use hmac::{Hmac, Mac};
use serde::Serialize;
use sha2::Sha256;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use std::sync::atomic::{AtomicU64, Ordering};
use storage::{AuditRow, NewAuditRow, Store};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

/// Longest text kept in `bucket`, `target` and string detail values.
pub const MAX_TEXT: usize = 1024;
const BATCH_MAX: usize = 500;
const FLUSH_EVERY: Duration = Duration::from_millis(250);
const QUEUE_CAPACITY: usize = 10_000;
const VERIFY_BATCH: u64 = 1000;
/// Most rows one verify call checks; the result says where to continue.
pub const VERIFY_MAX_ROWS: u64 = 100_000;

/// Actions that only look. Servers set to log changes skip these; downloads
/// and zips still count, because data leaves the bucket.
const READ_ACTIONS: [&str; 3] = ["object.list", "object.view", "audit.view"];

/// Whether `action` is a read, skipped when a server logs changes only.
#[must_use]
pub fn is_read_action(action: &str) -> bool {
    READ_ACTIONS.contains(&action)
}

/// HMAC key for the chain.
#[derive(Clone)]
pub struct ChainKey(Arc<Vec<u8>>);

impl std::fmt::Debug for ChainKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ChainKey(<redacted>)")
    }
}

impl ChainKey {
    /// Wrap raw key bytes.
    #[must_use]
    pub fn new(bytes: Vec<u8>) -> Self {
        Self(Arc::new(bytes))
    }

    fn mac(&self, content: &str) -> String {
        // HMAC accepts keys of any length, so this cannot fail.
        let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(&self.0) else {
            return String::new();
        };
        mac.update(content.as_bytes());
        hex::encode(mac.finalize().into_bytes())
    }
}

fn clip(s: &str) -> String {
    s.replace('\0', "\u{FFFD}").chars().take(MAX_TEXT).collect()
}

fn clip_detail(v: serde_json::Value) -> serde_json::Value {
    match v {
        serde_json::Value::Object(map) => serde_json::Value::Object(
            map.into_iter()
                .map(|(k, v)| {
                    let v = match v {
                        serde_json::Value::String(s) => serde_json::Value::String(clip(&s)),
                        other => other,
                    };
                    (clip(&k), v)
                })
                .collect(),
        ),
        serde_json::Value::Null => serde_json::Value::Object(serde_json::Map::new()),
        other => other,
    }
}

/// The text a row's hash covers. Detail keys are sorted because jsonb does
/// not keep key order.
#[allow(
    clippy::too_many_arguments,
    reason = "mirrors the hashed columns one to one"
)]
fn canonical(
    server_id: &str,
    seq: i64,
    at: i64,
    actor_id: Option<&str>,
    actor_name: &str,
    action: &str,
    bucket: Option<&str>,
    target: Option<&str>,
    detail: &serde_json::Value,
    prev_hash: &str,
) -> String {
    let sorted: BTreeMap<&String, &serde_json::Value> = match detail {
        serde_json::Value::Object(m) => m.iter().collect(),
        _ => BTreeMap::new(),
    };
    let detail_text = serde_json::to_string(&sorted).unwrap_or_default();
    serde_json::json!([
        server_id,
        seq,
        actor_id,
        actor_name,
        action,
        bucket,
        target,
        detail_text,
        at,
        prev_hash
    ])
    .to_string()
}

/// Hash a new row chained to `prev_hash` at position `seq`.
#[must_use]
pub fn hash_new(key: &ChainKey, prev_hash: &str, seq: i64, r: &NewAuditRow) -> String {
    key.mac(&canonical(
        &r.server_id,
        seq,
        r.at,
        r.actor_id.as_deref(),
        &r.actor_name,
        &r.action,
        r.bucket.as_deref(),
        r.target.as_deref(),
        &r.detail,
        prev_hash,
    ))
}

fn hash_stored(key: &ChainKey, r: &AuditRow) -> String {
    key.mac(&canonical(
        &r.server_id,
        r.seq,
        r.at,
        r.actor_id.as_deref(),
        &r.actor_name,
        &r.action,
        r.bucket.as_deref(),
        r.target.as_deref(),
        &r.detail,
        &r.prev_hash,
    ))
}

/// One thing that happened.
#[derive(Debug, Clone)]
pub struct AuditEvent {
    /// Server.
    pub server_id: String,
    /// Acting user id.
    pub actor_id: Option<String>,
    /// Acting username.
    pub actor_name: String,
    /// Action name, e.g. `object.delete`.
    pub action: String,
    /// Bucket, if any.
    pub bucket: Option<String>,
    /// Target, if any.
    pub target: Option<String>,
    /// Flat JSON object of extra detail.
    pub detail: serde_json::Value,
    /// False when the S3 call's outcome is unknown.
    pub confirmed: bool,
}

impl AuditEvent {
    fn into_row(self) -> NewAuditRow {
        NewAuditRow {
            server_id: self.server_id,
            at: domain::now_ms(),
            actor_id: self.actor_id,
            actor_name: clip(&self.actor_name),
            action: self.action,
            bucket: self.bucket.as_deref().map(clip),
            target: self.target.as_deref().map(clip),
            detail: clip_detail(self.detail),
            confirmed: self.confirmed,
        }
    }
}

/// Handle to the background writer. Cheap to clone.
#[derive(Clone, Debug)]
pub struct AuditLog {
    tx: mpsc::Sender<NewAuditRow>,
    key: ChainKey,
    /// Events dropped because the queue was full.
    dropped: Arc<AtomicU64>,
    /// Rows lost to a failed flush.
    lost: Arc<AtomicU64>,
}

impl AuditLog {
    /// Start the writer task.
    #[must_use]
    pub fn start(store: Store, key: ChainKey) -> (Self, JoinHandle<()>) {
        let (tx, rx) = mpsc::channel(QUEUE_CAPACITY);
        let dropped = Arc::new(AtomicU64::new(0));
        let lost = Arc::new(AtomicU64::new(0));
        let task = tokio::spawn(run_writer(store, key.clone(), rx, Arc::clone(&lost)));
        (
            Self {
                tx,
                key,
                dropped,
                lost,
            },
            task,
        )
    }

    /// The chain key, for verification.
    #[must_use]
    pub fn key(&self) -> &ChainKey {
        &self.key
    }

    /// Events this instance dropped or failed to persist since start. A
    /// nonzero value means the chain verifies but is incomplete.
    #[must_use]
    pub fn lost_events(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed) + self.lost.load(Ordering::Relaxed)
    }

    /// Queue an event. When the queue is full the event is dropped and
    /// counted, so a stuck database never blocks requests and the loss is
    /// visible rather than silent.
    pub fn record(&self, event: AuditEvent) {
        if let Err(e) = self.tx.try_send(event.into_row()) {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            tracing::error!(error = %e, "audit queue full, event dropped");
        }
    }
}
async fn run_writer(
    store: Store,
    key: ChainKey,
    mut rx: mpsc::Receiver<NewAuditRow>,
    lost: Arc<AtomicU64>,
) {
    let mut buf: Vec<NewAuditRow> = Vec::with_capacity(BATCH_MAX);
    loop {
        let got = tokio::time::timeout(FLUSH_EVERY, rx.recv()).await;
        match got {
            Ok(Some(row)) => {
                buf.push(row);
                if buf.len() < BATCH_MAX {
                    continue;
                }
            }
            Ok(None) => {
                flush(&store, &key, &mut buf, &lost).await;
                return;
            }
            Err(_) => {}
        }
        flush(&store, &key, &mut buf, &lost).await;
    }
}

async fn flush(store: &Store, key: &ChainKey, buf: &mut Vec<NewAuditRow>, lost: &AtomicU64) {
    if buf.is_empty() {
        return;
    }
    let mut by_server: BTreeMap<String, Vec<NewAuditRow>> = BTreeMap::new();
    for row in buf.drain(..) {
        by_server
            .entry(row.server_id.clone())
            .or_default()
            .push(row);
    }
    for (server_id, rows) in by_server {
        let k = key.clone();
        if let Err(e) = store
            .append_audit(&server_id, &rows, move |prev, seq, r| {
                hash_new(&k, prev, seq, r)
            })
            .await
        {
            lost.fetch_add(rows.len() as u64, Ordering::Relaxed);
            tracing::error!(error = %e, server_id, count = rows.len(), "audit flush failed");
        }
    }
}

/// Result of walking a chain.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Verification {
    /// Every checked row links and hashes correctly.
    pub ok: bool,
    /// Rows checked.
    pub rows: u64,
    /// First seq checked.
    pub first_seq: Option<i64>,
    /// Last seq checked.
    pub last_seq: Option<i64>,
    /// Seq of the first bad row.
    pub broken_at: Option<i64>,
    /// The chain head's seq.
    pub anchor_seq: Option<i64>,
    /// More rows remain; continue from this seq.
    pub next_from_seq: Option<i64>,
    /// The head says rows exist past the last one found.
    pub truncated: bool,
    /// Events this instance dropped or failed to write since start; a chain
    /// can verify while these are missing.
    pub lost_events: u64,
}

/// Walk a server's chain from `from_seq` (0 for the start).
///
/// # Errors
/// Returns [`domain::Error::Storage`] on a database failure.
pub async fn verify(
    store: &Store,
    key: &ChainKey,
    server_id: &str,
    from_seq: i64,
) -> domain::Result<Verification> {
    let head = store.audit_head(server_id).await?;
    let pruned = head.as_ref().map_or(0, |h| h.2);
    let anchor_seq = head.as_ref().map(|h| h.0);
    let mut v = Verification {
        ok: true,
        rows: 0,
        first_seq: None,
        last_seq: None,
        broken_at: None,
        anchor_seq,
        next_from_seq: None,
        truncated: false,
        lost_events: 0,
    };
    let mut prev: Option<(i64, String)> = None;
    let mut next = from_seq.max(pruned + 1);
    if from_seq > pruned + 1 {
        let Some(r) = store
            .audit_chain_from(server_id, from_seq - 1, 1)
            .await?
            .pop()
        else {
            v.ok = false;
            v.broken_at = Some(from_seq);
            return Ok(v);
        };
        prev = Some((r.seq, r.hash));
    }
    loop {
        let batch = store
            .audit_chain_from(server_id, next, VERIFY_BATCH)
            .await?;
        if batch.is_empty() {
            break;
        }
        for row in &batch {
            v.rows += 1;
            v.first_seq.get_or_insert(row.seq);
            v.last_seq = Some(row.seq);
            let linked = match &prev {
                Some((seq, hash)) => row.prev_hash == *hash && row.seq == seq + 1,
                None => row.seq == pruned + 1 && (pruned > 0 || row.prev_hash.is_empty()),
            };
            if !linked || hash_stored(key, row) != row.hash {
                v.ok = false;
                v.broken_at = Some(row.seq);
                return Ok(v);
            }
            prev = Some((row.seq, row.hash.clone()));
        }
        next = prev.as_ref().map_or(next, |p| p.0 + 1);
        if v.rows >= VERIFY_MAX_ROWS {
            v.next_from_seq = Some(next);
            return Ok(v);
        }
    }
    if let (Some((h_seq, h_hash, _)), Some((seq, hash))) = (&head, &prev) {
        if h_seq != seq || h_hash != hash {
            v.ok = false;
            v.truncated = true;
        }
    } else if head.as_ref().is_some_and(|h| h.0 > pruned) && prev.is_none() {
        v.ok = false;
        v.truncated = true;
    }
    Ok(v)
}

fn csv_cell(value: Option<&str>) -> String {
    let text = value.unwrap_or("");
    // A leading =, +, -, @, tab or CR makes spreadsheets run the cell as a formula.
    let safe = if text.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{text}")
    } else {
        text.to_owned()
    };
    format!("\"{}\"", safe.replace('"', "\"\""))
}

fn csv_line(values: &[Option<&str>]) -> String {
    let mut s = values
        .iter()
        .map(|v| csv_cell(*v))
        .collect::<Vec<_>>()
        .join(",");
    s.push_str("\r\n");
    s
}

/// CSV header for exports.
#[must_use]
pub fn csv_header() -> String {
    csv_line(&[
        Some("seq"),
        Some("createdAt"),
        Some("actor"),
        Some("actorId"),
        Some("action"),
        Some("bucket"),
        Some("target"),
        Some("detail"),
        Some("confirmed"),
        Some("prevHash"),
        Some("hash"),
    ])
}

/// One CSV line for a row.
#[must_use]
pub fn csv_row(r: &AuditRow) -> String {
    let seq = r.seq.to_string();
    let at = iso_time(r.at);
    let detail = serde_json::to_string(&r.detail).unwrap_or_default();
    let confirmed = r.confirmed.to_string();
    csv_line(&[
        Some(&seq),
        Some(&at),
        Some(&r.actor_name),
        r.actor_id.as_deref(),
        Some(&r.action),
        r.bucket.as_deref(),
        r.target.as_deref(),
        Some(&detail),
        Some(&confirmed),
        Some(&r.prev_hash),
        Some(&r.hash),
    ])
}

/// Format epoch ms as an RFC 3339 UTC timestamp with milliseconds.
#[must_use]
pub fn iso_time(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .unwrap_or_default()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "tests may unwrap")]
mod tests {
    use super::*;

    fn row() -> NewAuditRow {
        NewAuditRow {
            server_id: "s".into(),
            at: 1_700_000_000_000,
            actor_id: Some("u".into()),
            actor_name: "alice".into(),
            action: "object.delete".into(),
            bucket: Some("b".into()),
            target: Some("k".into()),
            detail: serde_json::json!({"z": 1, "a": "x"}),
            confirmed: true,
        }
    }

    #[test]
    fn hash_depends_on_prev_and_content() {
        let key = ChainKey::new(b"k".to_vec());
        let a = hash_new(&key, "", 1, &row());
        assert_eq!(a.len(), 64);
        assert_ne!(a, hash_new(&key, "x", 1, &row()));
        let mut r = row();
        r.target = Some("other".into());
        assert_ne!(a, hash_new(&key, "", 1, &r));
        assert_ne!(a, hash_new(&ChainKey::new(b"k2".to_vec()), "", 1, &row()));
    }

    #[test]
    fn stored_and_new_hash_agree() {
        let key = ChainKey::new(b"k".to_vec());
        let n = row();
        let h = hash_new(&key, "p", 3, &n);
        let stored = AuditRow {
            id: 1,
            server_id: n.server_id,
            seq: 3,
            at: n.at,
            actor_id: n.actor_id,
            actor_name: n.actor_name,
            action: n.action,
            bucket: n.bucket,
            target: n.target,
            detail: n.detail,
            confirmed: true,
            prev_hash: "p".into(),
            hash: h.clone(),
        };
        assert_eq!(hash_stored(&key, &stored), h);
    }

    #[test]
    fn csv_escapes_formulas_and_quotes() {
        assert_eq!(csv_cell(Some("=SUM(A1)")), "\"'=SUM(A1)\"");
        assert_eq!(csv_cell(Some("a\"b")), "\"a\"\"b\"");
        assert_eq!(csv_cell(None), "\"\"");
    }

    #[test]
    fn iso_formatting() {
        assert_eq!(iso_time(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso_time(1_700_000_000_123), "2023-11-14T22:13:20.123Z");
    }

    #[test]
    fn clipping_limits_text() {
        let long = "x".repeat(MAX_TEXT + 10);
        assert_eq!(clip(&long).len(), MAX_TEXT);
        assert_eq!(clip("a\0b"), "a\u{FFFD}b");
    }
}
