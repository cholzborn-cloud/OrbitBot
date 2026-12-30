//! Shop pages come from the open internet only: an address in a private or local network is turned away, also when a
//! shop only leads there or when just the name of a computer points to it.

use std::net::{IpAddr, ToSocketAddrs};

/// Where an address leads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Leads {
    Open,
    Private,
    /// Its name is unknown, or it is no page at all.
    Nowhere,
}

/// What a name stands for, all of it; empty when nobody knows it.
fn look_up(host: &str, port: u16) -> Vec<IpAddr> {
    (host, port)
        .to_socket_addrs()
        .map_or_else(|_| Vec::new(), |all| all.map(|one| one.ip()).collect())
}

/// Blocks while the name is looked up, as this computer's browser does it, too.
pub fn leads(url: &str) -> Leads {
    leads_by(url, look_up)
}

pub fn leads_by(url: &str, look_up: impl Fn(&str, u16) -> Vec<IpAddr>) -> Leads {
    let Ok(url) = reqwest::Url::parse(url) else {
        return Leads::Nowhere;
    };
    let (Some(host), Some(port), "https" | "http") =
        (url.host_str(), url.port_or_known_default(), url.scheme())
    else {
        return Leads::Nowhere;
    };
    let ips = match host.trim_matches(['[', ']']).parse::<IpAddr>() {
        Ok(ip) => vec![ip],
        Err(_) => look_up(host, port),
    };
    if ips.is_empty() {
        Leads::Nowhere
    } else if ips.into_iter().all(crate::public_net::ip_allowed) {
        Leads::Open
    } else {
        Leads::Private
    }
}

/// The page came from `ip`: a name may stand for another computer than a moment ago. A proxy often runs on a
/// private address, but on a port of its own.
pub fn came_from_private(url: &str, ip: &str, port: u64) -> bool {
    let own = reqwest::Url::parse(url)
        .ok()
        .and_then(|url| url.port_or_known_default());
    own.map(u64::from) == Some(port)
        && ip
            .trim_matches(['[', ']'])
            .parse::<IpAddr>()
            .is_ok_and(|ip| !crate::public_net::ip_allowed(ip))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_open_internet_is_open() {
        let names = |host: &str, _: u16| -> Vec<IpAddr> {
            let ips: &[&str] = match host {
                "shop.example" => &["93.184.216.34", "2606:2800:220:1::1"],
                "router.example" => &["192.168.178.1"],
                "both.example" => &["93.184.216.34", "10.0.0.5"],
                "localhost" => &["127.0.0.1", "::1"],
                _ => &[],
            };
            ips.iter().map(|ip| ip.parse().unwrap()).collect()
        };
        for (url, there) in [
            ("https://shop.example/p", Leads::Open),
            ("http://shop.example/p", Leads::Open),
            ("https://93.184.216.34/p", Leads::Open),
            ("https://router.example/p", Leads::Private),
            ("https://both.example/p", Leads::Private),
            ("https://localhost:8443/p", Leads::Private),
            ("http://127.1/p", Leads::Private),
            ("http://2130706433/p", Leads::Private),
            ("http://0x7f.1/p", Leads::Private),
            ("https://[::1]/p", Leads::Private),
            ("https://[::ffff:192.168.0.1]/p", Leads::Private),
            ("http://169.254.169.254/latest", Leads::Private),
            ("https://shop.example@10.0.0.1/p", Leads::Private),
            ("https://unknown.example/p", Leads::Nowhere),
            ("file:///etc/hosts", Leads::Nowhere),
            ("chrome-error://chromewebdata/", Leads::Nowhere),
            ("about:blank", Leads::Nowhere),
        ] {
            assert_eq!(leads_by(url, names), there, "{url}");
        }
    }

    #[test]
    fn the_computer_a_page_came_from_counts_and_a_proxy_does_not() {
        let shop = "https://shop.example/p";
        assert!(came_from_private(shop, "192.168.0.1", 443));
        assert!(came_from_private(
            "https://shop.example:8443/p",
            "[::1]",
            8443
        ));
        assert!(!came_from_private(shop, "93.184.216.34", 443));
        assert!(!came_from_private(shop, "127.0.0.1", 3128));
        assert!(!came_from_private(shop, "", 0));
    }
}
