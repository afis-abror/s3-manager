//! Admin endpoints: users, roles and everyone's sessions. Each needs its own
//! permission, so a custom role can manage users without managing roles.

use crate::account::SessionView;
use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use domain::user::USER_ROLE_ID;
use domain::{Permission, RoleInfo, UserInfo};
use serde::{Deserialize, Serialize};
use storage::{NewUser, RoleDraft, UserPatch};

/// `GET /api/users`.
///
/// # Errors
/// Returns 403 without `user.manage`.
pub async fn list_users(
    auth: AuthUser,
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<UserInfo>>> {
    auth.require(Permission::UserManage)?;
    Ok(Json(state.store.list_users().await?))
}

/// New user request.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateUser {
    /// Login name.
    pub username: String,
    /// Initial password.
    pub password: String,
    /// Display name; defaults to the username.
    #[serde(default)]
    pub name: Option<String>,
    /// Email.
    #[serde(default)]
    pub email: Option<String>,
    /// Role; defaults to `user`.
    #[serde(default)]
    pub role_id: Option<String>,
}

/// `POST /api/users`.
///
/// # Errors
/// Returns 403 without `user.manage`, 409 for a taken username.
pub async fn create_user(
    auth: AuthUser,
    State(state): State<AppState>,
    Json(r): Json<CreateUser>,
) -> ApiResult<(StatusCode, Json<UserInfo>)> {
    auth.require(Permission::UserManage)?;
    let role_id = r.role_id.unwrap_or_else(|| USER_ROLE_ID.to_owned());
    guard_admin_grant(&auth, &role_id)?;
    let user = state
        .store
        .create_user(NewUser {
            name: r
                .name
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| r.username.clone()),
            username: r.username.trim().to_owned(),
            email: r.email.unwrap_or_default(),
            password: r.password,
            role_id,
        })
        .await?;
    Ok((StatusCode::CREATED, Json(user)))
}

/// Granting the admin role hands over every permission, so only someone who
/// holds every permission may do it.
fn guard_admin_grant(auth: &AuthUser, role_id: &str) -> ApiResult<()> {
    if role_id == domain::user::ADMIN_ROLE_ID && !Permission::ALL.iter().all(|p| auth.has(*p)) {
        return Err(ApiError::Forbidden(
            "Only an admin can make someone an admin".into(),
        ));
    }
    Ok(())
}

/// User edit request.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditUser {
    /// Display name.
    pub name: Option<String>,
    /// Email.
    pub email: Option<String>,
    /// Role.
    pub role_id: Option<String>,
    /// Enable or disable.
    pub disabled: Option<bool>,
    /// New password; signs the user out everywhere.
    pub password: Option<String>,
}

/// `PATCH /api/users/{id}`.
///
/// # Errors
/// Returns 403 without `user.manage`, or when the change would lock out the
/// last admin or the caller themselves.
pub async fn update_user(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(r): Json<EditUser>,
) -> ApiResult<Json<UserInfo>> {
    auth.require(Permission::UserManage)?;
    if let Some(role) = &r.role_id {
        guard_admin_grant(&auth, role)?;
    }
    let target = state
        .store
        .get_user(&id)
        .await?
        .ok_or_else(|| ApiError::NotFound("User not found".into()))?;
    if target.role_id == domain::user::ADMIN_ROLE_ID {
        guard_admin_grant(&auth, &target.role_id)?;
    }
    if id == auth.user.id && r.disabled == Some(true) {
        return Err(ApiError::Forbidden("You can't disable yourself".into()));
    }
    if let Some(pw) = &r.password {
        state.store.set_password(&id, pw, None).await?;
    }
    let user = state
        .store
        .update_user(
            &id,
            UserPatch {
                email: r.email,
                name: r.name,
                role_id: r.role_id,
                disabled: r.disabled,
            },
        )
        .await?;
    Ok(Json(user))
}

