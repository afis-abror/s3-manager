//! Application configuration, loaded with figment from an optional
//! `config.toml` and `S3M_*` environment variables (`__` separates sections).

use serde::{Deserialize, Serialize};

/// Root application configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    /// HTTP binding.
    #[serde(default)]
    pub server: ServerConfig,
    /// PostgreSQL connection.
    pub database: DatabaseConfig,
    /// JWT signing and lifetime.
    #[serde(default)]
    pub jwt: JwtConfig,
    /// Credential envelope key.
    #[serde(default)]
    pub encryption: EncryptionConfig,
    /// Activity log.
    #[serde(default)]
    pub audit: AuditConfig,
    /// S3 client limits and endpoint policy.
    #[serde(default)]
    pub s3: S3Config,
    /// First-run account.
    #[serde(default)]
    pub bootstrap: BootstrapConfig,
    /// Directory of the exported web UI. When set, the API serves it too.
    #[serde(default)]
    pub web_dir: Option<String>,
    /// Directory where generated secrets are kept between restarts.
    #[serde(default)]
    pub data_dir: Option<String>,
}

impl AppConfig {
    /// Load from `config.toml` (if present) and `S3M_*` environment variables.
    ///
    /// # Errors
    /// Returns [`crate::Error::Config`] when a value is missing or malformed.
    pub fn load() -> crate::Result<Self> {
        use figment::providers::{Env, Format, Toml};
        figment::Figment::new()
            .merge(Toml::file("config.toml"))
            .merge(Env::prefixed("S3M_").split("__"))
            .extract()
            .map_err(|e| crate::Error::Config(e.to_string()))
    }
}

/// HTTP binding.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
    /// Interface to bind to.
    #[serde(default = "default_host")]
    pub host: String,
    /// TCP port.
    #[serde(default = "default_port")]
    pub port: u16,
    /// Reverse proxies whose `X-Real-IP` / `X-Forwarded-For` name the client
    /// for the per-IP login limit: IP addresses or CIDRs, separated by commas.
    /// Loopback is always trusted. In Kubernetes this is the pod CIDR the
    /// ingress or gateway pods run in.
    #[serde(default)]
    pub trusted_proxies: String,
}

fn default_host() -> String {
    "0.0.0.0".to_owned()
}

const fn default_port() -> u16 {
    7790
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            host: default_host(),
            port: default_port(),
            trusted_proxies: String::new(),
        }
    }
}

/// PostgreSQL connection.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatabaseConfig {
    /// `postgres://user:pass@host:port/db`.
    pub url: String,
    /// Pool size.
    #[serde(default = "default_max_connections")]
    pub max_connections: u32,
}

const fn default_max_connections() -> u32 {
    10
}

/// JWT signing and lifetime.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JwtConfig {
    /// HMAC secret. When unset, one is generated into `data_dir`.
    #[serde(default)]
    pub secret: Option<String>,
    /// Session lifetime in seconds (default 30 days).
    #[serde(default = "default_access_expiration")]
    pub access_expiration: i64,
}

const fn default_access_expiration() -> i64 {
    60 * 60 * 24 * 30
}

impl Default for JwtConfig {
    fn default() -> Self {
        Self {
            secret: None,
            access_expiration: default_access_expiration(),
        }
    }
}

/// RSA key that opens credential envelopes sealed in the browser.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EncryptionConfig {
    /// PEM private key (PKCS#8 or PKCS#1, RSA of at least 2048 bits). When
    /// unset, one is generated into `data_dir`.
    #[serde(default)]
    pub private_key: Option<String>,
    /// Boot even though the key differs from the one recorded at first start.
    /// Stored credentials sealed with the old key become unreadable.
    #[serde(default)]
    pub accept_new_key: bool,
}

/// Activity log settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditConfig {
    /// HMAC key for the hash chain, base64. Generated into `data_dir` when unset.
    #[serde(default)]
    pub chain_key: Option<String>,
    /// Boot even though the chain key changed; older rows stop verifying.
    #[serde(default)]
    pub accept_new_chain_key: bool,
    /// Default retention for new servers, in days.
    #[serde(default = "default_retention_days")]
    pub retention_days: u32,
}

const fn default_retention_days() -> u32 {
    90
}

