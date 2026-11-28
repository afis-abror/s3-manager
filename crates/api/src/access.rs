//! Loading a server or bucket for the caller with their effective access, and
//! the checks every route runs before touching storage.

use crate::error::{code, ApiError, ApiResult};
use crate::state::AppState;
use audit::AuditEvent;
use axum::http::StatusCode;
use domain::folder_scope::{
    has_dot_segment, is_in_folder_scope, is_prefix_in_folder_scope, DOT_SEGMENTS_MESSAGE,
};
use domain::{AccessContext, BucketAccess, ServerAction, ServerRole, UserInfo};
use s3::ServerClient;
use std::sync::Arc;
use storage::{AuditLevel, ServerRow};

/// A server the caller can reach.
#[derive(Debug, Clone)]
pub struct ServerCtx {
    /// The stored server.
    pub server: ServerRow,
    /// Inputs to the access rules.
    pub access: AccessContext,
    /// The caller's effective level.
    pub role: ServerRole,
}

fn server_not_found() -> ApiError {
    ApiError::NotFound("Server not found".into())
}

/// Build the access context for `auth` on `server`.
///
/// # Errors
/// Returns 500 on a database failure.
pub async fn access_for(
    state: &AppState,
    user: &UserInfo,
    server: &ServerRow,
) -> ApiResult<AccessContext> {
    let mut shares = state
        .store
        .shares_for_user(
            &user.id,
            &user.role_id,
            Some(std::slice::from_ref(&server.id)),
        )
        .await?;
    Ok(AccessContext {
        user_id: user.id.clone(),
        permissions: user.permissions.clone(),
        owner_id: server.owner_id.clone(),
        restricted_buckets: server.restricted_buckets,
        allowed_buckets: server.allowed_buckets.clone(),
        shares: shares.remove(&server.id).unwrap_or_default(),
    })
}

/// Load a server the caller can reach. Unreachable and missing servers both
/// answer 404, so ids of other people's servers do not leak.
///
/// # Errors
/// Returns 404 when the server is missing or out of reach.
pub async fn load_server(
    state: &AppState,
    user: &UserInfo,
    server_id: &str,
) -> ApiResult<ServerCtx> {
    let server = state
        .store
        .get_server(server_id)
        .await?
        .ok_or_else(server_not_found)?;
    let access = access_for(state, user, &server).await?;
    let role = access.server_role().ok_or_else(server_not_found)?;
    Ok(ServerCtx {
        server,
        access,
        role,
    })
}

impl ServerCtx {
    /// Fail with 403 unless the caller's level includes `action`.
    ///
    /// # Errors
    /// Returns [`ApiError::Forbidden`].
    pub fn require(&self, action: ServerAction) -> ApiResult<()> {
        if self.role.allows(action) {
            Ok(())
        } else {
            Err(ApiError::Forbidden(
                "Your access to this server doesn't allow this".into(),
            ))
        }
    }

    /// The S3 client, built from the stored envelope on first use.
    ///
    /// # Errors
    /// Returns `CREDENTIALS_UNREADABLE` when the envelope cannot be opened, or
    /// 400 when the endpoint is no longer allowed.
    pub async fn client(&self, state: &AppState) -> ApiResult<Arc<ServerClient>> {
        if let Some(c) = state.clients.get(&self.server.id, &self.server.credentials) {
            return Ok(c);
        }
        let creds = state.vault.open(&self.server.credentials, &self.server.sealed_by).map_err(|e| {
            tracing::warn!(server_id = %self.server.id, error = %e, "stored credentials unreadable");
            ApiError::coded(
                StatusCode::CONFLICT,
                code::CREDENTIALS_UNREADABLE,
                "This server's credentials can't be read. The owner needs to enter them again.",
            )
        })?;
        let client = Arc::new(
            ServerClient::connect(creds, state.endpoint_policy(), state.s3_timeout()).await?,
        );
        state.clients.put(
            &self.server.id,
            &self.server.credentials,
            Arc::clone(&client),
        );
        Ok(client)
    }

    /// Record an event, honouring the server's log settings.
    pub fn record(
        &self,
        state: &AppState,
        user: &UserInfo,
        action: &str,
        bucket: Option<&str>,
        target: Option<&str>,
        detail: serde_json::Value,
    ) {
        record_event(
            state,
            &self.server,
            user,
            action,
            bucket,
            target,
            detail,
            true,
        );
    }
}

