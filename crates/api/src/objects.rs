//! Object routes inside a bucket. Every handler loads the bucket with the
//! action it needs, then checks each key against the caller's folders.

use crate::access::{load_bucket, BucketCtx};
use crate::auth::AuthUser;
use crate::body::{content_length, into_byte_stream};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use domain::folder_scope::folders_leading_to_scope;
use domain::ServerAction;
use s3::objects::{base_name, synthetic_folders};
use s3::types::{
    S3DeleteResult, S3DeleteTarget, S3KeyFailure, S3KeysPage, S3MoveResult, S3ObjectListPage,
    S3ObjectSettings, S3ObjectUploaded, S3ObjectsExist, S3PresignedUrl, SettingsUpdate,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Longest object key S3 accepts, in bytes.
pub const MAX_KEY_BYTES: usize = 1024;
/// Most keys in one batch request.
pub const MAX_BATCH_KEYS: usize = 1000;
/// Most keys in one move request.
pub const MAX_MOVE_KEYS: usize = 250;

/// Reject empty, oversized or control-character keys.
///
/// # Errors
/// Returns 400.
pub fn validate_key(key: &str) -> ApiResult<()> {
    if key.is_empty() || key.len() > MAX_KEY_BYTES || key.chars().any(char::is_control) {
        return Err(ApiError::BadRequest("Invalid object key".into()));
    }
    Ok(())
}

fn validate_file_key(key: &str) -> ApiResult<()> {
    validate_key(key)?;
    if key.ends_with('/') {
        return Err(ApiError::BadRequest("A file name can't end with /".into()));
    }
    Ok(())
}

fn validate_etag(e: &str) -> ApiResult<()> {
    let ok =
        e.len() <= 256 && e.len() >= 3 && e.starts_with('"') && e.ends_with('"') && e != "\"*\"";
    if ok {
        Ok(())
    } else {
        Err(ApiError::BadRequest("Invalid ETag".into()))
    }
}

type BucketPath = Path<(String, String)>;

async fn bucket(
    state: &AppState,
    auth: &AuthUser,
    p: &(String, String),
    action: ServerAction,
) -> ApiResult<BucketCtx> {
    load_bucket(state, &auth.user, &p.0, &p.1, action).await
}

/// Listing query.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListQuery {
    /// Folder prefix.
    #[serde(default)]
    pub prefix: String,
    /// Continuation token.
    pub continuation_token: Option<String>,
    /// Rows per page, 1 to 1000.
    pub block_size: Option<usize>,
}

/// `GET .../objects`: one level of a folder.
///
/// # Errors
/// Returns 403 when the prefix is outside the caller's folders and leads to
/// none of them.
pub async fn list(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(p): BucketPath,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<S3ObjectListPage>> {
    let ctx = bucket(&state, &auth, &p, ServerAction::ListObjects).await?;
    if !q.prefix.is_empty() {
        validate_key(&q.prefix)?;
    }
    if !ctx.prefix_allowed(&q.prefix) {
        let leading = ctx
            .folders()
            .map(|f| folders_leading_to_scope(f, &q.prefix))
            .unwrap_or_default();
        if leading.is_empty() {
            ctx.check_key(&q.prefix)?;
        }
        return Ok(Json(synthetic_folders(leading)));
    }
    let size = q.block_size.unwrap_or(200).clamp(1, 1000);
    let page = ctx
        .bucket
        .list_page(&q.prefix, q.continuation_token, size)
        .await?;
    ctx.record(
        &state,
        &auth.user,
        "object.list",
        Some(&q.prefix),
        json!({}),
    );
    Ok(Json(page))
}

/// Recursive key walk query.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeysQuery {
    /// Folder prefix, ending in `/`.
    pub prefix: String,
    /// Continuation token.
    pub continuation_token: Option<String>,
}

