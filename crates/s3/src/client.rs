//! Building S3 clients from stored credentials, and caching them per server.

use crate::endpoint::{check_endpoint, EndpointPolicy, GuardedResolver};
use crate::error::S3Result;
use aws_sdk_s3::config::{
    timeout::TimeoutConfig, BehaviorVersion, Credentials, Region, RequestChecksumCalculation,
    ResponseChecksumValidation, SharedHttpClient,
};
use aws_sdk_s3::Client;
use aws_smithy_http_client::tls::{self, rustls_provider::CryptoMode};
use domain::Provider;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use url::Url;
use vault::ServerCredentials;

/// A client for one server, plus per-region clients for AWS buckets that
/// live outside the configured region.
#[derive(Debug)]
pub struct ServerClient {
    base: Client,
    http: SharedHttpClient,
    creds: ServerCredentials,
    endpoint: Url,
    provider: Provider,
    timeout: Duration,
    regional: Mutex<HashMap<String, Client>>,
    bucket_region: Mutex<HashMap<String, String>>,
}

/// An HTTPS client whose every DNS lookup goes through the endpoint policy.
fn guarded_http(policy: EndpointPolicy) -> SharedHttpClient {
    aws_smithy_http_client::Builder::new()
        .tls_provider(tls::Provider::Rustls(CryptoMode::AwsLc))
        .build_with_resolver(GuardedResolver::new(policy))
}

fn build(
    http: &SharedHttpClient,
    creds: &ServerCredentials,
    endpoint: &Url,
    region: &str,
    provider: Provider,
    timeout: Duration,
) -> Client {
    let credentials = Credentials::new(
        &creds.access_key,
        &creds.secret_key,
        creds.session_token.clone(),
        None,
        "s3-manager",
    );
    let cfg = aws_sdk_s3::Config::builder()
        .behavior_version(BehaviorVersion::latest())
        .http_client(http.clone())
        .region(Region::new(region.to_owned()))
        .endpoint_url(endpoint.as_str().trim_end_matches('/'))
        .credentials_provider(credentials)
        .force_path_style(provider != Provider::S3)
        // Many S3-compatible providers reject the SDK's default CRC32 trailers.
        .request_checksum_calculation(RequestChecksumCalculation::WhenRequired)
        .response_checksum_validation(ResponseChecksumValidation::WhenRequired)
        .timeout_config(
            TimeoutConfig::builder()
                .connect_timeout(Duration::from_secs(10))
                .read_timeout(timeout)
                .build(),
        )
        .build();
    Client::from_conf(cfg)
}

impl ServerClient {
    /// Build a client after checking the endpoint against the policy.
    ///
    /// # Errors
    /// Returns [`S3Error::Endpoint`] when the endpoint is not allowed.
    pub async fn connect(
        creds: ServerCredentials,
        policy: EndpointPolicy,
        timeout: Duration,
    ) -> S3Result<Self> {
        let endpoint = check_endpoint(&creds.endpoint, policy).await?;
        let provider = Provider::detect(endpoint.host_str().unwrap_or_default());
        let http = guarded_http(policy);
        let base = build(&http, &creds, &endpoint, &creds.region, provider, timeout);
        Ok(Self {
            base,
            http,
            creds,
            endpoint,
            provider,
            timeout,
            regional: Mutex::new(HashMap::new()),
            bucket_region: Mutex::new(HashMap::new()),
        })
    }

    /// The detected provider.
    #[must_use]
    pub fn provider(&self) -> Provider {
        self.provider
    }

    /// The checked endpoint.
    #[must_use]
    pub fn endpoint(&self) -> &Url {
        &self.endpoint
    }

    /// The client for server-wide calls (ListBuckets, CreateBucket).
    #[must_use]
    pub fn base(&self) -> &Client {
        &self.base
    }

    /// The configured region.
    #[must_use]
    pub fn region(&self) -> &str {
        &self.creds.region
    }

