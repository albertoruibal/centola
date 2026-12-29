use std::net::{IpAddr, SocketAddr};
use std::net::{Ipv4Addr, Ipv6Addr};

/// Address and port the coder web interface listens on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WebBindConfig {
    pub bind_ip: IpAddr,
    pub port: u16,
}

impl WebBindConfig {
    pub fn socket_addr(self) -> SocketAddr {
        SocketAddr::new(self.bind_ip, self.port)
    }

    /// The URL a browser should open. Wildcard bind addresses are shown as
    /// their loopback equivalent; users can substitute a LAN address.
    pub fn base_url(self) -> String {
        let display_ip = match self.bind_ip {
            IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
            ip => ip,
        };
        format!("https://{}:{}", url_host(display_ip), self.port)
    }

    pub fn url_with_token(self, token: &str) -> String {
        format!("{}?token={token}", self.base_url())
    }
}

pub(crate) fn url_host(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(ip) => ip.to_string(),
        IpAddr::V6(ip) => format!("[{ip}]"),
    }
}

/// Hostnames this machine answers to besides `localhost`: the system hostname
/// and, for a single-label name, its mDNS form (`<name>.local`). A bare FQDN
/// also contributes its short form.
pub(crate) fn local_host_names() -> Vec<String> {
    let host = gethostname::gethostname()
        .to_string_lossy()
        .trim()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let mut names = Vec::new();
    if host.is_empty() || host == "localhost" {
        return names;
    }
    names.push(host.clone());
    match host.split_once('.') {
        Some((short, _)) if !short.is_empty() => names.push(short.to_owned()),
        Some(_) => {}
        None => names.push(format!("{host}.local")),
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_host_names_cover_the_system_hostname() {
        let host = gethostname::gethostname()
            .to_string_lossy()
            .to_ascii_lowercase();
        if !host.is_empty() && host != "localhost" {
            assert!(local_host_names().contains(&host), "{host}");
        }
    }

    #[test]
    fn urls_bracket_ipv6_and_show_wildcard_binds_as_loopback() {
        let v4 = WebBindConfig {
            bind_ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 7070,
        };
        assert_eq!(v4.base_url(), "https://127.0.0.1:7070");

        let v6 = WebBindConfig {
            bind_ip: IpAddr::V6(Ipv6Addr::LOCALHOST),
            port: 8080,
        };
        assert_eq!(v6.base_url(), "https://[::1]:8080");

        let wildcard = WebBindConfig {
            bind_ip: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            port: 7070,
        };
        assert_eq!(wildcard.base_url(), "https://127.0.0.1:7070");

        let wildcard6 = WebBindConfig {
            bind_ip: IpAddr::V6(Ipv6Addr::UNSPECIFIED),
            port: 7070,
        };
        assert_eq!(wildcard6.base_url(), "https://[::1]:7070");

        assert_eq!(v4.url_with_token("abc"), "https://127.0.0.1:7070?token=abc");
    }
}