/// `GET .../objects/keys`: every key under a folder, for bulk actions.
///
/// # Errors
/// Returns 400 for a prefix without a trailing `/`, 403 outside the folders.
pub async fn keys(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(p): BucketPath,
    Query(q): Query<KeysQuery>,
) -> ApiResult<Json<S3KeysPage>> {
    let ctx = bucket(&state, &auth, &p, ServerAction::ListObjects).await?;
    validate_key(&q.prefix)?;
    if !q.prefix.ends_with('/') {
        return Err(ApiError::BadRequest("Prefix must end with /".into()));
    }
    ctx.check_key(&q.prefix)?;
    let mut page = ctx
        .bucket
        .list_keys(&q.prefix, q.continuation_token)
        .await?;
    page.objects.retain(|o| ctx.key_allowed(&o.key));
    Ok(Json(page))
}

/// Keys body.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeysBody {
    /// Keys.
    pub object_keys: Vec<String>,
}

/// `POST .../objects/exists`: which keys an upload would overwrite.
///
/// # Errors
/// Returns 400 for more than 1000 keys.
pub async fn exists(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(p): BucketPath,
    Json(b): Json<KeysBody>,
) -> ApiResult<Json<S3ObjectsExist>> {
    let ctx = bucket(&state, &auth, &p, ServerAction::UploadObject).await?;
    if b.object_keys.is_empty() || b.object_keys.len() > MAX_BATCH_KEYS {
        return Err(ApiError::BadRequest(format!(
            "Send 1 to {MAX_BATCH_KEYS} keys"
        )));
    }
    for k in &b.object_keys {
        validate_key(k)?;
    }
    ctx.check_keys(b.object_keys.iter().map(String::as_str))?;
    Ok(Json(ctx.bucket.exists(&b.object_keys).await?))
}

/// Single-object query.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyQuery {
    /// Key.
    pub object_key: String,
}

async fn object_ctx(
    state: &AppState,
    auth: &AuthUser,
    p: &(String, String),
    key: &str,
    action: ServerAction,
) -> ApiResult<BucketCtx> {
    validate_key(key)?;
    let ctx = bucket(state, auth, p, action).await?;
    ctx.check_key(key)?;
    Ok(ctx)
}

/// `GET .../objects/download-url`.
///
/// # Errors
/// Returns 404 for a missing object.
pub async fn download_url(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(p): BucketPath,
    Query(q): Query<KeyQuery>,
) -> ApiResult<Json<S3PresignedUrl>> {
    let ctx = object_ctx(
        &state,
        &auth,
        &p,
        &q.object_key,
        ServerAction::DownloadObject,
    )
    .await?;
    let head = ctx.bucket.settings(&q.object_key).await?;
    let url = ctx
        .bucket
        .presign_get(&q.object_key, Some(base_name(&q.object_key)), None)
        .await?;
    ctx.record(
        &state,
        &auth.user,
        "object.download",
        Some(&q.object_key),
        json!({ "size": head.content_length }),
    );
    Ok(Json(url))
}

/// Preview URL plus the object's settings.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    /// URL.
    #[serde(flatten)]
    pub url: S3PresignedUrl,
    /// Settings.
    #[serde(flatten)]
    pub settings: S3ObjectSettings,
}

/// `GET .../objects/preview-url`.
///
/// # Errors
/// Returns 404 for a missing object.
pub async fn preview_url(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(p): BucketPath,
    Query(q): Query<KeyQuery>,
) -> ApiResult<Json<Preview>> {
    let ctx = object_ctx(
        &state,
        &auth,
        &p,
        &q.object_key,
        ServerAction::DownloadObject,
    )
    .await?;
    let settings = ctx.bucket.settings(&q.object_key).await?;
    // Force the type the browser renders: a stored `text/html` on a `.pdf`
    // key must not run as markup in the preview frame at the provider origin.
    let url = ctx
        .bucket
        .presign_get(&q.object_key, None, Some("application/pdf"))
        .await?;
    ctx.record(
        &state,
        &auth.user,
        "object.view",
        Some(&q.object_key),
        json!({ "size": settings.content_length }),
    );
    Ok(Json(Preview { url, settings }))
}

