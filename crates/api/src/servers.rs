//! Servers (saved S3 connections) and sharing.

use crate::access::{load_server, record_event, ServerCtx};
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use domain::access::normalize_share;
use domain::{
    AccessContext, Permission, Provider, ServerAction, ServerRole, ShareInput, ShareSubject,
};
use s3::types::{BucketCheck, EstablishResult, StorageCapabilities};
use s3::ServerClient;
use serde::{Deserialize, Serialize};
use serde_json::json;
use storage::{NewServer, ServerRow, ShareRow, SubjectHit};

/// Public instance settings the UI needs before and after sign-in.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicConfig {
    /// SPKI PEM the browser seals credentials with.
    pub encryption_public_key: String,
    /// Plain http endpoints are accepted.
    pub allow_insecure_endpoints: bool,
    /// Server version.
    pub version: &'static str,
}

/// `GET /api/config`.
pub async fn config(State(state): State<AppState>) -> Json<PublicConfig> {
    Json(PublicConfig {
        encryption_public_key: state.vault.public_key_pem().to_owned(),
        allow_insecure_endpoints: state.s3.allow_insecure_endpoints,
        version: domain::VERSION,
    })
}

/// Activity log access for the caller.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditAccess {
    /// The log is on.
    pub enabled: bool,
    /// The caller can read it.
    pub can_view: bool,
    /// The caller can change its settings.
    pub can_manage: bool,
    /// The caller can verify the chain.
    pub can_verify: bool,
}

/// A server as the UI lists it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerInfo {
    /// Id.
    pub id: String,
    /// Name.
    pub name: String,
    /// The caller's level.
    pub user_role: ServerRole,
    /// Provider.
    pub provider: Provider,
    /// Provider capabilities.
    pub capabilities: serde_json::Value,
    /// The caller may create buckets.
    pub can_create_bucket: bool,
    /// The caller may take buckets off the list (restricted servers only).
    pub can_remove_buckets: bool,
    /// The caller may delete buckets from storage.
    pub can_delete_buckets: bool,
    /// The caller may manage sharing.
    pub can_share: bool,
    /// The caller reached it through a share, not ownership.
    pub shared: bool,
    /// Owner's username.
    pub owner_name: String,
    /// Activity log access.
    pub audit: AuditAccess,
}

/// Activity log access for a context.
#[must_use]
pub fn audit_access(server: &ServerRow, access: &AccessContext, role: ServerRole) -> AuditAccess {
    let global = access.permissions.contains(&Permission::AuditViewAll);
    let can_view = global || role >= server.audit.view_role;
    AuditAccess {
        enabled: server.audit.enabled,
        can_view,
        can_manage: role >= server.audit.manage_role,
        can_verify: can_view && (global || role >= ServerRole::Manager),
    }
}

fn info(
    server: &ServerRow,
    access: &AccessContext,
    role: ServerRole,
    owner_name: String,
) -> ServerInfo {
    ServerInfo {
        id: server.id.clone(),
        name: server.name.clone(),
        user_role: role,
        provider: server.provider,
        capabilities: server.capabilities.clone(),
        can_create_bucket: role.allows(ServerAction::CreateBucket),
        can_remove_buckets: server.restricted_buckets && role.allows(ServerAction::DeleteBucket),
        can_delete_buckets: role.allows(ServerAction::DestroyBucket),
        can_share: access.can_share(),
        shared: server.owner_id != access.user_id,
        owner_name,
        audit: audit_access(server, access, role),
    }
}

async fn owner_name(state: &AppState, owner_id: &str) -> String {
    state
        .store
        .get_user(owner_id)
        .await
        .ok()
        .flatten()
        .map(|u| u.username)
        .unwrap_or_default()
}

/// Wrapper the UI expects.
#[derive(Debug, Serialize)]
pub struct ServerEnvelope {
    /// The server.
    pub server: ServerInfo,
}

/// Page of servers.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerPage {
    /// Servers.
    pub servers: Vec<ServerInfo>,
    /// Always `None`: the list is not paged.
    pub next_cursor: Option<String>,
}

