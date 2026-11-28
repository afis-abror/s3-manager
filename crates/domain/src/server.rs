//! Storage providers and share subjects.

use serde::{Deserialize, Serialize};

/// The kind of S3-compatible provider behind a server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Provider {
    /// Amazon S3.
    S3,
    /// Cloudflare R2.
    R2,
    /// Any other S3-compatible service (MinIO, Backblaze B2, Ceph, ...).
    Other,
}

impl Provider {
    /// Lowercase name stored in the database.
    #[must_use]
    pub const fn as_db(self) -> &'static str {
        match self {
            Provider::S3 => "s3",
            Provider::R2 => "r2",
            Provider::Other => "other",
        }
    }

    /// Parse the database name; unknown values read as [`Provider::Other`].
    #[must_use]
    pub fn from_db(s: &str) -> Self {
        match s {
            "s3" => Provider::S3,
            "r2" => Provider::R2,
            _ => Provider::Other,
        }
    }

    /// Guess the provider from an endpoint host.
    #[must_use]
    pub fn detect(endpoint_host: &str) -> Self {
        let host = endpoint_host.to_ascii_lowercase();
        if host.ends_with(".r2.cloudflarestorage.com") {
            Provider::R2
        } else if host == "s3.amazonaws.com"
            || (host.starts_with("s3.") || host.starts_with("s3-"))
                && host.ends_with(".amazonaws.com")
        {
            Provider::S3
        } else {
            Provider::Other
        }
    }
}

/// Who a server share is for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "id", rename_all = "lowercase")]
pub enum ShareSubject {
    /// One user, by id.
    User(String),
    /// Every user holding this role, by role id.
    Role(String),
}

impl ShareSubject {
    /// The subject type stored in the database.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            ShareSubject::User(_) => "user",
            ShareSubject::Role(_) => "role",
        }
    }

    /// The subject id.
    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            ShareSubject::User(id) | ShareSubject::Role(id) => id,
        }
    }

    /// Build from the database columns.
    ///
    /// # Errors
    /// Returns [`crate::Error::Validation`] for an unknown subject type.
    pub fn from_db(kind: &str, id: String) -> crate::Result<Self> {
        match kind {
            "user" => Ok(ShareSubject::User(id)),
            "role" => Ok(ShareSubject::Role(id)),
            other => Err(crate::Error::Validation(format!(
                "unknown share subject: {other}"
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_providers() {
        assert_eq!(
            Provider::detect("abc.r2.cloudflarestorage.com"),
            Provider::R2
        );
        assert_eq!(Provider::detect("s3.eu-west-1.amazonaws.com"), Provider::S3);
        assert_eq!(Provider::detect("minio.local"), Provider::Other);
    }
}