/// Record an event for `server` if its log is on and the level includes it.
#[allow(
    clippy::too_many_arguments,
    reason = "one call site per field keeps call sites readable"
)]
pub fn record_event(
    state: &AppState,
    server: &ServerRow,
    user: &UserInfo,
    action: &str,
    bucket: Option<&str>,
    target: Option<&str>,
    detail: serde_json::Value,
    confirmed: bool,
) {
    if !server.audit.enabled {
        return;
    }
    if server.audit.level == AuditLevel::Changes && audit::is_read_action(action) {
        return;
    }
    state.audit.record(AuditEvent {
        server_id: server.id.clone(),
        actor_id: Some(user.id.clone()),
        actor_name: user.username.clone(),
        action: action.to_owned(),
        bucket: bucket.map(str::to_owned),
        target: target.map(str::to_owned),
        detail,
        confirmed,
    });
}

/// A bucket the caller can reach, with a scoped S3 client.
#[derive(Debug, Clone)]
pub struct BucketCtx {
    /// The server.
    pub server: ServerCtx,
    /// Bucket name.
    pub name: String,
    /// The caller's access inside the bucket.
    pub access: BucketAccess,
    /// The S3 client for this bucket.
    pub bucket: s3::Bucket,
    /// The server client (for server-wide calls).
    pub client: Arc<ServerClient>,
}

fn bucket_not_found() -> ApiError {
    ApiError::NotFound("Bucket not found".into())
}

/// Load a bucket and check the caller may perform `action` in it.
///
/// # Errors
/// Returns 404 when the server or bucket is out of reach, 403 when the
/// caller's level does not include `action`.
pub async fn load_bucket(
    state: &AppState,
    user: &UserInfo,
    server_id: &str,
    bucket: &str,
    action: ServerAction,
) -> ApiResult<BucketCtx> {
    let server = load_server(state, user, server_id).await?;
    let access = server
        .access
        .bucket_access(bucket)
        .ok_or_else(bucket_not_found)?;
    if !access.allows(action) {
        return Err(ApiError::Forbidden(
            "Your access to this bucket doesn't allow this".into(),
        ));
    }
    let client = server.client(state).await?;
    let b = client.bucket(bucket).await;
    Ok(BucketCtx {
        server,
        name: bucket.to_owned(),
        access,
        bucket: b,
        client,
    })
}

fn folder_denied() -> ApiError {
    ApiError::coded(
        StatusCode::FORBIDDEN,
        code::FOLDER_ACCESS,
        "That's outside the folders you can open.",
    )
}

impl BucketCtx {
    /// The caller's folder limit.
    #[must_use]
    pub fn folders(&self) -> Option<&[String]> {
        self.access.folders()
    }

    /// Whether the caller has owner-level access.
    #[must_use]
    pub fn is_owner(&self) -> bool {
        self.access.role == ServerRole::Owner
    }

    /// Fail unless `key` is inside the caller's folders.
    ///
    /// # Errors
    /// Returns 403 with code `FOLDER_ACCESS`.
    pub fn check_key(&self, key: &str) -> ApiResult<()> {
        if !self.is_owner() && has_dot_segment(key) {
            return Err(ApiError::Forbidden(DOT_SEGMENTS_MESSAGE.into()));
        }
        if is_in_folder_scope(self.folders(), key) {
            Ok(())
        } else {
            Err(folder_denied())
        }
    }

    /// Check every key.
    ///
    /// # Errors
    /// Returns the first key's error.
    pub fn check_keys<'a>(&self, keys: impl IntoIterator<Item = &'a str>) -> ApiResult<()> {
        keys.into_iter().try_for_each(|k| self.check_key(k))
    }

    /// Whether `key` passes [`Self::check_key`].
    #[must_use]
    pub fn key_allowed(&self, key: &str) -> bool {
        self.check_key(key).is_ok()
    }

    /// Whether a listing prefix is inside the caller's folders.
    #[must_use]
    pub fn prefix_allowed(&self, prefix: &str) -> bool {
        is_prefix_in_folder_scope(self.folders(), prefix)
    }

    /// Record an event in this bucket.
    pub fn record(
        &self,
        state: &AppState,
        user: &UserInfo,
        action: &str,
        target: Option<&str>,
        detail: serde_json::Value,
    ) {
        self.server
            .record(state, user, action, Some(&self.name), target, detail);
    }

    /// Record an event whose storage outcome is unknown.
    pub fn record_unconfirmed(
        &self,
        state: &AppState,
        user: &UserInfo,
        action: &str,
        target: Option<&str>,
        detail: serde_json::Value,
    ) {
        record_event(
            state,
            &self.server.server,
            user,
            action,
            Some(&self.name),
            target,
            detail,
            false,
        );
    }
}
