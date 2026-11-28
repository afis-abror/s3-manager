//! Opens S3 credential envelopes sealed in the browser.
//!
//! The browser fetches the instance's RSA public key, encrypts the credential
//! JSON with a fresh AES-256-GCM key (the user id as associated data), wraps
//! that key with RSA-OAEP-SHA256 and sends
//! `base64(JSON { v: 2, k, iv, ct })`. The format matches s3-viewer's
//! `credential-envelope.ts` byte for byte, so the old web code keeps working.
//!
//! This is sealing in transit and at rest, not end-to-end encryption: the
//! server holds the private key and sees the plaintext when it talks to S3.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use rand::RngCore;
use rsa::pkcs1::DecodeRsaPrivateKey;
use rsa::pkcs8::{DecodePrivateKey, EncodePrivateKey, EncodePublicKey, LineEnding};
use rsa::traits::PublicKeyParts;
use rsa::{Oaep, RsaPrivateKey, RsaPublicKey};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::fmt;
use thiserror::Error;

/// Envelope format version.
pub const ENVELOPE_VERSION: u8 = 2;
/// Smallest RSA modulus accepted.
pub const MIN_MODULUS_BITS: usize = 2048;
const GCM_IV_BYTES: usize = 12;
const GCM_TAG_BYTES: usize = 16;
const AES_KEY_BYTES: usize = 32;

/// Errors from loading the key or opening an envelope.
#[derive(Debug, Error)]
pub enum VaultError {
    /// The configured private key is not a usable RSA key.
    #[error("invalid private key: {0}")]
    Key(String),
    /// The envelope is malformed, sealed for another user, or tampered with.
    #[error("credentials could not be read")]
    Unreadable,
    /// The decrypted credentials failed validation.
    #[error("{0}")]
    Invalid(String),
}

/// S3 credentials as the browser sends them.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerCredentials {
    /// Endpoint URL, e.g. `https://s3.eu-west-1.amazonaws.com`.
    pub endpoint: String,
    /// Region name (`auto` for R2).
    pub region: String,
    /// Access key id.
    pub access_key: String,
    /// Secret access key.
    pub secret_key: String,
    /// Optional session token for temporary credentials.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_token: Option<String>,
}

impl fmt::Debug for ServerCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerCredentials")
            .field("endpoint", &self.endpoint)
            .field("region", &self.region)
            .field("access_key", &"<redacted>")
            .field("secret_key", &"<redacted>")
            .finish()
    }
}

impl ServerCredentials {
    fn validate(&self) -> Result<(), VaultError> {
        let region_ok = {
            let mut chars = self.region.chars();
            let first_ok = chars
                .next()
                .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
            first_ok
                && self.region.len() <= 64
                && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        };
        if self.endpoint.trim().is_empty() {
            return Err(VaultError::Invalid("Endpoint is required".into()));
        }
        if !region_ok {
            return Err(VaultError::Invalid("Invalid region".into()));
        }
        if self.access_key.is_empty() || self.secret_key.is_empty() {
            return Err(VaultError::Invalid(
                "Access key and secret key are required".into(),
            ));
        }
        if self.session_token.as_deref() == Some("") {
            return Err(VaultError::Invalid("Session token can't be empty".into()));
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
struct Envelope {
    v: u8,
    k: String,
    iv: String,
    ct: String,
}

/// The instance key pair.
#[derive(Clone)]
pub struct Vault {
    private: RsaPrivateKey,
    public_pem: String,
}

impl fmt::Debug for Vault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Vault")
            .field("bits", &(self.private.size() * 8))
            .finish()
    }
}

impl Vault {
    /// Load a PEM private key (PKCS#8 or PKCS#1).
    ///
    /// # Errors
    /// Returns [`VaultError::Key`] when the PEM does not parse or the key is
    /// smaller than [`MIN_MODULUS_BITS`].
    pub fn from_pem(pem: &str) -> Result<Self, VaultError> {
        let private = RsaPrivateKey::from_pkcs8_pem(pem)
            .or_else(|_| RsaPrivateKey::from_pkcs1_pem(pem))
            .map_err(|e| VaultError::Key(e.to_string()))?;
        if private.size() * 8 < MIN_MODULUS_BITS {
            return Err(VaultError::Key(format!(
                "RSA key must be at least {MIN_MODULUS_BITS} bits"
            )));
        }
        let public_pem = RsaPublicKey::from(&private)
            .to_public_key_pem(LineEnding::LF)
            .map_err(|e| VaultError::Key(e.to_string()))?;
        Ok(Self {
            private,
            public_pem,
        })
    }

    /// Generate a new 3072-bit key and return it with its PKCS#8 PEM.
    ///
    /// # Errors
    /// Returns [`VaultError::Key`] if generation or encoding fails.
    pub fn generate() -> Result<(Self, String), VaultError> {
        let mut rng = rand::thread_rng();
        let private =
            RsaPrivateKey::new(&mut rng, 3072).map_err(|e| VaultError::Key(e.to_string()))?;
        let pem = private
            .to_pkcs8_pem(LineEnding::LF)
            .map_err(|e| VaultError::Key(e.to_string()))?
            .to_string();
        Ok((Self::from_pem(&pem)?, pem))
    }

    /// SPKI PEM of the public key, served to browsers.
    #[must_use]
    pub fn public_key_pem(&self) -> &str {
        &self.public_pem
    }

