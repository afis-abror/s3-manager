//! Activity log: settings, search, chain verification and CSV export.

use crate::access::{load_server, ServerCtx};
use crate::auth::AuthUser;
use crate::error::{code, ApiError, ApiResult};
use crate::servers::audit_access;
use crate::state::AppState;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use domain::{Permission, ServerRole};
use serde::{Deserialize, Serialize};
use serde_json::json;
use storage::{AuditFilter, AuditLevel, AuditRow, AuditSettings};

const PAGE_DEFAULT: u64 = 50;
const PAGE_MAX: u64 = 200;
const EXPORT_BATCH: u64 = 1000;
const EXPORT_MAX_ROWS: u64 = 1_000_000;
/// Actions only the owner may read: they name the endpoint and key.
const OWNER_ONLY_ACTIONS: [&str; 1] = ["credentials.update"];

fn require_view(ctx: &ServerCtx) -> ApiResult<()> {
    let a = audit_access(&ctx.server, &ctx.access, ctx.role);
    if !a.can_view {
        return Err(ApiError::Forbidden(
            "You can't read this server's activity log".into(),
        ));
    }
    Ok(())
}

/// `GET /api/servers/{id}/audit/settings`.
///
/// # Errors
/// Returns 403 without manage access to the log.
pub async fn get_settings(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<AuditSettings>> {
    let ctx = load_server(&state, &auth.user, &id).await?;
    if !audit_access(&ctx.server, &ctx.access, ctx.role).can_manage {
        return Err(ApiError::Forbidden(
            "You can't manage this server's activity log".into(),
        ));
    }
    Ok(Json(ctx.server.audit))
}

/// Settings patch; omitted fields stay as they are.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsPatch {
    /// Turn logging on or off.
    pub enabled: Option<bool>,
    /// Log reads too, or writes only.
    pub level: Option<AuditLevel>,
    /// Days to keep rows (1 to 3650).
    pub retention_days: Option<u32>,
    /// Lowest level that reads the log.
    pub view_role: Option<ServerRole>,
    /// Lowest level that manages the log (`MANAGER` or `OWNER`).
    pub manage_role: Option<ServerRole>,
}

/// `PATCH /api/servers/{id}/audit/settings`. Anything that hides activity
/// (turning the log off, shortening retention, logging less, or changing who
/// reads or manages it) is owner-only and needs a fresh session.
///
/// # Errors
/// Returns 403 as described, 400 for out-of-range values.
pub async fn update_settings(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(p): Json<SettingsPatch>,
) -> ApiResult<Json<AuditSettings>> {
    let ctx = load_server(&state, &auth.user, &id).await?;
    if !audit_access(&ctx.server, &ctx.access, ctx.role).can_manage {
        return Err(ApiError::Forbidden(
            "You can't manage this server's activity log".into(),
        ));
    }
    let old = ctx.server.audit.clone();
    let mut new = old.clone();
    if let Some(v) = p.enabled {
        new.enabled = v;
    }
    if let Some(v) = p.level {
        new.level = v;
    }
    if let Some(v) = p.retention_days {
        if !(1..=3650).contains(&v) {
            return Err(ApiError::BadRequest(
                "Retention must be 1 to 3650 days".into(),
            ));
        }
        new.retention_days = v;
    }
    if let Some(v) = p.view_role {
        new.view_role = v;
    }
    if let Some(v) = p.manage_role {
        if v < ServerRole::Manager {
            return Err(ApiError::BadRequest(
                "Only managers or the owner can manage the log".into(),
            ));
        }
        new.manage_role = v;
    }
    let hides = (old.enabled && !new.enabled)
        || new.retention_days < old.retention_days
        || (old.level == AuditLevel::All && new.level == AuditLevel::Changes)
        || new.view_role != old.view_role
        || new.manage_role != old.manage_role;
    if hides {
        if !ctx.access.is_owner() {
            return Err(ApiError::Forbidden(
                "Only the owner can make this change".into(),
            ));
        }
        auth.require_fresh()?;
    }
    // Recorded before the change so turning the log off still leaves a trace.
    crate::access::record_event(
        &state,
        &ctx.server,
        &auth.user,
        "audit.settings_change",
        None,
        None,
        json!({ "enabled": new.enabled, "retentionDays": new.retention_days, "level": format!("{:?}", new.level) }),
        true,
    );
    state.store.set_audit_settings(&id, &new).await?;
    Ok(Json(new))
}

