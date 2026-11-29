//! Endpoint policy: users type the endpoint URL, and the server connects to
//! it, so a URL pointing at an internal address would let them probe the
//! network (SSRF). Ported from s3-viewer's `lib/utils/endpoint.ts`.
//!
//! The host is checked when credentials are saved or a client is built, and
//! again on every connection: S3 clients resolve names through
//! [`GuardedResolver`], so a host that later re-resolves to a blocked address
//! is refused before a socket opens.

use crate::error::{S3Error, S3Result};
use aws_smithy_runtime_api::client::dns::{DnsFuture, ResolveDns, ResolveDnsError};
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;
use url::Url;

const RESOLVE_TIMEOUT: Duration = Duration::from_secs(3);

/// What endpoints the instance accepts.
#[derive(Debug, Clone, Copy, Default)]
pub struct EndpointPolicy {
    /// Allow private, loopback and link-local addresses (metadata services
    /// stay blocked).
    pub allow_private: bool,
    /// Allow plain `http://`.
    pub allow_insecure: bool,
}

fn v4_in(ip: Ipv4Addr, base: [u8; 4], bits: u32) -> bool {
    let mask = if bits == 0 {
        0
    } else {
        u32::MAX << (32 - bits)
    };
    (u32::from(ip) & mask) == (u32::from(Ipv4Addr::from(base)) & mask)
}

fn is_metadata_v4(ip: Ipv4Addr) -> bool {
    v4_in(ip, [169, 254, 0, 0], 16)
        || ip == Ipv4Addr::new(168, 63, 129, 16)
        || ip == Ipv4Addr::new(100, 100, 100, 200)
}

fn is_non_public_v4(ip: Ipv4Addr) -> bool {
    const BLOCKS: [([u8; 4], u32); 16] = [
        ([0, 0, 0, 0], 8),
        ([10, 0, 0, 0], 8),
        ([100, 64, 0, 0], 10),
        ([127, 0, 0, 0], 8),
        ([169, 254, 0, 0], 16),
        ([168, 63, 129, 16], 32),
        ([172, 16, 0, 0], 12),
        ([192, 0, 0, 0], 24),
        ([192, 0, 2, 0], 24),
        ([192, 88, 99, 0], 24),
        ([192, 168, 0, 0], 16),
        ([198, 18, 0, 0], 15),
        ([198, 51, 100, 0], 24),
        ([203, 0, 113, 0], 24),
        ([224, 0, 0, 0], 4),
        ([240, 0, 0, 0], 4),
    ];
    BLOCKS.iter().any(|(b, bits)| v4_in(ip, *b, *bits))
}

/// The IPv4 address an IPv6 form reaches through mapping, NAT64 or 6to4.
fn v4_behind(ip: Ipv6Addr) -> Option<Ipv4Addr> {
    let s = ip.segments();
    let tail = |hi: u16, lo: u16| {
        let [a, b] = hi.to_be_bytes();
        let [c, d] = lo.to_be_bytes();
        Ipv4Addr::new(a, b, c, d)
    };
    if s[..5].iter().all(|x| *x == 0) && (s[5] == 0xffff || s[5] == 0) && !(s[5] == 0 && s[6] == 0)
    {
        return Some(tail(s[6], s[7]));
    }
    if s[0] == 0x0064 && s[1] == 0xff9b {
        return Some(tail(s[6], s[7]));
    }
    if s[0] == 0x2002 {
        return Some(tail(s[1], s[2]));
    }
    None
}

fn is_metadata_v6(ip: Ipv6Addr) -> bool {
    ip == Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254)
        || v4_behind(ip).is_some_and(is_metadata_v4)
}

fn is_non_public_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    let first = s[0];
    ip.is_unspecified()
        || ip.is_loopback()
        || (first & 0xfe00) == 0xfc00
        || (first & 0xffc0) == 0xfe80
        || (first & 0xffc0) == 0xfec0
        || (first & 0xff00) == 0xff00
        || (first == 0x2001 && s[1] == 0x0db8)
        || (first == 0x2001 && s[1] == 0)
        || (first == 0x0100 && s[1..4].iter().all(|x| *x == 0))
        || (s[..4].iter().all(|x| *x == 0) && s[4] == 0xffff && s[5] == 0)
        || v4_behind(ip).is_some_and(is_non_public_v4)
}

/// Whether an address hands out cloud credentials (always blocked).
#[must_use]
pub fn is_metadata(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_metadata_v4(v4),
        IpAddr::V6(v6) => is_metadata_v6(v6),
    }
}

/// Whether an address is not on the public internet.
#[must_use]
pub fn is_non_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_non_public_v4(v4),
        IpAddr::V6(v6) => is_non_public_v6(v6),
    }
}

/// Parse an endpoint URL. A bare host gets `https://`.
///
/// # Errors
/// Returns [`S3Error::Endpoint`] for anything that is not a plain http(s)
/// origin, or plain http when the policy forbids it.
pub fn parse_endpoint(raw: &str, policy: EndpointPolicy) -> S3Result<Url> {
    let trimmed = raw.trim();
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_owned()
    } else {
        format!("https://{trimmed}")
    };
    let url =
        Url::parse(&with_scheme).map_err(|_| S3Error::Endpoint("Invalid endpoint URL".into()))?;
    let scheme_ok = url.scheme() == "https" || (url.scheme() == "http" && policy.allow_insecure);
    if !scheme_ok {
        return Err(S3Error::Endpoint(if url.scheme() == "http" {
            "Endpoint must use https".into()
        } else {
            "Endpoint must be an http(s) URL".into()
        }));
    }
    if url.host_str().is_none_or(str::is_empty)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.path() != "/"
    {
        return Err(S3Error::Endpoint(
            "Endpoint must be a bare origin like https://host[:port]".into(),
        ));
    }
    Ok(url)
}