    /// Open an envelope sealed for `bound_to` (the sealing user's id).
    ///
    /// # Errors
    /// Returns [`VaultError::Unreadable`] for any decoding or authentication
    /// failure, and [`VaultError::Invalid`] when the credentials are malformed.
    pub fn open(&self, blob: &str, bound_to: &str) -> Result<ServerCredentials, VaultError> {
        let raw = B64
            .decode(blob.trim())
            .map_err(|_| VaultError::Unreadable)?;
        let env: Envelope = serde_json::from_slice(&raw).map_err(|_| VaultError::Unreadable)?;
        if env.v != ENVELOPE_VERSION {
            return Err(VaultError::Unreadable);
        }
        let wrapped = B64.decode(&env.k).map_err(|_| VaultError::Unreadable)?;
        let iv = B64.decode(&env.iv).map_err(|_| VaultError::Unreadable)?;
        let sealed = B64.decode(&env.ct).map_err(|_| VaultError::Unreadable)?;
        if iv.len() != GCM_IV_BYTES || sealed.len() <= GCM_TAG_BYTES {
            return Err(VaultError::Unreadable);
        }
        let aes_key = self
            .private
            .decrypt(Oaep::new::<Sha256>(), &wrapped)
            .map_err(|_| VaultError::Unreadable)?;
        if aes_key.len() != AES_KEY_BYTES {
            return Err(VaultError::Unreadable);
        }
        let cipher = Aes256Gcm::new_from_slice(&aes_key).map_err(|_| VaultError::Unreadable)?;
        let plain = cipher
            .decrypt(
                Nonce::from_slice(&iv),
                Payload {
                    msg: &sealed,
                    aad: bound_to.as_bytes(),
                },
            )
            .map_err(|_| VaultError::Unreadable)?;
        let creds: ServerCredentials =
            serde_json::from_slice(&plain).map_err(|_| VaultError::Unreadable)?;
        creds.validate()?;
        Ok(creds)
    }

    /// Seal credentials the way the browser does. Used by tests and tooling.
    ///
    /// # Errors
    /// Returns [`VaultError::Key`] if encryption fails.
    pub fn seal(&self, creds: &ServerCredentials, bound_to: &str) -> Result<String, VaultError> {
        seal_with(&RsaPublicKey::from(&self.private), creds, bound_to)
    }
}

fn seal_with(
    public: &RsaPublicKey,
    creds: &ServerCredentials,
    bound_to: &str,
) -> Result<String, VaultError> {
    let mut rng = rand::thread_rng();
    let mut key = [0u8; AES_KEY_BYTES];
    let mut iv = [0u8; GCM_IV_BYTES];
    rng.fill_bytes(&mut key);
    rng.fill_bytes(&mut iv);
    let plain = serde_json::to_vec(creds).map_err(|e| VaultError::Key(e.to_string()))?;
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| VaultError::Key(e.to_string()))?;
    let ct = cipher
        .encrypt(
            Nonce::from_slice(&iv),
            Payload {
                msg: &plain,
                aad: bound_to.as_bytes(),
            },
        )
        .map_err(|e| VaultError::Key(e.to_string()))?;
    let wrapped = public
        .encrypt(&mut rng, Oaep::new::<Sha256>(), &key)
        .map_err(|e| VaultError::Key(e.to_string()))?;
    let env = Envelope {
        v: ENVELOPE_VERSION,
        k: B64.encode(wrapped),
        iv: B64.encode(iv),
        ct: B64.encode(ct),
    };
    let json = serde_json::to_vec(&env).map_err(|e| VaultError::Key(e.to_string()))?;
    Ok(B64.encode(json))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "tests may unwrap")]
mod tests {
    use super::*;
    use std::sync::OnceLock;

    fn vault() -> &'static Vault {
        static V: OnceLock<Vault> = OnceLock::new();
        V.get_or_init(|| {
            let mut rng = rand::thread_rng();
            let key = RsaPrivateKey::new(&mut rng, 2048).unwrap();
            Vault::from_pem(&key.to_pkcs8_pem(LineEnding::LF).unwrap()).unwrap()
        })
    }

    fn creds() -> ServerCredentials {
        ServerCredentials {
            endpoint: "https://s3.eu-west-1.amazonaws.com".into(),
            region: "eu-west-1".into(),
            access_key: "AKIA".into(),
            secret_key: "secret".into(),
            session_token: None,
        }
    }

    #[test]
    fn seal_then_open_round_trips() {
        let blob = vault().seal(&creds(), "user-1").unwrap();
        assert_eq!(vault().open(&blob, "user-1").unwrap(), creds());
    }

    #[test]
    fn open_fails_for_another_user() {
        let blob = vault().seal(&creds(), "user-1").unwrap();
        assert!(matches!(
            vault().open(&blob, "user-2"),
            Err(VaultError::Unreadable)
        ));
    }

    #[test]
    fn open_rejects_garbage_and_bad_region() {
        assert!(vault().open("not base64!", "u").is_err());
        let mut c = creds();
        c.region = "EU West".into();
        let blob = vault().seal(&c, "u").unwrap();
        assert!(matches!(
            vault().open(&blob, "u"),
            Err(VaultError::Invalid(_))
        ));
    }

    #[test]
    fn debug_redacts_secrets() {
        let s = format!("{:?}", creds());
        assert!(!s.contains("secret\""));
        assert!(s.contains("<redacted>"));
    }

    #[test]
    fn public_key_is_spki_pem() {
        assert!(vault()
            .public_key_pem()
            .starts_with("-----BEGIN PUBLIC KEY-----"));
    }
}