/// Search query.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchQuery {
    /// Action prefix.
    pub action: Option<String>,
    /// Actor substring.
    pub actor: Option<String>,
    /// Bucket.
    pub bucket: Option<String>,
    /// Target substring.
    pub q: Option<String>,
    /// From, epoch ms or RFC 3339.
    pub from: Option<String>,
    /// To, epoch ms or RFC 3339.
    pub to: Option<String>,
    /// Cursor from the previous page.
    pub cursor: Option<String>,
    /// Page size.
    pub limit: Option<u64>,
}

fn parse_time(v: Option<&str>) -> ApiResult<Option<i64>> {
    let Some(s) = v.filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if let Ok(ms) = s.parse::<i64>() {
        return Ok(Some(ms));
    }
    chrono::DateTime::parse_from_rfc3339(s)
        .map(|d| Some(d.timestamp_millis()))
        .map_err(|_| ApiError::BadRequest("Invalid date".into()))
}

/// A row as the UI shows it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// Row id.
    pub id: String,
    /// Chain position.
    pub seq: i64,
    /// Action.
    pub action: String,
    /// Actor id.
    pub actor_id: Option<String>,
    /// Actor username.
    pub actor_name: String,
    /// Bucket.
    pub bucket: Option<String>,
    /// Target.
    pub target: Option<String>,
    /// Detail.
    pub detail: serde_json::Value,
    /// Whether the outcome is known.
    pub confirmed: bool,
    /// RFC 3339.
    pub created_at: String,
}

impl From<AuditRow> for Entry {
    fn from(r: AuditRow) -> Self {
        Self {
            id: r.id.to_string(),
            seq: r.seq,
            action: r.action,
            actor_id: r.actor_id,
            actor_name: r.actor_name,
            bucket: r.bucket,
            target: r.target,
            detail: r.detail,
            confirmed: r.confirmed,
            created_at: audit::iso_time(r.at),
        }
    }
}

/// A page of rows.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    /// Rows, newest first.
    pub entries: Vec<Entry>,
    /// Cursor for the next page.
    pub next_cursor: Option<String>,
}

/// What the caller may see: server-wide for managers and `audit.view_all`,
/// otherwise their buckets plus their own rows outside buckets.
fn filter_for(
    ctx: &ServerCtx,
    auth: &AuthUser,
    q: &SearchQuery,
    limit: u64,
) -> ApiResult<AuditFilter> {
    let wide = auth.has(Permission::AuditViewAll) || ctx.role >= ServerRole::Manager;
    // Users who reach every bucket are narrowed after the query, in `visible`.
    let reach = if wide || ctx.access.sees_all_buckets() {
        None
    } else {
        Some(ctx.access.granted_buckets())
    };
    Ok(AuditFilter {
        server_id: ctx.server.id.clone(),
        action: q.action.clone(),
        actor: q.actor.clone(),
        bucket: q.bucket.clone(),
        q: q.q.clone(),
        from: parse_time(q.from.as_deref())?,
        to: parse_time(q.to.as_deref())?,
        before_seq: q.cursor.as_deref().and_then(|c| c.parse().ok()),
        limit,
        reach,
        reader_id: Some(auth.user.id.clone()),
    })
}

fn visible(ctx: &ServerCtx, auth: &AuthUser, wide: bool, r: &AuditRow) -> bool {
    if OWNER_ONLY_ACTIONS.contains(&r.action.as_str()) && !ctx.access.is_owner() {
        return false;
    }
    if wide || ctx.role >= ServerRole::Manager {
        return true;
    }
    match &r.bucket {
        Some(b) => ctx.access.bucket_access(b).is_some(),
        None => r.actor_id.as_deref() == Some(auth.user.id.as_str()),
    }
}

