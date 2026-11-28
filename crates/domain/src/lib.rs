//! Shared types for s3-manager: configuration, errors, users and roles,
//! servers and shares, and the pure access rules every other crate relies on.

pub mod access;
pub mod config;
pub mod error;
pub mod folder_scope;
pub mod permission;
pub mod server;
pub mod user;

pub use access::{AccessContext, BucketAccess, BucketGrant, ShareInput};
pub use config::AppConfig;
pub use error::{Error, Result};
pub use permission::{Permission, ServerAction, ServerRole};
pub use server::{Provider, ShareSubject};
pub use user::{RoleInfo, UserInfo};

/// Server version, shared by every crate in the workspace.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Current time as epoch milliseconds.
#[must_use]
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}