    /// The client for calls inside `bucket`. On AWS a bucket can live in a
    /// region other than the configured one, so its region is looked up once.
    pub async fn for_bucket(&self, bucket: &str) -> Client {
        if self.provider != Provider::S3 {
            return self.base.clone();
        }
        let cached = self
            .bucket_region
            .lock()
            .ok()
            .and_then(|m| m.get(bucket).cloned());
        let region = match cached {
            Some(r) => r,
            None => {
                let r = self
                    .discover_region(bucket)
                    .await
                    .unwrap_or_else(|| self.creds.region.clone());
                if let Ok(mut m) = self.bucket_region.lock() {
                    m.insert(bucket.to_owned(), r.clone());
                }
                r
            }
        };
        if region == self.creds.region {
            return self.base.clone();
        }
        let Ok(mut map) = self.regional.lock() else {
            return self.base.clone();
        };
        map.entry(region.clone())
            .or_insert_with(|| {
                build(
                    &self.http,
                    &self.creds,
                    &self.endpoint,
                    &region,
                    self.provider,
                    self.timeout,
                )
            })
            .clone()
    }

    async fn discover_region(&self, bucket: &str) -> Option<String> {
        match self.base.head_bucket().bucket(bucket).send().await {
            Ok(out) => out.bucket_region().map(str::to_owned),
            Err(e) => e
                .raw_response()
                .and_then(|r| r.headers().get("x-amz-bucket-region"))
                .map(str::to_owned),
        }
    }
}

/// Clients by server id, rebuilt when the stored credentials change.
#[derive(Debug, Default)]
pub struct ClientCache {
    inner: Mutex<HashMap<String, (String, Arc<ServerClient>)>>,
}

/// Fingerprint of a sealed credential blob, used as the cache version.
#[must_use]
pub fn blob_fingerprint(blob: &str) -> String {
    hex::encode(Sha256::digest(blob.as_bytes()))
}

impl ClientCache {
    /// An empty cache.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The cached client for `server_id`, if built from the same blob.
    #[must_use]
    pub fn get(&self, server_id: &str, blob: &str) -> Option<Arc<ServerClient>> {
        let fp = blob_fingerprint(blob);
        let map = self.inner.lock().ok()?;
        map.get(server_id)
            .filter(|(v, _)| *v == fp)
            .map(|(_, c)| Arc::clone(c))
    }

    /// Store a client.
    pub fn put(&self, server_id: &str, blob: &str, client: Arc<ServerClient>) {
        if let Ok(mut map) = self.inner.lock() {
            map.insert(server_id.to_owned(), (blob_fingerprint(blob), client));
        }
    }

    /// Forget a server.
    pub fn evict(&self, server_id: &str) {
        if let Ok(mut map) = self.inner.lock() {
            map.remove(server_id);
        }
    }
}

/// Map an S3 time to RFC 3339.
pub(crate) fn iso(t: Option<&aws_sdk_s3::primitives::DateTime>) -> Option<String> {
    let t = t?;
    let secs = t.secs();
    let nanos = t.subsec_nanos();
    chrono::DateTime::from_timestamp(secs, nanos)
        .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "tests may unwrap")]
mod tests {
    use super::*;
    use crate::error::S3Error;

    /// The endpoint passed its check, then the name started pointing at a
    /// blocked address: the request must stop at DNS, not reach the socket.
    #[tokio::test]
    async fn requests_to_a_host_that_turned_private_are_refused() {
        let policy = EndpointPolicy {
            allow_private: false,
            allow_insecure: true,
        };
        let creds = ServerCredentials {
            endpoint: "http://localhost:9".into(),
            region: "us-east-1".into(),
            access_key: "k".into(),
            secret_key: "s".into(),
            session_token: None,
        };
        let endpoint = Url::parse(&creds.endpoint).unwrap();
        let http = guarded_http(policy);
        let client = ServerClient {
            base: build(
                &http,
                &creds,
                &endpoint,
                "us-east-1",
                Provider::Other,
                Duration::from_secs(5),
            ),
            http,
            creds,
            endpoint,
            provider: Provider::Other,
            timeout: Duration::from_secs(5),
            regional: Mutex::new(HashMap::new()),
            bucket_region: Mutex::new(HashMap::new()),
        };
        let got = client.list_buckets().await;
        assert!(
            matches!(&got, Err(S3Error::Endpoint(m)) if m == "Endpoint must be a public address"),
            "expected an endpoint refusal, got {got:?}"
        );
    }
}
