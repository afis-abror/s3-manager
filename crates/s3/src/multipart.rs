//! Multipart uploads: browser-driven (create, parts, complete), server-driven
//! streaming for transfers, and multipart copy for objects over 5 GiB.

use crate::error::{classify, S3Error, S3Result};
use crate::objects::Bucket;
use crate::types::{
    MultipartUploadInfo, MultipartUploadPage, PartInfo, S3ObjectSettings, S3ObjectUploaded,
};
use aws_sdk_s3::primitives::ByteStream;
use aws_sdk_s3::types::{CompletedMultipartUpload, CompletedPart};
use bytes::{Bytes, BytesMut};
use futures_util::{Stream, StreamExt};
use serde::Serialize;

const MIB: i64 = 1024 * 1024;
/// Most parts S3 allows in one upload.
pub const MAX_PARTS: i64 = 10_000;
/// Smallest part (except the last) S3 accepts.
pub const MIN_PART_BYTES: i64 = 5 * MIB;
/// Largest part S3 accepts.
pub const MAX_PART_BYTES: i64 = 5 * 1024 * MIB;
const DEFAULT_PART_BYTES: i64 = 16 * MIB;
const COPY_PART_BYTES: i64 = 512 * MIB;

/// The part size for an upload of `total` bytes: 16 MiB, or more when needed
/// to stay within 10,000 parts, rounded up to a whole MiB.
#[must_use]
pub fn planned_part_size(total: i64) -> i64 {
    let needed = (total + MAX_PARTS - 1) / MAX_PARTS;
    let rounded = (needed + MIB - 1) / MIB * MIB;
    rounded.clamp(DEFAULT_PART_BYTES, MAX_PART_BYTES)
}

/// Answer to a create call.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MultipartCreated {
    /// Key.
    pub key: String,
    /// Provider upload id.
    pub upload_id: String,
    /// Bytes per part (the last one may be smaller).
    pub part_size: i64,
    /// Number of parts.
    pub part_count: i64,
}

/// Result of a bulk abort.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AbortResult {
    /// Uploads aborted or already gone.
    pub aborted: Vec<UploadRef>,
    /// Uploads that could not be aborted.
    pub failed: Vec<UploadFailure>,
}

/// An upload reference.
#[derive(Debug, Clone, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadRef {
    /// Key.
    pub key: String,
    /// Upload id.
    pub upload_id: String,
}

/// An upload that failed to abort.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadFailure {
    /// Key.
    pub key: String,
    /// Upload id.
    pub upload_id: String,
    /// Why.
    pub message: String,
}

impl Bucket {
    /// Start an upload of `total_bytes`. `expected` is checked now and again
    /// on completion.
    ///
    /// # Errors
    /// Returns [`S3Error::Precondition`] / [`S3Error::Conflict`] when the
    /// destination check fails, or the classified provider error.
    pub async fn create_upload(
        &self,
        key: &str,
        content_type: &str,
        total_bytes: i64,
        expected: Option<&str>,
        overwrite: bool,
    ) -> S3Result<MultipartCreated> {
        if !overwrite || expected.is_some() {
            self.check_etag(key, expected).await?;
        }
        let out = self
            .client()
            .create_multipart_upload()
            .bucket(self.name())
            .key(key)
            .content_type(content_type)
            .send()
            .await
            .map_err(|e| classify(e, "Bucket"))?;
        let upload_id = out
            .upload_id()
            .ok_or_else(|| S3Error::Unavailable("Storage returned no upload id".into()))?
            .to_owned();
        let part_size = planned_part_size(total_bytes);
        Ok(MultipartCreated {
            key: key.to_owned(),
            upload_id,
            part_size,
            part_count: (total_bytes + part_size - 1) / part_size,
        })
    }

    /// Upload one part.
    ///
    /// # Errors
    /// Returns the classified provider error.
    pub async fn upload_part(
        &self,
        key: &str,
        upload_id: &str,
        part_number: i32,
        body: ByteStream,
        length: i64,
    ) -> S3Result<PartInfo> {
        let out = self
            .client()
            .upload_part()
            .bucket(self.name())
            .key(key)
            .upload_id(upload_id)
            .part_number(part_number)
            .content_length(length)
            .body(body)
            .send()
            .await
            .map_err(|e| classify(e, "Upload"))?;
        Ok(PartInfo {
            part_number,
            e_tag: out.e_tag().unwrap_or_default().to_owned(),
            size: Some(length),
        })
    }

