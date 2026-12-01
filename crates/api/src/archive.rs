//! Zip downloads. The browser cannot attach a bearer token to a plain
//! navigation, so a POST with the token issues a short-lived ticket and the
//! download URL carries the ticket instead. Access is checked again when the
//! ticket is redeemed.

use crate::access::load_bucket;
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::objects::{validate_key, MAX_BATCH_KEYS};
use crate::state::AppState;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use domain::{now_ms, ServerAction};
use rand::RngCore;
use s3::archive::{archive_filename, collect_entries, stream_zip};
use s3::objects::content_disposition;
use serde::{Deserialize, Serialize};
use serde_json::json;
use storage::ArchiveTicket;

const TICKET_TTL_MS: i64 = 5 * 60 * 1000;

/// Archive request.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveBody {
    /// Files and folders (ending in `/`) to include.
    pub object_keys: Vec<String>,
}

/// Issued ticket.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TicketView {
    /// Token for the download URL.
    pub token: String,
    /// RFC 3339.
    pub expires_at: String,
    /// Download file name.
    pub filename: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Payload {
    keys: Vec<String>,
    filename: String,
}

/// `POST .../objects/v3/archive`.
///
/// # Errors
/// Returns 400 for an empty or oversized selection, 403 outside the folders.
pub async fn create(
    auth: AuthUser,
    State(state): State<AppState>,
    Path((id, bucket)): Path<(String, String)>,
    Json(b): Json<ArchiveBody>,
) -> ApiResult<(StatusCode, Json<TicketView>)> {
    if b.object_keys.is_empty() || b.object_keys.len() > MAX_BATCH_KEYS {
        return Err(ApiError::BadRequest(format!(
            "Zip 1 to {MAX_BATCH_KEYS} items at a time"
        )));
    }
    let ctx = load_bucket(
        &state,
        &auth.user,
        &id,
        &bucket,
        ServerAction::DownloadObject,
    )
    .await?;
    for k in &b.object_keys {
        validate_key(k)?;
        ctx.check_key(k)?;
    }
    let mut raw = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut raw);
    let token = URL_SAFE_NO_PAD.encode(raw);
    let filename = archive_filename(&bucket, &b.object_keys);
    let expires_at = now_ms() + TICKET_TTL_MS;
    let payload = serde_json::to_value(Payload {
        keys: b.object_keys,
        filename: filename.clone(),
    })
    .map_err(|e| ApiError::Internal(e.to_string()))?;
    state
        .store
        .create_ticket(&ArchiveTicket {
            id: token.clone(),
            user_id: auth.user.id.clone(),
            server_id: id,
            bucket,
            payload,
            expires_at,
        })
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(TicketView {
            token,
            expires_at: audit::iso_time(expires_at),
            filename,
        }),
    ))
}

/// `GET .../objects/v3/archive/{token}`: stream the zip.
///
/// # Errors
/// Returns 404 for an unknown or expired ticket or one for another bucket,
/// 413 past the zip limits.
pub async fn download(
    State(state): State<AppState>,
    Path((id, bucket, token)): Path<(String, String, String)>,
) -> ApiResult<Response> {
    let gone =
        || ApiError::NotFound("This download link expired. Start the download again.".into());
    let ticket = state.store.get_ticket(&token).await?.ok_or_else(gone)?;
    if ticket.server_id != id || ticket.bucket != bucket {
        return Err(gone());
    }
    let user = state
        .store
        .get_user(&ticket.user_id)
        .await?
        .filter(|u| !u.disabled)
        .ok_or_else(gone)?;
    // Consume on redemption: a leaked URL works once, not for the TTL.
    state.store.delete_ticket(&token).await?;
    let payload: Payload = serde_json::from_value(ticket.payload).map_err(|_| gone())?;
    let ctx = load_bucket(&state, &user, &id, &bucket, ServerAction::DownloadObject).await?;
    let entries = collect_entries(
        &ctx.bucket,
        &payload.keys,
        |k| ctx.key_allowed(k),
        state.s3.max_archive_objects,
        state.s3.max_archive_bytes,
    )
    .await?;
    let total: i64 = entries.iter().map(|e| e.size).sum();
    ctx.record(
        &state,
        &user,
        "object.archive",
        None,
        json!({ "files": entries.len(), "size": total }),
    );
    let mut res = Body::from_stream(stream_zip(ctx.bucket.clone(), entries)).into_response();
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/zip"),
    );
    if let Ok(v) = HeaderValue::from_str(&content_disposition("attachment", &payload.filename)) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(res)
}
