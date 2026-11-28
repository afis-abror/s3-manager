//! API errors and their JSON form: `{ "message": ..., "code"?: ... }`, the
//! shape the web UI reads.

use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use s3::S3Error;
use serde_json::json;
use thiserror::Error;

/// Result alias for handlers.
pub type ApiResult<T> = Result<T, ApiError>;

/// Machine-readable codes the UI branches on.
pub mod code {
    /// Input failed validation.
    pub const VALIDATION: &str = "VALIDATION";
    /// The action needs a session created in the last 24 hours.
    pub const SESSION_STALE: &str = "SESSION_STALE";
    /// The stored credentials could not be decrypted.
    pub const CREDENTIALS_UNREADABLE: &str = "CREDENTIALS_UNREADABLE";
    /// The provider refused the stored credentials.
    pub const CREDENTIALS_REJECTED: &str = "CREDENTIALS_REJECTED";
    /// The key is outside the caller's folders.
    pub const FOLDER_ACCESS: &str = "FOLDER_ACCESS";
    /// Too many requests.
    pub const RATE_LIMITED: &str = "RATE_LIMITED";
    /// The activity log is off for this server.
    pub const AUDIT_UNAVAILABLE: &str = "AUDIT_UNAVAILABLE";
}

/// A handler error.
#[derive(Debug, Error)]
pub enum ApiError {
    /// 400.
    #[error("{0}")]
    BadRequest(String),
    /// 401.
    #[error("{0}")]
    Unauthorized(String),
    /// 403.
    #[error("{0}")]
    Forbidden(String),
    /// 404.
    #[error("{0}")]
    NotFound(String),
    /// 409.
    #[error("{0}")]
    Conflict(String),
    /// 412.
    #[error("{0}")]
    Precondition(String),
    /// 413.
    #[error("{0}")]
    TooLarge(String),
    /// 429, with seconds to wait.
    #[error("Too many requests. Try again in {0} seconds.")]
    RateLimited(u64),
    /// 502: the storage provider failed.
    #[error("{0}")]
    Upstream(String),
    /// 500.
    #[error("Something went wrong. Please try again.")]
    Internal(String),
    /// Any status with a code.
    #[error("{message}")]
    Coded {
        /// HTTP status.
        status: StatusCode,
        /// Code from [`code`].
        code: &'static str,
        /// Message.
        message: String,
    },
}

impl ApiError {
    /// A coded error.
    #[must_use]
    pub fn coded(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self::Coded {
            status,
            code,
            message: message.into(),
        }
    }

    fn status(&self) -> StatusCode {
        match self {
            ApiError::BadRequest(_) => StatusCode::BAD_REQUEST,
            ApiError::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            ApiError::Forbidden(_) => StatusCode::FORBIDDEN,
            ApiError::NotFound(_) => StatusCode::NOT_FOUND,
            ApiError::Conflict(_) => StatusCode::CONFLICT,
            ApiError::Precondition(_) => StatusCode::PRECONDITION_FAILED,
            ApiError::TooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
            ApiError::RateLimited(_) => StatusCode::TOO_MANY_REQUESTS,
            ApiError::Upstream(_) => StatusCode::BAD_GATEWAY,
            ApiError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
            ApiError::Coded { status, .. } => *status,
        }
    }

    fn code(&self) -> Option<&'static str> {
        match self {
            ApiError::BadRequest(_) => Some(code::VALIDATION),
            ApiError::RateLimited(_) => Some(code::RATE_LIMITED),
            ApiError::Coded { code, .. } => Some(code),
            _ => None,
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = self.status();
        if let ApiError::Internal(detail) = &self {
            tracing::error!(error = %detail, "internal error");
        }
        let body = match self.code() {
            Some(c) => json!({ "message": self.to_string(), "code": c }),
            None => json!({ "message": self.to_string() }),
        };
        let mut res = (status, Json(body)).into_response();
        if let ApiError::RateLimited(secs) = self {
            if let Ok(v) = HeaderValue::from_str(&secs.to_string()) {
                res.headers_mut().insert("retry-after", v);
            }
        }
        res
    }
}

impl From<domain::Error> for ApiError {
    fn from(e: domain::Error) -> Self {
        match e {
            domain::Error::NotFound(m) => ApiError::NotFound(m),
            domain::Error::Validation(m) => ApiError::BadRequest(m),
            domain::Error::AlreadyExists(m) => ApiError::Conflict(m),
            domain::Error::Unauthorized(m) => ApiError::Unauthorized(m),
            domain::Error::Forbidden(m) => ApiError::Forbidden(m),
            other => ApiError::Internal(other.to_string()),
        }
    }
}

impl From<S3Error> for ApiError {
    fn from(e: S3Error) -> Self {
        match e {
            S3Error::NotFound(m) => ApiError::NotFound(m),
            S3Error::AccessDenied(m) => {
                ApiError::coded(StatusCode::FORBIDDEN, code::CREDENTIALS_REJECTED, m)
            }
            S3Error::Precondition(m) => ApiError::Precondition(m),
            S3Error::Conflict(m) => ApiError::Conflict(m),
            S3Error::Invalid(m) | S3Error::Endpoint(m) => ApiError::BadRequest(m),
            S3Error::TooLarge(m) => ApiError::TooLarge(m),
            S3Error::Unavailable(m) => ApiError::Upstream(m),
        }
    }
}

impl From<vault::VaultError> for ApiError {
    fn from(e: vault::VaultError) -> Self {
        match e {
            vault::VaultError::Invalid(m) => ApiError::BadRequest(m),
            vault::VaultError::Unreadable => ApiError::coded(
                StatusCode::BAD_REQUEST,
                code::CREDENTIALS_UNREADABLE,
                "The credentials could not be read. Reload the page and enter them again.",
            ),
            vault::VaultError::Key(m) => ApiError::Internal(m),
        }
    }
}