/// `GET .../objects/v3/content`: the bytes of a small object for the editor.
///
/// The body is sent as an attachment with `nosniff`, never with the object's
/// own type: the API shares the UI's origin, so HTML from a bucket must not
/// render here. The real type travels in `X-Object-Content-Type`.
///
/// # Errors
/// Returns 413 past the editor limit.
pub async fn content(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(p): BucketPath,
    Query(q): Query<KeyQuery>,
) -> ApiResult<Response> {
    let ctx = object_ctx(
        &state,
        &auth,
        &p,
        &q.object_key,
        ServerAction::DownloadObject,
    )
    .await?;
    let (bytes, head) = ctx
        .bucket
        .read_small(&q.object_key, state.s3.max_edit_bytes)
        .await?;
    ctx.record(
        &state,
        &auth.user,
        "object.view",
        Some(&q.object_key),
        json!({ "size": bytes.len() }),
    );
    let mut res = Body::from(bytes).into_response();
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    h.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment"),
    );
    h.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    if let Ok(v) = HeaderValue::from_str(&head.content_type) {
        h.insert("x-object-content-type", v);
    }
    if let Some(Ok(v)) = head.e_tag.as_deref().map(HeaderValue::from_str) {
        h.insert(header::ETAG, v);
    }
    Ok(res)
}

/// `GET .../objects/v3/settings`.
///
/// # Errors
/// Returns 404 for a missing object.
pub async fn get_settings(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(p): BucketPath,
    Query(q): Query<KeyQuery>,
) -> ApiResult<Json<S3ObjectSettings>> {
    let ctx = object_ctx(
        &state,
        &auth,
        &p,
        &q.object_key,
        ServerAction::DownloadObject,
    )
    .await?;
    Ok(Json(ctx.bucket.settings(&q.object_key).await?))
}

/// Settings update body.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsBody {
    /// Key.
    pub object_key: String,
    /// ETag the caller last saw.
    pub expected_e_tag: String,
    /// New settings.
    #[serde(flatten)]
    pub settings: SettingsUpdate,
}

/// `PATCH .../objects/v3/settings`.
///
/// # Errors
/// Returns 412 when the object changed.
pub async fn update_settings(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(p): BucketPath,
    Json(b): Json<SettingsBody>,
) -> ApiResult<Json<S3ObjectSettings>> {
    let ctx = object_ctx(&state, &auth, &p, &b.object_key, ServerAction::UploadObject).await?;
    validate_etag(&b.expected_e_tag)?;
    if b.settings.content_type.trim().is_empty() || b.settings.metadata.len() > 50 {
        return Err(ApiError::BadRequest(
            "Content type is required and metadata is limited to 50 keys".into(),
        ));
    }
    let out = ctx
        .bucket
        .update_settings(&b.object_key, &b.settings, &b.expected_e_tag)
        .await?;
    ctx.record(
        &state,
        &auth.user,
        "object.settings",
        Some(&b.object_key),
        json!({ "contentType": out.content_type }),
    );
    Ok(Json(out))
}

/// New folder body.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderBody {
    /// Folder key, ending in `/`.
    pub folder_key: String,
}

/// `POST .../objects/v3/folders`.
///
/// # Errors
/// Returns 400 without a trailing `/`.
pub async fn create_folder(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(p): BucketPath,
    Json(b): Json<FolderBody>,
) -> ApiResult<(StatusCode, Json<serde_json::Value>)> {
    if !b.folder_key.ends_with('/') {
        return Err(ApiError::BadRequest("Folders must end with /".into()));
    }
    let ctx = object_ctx(&state, &auth, &p, &b.folder_key, ServerAction::UploadObject).await?;
    ctx.bucket.create_folder(&b.folder_key).await?;
    ctx.record(
        &state,
        &auth.user,
        "folder.create",
        Some(&b.folder_key),
        json!({}),
    );
    Ok((StatusCode::CREATED, Json(json!({ "key": b.folder_key }))))
}

/// Upload query.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadQuery {
    /// Key.
    pub object_key: String,
    /// Content-Type to store.
    pub content_type: Option<String>,
    /// ETag of the object being replaced; omit for a new object.
    pub expected_e_tag: Option<String>,
}

