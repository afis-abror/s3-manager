//! Copying an object to another bucket or server.

use crate::access::load_bucket;
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::objects::validate_key;
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use domain::ServerAction;
use s3::transfer::{transfer, TransferTarget};
use s3::types::S3ObjectUploaded;
use serde::Deserialize;
use serde_json::json;

/// Source of a transfer.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    /// Bucket on the server in the path.
    pub bucket_name: String,
    /// Key.
    pub object_key: String,
    /// ETag the caller last saw.
    pub expected_e_tag: Option<String>,
}

/// Destination of a transfer.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Destination {
    /// Server, possibly another one.
    pub server_id: String,
    /// Bucket.
    pub bucket_name: String,
    /// Key.
    pub object_key: String,
}

/// Transfer body.
#[derive(Debug, Deserialize)]
pub struct TransferBody {
    /// Where from.
    pub source: Source,
    /// Where to.
    pub destination: Destination,
    /// Replace an existing destination object.
    #[serde(default)]
    pub overwrite: bool,
}

/// `POST /api/servers/{id}/transfers`.
///
/// # Errors
/// Returns 403 without download access on the source or upload access on the
/// destination, 409 when the destination exists and `overwrite` is off.
pub async fn create(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<TransferBody>,
) -> ApiResult<(StatusCode, Json<S3ObjectUploaded>)> {
    validate_key(&b.source.object_key)?;
    validate_key(&b.destination.object_key)?;
    if b.source.object_key.ends_with('/') || b.destination.object_key.ends_with('/') {
        return Err(ApiError::BadRequest("Folders can't be transferred".into()));
    }
    let src = load_bucket(
        &state,
        &auth.user,
        &id,
        &b.source.bucket_name,
        ServerAction::DownloadObject,
    )
    .await?;
    src.check_key(&b.source.object_key)?;
    let dst = load_bucket(
        &state,
        &auth.user,
        &b.destination.server_id,
        &b.destination.bucket_name,
        ServerAction::UploadObject,
    )
    .await?;
    dst.check_key(&b.destination.object_key)?;
    let same_server = id == b.destination.server_id;
    if same_server
        && b.source.bucket_name == b.destination.bucket_name
        && b.source.object_key == b.destination.object_key
    {
        return Err(ApiError::BadRequest(
            "Source and destination are the same".into(),
        ));
    }
    let target = TransferTarget {
        bucket: &dst.bucket,
        key: &b.destination.object_key,
        overwrite: b.overwrite,
        same_server,
    };
    let out = transfer(
        &src.bucket,
        &b.source.object_key,
        b.source.expected_e_tag.as_deref(),
        target,
    )
    .await?;
    let detail = json!({
        "toServer": b.destination.server_id,
        "toBucket": b.destination.bucket_name,
        "toKey": b.destination.object_key,
        "size": out.size,
    });
    src.record(
        &state,
        &auth.user,
        "object.transfer",
        Some(&b.source.object_key),
        detail.clone(),
    );
    if !same_server {
        dst.record(
            &state,
            &auth.user,
            "object.upload",
            Some(&b.destination.object_key),
            json!({ "size": out.size, "transfer": true }),
        );
    }
    Ok((StatusCode::CREATED, Json(out)))
}