/// `GET /api/servers`.
///
/// # Errors
/// Returns 500 on a database failure.
pub async fn list(auth: AuthUser, State(state): State<AppState>) -> ApiResult<Json<ServerPage>> {
    let all = auth.has(Permission::ServerManageAll);
    let servers = state
        .store
        .servers_visible_to(&auth.user.id, &auth.user.role_id, all)
        .await?;
    let ids: Vec<String> = servers.iter().map(|s| s.id.clone()).collect();
    let mut shares = state
        .store
        .shares_for_user(&auth.user.id, &auth.user.role_id, Some(&ids))
        .await?;
    let users = state.store.list_users().await?;
    let name_of = |id: &str| {
        users
            .iter()
            .find(|u| u.id == id)
            .map(|u| u.username.clone())
            .unwrap_or_default()
    };
    let mut out = Vec::with_capacity(servers.len());
    for s in servers {
        let access = AccessContext {
            user_id: auth.user.id.clone(),
            permissions: auth.user.permissions.clone(),
            owner_id: s.owner_id.clone(),
            restricted_buckets: s.restricted_buckets,
            allowed_buckets: s.allowed_buckets.clone(),
            shares: shares.remove(&s.id).unwrap_or_default(),
        };
        if let Some(role) = access.server_role() {
            out.push(info(&s, &access, role, name_of(&s.owner_id)));
        }
    }
    Ok(Json(ServerPage {
        servers: out,
        next_cursor: None,
    }))
}

/// `GET /api/servers/{id}`.
///
/// # Errors
/// Returns 404 when out of reach.
pub async fn get(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<ServerEnvelope>> {
    let ctx = load_server(&state, &auth.user, &id).await?;
    let owner = owner_name(&state, &ctx.server.owner_id).await;
    Ok(Json(ServerEnvelope {
        server: info(&ctx.server, &ctx.access, ctx.role, owner),
    }))
}

/// Body carrying sealed credentials.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SealedCredentials {
    /// The envelope.
    pub encrypted_credentials: String,
}

async fn can_connect(state: &AppState, auth: &AuthUser) -> ApiResult<()> {
    if auth.has(Permission::ServerCreate)
        || auth.has(Permission::ServerManageAll)
        || state.store.count_owned_servers(&auth.user.id).await? > 0
    {
        Ok(())
    } else {
        Err(ApiError::Forbidden(
            "Your role doesn't allow connecting servers (server.create)".into(),
        ))
    }
}

async fn open_client(state: &AppState, auth: &AuthUser, blob: &str) -> ApiResult<ServerClient> {
    if blob.len() > 16 * 1024 {
        return Err(ApiError::BadRequest("Credentials are too large".into()));
    }
    let creds = state.vault.open(blob, &auth.user.id)?;
    Ok(ServerClient::connect(creds, state.endpoint_policy(), state.s3_timeout()).await?)
}

/// `POST /api/servers/establish`: test credentials before saving them.
///
/// # Errors
/// Returns 403 without the right to connect servers, 400 for bad credentials
/// or a blocked endpoint, 502 when storage cannot be reached.
pub async fn establish(
    auth: AuthUser,
    State(state): State<AppState>,
    Json(b): Json<SealedCredentials>,
) -> ApiResult<Json<EstablishResult>> {
    can_connect(&state, &auth).await?;
    let client = open_client(&state, &auth, &b.encrypted_credentials).await?;
    Ok(Json(client.establish().await?))
}

/// Body for bucket checks.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidateBuckets {
    /// The envelope.
    pub encrypted_credentials: String,
    /// Buckets to check, at most 20.
    pub bucket_names: Vec<String>,
}

/// Bucket check results.
#[derive(Debug, Serialize)]
pub struct BucketChecks {
    /// One per name.
    pub results: Vec<BucketCheck>,
}

fn valid_bucket_name(name: &str) -> bool {
    (3..=63).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '_'))
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
}

fn clean_buckets(names: &[String]) -> ApiResult<Vec<String>> {
    let mut out: Vec<String> = names
        .iter()
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty())
        .collect();
    out.sort();
    out.dedup();
    if let Some(bad) = out.iter().find(|n| !valid_bucket_name(n)) {
        return Err(ApiError::BadRequest(format!("Invalid bucket name: {bad}")));
    }
    Ok(out)
}

