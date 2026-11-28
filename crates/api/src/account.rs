//! The signed-in user's own account: profile, password and sessions.

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use domain::UserInfo;
use serde::{Deserialize, Serialize};
use storage::{SessionRow, UserPatch};

/// The current session, as `/api/me` reports it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CurrentSession {
    /// Session id.
    pub id: String,
    /// Epoch ms.
    pub created_at: i64,
    /// Epoch ms.
    pub expires_at: i64,
}

/// `/api/me` answer.
#[derive(Debug, Serialize)]
pub struct Me {
    /// The user with role permissions.
    pub user: UserInfo,
    /// The session the token belongs to.
    pub session: CurrentSession,
}

/// `GET /api/me`.
pub async fn me(auth: AuthUser) -> Json<Me> {
    Json(Me {
        session: CurrentSession {
            id: auth.session.id,
            created_at: auth.session.created_at,
            expires_at: auth.session.expires_at,
        },
        user: auth.user,
    })
}

/// Profile changes a user may make themselves.
#[derive(Debug, Deserialize)]
pub struct ProfilePatch {
    /// Display name.
    pub name: Option<String>,
    /// Email.
    pub email: Option<String>,
}

/// `PATCH /api/me`.
///
/// # Errors
/// Returns 400 for an empty name.
pub async fn update_me(
    auth: AuthUser,
    State(state): State<AppState>,
    Json(p): Json<ProfilePatch>,
) -> ApiResult<Json<UserInfo>> {
    if p.name
        .as_deref()
        .is_some_and(|n| n.trim().is_empty() || n.len() > 128)
    {
        return Err(ApiError::BadRequest(
            "Name must be 1 to 128 characters".into(),
        ));
    }
    let user = state
        .store
        .update_user(
            &auth.user.id,
            UserPatch {
                name: p.name,
                email: p.email,
                ..Default::default()
            },
        )
        .await?;
    Ok(Json(user))
}

/// Password change request.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasswordChange {
    /// Current password.
    pub current_password: String,
    /// New password.
    pub new_password: String,
}

/// `POST /api/me/password`: change password and sign out other sessions.
///
/// # Errors
/// Returns 400 when the current password is wrong or the new one is invalid.
pub async fn change_password(
    auth: AuthUser,
    State(state): State<AppState>,
    Json(p): Json<PasswordChange>,
) -> ApiResult<StatusCode> {
    let hash = state.store.password_hash(&auth.user.id).await?;
    if !storage::password::verify_password(&p.current_password, &hash) {
        return Err(ApiError::BadRequest(
            "Your current password is wrong".into(),
        ));
    }
    state
        .store
        .set_password(&auth.user.id, &p.new_password, Some(&auth.session.id))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A session with a flag for the one making the request.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    /// The session.
    #[serde(flatten)]
    pub session: SessionRow,
    /// Whether this is the caller's current session.
    pub current: bool,
}

/// `GET /api/me/sessions`.
///
/// # Errors
/// Returns 500 on a database failure.
pub async fn my_sessions(
    auth: AuthUser,
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<SessionView>>> {
    let rows = state.store.list_sessions(Some(&auth.user.id)).await?;
    Ok(Json(
        rows.into_iter()
            .map(|s| SessionView {
                current: s.id == auth.session.id,
                session: s,
            })
            .collect(),
    ))
}

/// `DELETE /api/me/sessions/{id}`.
///
/// # Errors
/// Returns 404 for a session that is not the caller's.
pub async fn revoke_my_session(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let s = state.store.get_session(&id).await?;
    if s.is_none_or(|s| s.user_id != auth.user.id) {
        return Err(ApiError::NotFound("Session not found".into()));
    }
    state.store.revoke_session(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/me/sessions/revoke-others`.
///
/// # Errors
/// Returns 500 on a database failure.
pub async fn revoke_other_sessions(
    auth: AuthUser,
    State(state): State<AppState>,
) -> ApiResult<StatusCode> {
    state
        .store
        .revoke_user_sessions(&auth.user.id, Some(&auth.session.id))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
