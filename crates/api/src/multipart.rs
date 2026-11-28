//! Multipart upload routes, driven by the browser for files over 64 MiB.

use crate::access::{load_bucket, BucketCtx};
use crate::auth::AuthUser;
use crate::body::{content_length, into_byte_stream, upload_slot};
use crate::error::{ApiError, ApiResult};
use crate::objects::validate_key;
use crate::state::AppState;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use domain::ServerAction;
use s3::multipart::{AbortResult, MultipartCreated, UploadRef, MAX_PARTS, MAX_PART_BYTES};
use s3::types::{MultipartUploadPage, PartInfo, S3ObjectUploaded};
use serde::{Deserialize, Serialize};
use serde_json::json;

type BucketPath = Path<(String, String)>;

async fn ctx_for(
    state: &AppState,
    auth: &AuthUser,
    p: &(String, String),
    key: &str,
) -> ApiResult<BucketCtx> {
    validate_key(key)?;
    let ctx = load_bucket(state, &auth.user, &p.0, &p.1, ServerAction::UploadObject).await?;
    ctx.check_key(key)?;
    Ok(ctx)
}

/// Listing query.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadsQuery {
    /// Prefix.
    #[serde(default)]
    pub prefix: String,
    /// Key marker.
    pub key_marker: Option<String>,
    /// Upload id marker.
    pub upload_id_marker: Option<String>,
}

/// `GET .../multipart-uploads`: incomplete uploads, for cleanup.
///
/// # Errors
/// Returns 403 below editor.
pub async fn list(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(p): BucketPath,
    Query(q): Query<UploadsQuery>,
) -> ApiResult<Json<MultipartUploadPage>> {
    let ctx = load_bucket(&state, &auth.user, &p.0, &p.1, ServerAction::UploadObject).await?;
    let mut page = ctx
        .bucket
        .list_uploads(&q.prefix, q.key_marker, q.upload_id_marker)
        .await?;
    page.uploads.retain(|u| ctx.key_allowed(&u.key));
    Ok(Json(page))
}

/// Bulk abort body.
#[derive(Debug, Deserialize)]
pub struct AbortManyBody {
    /// Uploads.
    pub uploads: Vec<UploadRef>,
}

/// `DELETE .../multipart-uploads`.
///
/// # Errors
/// Returns 400 for an empty or oversized batch.
pub async fn abort_many(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(p): BucketPath,
    Json(b): Json<AbortManyBody>,
) -> ApiResult<Json<AbortResult>> {
    if b.uploads.is_empty() || b.uploads.len() > 1000 {
        return Err(ApiError::BadRequest(
            "Abort 1 to 1000 uploads at a time".into(),
        ));
    }
    let ctx = load_bucket(&state, &auth.user, &p.0, &p.1, ServerAction::UploadObject).await?;
    ctx.check_keys(b.uploads.iter().map(|u| u.key.as_str()))?;
    let out = ctx.bucket.abort_many(b.uploads).await;
    for u in &out.aborted {
        ctx.record(
            &state,
            &auth.user,
            "object.multipart_abort",
            Some(&u.key),
            json!({ "count": out.aborted.len() }),
        );
    }
    Ok(Json(out))
}

/// Create body.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateBody {
    /// Key.
    pub object_key: String,
    /// Content-Type.
    pub content_type: Option<String>,
    /// Total size.
    pub total_bytes: i64,
    /// ETag of the object being replaced.
    pub expected_e_tag: Option<String>,
}

/// `POST .../multipart-uploads`.
///
/// # Errors
/// Returns 409 when the key exists and no ETag was given.
pub async fn create(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(p): BucketPath,
    Json(b): Json<CreateBody>,
) -> ApiResult<(StatusCode, Json<MultipartCreated>)> {
    if b.object_key.ends_with('/') {
        return Err(ApiError::BadRequest("A file name can't end with /".into()));
    }
    let max = i64::try_from(state.s3.max_upload_bytes)
        .unwrap_or(i64::MAX)
        .min(MAX_PARTS * MAX_PART_BYTES);
    if b.total_bytes < 1 || b.total_bytes > max {
        return Err(ApiError::TooLarge(format!(
            "Uploads are limited to {max} bytes"
        )));
    }
    let ctx = ctx_for(&state, &auth, &p, &b.object_key).await?;
    let ct = b
        .content_type
        .filter(|c| !c.trim().is_empty())
        .unwrap_or_else(|| "application/octet-stream".into());
    let out = ctx
        .bucket
        .create_upload(
            &b.object_key,
            &ct,
            b.total_bytes,
            b.expected_e_tag.as_deref(),
            false,
        )
        .await?;
    Ok((StatusCode::CREATED, Json(out)))
}

