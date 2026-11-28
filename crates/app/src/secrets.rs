//! Instance secrets: the JWT key, the RSA key that opens credential
//! envelopes, and the audit chain key.
//!
//! Each comes from config when set. Otherwise it is generated once into
//! `data_dir` and read back on later starts. A SHA-256 fingerprint of each is
//! recorded in the database, and startup stops when a key changes, because a
//! new RSA key makes every stored credential unreadable and a new chain key
//! breaks verification of older log rows.

use anyhow::{bail, Context, Result};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use rand::RngCore;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use storage::Store;
use vault::Vault;

/// The loaded secrets.
pub struct Secrets {
    /// JWT HMAC key.
    pub jwt: Vec<u8>,
    /// Credential envelope key.
    pub vault: Vault,
    /// Audit chain HMAC key.
    pub chain: Vec<u8>,
}

fn fingerprint(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn read_or_create(
    dir: Option<&Path>,
    name: &str,
    make: impl FnOnce() -> Result<String>,
) -> Result<String> {
    let Some(dir) = dir else {
        bail!("{name} is not configured and no data directory is set (S3M_DATA_DIR) to generate it into");
    };
    let path: PathBuf = dir.join(name);
    if path.exists() {
        return std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()));
    }
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let value = make()?;
    write_private(&path, &value)?;
    tracing::warn!(path = %path.display(), "generated a new {name}; back up the data directory");
    Ok(value)
}

#[cfg(unix)]
fn write_private(path: &Path, value: &str) -> Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("creating {}", path.display()))?;
    f.write_all(value.as_bytes())?;
    Ok(())
}

#[cfg(not(unix))]
fn write_private(path: &Path, value: &str) -> Result<()> {
    std::fs::write(path, value).with_context(|| format!("writing {}", path.display()))
}

async fn check_fingerprint(
    store: &Store,
    name: &str,
    bytes: &[u8],
    accept_new: bool,
) -> Result<()> {
    let fp = fingerprint(bytes);
    match store.secret_fingerprint(name).await? {
        Some(old) if old == fp => Ok(()),
        Some(_) if !accept_new => bail!(
            "{name} differs from the one this database was set up with. Restore the old key, or set the matching accept-new option to switch on purpose."
        ),
        _ => {
            store.record_secret_fingerprint(name, &fp).await?;
            Ok(())
        }
    }
}

fn random_b64(len: usize) -> String {
    let mut buf = vec![0u8; len];
    rand::thread_rng().fill_bytes(&mut buf);
    B64.encode(buf)
}

/// Load or create every secret and check it against the database.
///
/// # Errors
/// Fails when a secret is missing with nowhere to generate it, unreadable,
/// or differs from the recorded fingerprint.
pub async fn load(config: &domain::AppConfig, store: &Store) -> Result<Secrets> {
    let dir = config.data_dir.as_deref().map(Path::new);

    let jwt = match &config.jwt.secret {
        Some(s) if !s.is_empty() => s.clone(),
        _ => read_or_create(dir, "jwt-secret", || Ok(random_b64(48)))?,
    };
    if jwt.len() < 32 {
        bail!("the JWT secret must be at least 32 characters");
    }

    let pem = match &config.encryption.private_key {
        Some(k) if !k.trim().is_empty() => k.clone(),
        _ => read_or_create(dir, "encryption-key.pem", || {
            Vault::generate()
                .map(|(_, pem)| pem)
                .map_err(|e| anyhow::anyhow!(e.to_string()))
        })?,
    };
    let vault = Vault::from_pem(&pem).map_err(|e| anyhow::anyhow!("encryption key: {e}"))?;
    check_fingerprint(
        store,
        "encryption_key",
        vault.public_key_pem().as_bytes(),
        config.encryption.accept_new_key,
    )
    .await?;

    let chain_b64 = match &config.audit.chain_key {
        Some(k) if !k.is_empty() => k.clone(),
        _ => read_or_create(dir, "audit-chain-key", || Ok(random_b64(32)))?,
    };
    let chain = B64
        .decode(chain_b64.trim())
        .context("the audit chain key must be base64")?;
    if chain.len() < 32 {
        bail!("the audit chain key must decode to at least 32 bytes");
    }
    check_fingerprint(
        store,
        "audit_chain_key",
        &chain,
        config.audit.accept_new_chain_key,
    )
    .await?;

    Ok(Secrets {
        jwt: jwt.into_bytes(),
        vault,
        chain,
    })
}