/// `POST /api/servers/validate-buckets`.
///
/// # Errors
/// As [`establish`], plus 400 for more than 20 names.
pub async fn validate_buckets(
    auth: AuthUser,
    State(state): State<AppState>,
    Json(b): Json<ValidateBuckets>,
) -> ApiResult<Json<BucketChecks>> {
    can_connect(&state, &auth).await?;
    let names = clean_buckets(&b.bucket_names)?;
    if names.is_empty() || names.len() > 20 {
        return Err(ApiError::BadRequest(
            "Check between 1 and 20 buckets at a time".into(),
        ));
    }
    let client = open_client(&state, &auth, &b.encrypted_credentials).await?;
    Ok(Json(BucketChecks {
        results: client.check_buckets(&names).await,
    }))
}

/// New server body.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateServer {
    /// The envelope.
    pub encrypted_credentials: String,
    /// Display name.
    pub server_name: String,
    /// Limit the server to these buckets.
    #[serde(default)]
    pub bucket_names: Option<Vec<String>>,
}

fn clean_name(name: &str) -> ApiResult<String> {
    let n = name.trim();
    if n.is_empty() || n.chars().count() > 64 {
        return Err(ApiError::BadRequest(
            "Server name must be 1 to 64 characters".into(),
        ));
    }
    Ok(n.to_owned())
}

fn capabilities(client: &ServerClient) -> serde_json::Value {
    let caps = StorageCapabilities::for_provider(
        client.provider(),
        client.endpoint().host_str().unwrap_or_default(),
    );
    serde_json::to_value(caps).unwrap_or_else(|_| json!({}))
}

/// `POST /api/servers`.
///
/// # Errors
/// Returns 403 without `server.create`, 400 for bad input, 409 past the
/// per-user server limit.
pub async fn create(
    auth: AuthUser,
    State(state): State<AppState>,
    Json(b): Json<CreateServer>,
) -> ApiResult<(StatusCode, Json<ServerEnvelope>)> {
    auth.require(Permission::ServerCreate)?;
    let name = clean_name(&b.server_name)?;
    if state.store.count_owned_servers(&auth.user.id).await? >= state.s3.max_servers_per_user {
        return Err(ApiError::Conflict(format!(
            "You can own at most {} servers",
            state.s3.max_servers_per_user
        )));
    }
    let buckets = match &b.bucket_names {
        Some(list) if !list.is_empty() => Some(clean_buckets(list)?),
        _ => None,
    };
    let client = open_client(&state, &auth, &b.encrypted_credentials).await?;
    let row = state
        .store
        .create_server(NewServer {
            name,
            provider: client.provider(),
            credentials: b.encrypted_credentials,
            owner_id: auth.user.id.clone(),
            allowed_buckets: buckets,
            capabilities: capabilities(&client),
            audit_retention_days: state.audit_retention_days,
        })
        .await?;
    let ctx = load_server(&state, &auth.user, &row.id).await?;
    ctx.record(
        &state,
        &auth.user,
        "server.create",
        None,
        Some(&row.name),
        json!({}),
    );
    let server = info(
        &ctx.server,
        &ctx.access,
        ctx.role,
        auth.user.username.clone(),
    );
    Ok((StatusCode::CREATED, Json(ServerEnvelope { server })))
}

/// Rename body.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameServer {
    /// New name.
    pub server_name: String,
}

/// `PATCH /api/servers/{id}`.
///
/// # Errors
/// Returns 403 below manager.
pub async fn rename(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<RenameServer>,
) -> ApiResult<Json<ServerEnvelope>> {
    let ctx = load_server(&state, &auth.user, &id).await?;
    ctx.require(ServerAction::RenameServer)?;
    let name = clean_name(&b.server_name)?;
    state.store.rename_server(&id, &name).await?;
    ctx.record(
        &state,
        &auth.user,
        "server.rename",
        None,
        Some(&name),
        json!({ "from": ctx.server.name }),
    );
    get(auth, State(state), Path(id)).await
}

/// `DELETE /api/servers/{id}`.
///
/// # Errors
/// Returns 403 unless owner with a fresh session.
pub async fn delete(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let ctx = load_server(&state, &auth.user, &id).await?;
    ctx.require(ServerAction::DeleteServer)?;
    auth.require_fresh()?;
    ctx.record(
        &state,
        &auth.user,
        "server.delete",
        None,
        Some(&ctx.server.name),
        json!({}),
    );
    state.store.delete_server(&id).await?;
    state.clients.evict(&id);
    Ok(StatusCode::NO_CONTENT)
}