/// `GET /api/servers/{id}/audit`.
///
/// # Errors
/// Returns 403 without read access, 409 with code `AUDIT_UNAVAILABLE` when
/// the log is off and empty.
pub async fn search(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<SearchQuery>,
) -> ApiResult<Json<Page>> {
    let ctx = load_server(&state, &auth.user, &id).await?;
    require_view(&ctx)?;
    let limit = q.limit.unwrap_or(PAGE_DEFAULT).clamp(1, PAGE_MAX);
    let filter = filter_for(&ctx, &auth, &q, limit)?;
    let wide = auth.has(Permission::AuditViewAll);
    let rows = state.store.query_audit(&filter).await?;
    if rows.is_empty() && !ctx.server.audit.enabled && q.cursor.is_none() {
        return Err(ApiError::coded(
            StatusCode::CONFLICT,
            code::AUDIT_UNAVAILABLE,
            "The activity log is off for this server",
        ));
    }
    let next_cursor = (rows.len() as u64 == limit)
        .then(|| rows.last().map(|r| r.seq.to_string()))
        .flatten();
    let entries = rows
        .into_iter()
        .filter(|r| visible(&ctx, &auth, wide, r))
        .map(Entry::from)
        .collect();
    ctx.record(&state, &auth.user, "audit.view", None, None, json!({}));
    Ok(Json(Page {
        entries,
        next_cursor,
    }))
}

/// Verify query.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyQuery {
    /// Start here; 0 for the beginning.
    #[serde(default)]
    pub from_seq: i64,
}

/// `GET /api/servers/{id}/audit/verify`.
///
/// # Errors
/// Returns 403 without verify access.
pub async fn verify(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<VerifyQuery>,
) -> ApiResult<Json<audit::Verification>> {
    let ctx = load_server(&state, &auth.user, &id).await?;
    if !audit_access(&ctx.server, &ctx.access, ctx.role).can_verify {
        return Err(ApiError::Forbidden(
            "You can't verify this server's activity log".into(),
        ));
    }
    let mut v = audit::verify(&state.store, state.audit.key(), &id, q.from_seq).await?;
    v.lost_events = state.audit.lost_events();
    Ok(Json(v))
}

/// `GET /api/servers/{id}/audit/export`: CSV of the filtered rows.
///
/// # Errors
/// Returns 403 without read access.
pub async fn export(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<SearchQuery>,
) -> ApiResult<Response> {
    let ctx = load_server(&state, &auth.user, &id).await?;
    require_view(&ctx)?;
    let mut filter = filter_for(&ctx, &auth, &q, EXPORT_BATCH)?;
    let wide = auth.has(Permission::AuditViewAll);
    ctx.record(&state, &auth.user, "audit.export", None, None, json!({}));
    let store = state.store.clone();
    let stream = async_stream(move |tx| async move {
        let _ = tx.send(Ok(audit::csv_header())).await;
        let mut sent = 0;
        loop {
            let rows = match store.query_audit(&filter).await {
                Ok(r) => r,
                Err(e) => {
                    let _ = tx.send(Err(std::io::Error::other(e.to_string()))).await;
                    return;
                }
            };
            let Some(last) = rows.last().map(|r| r.seq) else {
                return;
            };
            let n = rows.len() as u64;
            for r in rows.iter().filter(|r| visible(&ctx, &auth, wide, r)) {
                if tx.send(Ok(audit::csv_row(r))).await.is_err() {
                    return;
                }
            }
            sent += n;
            if n < EXPORT_BATCH || sent >= EXPORT_MAX_ROWS {
                return;
            }
            filter.before_seq = Some(last);
        }
    });
    let mut res = Body::from_stream(stream).into_response();
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    let name = format!("attachment; filename=\"audit-{id}.csv\"");
    if let Ok(v) = HeaderValue::from_str(&name) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(res)
}

/// Run `f` in a task that feeds a channel, and expose the channel as a stream.
fn async_stream<F, Fut>(f: F) -> impl futures_util::Stream<Item = Result<String, std::io::Error>>
where
    F: FnOnce(tokio::sync::mpsc::Sender<Result<String, std::io::Error>>) -> Fut,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let (tx, mut rx) = tokio::sync::mpsc::channel(16);
    tokio::spawn(f(tx));
    futures_util::stream::poll_fn(move |cx| rx.poll_recv(cx))
}
