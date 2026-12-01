//! Bucket and object operations.

use crate::client::{iso, ServerClient};
use crate::error::{classify, S3Error, S3Result};
use crate::types::{
    BucketCheck, EstablishResult, S3DeleteResult, S3DeleteTarget, S3KeyFailure, S3KeyRow,
    S3KeysPage, S3MoveResult, S3Object, S3ObjectListPage, S3ObjectSettings, S3ObjectUploaded,
    S3ObjectsExist, S3PresignedUrl, SettingsUpdate,
};
use aws_sdk_s3::presigning::PresigningConfig;
use aws_sdk_s3::primitives::ByteStream;
use aws_sdk_s3::types::{BucketLocationConstraint, CreateBucketConfiguration, MetadataDirective};
use aws_sdk_s3::Client;
use bytes::Bytes;
use futures_util::stream::{self, StreamExt};
use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

/// Largest object CopyObject handles in one call; bigger ones use multipart copy.
pub const MAX_SINGLE_COPY_BYTES: i64 = 5 * 1024 * 1024 * 1024;
/// Keys per listing call.
pub const MAX_KEYS: i32 = 1000;
const MAX_CALLS_PER_PAGE: usize = 20;
const HEAD_CONCURRENCY: usize = 8;
/// Presigned URL lifetime.
pub const PRESIGN_EXPIRY: Duration = Duration::from_secs(15 * 60);

/// A client scoped to one bucket.
#[derive(Debug, Clone)]
pub struct Bucket {
    client: Client,
    name: String,
}

impl ServerClient {
    /// Scope to a bucket.
    pub async fn bucket(&self, name: &str) -> Bucket {
        Bucket {
            client: self.for_bucket(name).await,
            name: name.to_owned(),
        }
    }