/// `PUT .../objects/v3/upload`: stream the request body into one object.
///
/// # Errors
/// Returns 411 without a Content-Length, 413 past the upload limit, 409 when
/// the key exists and no ETag was given, 503 when every upload slot is busy.
pub async fn upload(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(p): BucketPath,
    Query(q): Query<UploadQuery>,
    headers: HeaderMap,
    body: Body,
) -> ApiResult<(StatusCode, Json<S3ObjectUploaded>)> {
    validate_file_key(&q.object_key)?;
    if let Some(e) = &q.expected_e_tag {
        validate_etag(e)?;
    }
    let ctx = object_ctx(&state, &auth, &p, &q.object_key, ServerAction::UploadObject).await?;
    let length = content_length(&headers)?;
    // One PUT is capped at S3's single-object limit; larger files go multipart.
    let single_max = state.s3.max_upload_bytes.min(5 * 1024 * 1024 * 1024);
    if u64::try_from(length).unwrap_or(u64::MAX) > single_max {
        return Err(ApiError::TooLarge(format!(
            "Single uploads are limited to {single_max} bytes; larger files use multipart"
        )));
    }
    let _slot = crate::body::upload_slot(&state)?;
    let content_type = q
        .content_type
        .filter(|c| !c.trim().is_empty())
        .unwrap_or_else(|| "application/octet-stream".into());
    let stream = into_byte_stream(body, length);
    let out = ctx
        .bucket
        .put(
            &q.object_key,
            stream,
            length,
            &content_type,
            q.expected_e_tag.as_deref(),
            false,
        )
        .await?;
    ctx.record(
        &state,
        &auth.user,
        "object.upload",
        Some(&q.object_key),
        json!({ "size": out.size, "contentType": content_type, "replaced": q.expected_e_tag.is_some() }),
    );
    Ok((StatusCode::CREATED, Json(out)))
}

/// Rename body.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameBody {
    /// Current key.
    pub object_key: String,
    /// New key.
    pub new_object_key: String,
    /// ETag the caller last saw.
    pub expected_e_tag: String,
}

/// `POST .../objects/v3/rename`.
///
/// # Errors
/// Returns 400 for folders or identical keys, 409 when the new key exists.
pub async fn rename(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(p): BucketPath,
    Json(b): Json<RenameBody>,
) -> ApiResult<StatusCode> {
    validate_file_key(&b.object_key)?;
    validate_file_key(&b.new_object_key)?;
    validate_etag(&b.expected_e_tag)?;
    if b.object_key == b.new_object_key {
        return Err(ApiError::BadRequest(
            "New name must be different from the current name".into(),
        ));
    }
    let ctx = object_ctx(&state, &auth, &p, &b.object_key, ServerAction::DeleteObject).await?;
    ctx.check_key(&b.new_object_key)?;
    ctx.bucket
        .rename(&b.object_key, &b.new_object_key, Some(&b.expected_e_tag))
        .await?;
    ctx.record(
        &state,
        &auth.user,
        "object.rename",
        Some(&b.object_key),
        json!({ "to": b.new_object_key }),
    );
    Ok(StatusCode::NO_CONTENT)
}

/// Copy body.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyBody {
    /// Source key.
    pub object_key: String,
    /// Destination key.
    pub new_object_key: String,
    /// Source ETag.
    pub expected_e_tag: String,
    /// Destination ETag to replace, if any.
    pub expected_destination_e_tag: Option<String>,
}

/// `POST .../objects/v3/copy`.
///
/// # Errors
/// Returns 409 when the destination exists and no destination ETag was given.
pub async fn copy(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(p): BucketPath,
    Json(b): Json<CopyBody>,
) -> ApiResult<(StatusCode, Json<S3ObjectUploaded>)> {
    validate_file_key(&b.object_key)?;
    validate_file_key(&b.new_object_key)?;
    validate_etag(&b.expected_e_tag)?;
    if let Some(e) = &b.expected_destination_e_tag {
        validate_etag(e)?;
    }
    if b.object_key == b.new_object_key {
        return Err(ApiError::BadRequest(
            "New name must be different from the current name".into(),
        ));
    }
    let ctx = object_ctx(&state, &auth, &p, &b.object_key, ServerAction::UploadObject).await?;
    ctx.check_key(&b.new_object_key)?;
    let out = ctx
        .bucket
        .copy(
            &b.object_key,
            &b.new_object_key,
            Some(&b.expected_e_tag),
            b.expected_destination_e_tag.as_deref(),
            false,
        )
        .await?;
    ctx.record(
        &state,
        &auth.user,
        "object.copy",
        Some(&b.object_key),
        json!({ "to": b.new_object_key }),
    );
    Ok((StatusCode::CREATED, Json(out)))
}