    /// Parts already uploaded, for resuming.
    ///
    /// # Errors
    /// Returns the classified provider error.
    pub async fn list_parts(&self, key: &str, upload_id: &str) -> S3Result<Vec<PartInfo>> {
        let mut parts = Vec::new();
        let mut marker: Option<String> = None;
        loop {
            let out = self
                .client()
                .list_parts()
                .bucket(self.name())
                .key(key)
                .upload_id(upload_id)
                .set_part_number_marker(marker.clone())
                .send()
                .await
                .map_err(|e| classify(e, "Upload"))?;
            parts.extend(out.parts().iter().filter_map(|p| {
                Some(PartInfo {
                    part_number: p.part_number()?,
                    e_tag: p.e_tag()?.to_owned(),
                    size: p.size(),
                })
            }));
            match out.next_part_number_marker() {
                Some(m) if out.is_truncated().unwrap_or(false) && Some(m) != marker.as_deref() => {
                    marker = Some(m.to_owned());
                }
                _ => break,
            }
        }
        Ok(parts)
    }

    /// Finish an upload. The destination is checked again so a concurrent
    /// writer is not silently overwritten.
    ///
    /// # Errors
    /// Returns [`S3Error::Precondition`] / [`S3Error::Conflict`] or the
    /// classified provider error.
    pub async fn complete_upload(
        &self,
        key: &str,
        upload_id: &str,
        parts: &[PartInfo],
        expected: Option<&str>,
        overwrite: bool,
    ) -> S3Result<S3ObjectUploaded> {
        if !overwrite || expected.is_some() {
            self.check_etag(key, expected).await?;
        }
        let completed = CompletedMultipartUpload::builder()
            .set_parts(Some(
                parts
                    .iter()
                    .map(|p| {
                        CompletedPart::builder()
                            .part_number(p.part_number)
                            .e_tag(&p.e_tag)
                            .build()
                    })
                    .collect(),
            ))
            .build();
        let out = self
            .client()
            .complete_multipart_upload()
            .bucket(self.name())
            .key(key)
            .upload_id(upload_id)
            .multipart_upload(completed)
            .send()
            .await
            .map_err(|e| classify(e, "Upload"))?;
        let size = self.head(key).await?.map_or(0, |h| h.content_length);
        Ok(S3ObjectUploaded {
            key: key.to_owned(),
            size,
            e_tag: out.e_tag().map(str::to_owned),
        })
    }

    /// Abort one upload. A missing upload counts as aborted.
    ///
    /// # Errors
    /// Returns the classified provider error.
    pub async fn abort_upload(&self, key: &str, upload_id: &str) -> S3Result<()> {
        match self
            .client()
            .abort_multipart_upload()
            .bucket(self.name())
            .key(key)
            .upload_id(upload_id)
            .send()
            .await
        {
            Ok(_) => Ok(()),
            Err(e) => match classify(e, "Upload") {
                S3Error::NotFound(_) => Ok(()),
                other => Err(other),
            },
        }
    }

    /// Abort many uploads.
    pub async fn abort_many(&self, uploads: Vec<UploadRef>) -> AbortResult {
        let mut out = AbortResult::default();
        for u in uploads {
            match self.abort_upload(&u.key, &u.upload_id).await {
                Ok(()) => out.aborted.push(u),
                Err(e) => out.failed.push(UploadFailure {
                    key: u.key,
                    upload_id: u.upload_id,
                    message: e.to_string(),
                }),
            }
        }
        out
    }

    /// Incomplete uploads under `prefix`.
    ///
    /// # Errors
    /// Returns the classified provider error.
    pub async fn list_uploads(
        &self,
        prefix: &str,
        key_marker: Option<String>,
        upload_id_marker: Option<String>,
    ) -> S3Result<MultipartUploadPage> {
        let out = self
            .client()
            .list_multipart_uploads()
            .bucket(self.name())
            .prefix(prefix)
            .set_key_marker(key_marker)
            .set_upload_id_marker(upload_id_marker)
            .max_uploads(1000)
            .send()
            .await
            .map_err(|e| classify(e, "Bucket"))?;
        let uploads = out
            .uploads()
            .iter()
            .filter_map(|u| {
                Some(MultipartUploadInfo {
                    key: u.key()?.to_owned(),
                    upload_id: u.upload_id()?.to_owned(),
                    initiated: crate::client::iso(u.initiated()),
                })
            })
            .collect();
        let truncated = out.is_truncated().unwrap_or(false);
        Ok(MultipartUploadPage {
            uploads,
            next_key_marker: truncated
                .then(|| out.next_key_marker().map(str::to_owned))
                .flatten(),
            next_upload_id_marker: truncated
                .then(|| out.next_upload_id_marker().map(str::to_owned))
                .flatten(),
        })
    }