    /// List the buckets the credentials can see: `(name, creation date)`.
    ///
    /// # Errors
    /// Returns the classified provider error.
    pub async fn list_buckets(&self) -> S3Result<Vec<(String, Option<String>)>> {
        let mut out = Vec::new();
        let mut token: Option<String> = None;
        loop {
            let res = self
                .base()
                .list_buckets()
                .set_continuation_token(token.clone())
                .send()
                .await
                .map_err(|e| classify(e, "Bucket"))?;
            out.extend(
                res.buckets()
                    .iter()
                    .filter_map(|b| b.name().map(|n| (n.to_owned(), iso(b.creation_date())))),
            );
            match res.continuation_token() {
                Some(t) if Some(t) != token.as_deref() && !t.is_empty() => {
                    token = Some(t.to_owned())
                }
                _ => break,
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    }

    /// Test the credentials: can they list buckets?
    ///
    /// # Errors
    /// Returns the classified error when storage cannot be reached at all.
    pub async fn establish(&self) -> S3Result<EstablishResult> {
        match self.list_buckets().await {
            Ok(b) => Ok(EstablishResult {
                list_buckets_allowed: true,
                bucket_count: b.len(),
                provider: self.provider(),
            }),
            Err(S3Error::AccessDenied(_)) => Ok(EstablishResult {
                list_buckets_allowed: false,
                bucket_count: 0,
                provider: self.provider(),
            }),
            Err(e) => Err(e),
        }
    }

    /// HeadBucket on each name.
    pub async fn check_buckets(&self, names: &[String]) -> Vec<BucketCheck> {
        stream::iter(names.iter().cloned())
            .map(|name| async move {
                let c = self.for_bucket(&name).await;
                let accessible = c.head_bucket().bucket(&name).send().await.is_ok();
                BucketCheck {
                    bucket_name: name,
                    accessible,
                }
            })
            .buffered(HEAD_CONCURRENCY)
            .collect()
            .await
    }

    /// Whether a bucket exists. `Ok(false)` only when storage answers that it
    /// does not; access errors and outages are returned as errors so callers
    /// never mistake them for a deleted bucket.
    ///
    /// # Errors
    /// Returns the classified provider error for anything but not-found.
    pub async fn bucket_exists(&self, name: &str) -> S3Result<bool> {
        let client = self.for_bucket(name).await;
        match client.head_bucket().bucket(name).send().await {
            Ok(_) => Ok(true),
            Err(e) => match classify(e, "Bucket") {
                S3Error::NotFound(_) => Ok(false),
                other => Err(other),
            },
        }
    }

    /// Delete a bucket from storage. With `empty_first`, every object
    /// version, delete marker and incomplete upload goes first; without it,
    /// a non-empty bucket fails with [`S3Error::Conflict`].
    ///
    /// # Errors
    /// Returns [`S3Error::Conflict`] for a non-empty bucket, or the classified
    /// provider error.
    pub async fn delete_bucket(&self, name: &str, empty_first: bool) -> S3Result<()> {
        let bucket = self.bucket(name).await;
        if empty_first {
            bucket.empty().await?;
        }
        bucket
            .client()
            .delete_bucket()
            .bucket(name)
            .send()
            .await
            .map_err(|e| classify(e, "Bucket"))?;
        Ok(())
    }

    /// Create a bucket in the configured region.
    ///
    /// # Errors
    /// Returns [`S3Error::Conflict`] when it exists, or the classified error.
    pub async fn create_bucket(&self, name: &str) -> S3Result<()> {
        let mut req = self.base().create_bucket().bucket(name);
        let region = self.region();
        if self.provider() == domain::Provider::S3 && region != "us-east-1" {
            req = req.create_bucket_configuration(
                CreateBucketConfiguration::builder()
                    .location_constraint(BucketLocationConstraint::from(region))
                    .build(),
            );
        }
        req.send().await.map_err(|e| classify(e, "Bucket"))?;
        Ok(())
    }
}

fn row_from_object(o: &aws_sdk_s3::types::Object) -> Option<S3Object> {
    Some(S3Object {
        key: o.key()?.to_owned(),
        is_folder: false,
        e_tag: o.e_tag().map(str::to_owned),
        last_modified: iso(o.last_modified()),
        size: o.size(),
    })
}

fn folder_row(prefix: &str) -> S3Object {
    S3Object {
        key: prefix.to_owned(),
        is_folder: true,
        e_tag: None,
        last_modified: None,
        size: None,
    }
}

/// Build a listing page of synthetic folders (for a user limited to deeper
/// folders who is browsing above them).
#[must_use]
pub fn synthetic_folders(folders: Vec<String>) -> S3ObjectListPage {
    S3ObjectListPage {
        objects: folders.iter().map(|f| folder_row(f)).collect(),
        next_token: None,
    }
}

fn settings_from_head(
    h: &aws_sdk_s3::operation::head_object::HeadObjectOutput,
) -> S3ObjectSettings {
    S3ObjectSettings {
        content_type: h
            .content_type()
            .unwrap_or("application/octet-stream")
            .to_owned(),
        content_length: h.content_length().unwrap_or(0),
        last_modified: iso(h.last_modified()),
        storage_class: h.storage_class().map(|s| s.as_str().to_owned()),
        e_tag: h.e_tag().map(str::to_owned),
        cache_control: h.cache_control().map(str::to_owned),
        content_disposition: h.content_disposition().map(str::to_owned),
        content_encoding: h.content_encoding().map(str::to_owned),
        content_language: h.content_language().map(str::to_owned),
        expires: h.expires_string().map(str::to_owned),
        metadata: h
            .metadata()
            .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default(),
        server_side_encryption: h.server_side_encryption().map(|s| s.as_str().to_owned()),
        sse_kms_key_id: h.ssekms_key_id().map(str::to_owned),
        version_id: h.version_id().map(str::to_owned),
    }
}

fn failure(key: &str, e: &S3Error) -> S3KeyFailure {
    S3KeyFailure {
        key: key.to_owned(),
        message: e.to_string(),
        retryable: matches!(e, S3Error::Unavailable(_)),
        refused: false,
    }
}

/// Copy `source` to `dest` as a URL-encoded `bucket/key` source header.
fn copy_source(bucket: &str, key: &str) -> String {
    let encoded: String = url::form_urlencoded::byte_serialize(key.as_bytes())
        .collect::<String>()
        .replace("%2F", "/")
        .replace('+', "%20");
    format!("{bucket}/{encoded}")
}

/// Whether two ETags name the same content, ignoring quotes and weak marks.
#[must_use]
pub fn same_etag(a: &str, b: &str) -> bool {
    let norm = |s: &str| {
        s.trim()
            .trim_start_matches("W/")
            .trim_matches('"')
            .to_owned()
    };
    norm(a) == norm(b)
}

impl Bucket {
    /// The bucket name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The SDK client.
    #[must_use]
    pub fn client(&self) -> &Client {
        &self.client
    }

    /// One page of a delimiter listing under `prefix`, folders before files.
    ///
    /// # Errors
    /// Returns the classified provider error.
    pub async fn list_page(
        &self,
        prefix: &str,
        token: Option<String>,
        block_size: usize,
    ) -> S3Result<S3ObjectListPage> {
        let mut folders = Vec::new();
        let mut objects = Vec::new();
        let mut token = token;
        for _ in 0..MAX_CALLS_PER_PAGE {
            let want = block_size
                .saturating_sub(folders.len() + objects.len())
                .clamp(1, 1000);
            let res = self
                .client
                .list_objects_v2()
                .bucket(&self.name)
                .prefix(prefix)
                .delimiter("/")
                .max_keys(i32::try_from(want).unwrap_or(MAX_KEYS))
                .set_continuation_token(token.clone())
                .send()
                .await
                .map_err(|e| classify(e, "Bucket"))?;
            folders.extend(
                res.common_prefixes()
                    .iter()
                    .filter_map(|p| p.prefix())
                    .map(folder_row),
            );
            objects.extend(
                res.contents()
                    .iter()
                    .filter(|o| o.key() != Some(prefix))
                    .filter_map(row_from_object),
            );
            let next = res.next_continuation_token().map(str::to_owned);
            let truncated = res.is_truncated().unwrap_or(false);
            match next {
                Some(n) if truncated && Some(&n) != token.as_ref() => token = Some(n),
                _ => {
                    token = None;
                    break;
                }
            }
            if folders.len() + objects.len() >= block_size {
                break;
            }
        }
        folders.append(&mut objects);
        Ok(S3ObjectListPage {
            objects: folders,
            next_token: token,
        })
    }

    /// One page of every key under `prefix`, recursively.
    ///
    /// # Errors
    /// Returns the classified provider error.
    pub async fn list_keys(&self, prefix: &str, token: Option<String>) -> S3Result<S3KeysPage> {
        let res = self
            .client
            .list_objects_v2()
            .bucket(&self.name)
            .prefix(prefix)
            .max_keys(MAX_KEYS)
            .set_continuation_token(token)
            .send()
            .await
            .map_err(|e| classify(e, "Bucket"))?;
        let objects = res
            .contents()
            .iter()
            .filter_map(|o| {
                Some(S3KeyRow {
                    key: o.key()?.to_owned(),
                    expected_e_tag: o.e_tag().map(str::to_owned),
                    size: o.size(),
                })
            })
            .collect();
        let next = if res.is_truncated().unwrap_or(false) {
            res.next_continuation_token().map(str::to_owned)
        } else {
            None
        };
        Ok(S3KeysPage {
            objects,
            next_token: next,
        })
    }

    /// HeadObject, returning `None` for a missing object.
    ///
    /// # Errors
    /// Returns the classified provider error for anything but not-found.
    pub async fn head(&self, key: &str) -> S3Result<Option<S3ObjectSettings>> {
        match self
            .client
            .head_object()
            .bucket(&self.name)
            .key(key)
            .send()
            .await
        {
            Ok(h) => Ok(Some(settings_from_head(&h))),
            Err(e) => match classify(e, "Object") {
                S3Error::NotFound(_) => Ok(None),
                other => Err(other),
            },
        }
    }

    /// HeadObject that fails with [`S3Error::NotFound`] for a missing object.
    ///
    /// # Errors
    /// Returns the classified provider error.
    pub async fn settings(&self, key: &str) -> S3Result<S3ObjectSettings> {
        self.head(key)
            .await?
            .ok_or_else(|| S3Error::NotFound("Object not found".into()))
    }

    /// Which of `keys` exist, with their ETags.
    ///
    /// # Errors
    /// Returns the first non-not-found error.
    pub async fn exists(&self, keys: &[String]) -> S3Result<S3ObjectsExist> {
        let results: Vec<(String, S3Result<Option<S3ObjectSettings>>)> =
            stream::iter(keys.iter().cloned())
                .map(|k| async move {
                    let r = self.head(&k).await;
                    (k, r)
                })
                .buffered(HEAD_CONCURRENCY)
                .collect()
                .await;
        let mut existing = Vec::new();
        let mut e_tags = BTreeMap::new();
        for (k, r) in results {
            if let Some(h) = r? {
                if let Some(t) = h.e_tag {
                    e_tags.insert(k.clone(), t);
                }
                existing.push(k);
            }
        }
        Ok(S3ObjectsExist { existing, e_tags })
    }

    /// Fail with [`S3Error::Precondition`] unless the object's current ETag
    /// matches `expected`. `None` expects the key to be free.
    ///
    /// # Errors
    /// Returns [`S3Error::Precondition`] or the classified provider error.
    pub async fn check_etag(
        &self,
        key: &str,
        expected: Option<&str>,
    ) -> S3Result<Option<S3ObjectSettings>> {
        let current = self.head(key).await?;
        match (expected, &current) {
            (None, None) => Ok(None),
            (None, Some(_)) => Err(S3Error::Conflict(
                "An object with that name already exists".into(),
            )),
            (Some(_), None) => Err(S3Error::Precondition(
                "The object was deleted since you opened it".into(),
            )),
            (Some(want), Some(h)) => {
                if h.e_tag.as_deref().is_some_and(|t| same_etag(t, want)) {
                    Ok(current)
                } else {
                    Err(S3Error::Precondition(
                        "The object changed since you opened it".into(),
                    ))
                }
            }
        }
    }

    /// Presigned GET. `attachment` sets the download file name; `Some` inline
    /// type forces the content type the browser sees, so a viewer renders the
    /// bytes as that type even when the stored content type says otherwise.
    ///
    /// # Errors
    /// Returns [`S3Error::Invalid`] when the URL cannot be signed.
    pub async fn presign_get(
        &self,
        key: &str,
        attachment: Option<&str>,
        inline_type: Option<&str>,
    ) -> S3Result<S3PresignedUrl> {
        let cfg = PresigningConfig::expires_in(PRESIGN_EXPIRY)
            .map_err(|e| S3Error::Invalid(e.to_string()))?;
        let mut req = self.client.get_object().bucket(&self.name).key(key);
        req = match attachment {
            Some(name) => req.response_content_disposition(content_disposition("attachment", name)),
            None => req.response_content_disposition("inline"),
        };
        if let Some(t) = inline_type {
            req = req.response_content_type(t);
        }
        let signed = req
            .presigned(cfg)
            .await
            .map_err(|e| classify(e, "Object"))?;
        let expires = chrono::Utc::now()
            + chrono::Duration::from_std(PRESIGN_EXPIRY)
                .unwrap_or_else(|_| chrono::Duration::minutes(15));
        Ok(S3PresignedUrl {
            url: signed.uri().to_owned(),
            expires_at: expires.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        })
    }

    /// Read a whole object of at most `max_bytes`.
    ///
    /// # Errors
    /// Returns [`S3Error::TooLarge`] past the limit, or the classified error.
    pub async fn read_small(
        &self,
        key: &str,
        max_bytes: u64,
    ) -> S3Result<(Bytes, S3ObjectSettings)> {
        let head = self.settings(key).await?;
        if u64::try_from(head.content_length).unwrap_or(u64::MAX) > max_bytes {
            return Err(S3Error::TooLarge(format!(
                "Files over {} MiB can't be opened in the editor",
                max_bytes / (1024 * 1024)
            )));
        }
        let mut req = self.client.get_object().bucket(&self.name).key(key);
        if let Some(t) = &head.e_tag {
            req = req.if_match(t);
        }
        let out = req.send().await.map_err(|e| classify(e, "Object"))?;
        let body = out
            .body
            .collect()
            .await
            .map_err(|e| S3Error::Unavailable(e.to_string()))?
            .into_bytes();
        Ok((body, head))
    }

    /// Stream an object's body.
    ///
    /// # Errors
    /// Returns the classified provider error.
    pub async fn get_stream(&self, key: &str) -> S3Result<(ByteStream, Option<i64>)> {
        let out = self
            .client
            .get_object()
            .bucket(&self.name)
            .key(key)
            .send()
            .await
            .map_err(|e| classify(e, "Object"))?;
        let len = out.content_length();
        Ok((out.body, len))
    }

    /// PutObject with a body of known length. `expected` is the ETag the
    /// object must still have (`None` when the key must be free, unless
    /// `overwrite` is set).
    ///
    /// # Errors
    /// Returns [`S3Error::Precondition`] or [`S3Error::Conflict`] when the
    /// check fails, or the classified provider error.
    pub async fn put(
        &self,
        key: &str,
        body: ByteStream,
        length: i64,
        content_type: &str,
        expected: Option<&str>,
        overwrite: bool,
    ) -> S3Result<S3ObjectUploaded> {
        let mut req = self
            .client
            .put_object()
            .bucket(&self.name)
            .key(key)
            .content_length(length)
            .content_type(content_type)
            .body(body);
        if !overwrite || expected.is_some() {
            self.check_etag(key, expected).await?;
        }
        if let Some(t) = expected {
            req = req.if_match(t);
        }
        let out = req.send().await.map_err(|e| classify(e, "Object"))?;
        Ok(S3ObjectUploaded {
            key: key.to_owned(),
            size: length,
            e_tag: out.e_tag().map(str::to_owned),
        })
    }

    /// Create an empty folder marker.
    ///
    /// # Errors
    /// Returns the classified provider error.
    pub async fn create_folder(&self, folder_key: &str) -> S3Result<()> {
        self.client
            .put_object()
            .bucket(&self.name)
            .key(folder_key)
            .content_length(0)
            .body(ByteStream::from_static(b""))
            .send()
            .await
            .map_err(|e| classify(e, "Bucket"))?;
        Ok(())
    }

    /// Server-side copy inside this bucket. Checks the source still has
    /// `expected_source` and that the destination matches
    /// `expected_destination` (`None`: must be free, unless `overwrite`).
    ///
    /// # Errors
    /// Returns [`S3Error::Precondition`] / [`S3Error::Conflict`] when a check
    /// fails, or the classified provider error.
    pub async fn copy(
        &self,
        source: &str,
        dest: &str,
        expected_source: Option<&str>,
        expected_destination: Option<&str>,
        overwrite: bool,
    ) -> S3Result<S3ObjectUploaded> {
        let src = match expected_source {
            Some(e) => self.check_etag(source, Some(e)).await?,
            None => self.head(source).await?,
        }
        .ok_or_else(|| S3Error::NotFound("Object not found".into()))?;
        if !overwrite || expected_destination.is_some() {
            self.check_etag(dest, expected_destination).await?;
        }
        let e_tag = if src.content_length > MAX_SINGLE_COPY_BYTES {
            crate::multipart::copy_large(self, source, dest, &src).await?
        } else {
            let mut req = self
                .client
                .copy_object()
                .bucket(&self.name)
                .key(dest)
                .copy_source(copy_source(&self.name, source));
            if let Some(t) = &src.e_tag {
                req = req.copy_source_if_match(t);
            }
            let out = req.send().await.map_err(|e| classify(e, "Object"))?;
            out.copy_object_result()
                .and_then(|r| r.e_tag())
                .map(str::to_owned)
        };
        Ok(S3ObjectUploaded {
            key: dest.to_owned(),
            size: src.content_length,
            e_tag,
        })
    }

    /// Delete one object after checking its ETag when given.
    ///
    /// # Errors
    /// Returns [`S3Error::Precondition`] or the classified provider error.
    pub async fn delete_checked(&self, key: &str, expected: Option<&str>) -> S3Result<()> {
        if let Some(e) = expected {
            self.check_etag(key, Some(e)).await?;
        }
        self.client
            .delete_object()
            .bucket(&self.name)
            .key(key)
            .send()
            .await
            .map_err(|e| classify(e, "Object"))?;
        Ok(())
    }

    /// Delete many objects, each checked against its expected ETag. Returns a
    /// partial result rather than failing as a whole.
    pub async fn delete_many(&self, targets: Vec<S3DeleteTarget>) -> S3DeleteResult {
        let results: Vec<(String, S3Result<()>)> = stream::iter(targets)
            .map(|t| async move {
                let r = self
                    .delete_checked(&t.key, t.expected_e_tag.as_deref())
                    .await;
                (t.key, r)
            })
            .buffered(HEAD_CONCURRENCY)
            .collect()
            .await;
        let mut out = S3DeleteResult::default();
        for (k, r) in results {
            match r {
                Ok(()) | Err(S3Error::NotFound(_)) => out.deleted.push(k),
                Err(e) => out.failed.push(failure(&k, &e)),
            }
        }
        out
    }

    /// Rename: copy to the new key, then delete the old one.
    ///
    /// # Errors
    /// Returns the copy's error, or the delete's when the copy succeeded.
    pub async fn rename(
        &self,
        from: &str,
        to: &str,
        expected: Option<&str>,
    ) -> S3Result<S3ObjectUploaded> {
        let copied = self.copy(from, to, expected, None, false).await?;
        self.delete_checked(from, None).await?;
        Ok(copied)
    }

    /// Move many objects: `(from, to, expected ETag)`. Each is a rename.
    pub async fn move_many(&self, moves: Vec<(String, String, Option<String>)>) -> S3MoveResult {
        let results: Vec<(String, S3Result<S3ObjectUploaded>)> = stream::iter(moves)
            .map(|(from, to, expected)| async move {
                let r = self.rename(&from, &to, expected.as_deref()).await;
                (from, r)
            })
            .buffered(4)
            .collect()
            .await;
        let mut out = S3MoveResult::default();
        for (k, r) in results {
            match r {
                Ok(_) => out.moved.push(k),
                Err(e) => out.failed.push(failure(&k, &e)),
            }
        }
        out
    }

    /// Replace an object's headers and metadata with a self-copy.
    ///
    /// # Errors
    /// Returns [`S3Error::Precondition`] when the object changed, or the
    /// classified provider error.
    pub async fn update_settings(
        &self,
        key: &str,
        s: &SettingsUpdate,
        expected: &str,
    ) -> S3Result<S3ObjectSettings> {
        let current = self
            .check_etag(key, Some(expected))
            .await?
            .ok_or_else(|| S3Error::NotFound("Object not found".into()))?;
        if current.content_length > MAX_SINGLE_COPY_BYTES {
            return Err(S3Error::TooLarge(
                "Settings can't be changed on objects over 5 GiB".into(),
            ));
        }
        let expires = match s.expires.as_deref().filter(|v| !v.is_empty()) {
            Some(v) => Some(
                aws_sdk_s3::primitives::DateTime::from_str(
                    v,
                    aws_sdk_s3::primitives::DateTimeFormat::DateTime,
                )
                .map_err(|_| S3Error::Invalid("Invalid Expires date".into()))?,
            ),
            None => None,
        };
        let meta: HashMap<String, String> = s.metadata.clone().into_iter().collect();
        let empty_none = |v: &Option<String>| v.clone().filter(|x| !x.is_empty());
        self.client
            .copy_object()
            .bucket(&self.name)
            .key(key)
            .copy_source(copy_source(&self.name, key))
            .copy_source_if_match(expected)
            .metadata_directive(MetadataDirective::Replace)
            .content_type(&s.content_type)
            .set_cache_control(empty_none(&s.cache_control))
            .set_content_disposition(empty_none(&s.content_disposition))
            .set_content_encoding(empty_none(&s.content_encoding))
            .set_content_language(empty_none(&s.content_language))
            .set_expires(expires)
            .set_metadata(Some(meta))
            .send()
            .await
            .map_err(|e| classify(e, "Object"))?;
        self.settings(key).await
    }
}

impl Bucket {
    /// Remove every object version, delete marker and incomplete multipart
    /// upload. Falls back to plain listing on providers without versioning.
    async fn empty(&self) -> S3Result<()> {
        use aws_sdk_s3::types::{Delete, ObjectIdentifier};
        let mut batch: Vec<ObjectIdentifier> = Vec::with_capacity(1000);
        let flush = |items: Vec<ObjectIdentifier>| async move {
            if items.is_empty() {
                return Ok(());
            }
            let delete = Delete::builder()
                .set_objects(Some(items))
                .quiet(true)
                .build()
                .map_err(|e| S3Error::Invalid(e.to_string()))?;
            let out = self
                .client
                .delete_objects()
                .bucket(&self.name)
                .delete(delete)
                .send()
                .await
                .map_err(|e| classify(e, "Bucket"))?;
            match out.errors().first() {
                Some(err) => Err(S3Error::Unavailable(format!(
                    "Couldn't delete {}: {}",
                    err.key().unwrap_or("an object"),
                    err.message().unwrap_or("storage refused")
                ))),
                None => Ok(()),
            }
        };
        let ident = |key: &str, version: Option<&str>| {
            ObjectIdentifier::builder()
                .key(key)
                .set_version_id(version.map(str::to_owned))
                .build()
                .map_err(|e| S3Error::Invalid(e.to_string()))
        };

        let versioned = self
            .client
            .list_object_versions()
            .bucket(&self.name)
            .max_keys(1)
            .send()
            .await
            .is_ok();
        if versioned {
            let (mut key_marker, mut version_marker): (Option<String>, Option<String>) =
                (None, None);
            loop {
                let page = self
                    .client
                    .list_object_versions()
                    .bucket(&self.name)
                    .set_key_marker(key_marker.clone())
                    .set_version_id_marker(version_marker.clone())
                    .send()
                    .await
                    .map_err(|e| classify(e, "Bucket"))?;
                for v in page.versions() {
                    if let Some(k) = v.key() {
                        batch.push(ident(k, v.version_id())?);
                    }
                }
                for m in page.delete_markers() {
                    if let Some(k) = m.key() {
                        batch.push(ident(k, m.version_id())?);
                    }
                }
                if batch.len() >= 1000 || !page.is_truncated().unwrap_or(false) {
                    flush(std::mem::take(&mut batch)).await?;
                }
                if !page.is_truncated().unwrap_or(false) {
                    break;
                }
                key_marker = page.next_key_marker().map(str::to_owned);
                version_marker = page.next_version_id_marker().map(str::to_owned);
            }
        }
        // Unversioned providers, and anything the version listing missed.
        let mut last_first: Option<String> = None;
        loop {
            let page = self
                .client
                .list_objects_v2()
                .bucket(&self.name)
                .max_keys(1000)
                .send()
                .await
                .map_err(|e| classify(e, "Bucket"))?;
            let keys: Vec<ObjectIdentifier> = page
                .contents()
                .iter()
                .filter_map(|o| o.key())
                .map(|k| ident(k, None))
                .collect::<S3Result<_>>()?;
            if keys.is_empty() {
                break;
            }
            let first = page
                .contents()
                .first()
                .and_then(|o| o.key())
                .map(str::to_owned);
            if first.is_some() && first == last_first {
                return Err(S3Error::Unavailable(
                    "Storage reported the objects deleted but still lists them".into(),
                ));
            }
            last_first = first;
            flush(keys).await?;
        }
        loop {
            let page = self.list_uploads("", None, None).await?;
            if page.uploads.is_empty() {
                break;
            }
            for u in page.uploads {
                self.abort_upload(&u.key, &u.upload_id).await?;
            }
        }
        Ok(())
    }
}

/// A Content-Disposition value with an RFC 5987 file name.
#[must_use]
pub fn content_disposition(kind: &str, file_name: &str) -> String {
    let ascii: String = file_name
        .chars()
        .map(|c| {
            if c.is_ascii_graphic() && c != '"' && c != '\\' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let encoded: String = url::form_urlencoded::byte_serialize(file_name.as_bytes())
        .collect::<String>()
        .replace('+', "%20");
    format!("{kind}; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")
}

/// The last path segment of a key, for download names.
#[must_use]
pub fn base_name(key: &str) -> &str {
    key.trim_end_matches('/').rsplit('/').next().unwrap_or(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn etag_comparison_ignores_quotes() {
        assert!(same_etag("\"abc\"", "abc"));
        assert!(same_etag("W/\"abc\"", "\"abc\""));
        assert!(!same_etag("abc", "abd"));
    }

    #[test]
    fn copy_source_encodes_key() {
        assert_eq!(
            copy_source("b", "a dir/ü+x.txt"),
            "b/a%20dir/%C3%BC%2Bx.txt"
        );
    }

    #[test]
    fn disposition_has_fallback_and_utf8_name() {
        let d = content_disposition("attachment", "résumé \"x\".pdf");
        assert!(d.starts_with("attachment; filename=\"r_sum_ _x_.pdf\""));
        assert!(d.contains("filename*=UTF-8''r%C3%A9sum%C3%A9%20%22x%22.pdf"));
    }

    #[test]
    fn base_name_of_keys() {
        assert_eq!(base_name("a/b/c.txt"), "c.txt");
        assert_eq!(base_name("a/b/"), "b");
        assert_eq!(base_name("c"), "c");
    }
}
