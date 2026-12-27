use std::net::{IpAddr, SocketAddr};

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
            IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(std::net::Ipv6Addr::LOCALHOST),
            ip => ip,
        };
        format!("http://{}:{}", url_host(display_ip), self.port)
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    #[test]
    fn urls_bracket_ipv6_and_show_wildcard_binds_as_loopback() {
        let v4 = WebBindConfig {
            bind_ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 7070,
        };
        assert_eq!(v4.base_url(), "http://127.0.0.1:7070");

        let v6 = WebBindConfig {
            bind_ip: IpAddr::V6(Ipv6Addr::LOCALHOST),
            port: 8080,
        };
        assert_eq!(v6.base_url(), "http://[::1]:8080");

        let wildcard = WebBindConfig {
            bind_ip: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            port: 7070,
        };
        assert_eq!(wildcard.base_url(), "http://127.0.0.1:7070");

        let wildcard6 = WebBindConfig {
            bind_ip: IpAddr::V6(Ipv6Addr::UNSPECIFIED),
            port: 7070,
        };
        assert_eq!(wildcard6.base_url(), "http://[::1]:7070");

        assert_eq!(v4.url_with_token("abc"), "http://127.0.0.1:7070?token=abc");
    }
}
