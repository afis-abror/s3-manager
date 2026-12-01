//! Sign-in, JWT handling and the [`AuthUser`] extractor.
//!
//! A token names a user and a session. Every request re-reads both from the
//! database, so disabling a user, changing their role or revoking a session
//! takes effect at once rather than when the token expires.

use crate::error::{code, ApiError, ApiResult};
use crate::state::AppState;
use axum::extract::{ConnectInfo, FromRequestParts, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use domain::{now_ms, Permission, UserInfo};
use jsonwebtoken::{decode, encode, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use storage::SessionRow;

/// Sessions older than this cannot do sensitive actions without signing in again.
pub const FRESH_SESSION_MS: i64 = 24 * 60 * 60 * 1000;

/// JWT claims.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
    /// User id.
    pub sub: String,
    /// Session id.
    pub sid: String,
    /// Issued at, epoch seconds.
    pub iat: i64,
    /// Expiry, epoch seconds.
    pub exp: i64,
}

/// Sign a token.
///
/// # Errors
/// Returns [`ApiError::Internal`] if encoding fails.
pub fn encode_token(secret: &[u8], claims: &Claims) -> ApiResult<String> {
    encode(
        &Header::default(),
        claims,
        &EncodingKey::from_secret(secret),
    )
    .map_err(|e| ApiError::Internal(e.to_string()))
}

fn decode_token(secret: &[u8], token: &str) -> Option<Claims> {
    decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret),
        &Validation::default(),
    )
    .ok()
    .map(|d| d.claims)
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(str::trim)
}

/// A signed-in, enabled user with a live session.
#[derive(Debug, Clone)]
pub struct AuthUser {
    /// The user, with role permissions.
    pub user: UserInfo,
    /// The session the token belongs to.
    pub session: SessionRow,
}

impl AuthUser {
    /// Whether the user's role grants `p`.
    #[must_use]
    pub fn has(&self, p: Permission) -> bool {
        self.user.has(p)
    }

    /// Fail with 403 unless the role grants `p`.
    ///
    /// # Errors
    /// Returns [`ApiError::Forbidden`].
    pub fn require(&self, p: Permission) -> ApiResult<()> {
        if self.has(p) {
            Ok(())
        } else {
            Err(ApiError::Forbidden(format!(
                "Your role doesn't allow this ({p})"
            )))
        }
    }

    /// Fail unless the session was created in the last 24 hours.
    ///
    /// # Errors
    /// Returns a 403 with code `SESSION_STALE`.
    pub fn require_fresh(&self) -> ApiResult<()> {
        if now_ms() - self.session.created_at <= FRESH_SESSION_MS {
            Ok(())
        } else {
            Err(ApiError::coded(
                StatusCode::FORBIDDEN,
                code::SESSION_STALE,
                "Sign in again to do this.",
            ))
        }
    }
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let unauthorized = || ApiError::Unauthorized("Sign in to continue".into());
        let token = bearer(&parts.headers).ok_or_else(unauthorized)?;
        let claims = decode_token(&state.jwt_secret, token).ok_or_else(unauthorized)?;
        let session = state
            .store
            .get_session(&claims.sid)
            .await?
            .ok_or_else(unauthorized)?;
        if session.user_id != claims.sub || !session.is_active(now_ms()) {
            return Err(unauthorized());
        }
        let user = state
            .store
            .get_user(&claims.sub)
            .await?
            .ok_or_else(unauthorized)?;
        if user.disabled {
            return Err(unauthorized());
        }
        if let Err(e) = state.store.touch_session(&session).await {
            tracing::warn!(error = %e, "could not record session activity");
        }
        Ok(AuthUser { user, session })
    }
}

/// Sign-in request.
#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    /// Username.
    pub username: String,
    /// Password.
    pub password: String,
}

/// Sign-in response.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginResponse {
    /// Bearer token.
    pub token: String,
    /// Always `Bearer`.
    pub token_type: &'static str,
    /// Seconds until expiry.
    pub expires_in: i64,
    /// The signed-in user.
    pub user: UserInfo,
}

fn dummy_hash() -> &'static str {
    static HASH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HASH.get_or_init(|| storage::password::hash_password("not-a-real-password").unwrap_or_default())
}

/// The per-IP limit key. Proxy headers count only from a trusted peer (see
/// [`crate::client_ip`]), so a client cannot mint fresh buckets per request.
fn client_key(
    state: &AppState,
    headers: &HeaderMap,
    peer: Option<&ConnectInfo<SocketAddr>>,
) -> String {
    state
        .trusted_proxies
        .client_ip(headers, peer.map(|p| p.0))
        .map_or_else(|| "unknown".into(), |ip| ip.to_string())
}

fn check_rate(state: &AppState, key: String) -> ApiResult<()> {
    state.login_limiter.check_key(&key).map_err(|not_until| {
        let wait = not_until.wait_time_from(governor::clock::Clock::now(
            &governor::clock::DefaultClock::default(),
        ));
        ApiError::RateLimited(wait.as_secs().max(1))
    })
}

/// `POST /auth/login`.
///
/// # Errors
/// Returns 401 for a wrong username or password, or a disabled user, and 429
/// after too many attempts.
pub async fn login(
    State(state): State<AppState>,
    peer: Option<axum::Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    Json(req): Json<LoginRequest>,
) -> ApiResult<Json<LoginResponse>> {
    let username = req.username.trim().to_owned();
    check_rate(
        &state,
        format!(
            "ip:{}",
            client_key(&state, &headers, peer.as_ref().map(|e| &e.0))
        ),
    )?;
    // Only wrong attempts burn the per-username quota, so an attacker cannot
    // lock a known account out by spamming attempts (they still cost the
    // attacker their own IP bucket).
    let user_key = format!("user:{}", username.to_lowercase());
    check_rate(&state, user_key.clone())?;
    let wrong = || ApiError::Unauthorized("Wrong username or password".into());
    let Some((user, hash)) = state.store.find_login(&username).await? else {
        // Verify against a real hash so a missing user takes as long as a wrong password.
        let _ = storage::password::verify_password(&req.password, dummy_hash());
        return Err(wrong());
    };
    if user.disabled || !storage::password::verify_password(&req.password, &hash) {
        return Err(wrong());
    }
    let agent = headers
        .get(axum::http::header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let ttl_ms = state.session_ttl_secs.saturating_mul(1000);
    let session = state.store.create_session(&user.id, agent, ttl_ms).await?;
    let now = now_ms() / 1000;
    let token = encode_token(
        &state.jwt_secret,
        &Claims {
            sub: user.id.clone(),
            sid: session.id,
            iat: now,
            exp: now + state.session_ttl_secs,
        },
    )?;
    // A success refunds the username bucket: the quota exists to stop password
    // guessing, not to let anyone rate-limit a legitimate sign-in.
    state.login_limiter.check_key(&user_key).ok();
    Ok(Json(LoginResponse {
        token,
        token_type: "Bearer",
        expires_in: state.session_ttl_secs,
        user,
    }))
}

/// `POST /auth/logout`: revoke the current session.
///
/// # Errors
/// Returns 401 without a valid session.
pub async fn logout(auth: AuthUser, State(state): State<AppState>) -> ApiResult<StatusCode> {
    state.store.revoke_session(&auth.session.id).await?;
    Ok(StatusCode::NO_CONTENT)
}