/// One move.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveItem {
    /// Current key.
    pub key: String,
    /// New key.
    pub new_key: String,
    /// ETag the caller last saw.
    #[serde(default)]
    pub expected_e_tag: Option<String>,
}

/// Move body.
#[derive(Debug, Deserialize)]
pub struct MoveBody {
    /// Moves, at most 250.
    pub objects: Vec<MoveItem>,
}

fn refused(key: &str) -> S3KeyFailure {
    S3KeyFailure {
        key: key.to_owned(),
        message: "That's outside the folders you can open.".into(),
        retryable: false,
        refused: true,
    }
}

/// `POST .../objects/v3/move`: partial result, one entry per key.
///
/// # Errors
/// Returns 400 for an empty or oversized batch.
pub async fn move_objects(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(p): BucketPath,
    Json(b): Json<MoveBody>,
) -> ApiResult<Json<S3MoveResult>> {
    if b.objects.is_empty() || b.objects.len() > MAX_MOVE_KEYS {
        return Err(ApiError::BadRequest(format!(
            "Move 1 to {MAX_MOVE_KEYS} objects at a time"
        )));
    }
    let ctx = bucket(&state, &auth, &p, ServerAction::DeleteObject).await?;
    let mut failed = Vec::new();
    let mut moves = Vec::new();
    for m in b.objects {
        validate_key(&m.key)?;
        validate_key(&m.new_key)?;
        if m.key == m.new_key || m.key.ends_with('/') != m.new_key.ends_with('/') {
            return Err(ApiError::BadRequest("Invalid move".into()));
        }
        if ctx.key_allowed(&m.key) && ctx.key_allowed(&m.new_key) {
            moves.push((m.key, m.new_key, m.expected_e_tag));
        } else {
            failed.push(refused(&m.key));
        }
    }
    let mut out = ctx.bucket.move_many(moves.clone()).await;
    for (from, to, _) in &moves {
        if out.moved.contains(from) {
            ctx.record(
                &state,
                &auth.user,
                "object.move",
                Some(from),
                json!({ "to": to }),
            );
        }
    }
    out.failed.extend(failed);
    Ok(Json(out))
}

/// Delete body.
#[derive(Debug, Deserialize)]
pub struct DeleteBody {
    /// Targets, at most 1000.
    pub objects: Vec<S3DeleteTarget>,
}

/// `DELETE .../objects/v3`: partial result, one entry per key.
///
/// # Errors
/// Returns 400 for an empty or oversized batch.
pub async fn delete_objects(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(p): BucketPath,
    Json(b): Json<DeleteBody>,
) -> ApiResult<Json<S3DeleteResult>> {
    if b.objects.is_empty() || b.objects.len() > MAX_BATCH_KEYS {
        return Err(ApiError::BadRequest(format!(
            "Delete 1 to {MAX_BATCH_KEYS} objects at a time"
        )));
    }
    let ctx = bucket(&state, &auth, &p, ServerAction::DeleteObject).await?;
    let mut refused_keys = Vec::new();
    let mut targets = Vec::new();
    for t in b.objects {
        validate_key(&t.key)?;
        if let Some(e) = &t.expected_e_tag {
            validate_etag(e)?;
        }
        if ctx.key_allowed(&t.key) {
            targets.push(t);
        } else {
            refused_keys.push(refused(&t.key));
        }
    }
    let mut out = ctx.bucket.delete_many(targets).await;
    for k in &out.deleted {
        ctx.record(
            &state,
            &auth.user,
            "object.delete",
            Some(k),
            json!({ "count": out.deleted.len() }),
        );
    }
    out.failed.extend(refused_keys);
    Ok(Json(out))
}