/// `PATCH /api/servers/{id}/credentials`.
///
/// # Errors
/// Returns 403 unless owner with a fresh session; 400/502 when the new
/// credentials fail.
pub async fn update_credentials(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<SealedCredentials>,
) -> ApiResult<Json<ServerEnvelope>> {
    let ctx = load_server(&state, &auth.user, &id).await?;
    ctx.require(ServerAction::UpdateCredentials)?;
    auth.require_fresh()?;
    let client = open_client(&state, &auth, &b.encrypted_credentials).await?;
    client.establish().await?;
    state
        .store
        .set_server_credentials(
            &id,
            &b.encrypted_credentials,
            &auth.user.id,
            client.provider(),
            capabilities(&client),
        )
        .await?;
    state.clients.evict(&id);
    ctx.record(
        &state,
        &auth.user,
        "credentials.update",
        None,
        None,
        json!({ "endpoint": client.endpoint().as_str() }),
    );
    get(auth, State(state), Path(id)).await
}

/// `POST /api/servers/{id}/leave`: drop the caller's own share.
///
/// # Errors
/// Returns 403 for the owner, 409 when access comes only through a role.
pub async fn leave(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let ctx = load_server(&state, &auth.user, &id).await?;
    if ctx.server.owner_id == auth.user.id {
        return Err(ApiError::Forbidden(
            "Owners can't leave their own server. Delete it instead.".into(),
        ));
    }
    let mine = state
        .store
        .find_share(&id, &ShareSubject::User(auth.user.id.clone()))
        .await?;
    let Some(share) = mine else {
        return Err(ApiError::Conflict(
            "You have access through your role, so only someone who manages sharing can remove it"
                .into(),
        ));
    };
    state.store.delete_share(&share.id).await?;
    ctx.record(&state, &auth.user, "server.leave", None, None, json!({}));
    Ok(StatusCode::NO_CONTENT)
}

/// A share with what the caller may do with it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareView {
    /// The share.
    #[serde(flatten)]
    pub share: ShareRow,
    /// The caller may edit or remove it.
    pub can_edit: bool,
}

/// Shares on a server.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareList {
    /// Shares.
    pub shares: Vec<ShareView>,
    /// The caller may add shares.
    pub can_share: bool,
    /// Owner's username.
    pub owner_name: String,
}

fn require_sharing(ctx: &ServerCtx) -> ApiResult<()> {
    if ctx.access.can_share() {
        Ok(())
    } else {
        Err(ApiError::Forbidden(
            "You can't manage sharing on this server. Managers also need the server.share permission.".into(),
        ))
    }
}

/// `GET /api/servers/{id}/shares`.
///
/// # Errors
/// Returns 403 below manager.
pub async fn list_shares(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<ShareList>> {
    let ctx = load_server(&state, &auth.user, &id).await?;
    ctx.require(ServerAction::ManageShares)?;
    let shares = state.store.list_shares(&id).await?;
    let views = shares
        .into_iter()
        .map(|s| {
            let can_edit = ctx.access.check_grant(&s.share).is_ok();
            ShareView { share: s, can_edit }
        })
        .collect();
    Ok(Json(ShareList {
        shares: views,
        can_share: ctx.access.can_share(),
        owner_name: owner_name(&state, &ctx.server.owner_id).await,
    }))
}

/// New share body.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateShare {
    /// User or role.
    pub subject: ShareSubject,
    /// Level and grants.
    #[serde(flatten)]
    pub share: ShareInput,
}