/// Why a lookup was refused. The HTTP client reports it as the source of a
/// dispatch failure, and [`crate::error`] turns it back into
/// [`S3Error::Endpoint`].
#[derive(Debug)]
pub(crate) struct Refused(pub(crate) String);

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

impl From<Refused> for S3Error {
    fn from(r: Refused) -> Self {
        S3Error::Endpoint(r.0)
    }
}

/// Resolve `host` and return its addresses if every one is allowed. One
/// blocked address refuses them all, so the connector cannot fall back to it.
async fn resolve_allowed(
    host: &str,
    port: u16,
    policy: EndpointPolicy,
) -> Result<Vec<IpAddr>, Refused> {
    let addrs: Vec<IpAddr> = if let Ok(ip) = host.parse::<IpAddr>() {
        vec![ip]
    } else {
        let lookup = tokio::net::lookup_host((host, port));
        tokio::time::timeout(RESOLVE_TIMEOUT, lookup)
            .await
            .map_err(|_| Refused("Endpoint host did not resolve in time".into()))?
            .map_err(|_| Refused("Endpoint host does not resolve".into()))?
            .map(|a| a.ip())
            .collect()
    };
    if addrs.is_empty() {
        return Err(Refused("Endpoint host does not resolve".into()));
    }
    if addrs
        .iter()
        .any(|ip| is_metadata(*ip) || (!policy.allow_private && is_non_public(*ip)))
    {
        return Err(Refused("Endpoint must be a public address".into()));
    }
    Ok(addrs)
}

/// Parse the endpoint and check every address it resolves to.
///
/// # Errors
/// Returns [`S3Error::Endpoint`] when the URL is not allowed or the host does
/// not resolve, or resolves to a blocked address.
pub async fn check_endpoint(raw: &str, policy: EndpointPolicy) -> S3Result<Url> {
    let url = parse_endpoint(raw, policy)?;
    let host = url
        .host_str()
        .unwrap_or_default()
        .trim_matches(['[', ']'])
        .to_owned();
    let port = url.port_or_known_default().unwrap_or(443);
    resolve_allowed(&host, port, policy).await?;
    Ok(url)
}

/// The DNS resolver for S3 connections. It applies the endpoint policy to
/// every lookup, including the per-bucket hosts of virtual-hosted AWS
/// requests. Endpoints written as IP literals skip DNS and were checked by
/// [`check_endpoint`] when the client was built.
#[derive(Debug, Clone, Copy)]
pub struct GuardedResolver {
    policy: EndpointPolicy,
}

impl GuardedResolver {
    /// A resolver enforcing `policy`.
    #[must_use]
    pub const fn new(policy: EndpointPolicy) -> Self {
        Self { policy }
    }
}

impl ResolveDns for GuardedResolver {
    fn resolve_dns<'a>(&'a self, name: &'a str) -> DnsFuture<'a> {
        let policy = self.policy;
        DnsFuture::new(async move {
            // The port only matters to getaddrinfo's service lookup; the
            // connector adds the real one.
            resolve_allowed(name, 0, policy)
                .await
                .map_err(ResolveDnsError::new)
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "tests may unwrap")]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn classifies_addresses() {
        for s in [
            "10.1.2.3",
            "127.0.0.1",
            "192.168.1.1",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:10.0.0.1",
            "64:ff9b::a00:1",
        ] {
            assert!(is_non_public(ip(s)), "{s}");
        }
        for s in ["8.8.8.8", "1.1.1.1", "2606:4700::1111"] {
            assert!(!is_non_public(ip(s)), "{s}");
        }
        assert!(is_metadata(ip("169.254.169.254")));
        assert!(is_metadata(ip("::ffff:169.254.169.254")));
        assert!(is_metadata(ip("fd00:ec2::254")));
        assert!(!is_metadata(ip("10.0.0.1")));
    }

    #[test]
    fn parses_endpoints() {
        let p = EndpointPolicy::default();
        assert_eq!(
            parse_endpoint("s3.example.com", p).unwrap().as_str(),
            "https://s3.example.com/"
        );
        assert!(parse_endpoint("http://s3.example.com", p).is_err());
        assert!(parse_endpoint(
            "http://s3.example.com",
            EndpointPolicy {
                allow_insecure: true,
                ..p
            }
        )
        .is_ok());
        assert!(parse_endpoint("https://u:p@s3.example.com", p).is_err());
        assert!(parse_endpoint("https://s3.example.com/path", p).is_err());
        assert!(parse_endpoint("ftp://x", p).is_err());
    }

    #[tokio::test]
    async fn blocks_private_unless_allowed() {
        let p = EndpointPolicy {
            allow_insecure: true,
            allow_private: false,
        };
        assert!(check_endpoint("http://127.0.0.1:9000", p).await.is_err());
        let open = EndpointPolicy {
            allow_private: true,
            ..p
        };
        assert!(check_endpoint("http://127.0.0.1:9000", open).await.is_ok());
        assert!(check_endpoint("http://169.254.169.254", open)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn resolver_refuses_blocked_names() {
        let closed = GuardedResolver::new(EndpointPolicy::default());
        let err = closed.resolve_dns("localhost").await.unwrap_err();
        let refused = std::error::Error::source(&err)
            .and_then(|e| e.downcast_ref::<Refused>())
            .unwrap();
        assert_eq!(refused.0, "Endpoint must be a public address");

        let open = GuardedResolver::new(EndpointPolicy {
            allow_private: true,
            allow_insecure: false,
        });
        let addrs = open.resolve_dns("localhost").await.unwrap();
        assert!(addrs.iter().all(|ip| ip.is_loopback()));
    }
}