    /// Upload a stream of unknown length as a multipart upload, buffering one
    /// part at a time. Aborts the upload on any error.
    ///
    /// # Errors
    /// Returns the classified provider error, or [`S3Error::Unavailable`] when
    /// the source stream fails.
    pub async fn upload_stream<S, E>(
        &self,
        key: &str,
        content_type: &str,
        mut body: S,
        size_hint: i64,
    ) -> S3Result<S3ObjectUploaded>
    where
        S: Stream<Item = Result<Bytes, E>> + Unpin + Send,
        E: std::fmt::Display,
    {
        let part_size = usize::try_from(planned_part_size(size_hint.max(1))).unwrap_or(16 << 20);
        let created = self
            .client()
            .create_multipart_upload()
            .bucket(self.name())
            .key(key)
            .content_type(content_type)
            .send()
            .await
            .map_err(|e| classify(e, "Bucket"))?;
        let upload_id = created
            .upload_id()
            .ok_or_else(|| S3Error::Unavailable("Storage returned no upload id".into()))?
            .to_owned();
        let result: S3Result<Vec<PartInfo>> = async {
            let mut parts = Vec::new();
            let mut buf = BytesMut::with_capacity(part_size);
            let mut number = 1;
            loop {
                let chunk = body.next().await;
                let done = chunk.is_none();
                if let Some(c) = chunk {
                    buf.extend_from_slice(
                        &c.map_err(|e| S3Error::Unavailable(format!("source read failed: {e}")))?,
                    );
                }
                while buf.len() >= part_size || (done && !buf.is_empty()) {
                    let take = buf.len().min(part_size);
                    let data = buf.split_to(take).freeze();
                    let len = i64::try_from(data.len()).unwrap_or(i64::MAX);
                    parts.push(
                        self.upload_part(key, &upload_id, number, ByteStream::from(data), len)
                            .await?,
                    );
                    number += 1;
                }
                if done {
                    break;
                }
            }
            if parts.is_empty() {
                parts.push(
                    self.upload_part(key, &upload_id, 1, ByteStream::from_static(b""), 0)
                        .await?,
                );
            }
            Ok(parts)
        }
        .await;
        match result {
            Ok(parts) => match self
                .complete_upload(key, &upload_id, &parts, None, true)
                .await
            {
                Ok(done) => Ok(done),
                Err(e) => {
                    let _ = self.abort_upload(key, &upload_id).await;
                    Err(e)
                }
            },
            Err(e) => {
                let _ = self.abort_upload(key, &upload_id).await;
                Err(e)
            }
        }
    }
}

/// Copy an object over 5 GiB with UploadPartCopy. Returns the new ETag.
pub(crate) async fn copy_large(
    b: &Bucket,
    source: &str,
    dest: &str,
    src: &S3ObjectSettings,
) -> S3Result<Option<String>> {
    let created = b
        .client()
        .create_multipart_upload()
        .bucket(b.name())
        .key(dest)
        .content_type(&src.content_type)
        .set_cache_control(src.cache_control.clone())
        .set_content_disposition(src.content_disposition.clone())
        .set_content_encoding(src.content_encoding.clone())
        .set_metadata(Some(src.metadata.clone().into_iter().collect()))
        .send()
        .await
        .map_err(|e| classify(e, "Bucket"))?;
    let upload_id = created
        .upload_id()
        .ok_or_else(|| S3Error::Unavailable("Storage returned no upload id".into()))?
        .to_owned();
    let source_header = format!(
        "{}/{}",
        b.name(),
        url::form_urlencoded::byte_serialize(source.as_bytes())
            .collect::<String>()
            .replace("%2F", "/")
            .replace('+', "%20")
    );
    let total = src.content_length;
    let part = COPY_PART_BYTES.max((total + MAX_PARTS - 1) / MAX_PARTS);
    let mut parts = Vec::new();
    let mut start = 0;
    let mut number = 1;
    let result: S3Result<()> = async {
        while start < total {
            let end = (start + part).min(total) - 1;
            let mut req = b
                .client()
                .upload_part_copy()
                .bucket(b.name())
                .key(dest)
                .upload_id(&upload_id)
                .part_number(number)
                .copy_source(&source_header)
                .copy_source_range(format!("bytes={start}-{end}"));
            if let Some(t) = &src.e_tag {
                req = req.copy_source_if_match(t);
            }
            let out = req.send().await.map_err(|e| classify(e, "Object"))?;
            let e_tag = out
                .copy_part_result()
                .and_then(|r| r.e_tag())
                .unwrap_or_default()
                .to_owned();
            parts.push(PartInfo {
                part_number: number,
                e_tag,
                size: None,
            });
            start = end + 1;
            number += 1;
        }
        Ok(())
    }
    .await;
    if let Err(e) = result {
        let _ = b.abort_upload(dest, &upload_id).await;
        return Err(e);
    }
    let done = b
        .complete_upload(dest, &upload_id, &parts, None, true)
        .await?;
    Ok(done.e_tag)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_size_stays_within_limits() {
        assert_eq!(planned_part_size(1), DEFAULT_PART_BYTES);
        assert_eq!(planned_part_size(100 * MIB), DEFAULT_PART_BYTES);
        let huge = 1024 * 1024 * MIB; // 1 TiB
        let p = planned_part_size(huge);
        assert!(p % MIB == 0 && (huge + p - 1) / p <= MAX_PARTS);
        assert_eq!(planned_part_size(i64::MAX / 2), MAX_PART_BYTES);
    }
}