impl Default for AuditConfig {
    fn default() -> Self {
        Self {
            chain_key: None,
            accept_new_chain_key: false,
            retention_days: default_retention_days(),
        }
    }
}

/// S3 client limits and endpoint policy.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct S3Config {
    /// Allow endpoints on private, loopback or link-local addresses (MinIO on
    /// the same host). Off by default to stop server-side request forgery.
    #[serde(default)]
    pub allow_private_endpoints: bool,
    /// Allow plain `http://` endpoints.
    #[serde(default)]
    pub allow_insecure_endpoints: bool,
    /// Largest upload the API accepts, in bytes (default 50 GiB).
    #[serde(default = "default_max_upload_bytes")]
    pub max_upload_bytes: u64,
    /// Uploads running at once across the instance.
    #[serde(default = "default_max_concurrent_uploads")]
    pub max_concurrent_uploads: usize,
    /// Most objects in one zip download.
    #[serde(default = "default_max_archive_objects")]
    pub max_archive_objects: usize,
    /// Most total bytes in one zip download (default 10 GiB).
    #[serde(default = "default_max_archive_bytes")]
    pub max_archive_bytes: u64,
    /// Largest object the text editor loads, in bytes (default 5 MiB).
    #[serde(default = "default_max_edit_bytes")]
    pub max_edit_bytes: u64,
    /// Servers one user may own.
    #[serde(default = "default_max_servers_per_user")]
    pub max_servers_per_user: u64,
    /// Timeout for one S3 request, in seconds.
    #[serde(default = "default_request_timeout_secs")]
    pub request_timeout_secs: u64,
}

const GIB: u64 = 1024 * 1024 * 1024;

const fn default_max_upload_bytes() -> u64 {
    50 * GIB
}
const fn default_max_concurrent_uploads() -> usize {
    16
}
const fn default_max_archive_objects() -> usize {
    10_000
}
const fn default_max_archive_bytes() -> u64 {
    10 * GIB
}
const fn default_max_edit_bytes() -> u64 {
    5 * 1024 * 1024
}
const fn default_max_servers_per_user() -> u64 {
    20
}
const fn default_request_timeout_secs() -> u64 {
    120
}

impl Default for S3Config {
    fn default() -> Self {
        Self {
            allow_private_endpoints: false,
            allow_insecure_endpoints: false,
            max_upload_bytes: default_max_upload_bytes(),
            max_concurrent_uploads: default_max_concurrent_uploads(),
            max_archive_objects: default_max_archive_objects(),
            max_archive_bytes: default_max_archive_bytes(),
            max_edit_bytes: default_max_edit_bytes(),
            max_servers_per_user: default_max_servers_per_user(),
            request_timeout_secs: default_request_timeout_secs(),
        }
    }
}

/// First-run account.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BootstrapConfig {
    /// Password for the `admin` user created on an empty database. Defaults to
    /// `admin`; change it after the first sign-in.
    #[serde(default)]
    pub admin_password: Option<String>,
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "tests may unwrap")]
mod tests {
    use super::*;
    use figment::providers::{Format, Toml};

    #[test]
    fn defaults_fill_missing_sections() {
        let cfg: AppConfig = figment::Figment::new()
            .merge(Toml::string("[database]\nurl = \"postgres://x\""))
            .extract()
            .unwrap();
        assert_eq!(cfg.server.port, 7790);
        assert_eq!(cfg.jwt.access_expiration, 2_592_000);
        assert!(!cfg.s3.allow_private_endpoints);
        assert_eq!(cfg.audit.retention_days, 90);
    }

    #[test]
    #[allow(
        clippy::result_large_err,
        reason = "figment::Jail fixes the closure's error type"
    )]
    fn trusted_proxies_read_from_the_environment_as_text() {
        figment::Jail::expect_with(|jail| {
            jail.set_env("S3M_DATABASE__URL", "postgres://x");
            let cfg = AppConfig::load().map_err(|e| e.to_string())?;
            assert_eq!(cfg.server.trusted_proxies, "");
            for value in ["10.0.3.11", "192.168.0.0/16, 10.96.0.0/12"] {
                jail.set_env("S3M_SERVER__TRUSTED_PROXIES", value);
                let cfg = AppConfig::load().map_err(|e| e.to_string())?;
                assert_eq!(cfg.server.trusted_proxies, value);
            }
            Ok(())
        });
    }
}
