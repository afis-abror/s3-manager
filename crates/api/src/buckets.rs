//! Bucket listing, creation, removal from a server's list, and deletion.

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

/// How many DB-listed buckets are checked one by one when the credentials
/// cannot list buckets; past this the list is shown as stored.
const MAX_EXISTENCE_CHECKS: usize = 50;

/// Drop buckets that storage says are gone from the allow-list and every
/// grant, so a bucket deleted elsewhere stops showing for everyone.
async fn forget_missing(state: &AppState, server_id: &str, missing: &[String]) {
    for bucket in missing {
        match state.store.forget_bucket(server_id, bucket).await {
            Ok(()) => {
                tracing::info!(server_id, bucket, "bucket no longer exists, forgotten");
                state.audit.record(audit::AuditEvent {
                    server_id: server_id.to_owned(),
                    actor_id: None,
                    actor_name: "system".into(),
                    action: "bucket.missing".into(),
                    bucket: Some(bucket.clone()),
                    target: None,
                    detail: json!({}),
                    confirmed: true,
                });
            }
            Err(e) => tracing::warn!(error = %e, bucket, "could not forget a missing bucket"),
        }
    }
}

/// Names stored in the database (allow-list and grants) that storage
/// confirms no longer exist. Errors count as "still there".
async fn confirmed_missing(
    client: &s3::ServerClient,
    listed: Option<&[(String, Option<String>)]>,
    stored: Vec<String>,
) -> Vec<String> {
    use futures_util::stream::{self, StreamExt};
    if let Some(list) = listed {
        return stored
            .into_iter()
            .filter(|name| !list.iter().any(|(n, _)| n == name))
            .collect();
    }
    if stored.len() > MAX_EXISTENCE_CHECKS {
        return vec![];
    }
    stream::iter(stored)
        .map(|name| async move {
            let gone = matches!(client.bucket_exists(&name).await, Ok(false));
            (name, gone)
        })
        .buffered(8)
        .filter_map(|(name, gone)| async move { gone.then_some(name) })
        .collect()
        .await
}

/// `GET /api/servers/{id}/buckets`. Also forgets buckets that were deleted
/// outside this app.
///
/// # Errors
/// Returns 404 for an unreachable server, or the storage error when the
/// caller should see every bucket and storage cannot list them.
pub async fn list(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<BucketList>> {
    let ctx = load_server(&state, &auth.user, &id).await?;
    ctx.require(ServerAction::ListBuckets)?;
    let lists_provider = ctx.access.sees_all_buckets() && !ctx.server.restricted_buckets;
    let client = match ctx.client(&state).await {
        Ok(c) => Some(c),
        Err(e) if lists_provider => return Err(e),
        Err(_) => None,
    };
    let listed = match &client {
        Some(c) => match c.list_buckets().await {
            Ok(list) => Some(list),
            Err(S3Error::AccessDenied(_)) => None,
            Err(e) if lists_provider => return Err(e.into()),
            Err(_) => None,
        },
        None => None,
    };

    let mut stored = state.store.granted_bucket_names(&id).await?;
    if ctx.server.restricted_buckets {
        stored.extend(ctx.server.allowed_buckets.iter().cloned());
        stored.sort();
        stored.dedup();
    }
    let missing = match &client {
        Some(c) => confirmed_missing(c, listed.as_deref(), stored).await,
        None => vec![],
    };
    forget_missing(&state, &id, &missing).await;

    let created_of = |name: &str| {
        listed
            .as_ref()
            .and_then(|l| l.iter().find(|(n, _)| n == name))
            .and_then(|(_, c)| c.clone())
    };
    let names: Vec<String> = if lists_provider {
        match &listed {
            Some(list) => list.iter().map(|(n, _)| n.clone()).collect(),
            // Credentials limited to some buckets cannot list them all;
            // fall back to the buckets granted one by one.
            None => ctx.access.granted_buckets(),
        }
    } else if ctx.access.sees_all_buckets() {
        ctx.server.allowed_buckets.clone()
    } else {
        ctx.access.granted_buckets()
    };
    let buckets = names
        .into_iter()
        .filter(|name| !missing.contains(name))
        .filter_map(|name| {
            let access = ctx.access.bucket_access(&name)?;
            let creation_date = created_of(&name);
            Some(S3Bucket {
                name,
                creation_date,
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

/// Delete request: the caller types the bucket name to confirm.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DestroyBucket {
    /// Must equal the bucket name.
    pub confirm_name: String,
    /// Delete every object, version and incomplete upload first.
    #[serde(default)]
    pub empty_first: bool,
}

/// `POST /api/servers/{id}/buckets/{bucket}/destroy`: delete the bucket in
/// storage, then forget it everywhere in this app. Owner only.
///
/// # Errors
/// Returns 403 below owner or with a stale session, 400 when the
/// confirmation does not match, 409 when the bucket is not empty and
/// `emptyFirst` is off.
pub async fn destroy(
    auth: AuthUser,
    State(state): State<AppState>,
    Path((id, bucket)): Path<(String, String)>,
    Json(b): Json<DestroyBucket>,
) -> ApiResult<StatusCode> {
    let ctx = load_bucket(
        &state,
        &auth.user,
        &id,
        &bucket,
        ServerAction::DestroyBucket,
    )
    .await?;
    ctx.server.require(ServerAction::DestroyBucket)?;
    auth.require_fresh()?;
    if b.confirm_name != bucket {
        return Err(ApiError::BadRequest(
            "Type the bucket name exactly to confirm".into(),
        ));
    }
    let result = ctx.client.delete_bucket(&bucket, b.empty_first).await;
    match result {
        Ok(()) | Err(S3Error::NotFound(_)) => {}
        Err(e) => {
            if b.empty_first {
                // Some objects may already be gone; the log should say so.
                ctx.record_unconfirmed(
                    &state,
                    &auth.user,
                    "bucket.delete",
                    None,
                    json!({ "emptied": true }),
                );
            }
            return Err(e.into());
        }
    }
    state.store.forget_bucket(&id, &bucket).await?;
    ctx.record(
        &state,
        &auth.user,
        "bucket.delete",
        None,
        json!({ "emptied": b.empty_first }),
    );
    Ok(StatusCode::NO_CONTENT)
}
