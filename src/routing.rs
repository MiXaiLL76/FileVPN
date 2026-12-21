use std::io;
use std::net::{IpAddr, SocketAddr};
use std::str::FromStr;

use ipnet::IpNet;

#[derive(Clone, Debug)]
pub enum TunnelRule {
    Ip(IpAddr),
    Network(IpNet),
    Name(String),
    Subdomain(String),
}

impl FromStr for TunnelRule {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if let Ok(ip) = value.parse() {
            return Ok(Self::Ip(ip));
        }
        if let Ok(network) = value.parse() {
            return Ok(Self::Network(network));
        }
        if let Some(suffix) = value.strip_prefix("*.") {
            return normalize_name(suffix)
                .map(Self::Subdomain)
                .ok_or("expected a DNS name after '*.'");
        }
        normalize_name(value)
            .map(Self::Name)
            .ok_or("expected an IP address, CIDR, DNS name, or *.domain")
    }
}

impl TunnelRule {
    fn matches_name(&self, host: &str) -> bool {
        let host = host.trim_end_matches('.');
        match self {
            Self::Name(name) => name == host,
            Self::Subdomain(suffix) => host
                .strip_suffix(suffix)
                .is_some_and(|prefix| prefix.ends_with('.')),
            Self::Ip(_) | Self::Network(_) => false,
        }
    }
}

impl std::fmt::Display for TunnelRule {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ip(ip) => ip.fmt(out),
            Self::Network(network) => network.fmt(out),
            Self::Name(name) => out.write_str(name),
            Self::Subdomain(suffix) => write!(out, "*.{suffix}"),
        }
    }
}

#[derive(Debug)]
pub(crate) enum Destination {
    Ip(SocketAddr),
    Name(String, u16),
}

impl std::fmt::Display for Destination {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ip(address) => address.fmt(out),
            Self::Name(host, port) => write!(out, "{host}:{port}"),
        }
    }
}

impl Destination {
    pub(crate) fn tunnel_by_name(&self, rules: &[TunnelRule]) -> bool {
        matches!(self, Self::Name(host, _) if rules.is_empty() || rules.iter().any(|rule| rule.matches_name(host)))
    }

    pub(crate) fn new(host: &str, port: u16) -> io::Result<Self> {
        if let Ok(ip) = host.parse::<IpAddr>() {
            return Ok(Self::Ip(SocketAddr::new(ip, port)));
        }
        let name = normalize_name(host).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "invalid destination name")
        })?;
        // Preserve a trailing dot for the resolver so an absolute name stays absolute.
        let name = if host.ends_with('.') {
            format!("{name}.")
        } else {
            name
        };
        Ok(Self::Name(name, port))
    }

    pub(crate) async fn route(&self, rules: &[TunnelRule]) -> io::Result<(bool, Vec<SocketAddr>)> {
        let mut addresses = match self {
            Self::Ip(address) => vec![*address],
            Self::Name(host, port) => tokio::net::lookup_host((host.as_str(), *port))
                .await?
                .collect(),
        };
        addresses.dedup();
        if addresses.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "destination has no addresses",
            ));
        }
        if rules.is_empty() || self.tunnel_by_name(rules) {
            return Ok((true, addresses));
        }
        let matches = |address: &SocketAddr| {
            let ip = address.ip().to_canonical();
            rules.iter().any(|rule| match rule {
                TunnelRule::Ip(allowed) => *allowed == address.ip() || allowed.to_canonical() == ip,
                TunnelRule::Network(network) => {
                    network.contains(&address.ip()) || network.contains(&ip)
                }
                TunnelRule::Name(_) | TunnelRule::Subdomain(_) => false,
            })
        };
        if addresses.iter().any(matches) {
            addresses.retain(matches);
            return Ok((true, addresses));
        }
        Ok((false, addresses))
    }
}

pub(crate) fn normalize_name(value: &str) -> Option<String> {
    let name = value.strip_suffix('.').unwrap_or(value);
    if name.len() > 253
        || !name.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
    {
        return None;
    }
    Some(name.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn literal_routes_by_ip_or_network() {
        let rules = [
            "192.0.2.9".parse().unwrap(),
            "192.0.2.128/25".parse().unwrap(),
            "2001:db8::/32".parse().unwrap(),
        ];
        for (ip, expected) in [
            ("192.0.2.9", true),
            ("192.0.2.229", true),
            ("2001:db8::1", true),
            ("192.0.2.10", false),
        ] {
            let (tunnel, _) = Destination::new(ip, 443)
                .unwrap()
                .route(&rules)
                .await
                .unwrap();
            assert_eq!(tunnel, expected);
        }
    }

    #[tokio::test]
    async fn dns_rule_matches_case_and_absolute_name() {
        let rules = ["LoCaLhOsT.".parse().unwrap()];
        let (tunnel, addresses) = Destination::new("LOCALHOST", 443)
            .unwrap()
            .route(&rules)
            .await
            .unwrap();
        assert!(tunnel);
        assert!(addresses.iter().all(|address| address.port() == 443));
        assert!("192.0.2.0/99".parse::<TunnelRule>().is_err());
    }

    #[test]
    fn wildcard_matches_only_subdomains_at_dns_label_boundaries() {
        let rule: TunnelRule = "*.AI.Example.COM.".parse().unwrap();
        for (host, expected) in [
            ("api.ai.example.com", true),
            ("deep.api.AI.example.com.", true),
            ("ai.example.com", false),
            ("fakeai.example.com", false),
            ("api.ai.example.com.other.test", false),
            ("192.0.2.9", false),
        ] {
            let Destination::Name(name, _) = Destination::new(host, 443).unwrap() else {
                assert!(!expected);
                continue;
            };
            assert_eq!(rule.matches_name(&name), expected, "{host}");
        }
        assert!("api.*.example.com".parse::<TunnelRule>().is_err());
    }
}
