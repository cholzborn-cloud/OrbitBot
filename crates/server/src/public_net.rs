//! Which addresses belong to the open internet. Shared by the server and `botctl` (which includes this file by path).

use std::net::IpAddr;

/// Whether an address is one the server may call: nothing private, loopback, link-local or reserved.
pub fn ip_allowed(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            !(v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_multicast()
                || (o[0] == 100 && (64..128).contains(&o[1]))
                || (o[0] == 198 && (18..20).contains(&o[1]))
                || o[0] == 0
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || o[0] >= 240)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return ip_allowed(IpAddr::V4(v4));
            }
            let seg = v6.segments();
            let first = seg[0];
            // An IPv4 address in disguise: `::a.b.c.d` (compatible), 6to4 `2002:a.b.c.d::` and NAT64 `64:ff9b::a.b.c.d`.
            let embedded = |hi: u16, lo: u16| {
                let [a, b] = hi.to_be_bytes();
                let [c, d] = lo.to_be_bytes();
                std::net::Ipv4Addr::new(a, b, c, d)
            };
            if seg[..6] == [0; 6] {
                return ip_allowed(IpAddr::V4(embedded(seg[6], seg[7])));
            }
            if first == 0x2002 {
                return ip_allowed(IpAddr::V4(embedded(seg[1], seg[2])));
            }
            if seg[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
                return ip_allowed(IpAddr::V4(embedded(seg[6], seg[7])));
            }
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (first & 0xfe00) == 0xfc00
                || (first & 0xffc0) == 0xfe80
                // Old site-local addresses and the NAT64 prefix a network picks for itself.
                || (first & 0xffc0) == 0xfec0
                || seg[..3] == [0x64, 0xff9b, 1])
        }
    }
}
