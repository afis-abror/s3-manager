//! The address a request came from, the identity of the per-IP login limit.
//!
//! Behind a reverse proxy the TCP peer is the proxy, never the browser, so the
//! proxy's headers are the only place the client address appears. They are
//! believed only when the peer is loopback or inside a configured proxy range
//! (`S3M_SERVER__TRUSTED_PROXIES`); see "Client IP behind a proxy" in
//! `AGENTS.md` for why this is not a forgery hole.

use std::net::{IpAddr, SocketAddr};

use axum::http::HeaderMap;
use ipnet::IpNet;
use thiserror::Error;

/// A `trusted_proxies` entry that is neither an IP address nor a CIDR.
#[derive(Debug, Error)]
#[error("invalid trusted proxy {entry:?}: expected an IP address or a CIDR such as 10.0.0.0/8")]
pub struct InvalidProxy {
    entry: String,
}

/// Peers whose `X-Real-IP` and `X-Forwarded-For` are believed. Loopback is
/// always trusted, so the default (empty) list trusts only a local proxy.
#[derive(Debug, Clone, Default)]
pub struct TrustedProxies {
    nets: Vec<IpNet>,
}

impl TrustedProxies {
    /// Parse a list of IP addresses and CIDRs separated by commas or spaces.
    ///
    /// # Errors
    ///
    /// Returns [`InvalidProxy`] for the first entry that does not parse.
    pub fn parse(list: &str) -> Result<Self, InvalidProxy> {
        let nets = list
            .split([',', ' ', '\n', '\t'])
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
            .map(|entry| {
                entry
                    .parse::<IpNet>()
                    .or_else(|_| entry.parse::<IpAddr>().map(IpNet::from))
                    .map(|net| net.trunc())
                    .map_err(|_| InvalidProxy {
                        entry: entry.to_owned(),
                    })
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { nets })
    }

    /// The configured ranges, for the startup log.
    #[must_use]
    pub fn nets(&self) -> &[IpNet] {
        &self.nets
    }

    fn trusts(&self, ip: IpAddr) -> bool {
        ip.is_loopback() || self.nets.iter().any(|net| net.contains(&ip))
    }

    /// The client address of a request that arrived from `peer`.
    ///
    /// An untrusted peer is the client. A trusted one is a proxy: its
    /// `X-Real-IP` wins, then the right-most `X-Forwarded-For` hop that is not
    /// itself a trusted proxy (the left-most hops are whatever the client
    /// sent). Without a usable header the peer is returned.
    #[must_use]
    pub fn client_ip(&self, headers: &HeaderMap, peer: Option<SocketAddr>) -> Option<IpAddr> {
        let peer = peer?.ip().to_canonical();
        if !self.trusts(peer) {
            return Some(peer);
        }
        if let Some(ip) = header_ip(headers.get("x-real-ip")) {
            return Some(ip);
        }
        let hops: Vec<&str> = headers
            .get_all("x-forwarded-for")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .collect();
        for hop in hops.into_iter().rev() {
            // A malformed hop means the chain cannot be followed further.
            let Ok(ip) = hop.trim().parse::<IpAddr>().map(|ip| ip.to_canonical()) else {
                break;
            };
            if !self.trusts(ip) {
                return Some(ip);
            }
        }
        Some(peer)
    }
}

fn header_ip(value: Option<&axum::http::HeaderValue>) -> Option<IpAddr> {
    value?
        .to_str()
        .ok()?
        .trim()
        .parse::<IpAddr>()
        .ok()
        .map(|ip| ip.to_canonical())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "tests may unwrap")]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (name, value) in pairs {
            h.append(*name, value.parse().unwrap());
        }
        h
    }

    fn peer(addr: &str) -> Option<SocketAddr> {
        Some(addr.parse().unwrap())
    }

    fn ip(addr: &str) -> Option<IpAddr> {
        Some(addr.parse().unwrap())
    }

    #[test]
    fn a_direct_client_cannot_forge_its_address() {
        let trusted = TrustedProxies::parse("192.168.0.0/16").unwrap();
        let h = headers(&[
            ("x-real-ip", "198.51.100.4"),
            ("x-forwarded-for", "198.51.100.5"),
        ]);
        assert_eq!(
            trusted.client_ip(&h, peer("203.0.113.9:4000")),
            ip("203.0.113.9")
        );
    }

    #[test]
    fn a_proxy_in_a_trusted_range_names_the_client() {
        let trusted = TrustedProxies::parse("192.168.0.0/16, 10.96.0.0/12").unwrap();
        let h = headers(&[("x-real-ip", "198.51.100.4")]);
        assert_eq!(
            trusted.client_ip(&h, peer("192.168.1.112:5000")),
            ip("198.51.100.4")
        );
    }

    #[test]
    fn loopback_is_trusted_without_configuration() {
        let trusted = TrustedProxies::default();
        let h = headers(&[("x-real-ip", "2400:9800:f3::1")]);
        assert_eq!(
            trusted.client_ip(&h, peer("127.0.0.1:5000")),
            ip("2400:9800:f3::1")
        );
        assert_eq!(
            trusted.client_ip(&h, peer("192.168.1.112:5000")),
            ip("192.168.1.112")
        );
    }

    #[test]
    fn forwarded_for_is_read_from_the_right() {
        let trusted = TrustedProxies::parse("192.168.0.0/16").unwrap();
        // Client-sent junk on the left, the real client, then the tunnel pod.
        let h = headers(&[("x-forwarded-for", "6.6.6.6, 36.92.133.91,192.168.1.34")]);
        assert_eq!(
            trusted.client_ip(&h, peer("192.168.1.112:5000")),
            ip("36.92.133.91")
        );
        // Several header lines form one list.
        let h = headers(&[
            ("x-forwarded-for", "6.6.6.6"),
            ("x-forwarded-for", "36.92.133.91, 192.168.1.34"),
        ]);
        assert_eq!(
            trusted.client_ip(&h, peer("192.168.1.112:5000")),
            ip("36.92.133.91")
        );
    }

    #[test]
    fn unusable_headers_fall_back_to_the_peer() {
        let trusted = TrustedProxies::parse("192.168.0.0/16").unwrap();
        let h = headers(&[
            ("x-real-ip", "not-an-ip"),
            ("x-forwarded-for", "junk, 192.168.1.34"),
        ]);
        assert_eq!(
            trusted.client_ip(&h, peer("192.168.1.112:5000")),
            ip("192.168.1.112")
        );
        assert_eq!(trusted.client_ip(&HeaderMap::new(), None), None);
    }

    #[test]
    fn ipv4_mapped_peers_match_ipv4_ranges() {
        let trusted = TrustedProxies::parse("192.168.0.0/16").unwrap();
        let h = headers(&[("x-real-ip", "198.51.100.4")]);
        assert_eq!(
            trusted.client_ip(&h, peer("[::ffff:192.168.1.112]:5000")),
            ip("198.51.100.4")
        );
    }

    #[test]
    fn the_list_takes_addresses_and_ranges() {
        let trusted = TrustedProxies::parse(" 10.0.3.11,192.168.1.7/16\nfd00::/8 ").unwrap();
        let shown: Vec<String> = trusted.nets().iter().map(ToString::to_string).collect();
        assert_eq!(shown, ["10.0.3.11/32", "192.168.0.0/16", "fd00::/8"]);
        assert!(TrustedProxies::parse("").unwrap().nets().is_empty());
        let err = TrustedProxies::parse("192.168.0.0/16, 10.0.0.0/33").unwrap_err();
        assert!(err.to_string().contains("10.0.0.0/33"));
    }
}