/// `DELETE /api/users/{id}`.
///
/// # Errors
/// Returns 403 for the caller themselves or a user who owns servers.
pub async fn delete_user(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    auth.require(Permission::UserManage)?;
    auth.require_fresh()?;
    if id == auth.user.id {
        return Err(ApiError::Forbidden("You can't delete yourself".into()));
    }
    if let Some(target) = state.store.get_user(&id).await? {
        guard_admin_grant(&auth, &target.role_id)?;
    }
    state.store.delete_user(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A permission with its description, for the role editor.
#[derive(Debug, Serialize)]
pub struct PermissionInfo {
    /// Permission id.
    pub id: Permission,
    /// What it allows.
    pub description: &'static str,
}

/// `GET /api/permissions`: every permission a role can hold.
pub async fn list_permissions(_auth: AuthUser) -> Json<Vec<PermissionInfo>> {
    let describe = |p: Permission| match p {
        Permission::ServerCreate => "Connect new S3 servers",
        Permission::ServerShare => "Share servers they manage with other users and roles",
        Permission::ServerManageAll => "Owner access to every server",
        Permission::UserManage => "Create, edit and disable users",
        Permission::RoleManage => "Create, edit and delete roles",
        Permission::AuditViewAll => "Read the activity log of every server",
        Permission::SessionManageAll => "See and revoke everyone's sessions",
    };
    Json(
        Permission::ALL
            .iter()
            .map(|p| PermissionInfo {
                id: *p,
                description: describe(*p),
            })
            .collect(),
    )
}

/// `GET /api/roles`. Users who manage users need it too, to pick a role.
///
/// # Errors
/// Returns 403 without `role.manage` or `user.manage`.
pub async fn list_roles(
    auth: AuthUser,
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<RoleInfo>>> {
    if !auth.has(Permission::RoleManage) && !auth.has(Permission::UserManage) {
        auth.require(Permission::RoleManage)?;
    }
    Ok(Json(state.store.list_roles().await?))
}

/// Role create or edit request.
#[derive(Debug, Deserialize)]
pub struct RoleRequest {
    /// Name.
    pub name: String,
    /// Description.
    #[serde(default)]
    pub description: String,
    /// Permissions.
    #[serde(default)]
    pub permissions: Vec<Permission>,
}

fn guard_permissions(auth: &AuthUser, perms: &[Permission]) -> ApiResult<()> {
    if let Some(p) = perms.iter().find(|p| !auth.has(**p)) {
        return Err(ApiError::Forbidden(format!(
            "You can't grant a permission you don't hold ({p})"
        )));
    }
    Ok(())
}

/// `POST /api/roles`.
///
/// # Errors
/// Returns 403 without `role.manage` or when granting a permission the caller
/// lacks.
pub async fn create_role(
    auth: AuthUser,
    State(state): State<AppState>,
    Json(r): Json<RoleRequest>,
) -> ApiResult<(StatusCode, Json<RoleInfo>)> {
    auth.require(Permission::RoleManage)?;
    guard_permissions(&auth, &r.permissions)?;
    let role = state
        .store
        .create_role(RoleDraft {
            name: r.name,
            description: r.description,
            permissions: r.permissions,
        })
        .await?;
    Ok((StatusCode::CREATED, Json(role)))
}

/// `PUT /api/roles/{id}`.
///
/// # Errors
/// Returns 403 without `role.manage`, for the admin role, or when granting a
/// permission the caller lacks.
pub async fn update_role(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(r): Json<RoleRequest>,
) -> ApiResult<Json<RoleInfo>> {
    auth.require(Permission::RoleManage)?;
    guard_permissions(&auth, &r.permissions)?;
    let existing = state.store.get_role(&id).await?;
    guard_permissions(&auth, &existing.permissions)?;
    let role = state
        .store
        .update_role(
            &id,
            RoleDraft {
                name: r.name,
                description: r.description,
                permissions: r.permissions,
            },
        )
        .await?;
    Ok(Json(role))
}

/// `DELETE /api/roles/{id}`.
///
/// # Errors
/// Returns 403 for built-in roles or roles still held.
pub async fn delete_role(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    auth.require(Permission::RoleManage)?;
    state.store.delete_role(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/sessions`: every active session.
///
/// # Errors
/// Returns 403 without `session.manage_all`.
pub async fn list_all_sessions(
    auth: AuthUser,
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<SessionView>>> {
    auth.require(Permission::SessionManageAll)?;
    let rows = state.store.list_sessions(None).await?;
    Ok(Json(
        rows.into_iter()
            .map(|s| SessionView {
                current: s.id == auth.session.id,
                session: s,
            })
            .collect(),
    ))
}

/// `DELETE /api/sessions/{id}`.
///
/// # Errors
/// Returns 403 without `session.manage_all`.
pub async fn revoke_any_session(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    auth.require(Permission::SessionManageAll)?;
    if !state.store.revoke_session(&id).await? {
        return Err(ApiError::NotFound("Session not found".into()));
    }
    Ok(StatusCode::NO_CONTENT)
}
