//! Shared state handed to every handler.

use audit::AuditLog;
use domain::config::S3Config;
use governor::clock::DefaultClock;
use governor::state::keyed::DefaultKeyedStateStore;
use governor::{Quota, RateLimiter};
use s3::{ClientCache, EndpointPolicy};
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;
use storage::Store;
use tokio::sync::Semaphore;
use vault::Vault;

type KeyedLimiter = RateLimiter<String, DefaultKeyedStateStore<String>, DefaultClock>;

/// Everything a handler needs.
#[derive(Clone)]
pub struct AppState {
    /// Database.
    pub store: Store,
    /// Credential envelope key.
    pub vault: Arc<Vault>,
    /// Activity log writer.
    pub audit: AuditLog,
    /// S3 clients per server.
    pub clients: Arc<ClientCache>,
    /// JWT HMAC secret.
    pub jwt_secret: Arc<Vec<u8>>,
    /// Session lifetime in seconds.
    pub session_ttl_secs: i64,
    /// S3 limits.
    pub s3: Arc<S3Config>,
    /// Default log retention for new servers.
    pub audit_retention_days: u32,
    /// Uploads in flight across the instance.
    pub upload_slots: Arc<Semaphore>,
    /// Sign-in attempts per client address and per username.
    pub login_limiter: Arc<KeyedLimiter>,
    /// Proxies whose headers name the client for the login limit.
    pub trusted_proxies: Arc<crate::TrustedProxies>,
    /// Exported web UI to serve, if any.
    pub web_dir: Option<Arc<String>>,
}

impl std::fmt::Debug for AppState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppState").finish_non_exhaustive()
    }
}

/// Sign-in attempts allowed per key per minute.
const LOGIN_PER_MINUTE: u32 = 10;

impl AppState {
    /// Build the state.
    #[must_use]
    pub fn new(
        store: Store,
        vault: Vault,
        audit: AuditLog,
        jwt_secret: Vec<u8>,
        session_ttl_secs: i64,
        s3: S3Config,
        audit_retention_days: u32,
    ) -> Self {
        let per_minute = NonZeroU32::new(LOGIN_PER_MINUTE).unwrap_or(NonZeroU32::MIN);
        Self {
            store,
            vault: Arc::new(vault),
            audit,
            clients: Arc::new(ClientCache::new()),
            jwt_secret: Arc::new(jwt_secret),
            session_ttl_secs,
            upload_slots: Arc::new(Semaphore::new(s3.max_concurrent_uploads.max(1))),
            s3: Arc::new(s3),
            audit_retention_days,
            login_limiter: Arc::new(RateLimiter::keyed(Quota::per_minute(per_minute))),
            trusted_proxies: Arc::default(),
            web_dir: None,
        }
    }

    /// Believe the client address headers set by these proxies.
    #[must_use]
    pub fn with_trusted_proxies(mut self, proxies: crate::TrustedProxies) -> Self {
        self.trusted_proxies = Arc::new(proxies);
        self
    }

    /// Serve the exported UI from `dir`.
    #[must_use]
    pub fn with_web_dir(mut self, dir: Option<String>) -> Self {
        self.web_dir = dir.map(Arc::new);
        self
    }

    /// The endpoint policy from config.
    #[must_use]
    pub fn endpoint_policy(&self) -> EndpointPolicy {
        EndpointPolicy {
            allow_private: self.s3.allow_private_endpoints,
            allow_insecure: self.s3.allow_insecure_endpoints,
        }
    }

    /// Timeout for one S3 request.
    #[must_use]
    pub fn s3_timeout(&self) -> Duration {
        Duration::from_secs(self.s3.request_timeout_secs.max(5))
    }
}
