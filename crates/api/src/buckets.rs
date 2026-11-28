//! Bucket listing, creation and removal.

use crate::access::{load_bucket, load_server};
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use domain::{ServerAction, ServerRole};
use s3::types::S3Bucket;
use s3::S3Error;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Buckets the caller can open.
#[derive(Debug, Serialize)]
pub struct BucketList {
    /// Buckets.
    pub buckets: Vec<S3Bucket>,
}

/// `GET /api/servers/{id}/buckets`.
///
/// # Errors
/// Returns 404 for an unreachable server, or the storage error.
pub async fn list(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<BucketList>> {
    let ctx = load_server(&state, &auth.user, &id).await?;
    ctx.require(ServerAction::ListBuckets)?;
    let names: Vec<(String, Option<String>)> = if ctx.access.sees_all_buckets() {
        if ctx.server.restricted_buckets {
            ctx.server
                .allowed_buckets
                .iter()
                .map(|b| (b.clone(), None))
                .collect()
        } else {
            let client = ctx.client(&state).await?;
            match client.list_buckets().await {
                Ok(list) => list,
                // Credentials limited to some buckets cannot list them all;
                // fall back to the buckets granted one by one.
                Err(S3Error::AccessDenied(_)) => ctx
                    .access
                    .granted_buckets()
                    .into_iter()
                    .map(|b| (b, None))
                    .collect(),
                Err(e) => return Err(e.into()),
            }
        }
    } else {
        ctx.access
            .granted_buckets()
            .into_iter()
            .map(|b| (b, None))
            .collect()
    };
    let buckets = names
        .into_iter()
        .filter_map(|(name, created)| {
            let access = ctx.access.bucket_access(&name)?;
            Some(S3Bucket {
                name,
                creation_date: created,
                user_role: access.role,
                folders: access.folders,
            })
        })
        .collect();
    Ok(Json(BucketList { buckets }))
}

/// New bucket body.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateBucket {
    /// Name.
    pub bucket_name: String,
}

/// Created bucket.
#[derive(Debug, Serialize)]
pub struct CreatedBucket {
    /// The bucket.
    pub bucket: S3Bucket,
    /// Set when the bucket already existed and was put back on the list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub existing: Option<bool>,
}

/// `POST /api/servers/{id}/buckets`.
///
/// # Errors
/// Returns 403 below editor, or for users who would not see the new bucket;
/// 409 when the name is taken.
pub async fn create(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<CreateBucket>,
) -> ApiResult<(StatusCode, Json<CreatedBucket>)> {
    let ctx = load_server(&state, &auth.user, &id).await?;
    ctx.require(ServerAction::CreateBucket)?;
    let name = b.bucket_name.trim().to_owned();
    let valid = (3..=63).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-')
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.ends_with(|c: char| c.is_ascii_alphanumeric());
    if !valid {
        return Err(ApiError::BadRequest(
            "Bucket names are 3 to 63 lowercase letters, digits, dots and hyphens".into(),
        ));
    }
    if ctx.server.restricted_buckets && !ctx.access.is_owner() {
        return Err(ApiError::Forbidden(
            "Only the owner can add buckets to this server".into(),
        ));
    }
    if !ctx.access.sees_all_buckets() {
        return Err(ApiError::Forbidden(
            "You need access to every bucket on this server to create one".into(),
        ));
    }
    let client = ctx.client(&state).await?;
    let mut existing = None;
    match client.create_bucket(&name).await {
        Ok(()) => {}
        Err(S3Error::Conflict(m)) => {
            let listed = ctx.server.allowed_buckets.contains(&name);
            if !ctx.server.restricted_buckets || listed {
                return Err(ApiError::Conflict(m));
            }
            existing = Some(true);
        }
        Err(e) => return Err(e.into()),
    }
    if ctx.server.restricted_buckets && !ctx.server.allowed_buckets.contains(&name) {
        let mut list = ctx.server.allowed_buckets.clone();
        list.push(name.clone());
        list.sort();
        state.store.set_allowed_buckets(&id, true, list).await?;
    }
    ctx.record(
        &state,
        &auth.user,
        "bucket.create",
        Some(&name),
        None,
        json!({}),
    );
    let role = if ctx.access.is_owner() {
        ServerRole::Owner
    } else {
        ctx.role
    };
    Ok((
        StatusCode::CREATED,
        Json(CreatedBucket {
            bucket: S3Bucket {
                name,
                creation_date: None,
                user_role: role,
                folders: None,
            },
            existing,
        }),
    ))
}

/// `DELETE /api/servers/{id}/buckets/{bucket}`: take a bucket off a
/// restricted server's list and drop its grants. The bucket and its files stay.
///
/// # Errors
/// Returns 403 below manager, 409 on a server that is not restricted.
pub async fn remove(
    auth: AuthUser,
    State(state): State<AppState>,
    Path((id, bucket)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let ctx = load_bucket(&state, &auth.user, &id, &bucket, ServerAction::DeleteBucket).await?;
    ctx.server.require(ServerAction::DeleteBucket)?;
    if !ctx.server.server.restricted_buckets {
        return Err(ApiError::Conflict(
            "This server shows every bucket its credentials reach, so there is no list to remove it from".into(),
        ));
    }
    let list: Vec<String> = ctx
        .server
        .server
        .allowed_buckets
        .iter()
        .filter(|b| **b != bucket)
        .cloned()
        .collect();
    state.store.set_allowed_buckets(&id, true, list).await?;
    state.store.remove_bucket_grants(&id, &bucket).await?;
    ctx.record(&state, &auth.user, "bucket.remove", None, json!({}));
    Ok(StatusCode::NO_CONTENT)
}
