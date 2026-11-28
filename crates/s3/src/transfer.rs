//! Copying an object to another bucket or another server.

use crate::error::{classify, S3Result};
use crate::objects::{same_etag, Bucket};
use crate::types::S3ObjectUploaded;
use crate::S3Error;
use futures_util::TryStreamExt;

/// Where an object goes.
#[derive(Debug)]
pub struct TransferTarget<'a> {
    /// Destination bucket client.
    pub bucket: &'a Bucket,
    /// Destination key.
    pub key: &'a str,
    /// Replace an existing object.
    pub overwrite: bool,
    /// Same server as the source, so a server-side copy works.
    pub same_server: bool,
}

/// Copy `source_key` from `source` to `target`. On the same server this is a
/// server-side copy; across servers the bytes stream through this process as
/// a multipart upload.
///
/// # Errors
/// Returns [`S3Error::Precondition`] when the source changed,
/// [`S3Error::Conflict`] when the target exists and `overwrite` is off, or
/// the classified provider error.
pub async fn transfer(
    source: &Bucket,
    source_key: &str,
    expected_source: Option<&str>,
    target: TransferTarget<'_>,
) -> S3Result<S3ObjectUploaded> {
    let head = source
        .head(source_key)
        .await?
        .ok_or_else(|| S3Error::NotFound("Object not found".into()))?;
    if let Some(want) = expected_source {
        if !head.e_tag.as_deref().is_some_and(|t| same_etag(t, want)) {
            return Err(S3Error::Precondition(
                "The object changed since you opened it".into(),
            ));
        }
    }
    if !target.overwrite {
        target.bucket.check_etag(target.key, None).await?;
    }
    if target.same_server && head.content_length <= crate::objects::MAX_SINGLE_COPY_BYTES {
        let encoded: String = url::form_urlencoded::byte_serialize(source_key.as_bytes())
            .collect::<String>()
            .replace("%2F", "/")
            .replace('+', "%20");
        let mut req = target
            .bucket
            .client()
            .copy_object()
            .bucket(target.bucket.name())
            .key(target.key)
            .copy_source(format!("{}/{encoded}", source.name()));
        if let Some(t) = &head.e_tag {
            req = req.copy_source_if_match(t);
        }
        let out = req.send().await.map_err(|e| classify(e, "Object"))?;
        return Ok(S3ObjectUploaded {
            key: target.key.to_owned(),
            size: head.content_length,
            e_tag: out
                .copy_object_result()
                .and_then(|r| r.e_tag())
                .map(str::to_owned),
        });
    }
    let (body, _) = source.get_stream(source_key).await?;
    let stream =
        tokio_util::io::ReaderStream::new(body.into_async_read()).map_err(|e| e.to_string());
    target
        .bucket
        .upload_stream(
            target.key,
            &head.content_type,
            Box::pin(stream),
            head.content_length,
        )
        .await
}
