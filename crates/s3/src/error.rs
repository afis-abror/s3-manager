//! Errors from talking to a storage provider, sorted into the few kinds the
//! API turns into status codes.

use crate::endpoint::Refused;
use aws_sdk_s3::config::http::HttpResponse;
use aws_sdk_s3::error::{ProvideErrorMetadata, SdkError};
use thiserror::Error;

/// A classified storage error.
#[derive(Debug, Error)]
pub enum S3Error {
    /// The bucket or object does not exist.
    #[error("{0}")]
    NotFound(String),
    /// The provider refused the credentials or the action.
    #[error("{0}")]
    AccessDenied(String),
    /// The object changed since the caller last saw it (ETag mismatch).
    #[error("{0}")]
    Precondition(String),
    /// The target already exists.
    #[error("{0}")]
    Conflict(String),
    /// The request was malformed.
    #[error("{0}")]
    Invalid(String),
    /// The payload exceeds a limit.
    #[error("{0}")]
    TooLarge(String),
    /// The provider could not be reached or failed.
    #[error("{0}")]
    Unavailable(String),
    /// The endpoint is not allowed by the instance's endpoint policy.
    #[error("{0}")]
    Endpoint(String),
}

/// Result alias.
pub type S3Result<T> = Result<T, S3Error>;

/// The resolver's refusal, if it is what stopped the request.
fn refused_lookup<'a>(err: &'a (dyn std::error::Error + 'static)) -> Option<&'a Refused> {
    let mut next = Some(err);
    while let Some(e) = next {
        if let Some(r) = e.downcast_ref::<Refused>() {
            return Some(r);
        }
        next = e.source();
    }
    None
}

/// Classify an SDK error. `what` names the thing for not-found messages.
pub(crate) fn classify<E>(err: SdkError<E, HttpResponse>, what: &str) -> S3Error
where
    E: ProvideErrorMetadata + std::error::Error + Send + Sync + 'static,
{
    let status = err.raw_response().map(|r| r.status().as_u16());
    let code = err.code().map(str::to_owned);
    let message = err.message().map(str::to_owned);
    match &err {
        SdkError::TimeoutError(_) => return S3Error::Unavailable("Storage timed out".into()),
        SdkError::DispatchFailure(e) => {
            if let Some(refused) = refused_lookup(&err) {
                return S3Error::Endpoint(refused.0.clone());
            }
            tracing::debug!(error = ?e, "s3 dispatch failure");
            return S3Error::Unavailable("Can't reach the storage endpoint".into());
        }
        SdkError::ConstructionFailure(_) => {
            return S3Error::Invalid("The storage request could not be built".into())
        }
        _ => {}
    }
    match (code.as_deref(), status) {
        (Some("NoSuchKey" | "NoSuchBucket" | "NotFound" | "NoSuchUpload"), _)
        | (None, Some(404)) => S3Error::NotFound(format!("{what} not found")),
        (
            Some(
                "AccessDenied"
                | "InvalidAccessKeyId"
                | "SignatureDoesNotMatch"
                | "AllAccessDisabled"
                | "InvalidToken"
                | "ExpiredToken",
            ),
            _,
        )
        | (None, Some(401 | 403)) => {
            S3Error::AccessDenied(message.unwrap_or_else(|| "Storage refused the request".into()))
        }
        (Some("PreconditionFailed"), _) | (None, Some(412)) => {
            S3Error::Precondition("The object changed since you opened it".into())
        }
        (Some("BucketNotEmpty"), _) => S3Error::Conflict(
            "The bucket still has files in it. Choose to delete them too, or empty it first."
                .into(),
        ),
        (Some("BucketAlreadyOwnedByYou" | "BucketAlreadyExists"), _) | (None, Some(409)) => {
            S3Error::Conflict(message.unwrap_or_else(|| format!("{what} already exists")))
        }
        (Some("EntityTooLarge"), _) => S3Error::TooLarge("The object is too large".into()),
        (
            Some(
                "InvalidBucketName" | "InvalidArgument" | "InvalidRequest" | "InvalidPart"
                | "InvalidPartOrder",
            ),
            _,
        ) => S3Error::Invalid(message.unwrap_or_else(|| "Storage rejected the request".into())),
        (Some("PermanentRedirect" | "AuthorizationHeaderMalformed"), _) | (None, Some(301)) => {
            S3Error::Invalid("The bucket is in another region than the server's".into())
        }
        _ => {
            tracing::warn!(?code, ?status, ?message, "unclassified storage error");
            S3Error::Unavailable(message.unwrap_or_else(|| "Storage request failed".into()))
        }
    }
}
