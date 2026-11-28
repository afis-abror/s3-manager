//! Wire types shared with the web UI (`web-ui/lib/shared/s3-types.ts`).

use domain::ServerRole;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A bucket as the UI lists it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct S3Bucket {
    /// Bucket name.
    pub name: String,
    /// RFC 3339 creation time, when the provider reports it.
    pub creation_date: Option<String>,
    /// The caller's level in this bucket.
    pub user_role: ServerRole,
    /// The caller's folder limit, `None` for the whole bucket.
    pub folders: Option<Vec<String>>,
}

/// One listing row: an object or a folder prefix.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct S3Object {
    /// Key, or the prefix (ending in `/`) for a folder.
    pub key: String,
    /// Whether this row is a folder prefix.
    pub is_folder: bool,
    /// ETag as the provider returns it, quotes included.
    pub e_tag: Option<String>,
    /// RFC 3339.
    pub last_modified: Option<String>,
    /// Bytes.
    pub size: Option<i64>,
}

/// A page of a delimiter listing.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct S3ObjectListPage {
    /// Folders first, then objects, each in key order.
    pub objects: Vec<S3Object>,
    /// Continuation token for the next page.
    pub next_token: Option<String>,
}

/// A key with the ETag the caller expects, for deletes.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct S3DeleteTarget {
    /// Key.
    pub key: String,
    /// ETag the caller last saw; `None` deletes whatever is there.
    pub expected_e_tag: Option<String>,
}

/// One row of a recursive key walk.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct S3KeyRow {
    /// Key.
    pub key: String,
    /// ETag.
    pub expected_e_tag: Option<String>,
    /// Bytes.
    pub size: Option<i64>,
}

/// A page of a recursive key walk.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct S3KeysPage {
    /// Keys in order.
    pub objects: Vec<S3KeyRow>,
    /// Continuation token.
    pub next_token: Option<String>,
}

/// Which of the asked keys exist.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct S3ObjectsExist {
    /// Keys that exist.
    pub existing: Vec<String>,
    /// Their ETags.
    pub e_tags: BTreeMap<String, String>,
}

/// Object metadata and HTTP headers.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct S3ObjectSettings {
    /// Content-Type.
    pub content_type: String,
    /// Bytes.
    pub content_length: i64,
    /// RFC 3339.
    pub last_modified: Option<String>,
    /// Storage class.
    pub storage_class: Option<String>,
    /// ETag.
    pub e_tag: Option<String>,
    /// Cache-Control.
    pub cache_control: Option<String>,
    /// Content-Disposition.
    pub content_disposition: Option<String>,
    /// Content-Encoding.
    pub content_encoding: Option<String>,
    /// Content-Language.
    pub content_language: Option<String>,
    /// Expires, RFC 3339.
    pub expires: Option<String>,
    /// User metadata (`x-amz-meta-*`).
    pub metadata: BTreeMap<String, String>,
    /// Server-side encryption.
    pub server_side_encryption: Option<String>,
    /// KMS key id.
    pub sse_kms_key_id: Option<String>,
    /// Version id.
    pub version_id: Option<String>,
}

/// Editable settings, as the metadata modal sends them.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsUpdate {
    /// Content-Type.
    pub content_type: String,
    /// Cache-Control.
    #[serde(default)]
    pub cache_control: Option<String>,
    /// Content-Disposition.
    #[serde(default)]
    pub content_disposition: Option<String>,
    /// Content-Encoding.
    #[serde(default)]
    pub content_encoding: Option<String>,
    /// Content-Language.
    #[serde(default)]
    pub content_language: Option<String>,
    /// Expires, RFC 3339.
    #[serde(default)]
    pub expires: Option<String>,
    /// User metadata.
    #[serde(default)]
    pub metadata: BTreeMap<String, String>,
}

/// A presigned URL.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct S3PresignedUrl {
    /// URL.
    pub url: String,
    /// RFC 3339.
    pub expires_at: String,
}

/// Result of an upload.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct S3ObjectUploaded {
    /// Key.
    pub key: String,
    /// Bytes.
    pub size: i64,
    /// ETag.
    pub e_tag: Option<String>,
}

/// A key that a batch could not process.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct S3KeyFailure {
    /// Key.
    pub key: String,
    /// Why.
    pub message: String,
    /// Whether retrying may help.
    pub retryable: bool,
    /// Set when access rules, not storage, refused it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub refused: bool,
}

/// Result of a batch delete.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct S3DeleteResult {
    /// Deleted keys.
    pub deleted: Vec<String>,
    /// Failures.
    pub failed: Vec<S3KeyFailure>,
}

/// Result of a batch move.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct S3MoveResult {
    /// Source keys that moved.
    pub moved: Vec<String>,
    /// Failures.
    pub failed: Vec<S3KeyFailure>,
}

/// What a provider supports, shown in the UI.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StorageCapabilities {
    /// Writes are possible.
    pub writable: bool,
    /// How overwrites and deletes are protected: `conditional` (the provider
    /// enforces If-Match) or `checked` (the app compares ETags first).
    pub delete_protection: Option<String>,
    /// A note for the user, if any.
    pub notice: Option<String>,
}

impl StorageCapabilities {
    /// Capabilities for a provider.
    #[must_use]
    pub fn for_provider(provider: domain::Provider, endpoint_host: &str) -> Self {
        let b2 = endpoint_host.ends_with(".backblazeb2.com");
        Self {
            writable: true,
            delete_protection: Some(
                if provider == domain::Provider::S3 { "conditional" } else { "checked" }.to_owned(),
            ),
            notice: b2.then(|| {
                "Conditional writes are not enforced by Backblaze B2; S3 Manager checks before each write instead."
                    .to_owned()
            }),
        }
    }
}

/// Result of testing credentials.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EstablishResult {
    /// The credentials may list buckets.
    pub list_buckets_allowed: bool,
    /// How many buckets were listed.
    pub bucket_count: usize,
    /// Detected provider.
    pub provider: domain::Provider,
}

/// One bucket accessibility check.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BucketCheck {
    /// Bucket name.
    pub bucket_name: String,
    /// Whether HeadBucket succeeded.
    pub accessible: bool,
}

/// One multipart part.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartInfo {
    /// Part number, from 1.
    pub part_number: i32,
    /// ETag of the part.
    pub e_tag: String,
    /// Bytes, when listed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<i64>,
}

/// An incomplete multipart upload.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MultipartUploadInfo {
    /// Key.
    pub key: String,
    /// Upload id.
    pub upload_id: String,
    /// RFC 3339.
    #[serde(default)]
    pub initiated: Option<String>,
}

/// A page of incomplete uploads.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MultipartUploadPage {
    /// Uploads.
    pub uploads: Vec<MultipartUploadInfo>,
    /// Next key marker.
    pub next_key_marker: Option<String>,
    /// Next upload id marker.
    pub next_upload_id_marker: Option<String>,
}