/// `POST /api/servers/{id}/shares`: share with a user or role, replacing any
/// existing share for that subject.
///
/// # Errors
/// Returns 403 without sharing rights or when granting beyond the caller's
/// own access, 400 for a malformed share or unknown subject.
pub async fn create_share(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<CreateShare>,
) -> ApiResult<(StatusCode, Json<ShareRow>)> {
    let ctx = load_server(&state, &auth.user, &id).await?;
    require_sharing(&ctx)?;
    if !state.store.subject_exists(&b.subject).await? {
        return Err(ApiError::BadRequest(
            "That user or role doesn't exist".into(),
        ));
    }
    if b.subject == ShareSubject::User(ctx.server.owner_id.clone()) {
        return Err(ApiError::BadRequest(
            "The owner already has full access".into(),
        ));
    }
    if b.subject == ShareSubject::User(auth.user.id.clone()) && !ctx.access.is_owner() {
        return Err(ApiError::Forbidden(
            "You can't change your own access".into(),
        ));
    }
    let share = normalize_share(b.share)?;
    ctx.access.check_grant(&share)?;
    if let Some(existing) = state.store.find_share(&id, &b.subject).await? {
        ctx.access.check_grant(&existing.share)?;
    }
    let row = state
        .store
        .put_share(&id, &b.subject, &share, &auth.user.id)
        .await?;
    ctx.record(
        &state,
        &auth.user,
        "share.put",
        None,
        Some(&row.subject_name),
        json!({ "subject": row.subject.kind(), "role": share.role.as_db(), "allBuckets": share.all_buckets, "buckets": share.grants.len() }),
    );
    Ok((StatusCode::CREATED, Json(row)))
}

async fn load_share(state: &AppState, server_id: &str, share_id: &str) -> ApiResult<ShareRow> {
    state
        .store
        .get_share(share_id)
        .await?
        .filter(|s| s.server_id == server_id)
        .ok_or_else(|| ApiError::NotFound("Share not found".into()))
}

/// `PATCH /api/servers/{id}/shares/{share_id}`.
///
/// # Errors
/// As [`create_share`], and 403 when the caller has no authority over the
/// existing share.
pub async fn update_share(
    auth: AuthUser,
    State(state): State<AppState>,
    Path((id, share_id)): Path<(String, String)>,
    Json(b): Json<ShareInput>,
) -> ApiResult<Json<ShareRow>> {
    let ctx = load_server(&state, &auth.user, &id).await?;
    require_sharing(&ctx)?;
    let existing = load_share(&state, &id, &share_id).await?;
    if existing.subject == ShareSubject::User(auth.user.id.clone()) && !ctx.access.is_owner() {
        return Err(ApiError::Forbidden(
            "You can't change your own access".into(),
        ));
    }
    ctx.access.check_grant(&existing.share)?;
    let share = normalize_share(b)?;
    ctx.access.check_grant(&share)?;
    let row = state
        .store
        .put_share(&id, &existing.subject, &share, &auth.user.id)
        .await?;
    ctx.record(
        &state,
        &auth.user,
        "share.put",
        None,
        Some(&row.subject_name),
        json!({ "subject": row.subject.kind(), "role": share.role.as_db(), "allBuckets": share.all_buckets, "buckets": share.grants.len() }),
    );
    Ok(Json(row))
}

/// `DELETE /api/servers/{id}/shares/{share_id}`.
///
/// # Errors
/// Returns 403 without authority over the share.
pub async fn delete_share(
    auth: AuthUser,
    State(state): State<AppState>,
    Path((id, share_id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let ctx = load_server(&state, &auth.user, &id).await?;
    require_sharing(&ctx)?;
    let existing = load_share(&state, &id, &share_id).await?;
    ctx.access.check_grant(&existing.share)?;
    state.store.delete_share(&share_id).await?;
    record_event(
        &state,
        &ctx.server,
        &auth.user,
        "share.remove",
        None,
        Some(&existing.subject_name),
        json!({ "subject": existing.subject.kind() }),
        true,
    );
    Ok(StatusCode::NO_CONTENT)
}

/// Query for the subject picker.
#[derive(Debug, Deserialize)]
pub struct SubjectQuery {
    /// Search text.
    #[serde(default)]
    pub q: String,
}

/// `GET /api/share-subjects?q=`: users and roles to share with.
///
/// # Errors
/// Returns 403 for users who cannot share anything.
pub async fn share_subjects(
    auth: AuthUser,
    State(state): State<AppState>,
    Query(q): Query<SubjectQuery>,
) -> ApiResult<Json<Vec<SubjectHit>>> {
    let owns = state.store.count_owned_servers(&auth.user.id).await? > 0;
    if !owns && !auth.has(Permission::ServerShare) && !auth.has(Permission::ServerManageAll) {
        return Err(ApiError::Forbidden("You can't share servers".into()));
    }
    let hits = state.store.search_subjects(q.q.trim(), 20).await?;
    Ok(Json(
        hits.into_iter()
            .filter(|h| h.subject != ShareSubject::User(auth.user.id.clone()))
            .collect(),
    ))
}
