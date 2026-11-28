//! Streaming request bodies into S3 without buffering them in memory.

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use aws_smithy_types::byte_stream::ByteStream;
use axum::body::Body;
use axum::http::{header, HeaderMap, StatusCode};
use bytes::Bytes;
use futures_util::StreamExt;
use http_body::{Body as HttpBody, Frame, SizeHint};
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::sync::{mpsc, OwnedSemaphorePermit};

/// The declared Content-Length of an upload.
///
/// # Errors
/// Returns 411 when it is missing or not a number.
pub fn content_length(headers: &HeaderMap) -> ApiResult<i64> {
    headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<i64>().ok())
        .filter(|n| *n >= 0)
        .ok_or_else(|| {
            ApiError::coded(
                StatusCode::LENGTH_REQUIRED,
                "VALIDATION",
                "Uploads need a Content-Length",
            )
        })
}

/// Take an upload slot, or answer 503 when every slot is busy.
///
/// # Errors
/// Returns 503 when the instance is at its upload limit.
pub fn upload_slot(state: &AppState) -> ApiResult<OwnedSemaphorePermit> {
    std::sync::Arc::clone(&state.upload_slots)
        .try_acquire_owned()
        .map_err(|_| {
            ApiError::coded(
                StatusCode::SERVICE_UNAVAILABLE,
                "RATE_LIMITED",
                "Too many uploads are running. Try again in a moment.",
            )
        })
}

/// A body fed from a channel. The SDK needs a `Sync` body and axum's is not,
/// so a task forwards the request body into this one.
struct ChannelBody {
    rx: mpsc::Receiver<Result<Bytes, std::io::Error>>,
    length: u64,
}

impl HttpBody for ChannelBody {
    type Data = Bytes;
    type Error = std::io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        self.rx.poll_recv(cx).map(|o| o.map(|r| r.map(Frame::data)))
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.length)
    }
}

/// Forward `body` into a [`ByteStream`] of exactly `length` bytes. A body
/// that runs longer or shorter ends the stream with an error, so S3 never
/// stores a truncated object.
pub fn into_byte_stream(body: Body, length: i64) -> ByteStream {
    let declared = u64::try_from(length).unwrap_or(0);
    let (tx, rx) = mpsc::channel(8);
    tokio::spawn(async move {
        let mut stream = body.into_data_stream();
        let mut seen: u64 = 0;
        while let Some(chunk) = stream.next().await {
            let item = chunk.map_err(std::io::Error::other).and_then(|c| {
                seen += c.len() as u64;
                if seen > declared {
                    Err(std::io::Error::other("body is longer than Content-Length"))
                } else {
                    Ok(c)
                }
            });
            let stop = item.is_err();
            if tx.send(item).await.is_err() || stop {
                return;
            }
        }
        if seen != declared {
            let _ = tx
                .send(Err(std::io::Error::other(
                    "body is shorter than Content-Length",
                )))
                .await;
        }
    });
    ByteStream::from_body_1_x(ChannelBody {
        rx,
        length: declared,
    })
}