/// Part query.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartQuery {
    /// Key.
    pub object_key: String,
    /// Upload id.
    pub upload_id: String,
    /// Part number.
    pub part_number: i32,
}

/// `PUT .../multipart-uploads/parts`: stream one part.
///
/// # Errors
/// Returns 411 without a Content-Length, 413 for an oversized part.
pub async fn upload_part(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(p): BucketPath,
    Query(q): Query<PartQuery>,
    headers: HeaderMap,
    body: Body,
) -> ApiResult<Json<PartInfo>> {
    if !(1..=10_000).contains(&q.part_number) {
        return Err(ApiError::BadRequest("Invalid part number".into()));
    }
    let ctx = ctx_for(&state, &auth, &p, &q.object_key).await?;
    let length = content_length(&headers)?;
    if length == 0 || length > MAX_PART_BYTES {
        return Err(ApiError::TooLarge(format!(
            "Parts are limited to {MAX_PART_BYTES} bytes"
        )));
    }
    let _slot = upload_slot(&state)?;
    let part = ctx
        .bucket
        .upload_part(
            &q.object_key,
            &q.upload_id,
            q.part_number,
            into_byte_stream(body, length),
            length,
        )
        .await?;
    Ok(Json(part))
}

/// Parts query.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartsQuery {
    /// Key.
    pub object_key: String,
    /// Upload id.
    pub upload_id: String,
}

/// Uploaded parts.
#[derive(Debug, Serialize)]
pub struct Parts {
    /// Parts.
    pub parts: Vec<PartInfo>,
}

/// `GET .../multipart-uploads/parts`: for resuming.
///
/// # Errors
/// Returns 404 for an unknown upload.
pub async fn list_parts(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(p): BucketPath,
    Query(q): Query<PartsQuery>,
) -> ApiResult<Json<Parts>> {
    let ctx = ctx_for(&state, &auth, &p, &q.object_key).await?;
    Ok(Json(Parts {
        parts: ctx.bucket.list_parts(&q.object_key, &q.upload_id).await?,
    }))
}

/// Complete body.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompleteBody {
    /// Key.
    pub object_key: String,
    /// Upload id.
    pub upload_id: String,
    /// Parts, numbered from 1 without gaps.
    pub parts: Vec<PartInfo>,
    /// ETag of the object being replaced.
    pub expected_e_tag: Option<String>,
}

/// `POST .../multipart-uploads/complete`.
///
/// # Errors
/// Returns 400 for gaps in the part list, 409/412 when the destination moved.
pub async fn complete(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(p): BucketPath,
    Json(b): Json<CompleteBody>,
) -> ApiResult<(StatusCode, Json<S3ObjectUploaded>)> {
    let numbered = b
        .parts
        .iter()
        .enumerate()
        .all(|(i, part)| i64::from(part.part_number) == i64::try_from(i).unwrap_or(-1) + 1);
    if b.parts.is_empty() || !numbered {
        return Err(ApiError::BadRequest(
            "Parts must be numbered from 1 without gaps".into(),
        ));
    }
    let ctx = ctx_for(&state, &auth, &p, &b.object_key).await?;
    let detail = json!({ "parts": b.parts.len(), "replaced": b.expected_e_tag.is_some() });
    match ctx
        .bucket
        .complete_upload(
            &b.object_key,
            &b.upload_id,
            &b.parts,
            b.expected_e_tag.as_deref(),
            false,
        )
        .await
    {
        Ok(out) => {
            ctx.record(
                &state,
                &auth.user,
                "object.upload",
                Some(&b.object_key),
                json!({ "size": out.size, "parts": b.parts.len() }),
            );
            Ok((StatusCode::CREATED, Json(out)))
        }
        Err(e @ s3::S3Error::Unavailable(_)) => {
            ctx.record_unconfirmed(
                &state,
                &auth.user,
                "object.upload",
                Some(&b.object_key),
                detail,
            );
            Err(e.into())
        }
        Err(e) => Err(e.into()),
    }
}

/// Abort body.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AbortBody {
    /// Key.
    pub object_key: String,
    /// Upload id.
    pub upload_id: String,
}

/// `DELETE .../multipart-uploads/upload`.
///
/// # Errors
/// Returns the storage error.
pub async fn abort(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(p): BucketPath,
    Json(b): Json<AbortBody>,
) -> ApiResult<StatusCode> {
    let ctx = ctx_for(&state, &auth, &p, &b.object_key).await?;
    ctx.bucket.abort_upload(&b.object_key, &b.upload_id).await?;
    Ok(StatusCode::NO_CONTENT)
}
