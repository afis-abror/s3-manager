//! S3 access for s3-manager: endpoint policy, client cache, object and
//! multipart operations, zip streaming and cross-server transfers.

pub mod archive;
pub mod client;
pub mod endpoint;
pub mod error;
pub mod multipart;
pub mod objects;
pub mod transfer;
pub mod types;

pub use client::{ClientCache, ServerClient};
pub use endpoint::EndpointPolicy;
pub use error::{S3Error, S3Result};
pub use objects::Bucket;
