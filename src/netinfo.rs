use std::net::{Ipv4Addr, SocketAddr, UdpSocket};

use if_addrs::{IfAddr, IfOperStatus, get_if_addrs};

/// Local IPv4 network detected for the initial range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalNet {
    pub ip: Ipv4Addr,
    pub prefix: u8,
}

/// Picks the network the kernel would use for off-link traffic.
pub fn detect() -> Option<LocalNet> {
    let source = default_source_ip();
    let interfaces = get_if_addrs().ok()?;

    if let Some(source) = source {
        for interface in &interfaces {
            if let IfAddr::V4(v4) = &interface.addr {
                let prefix = mask_prefix(v4.netmask);
                if v4.ip == source && prefix <= 30 && is_usable(v4.ip) {
                    return Some(LocalNet { ip: v4.ip, prefix });
                }
            }
        }
    }

    interfaces
        .iter()
        .filter_map(|interface| match &interface.addr {
            IfAddr::V4(v4) => Some((interface, v4)),
            IfAddr::V6(_) => None,
        })
        .filter(|(interface, v4)| {
            let prefix = mask_prefix(v4.netmask);
            interface.oper_status == IfOperStatus::Up
                && is_usable(v4.ip)
                && prefix <= 30
                && !is_virtual_name(&interface.name)
        })
        .map(|(_, v4)| LocalNet {
            ip: v4.ip,
            prefix: mask_prefix(v4.netmask),
        })
        .next()
}

fn default_source_ip() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // RFC 5737 TEST-NET-1: never routed, no packets are sent by connect().
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()? {
        SocketAddr::V4(address) => Some(*address.ip()),
        SocketAddr::V6(_) => None,
    }
}

fn is_usable(ip: Ipv4Addr) -> bool {
    !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified() && !ip.is_broadcast()
}

fn is_virtual_name(name: &str) -> bool {
    const PREFIXES: [&str; 8] = [
        "docker",
        "br-",
        "veth",
        "virbr",
        "vmnet",
        "tun",
        "tap",
        "tailscale",
    ];
    PREFIXES.iter().any(|prefix| name.starts_with(prefix))
}

fn mask_prefix(mask: Ipv4Addr) -> u8 {
    u32::from(mask).leading_ones().min(32) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_prefix_from_mask() {
        assert_eq!(mask_prefix(Ipv4Addr::new(255, 255, 255, 0)), 24);
        assert_eq!(mask_prefix(Ipv4Addr::new(255, 255, 255, 128)), 25);
        assert_eq!(mask_prefix(Ipv4Addr::new(255, 255, 255, 255)), 32);
        assert_eq!(mask_prefix(Ipv4Addr::UNSPECIFIED), 0);
    }

    #[test]
    fn filters_unusable_addresses() {
        assert!(!is_usable(Ipv4Addr::LOCALHOST));
        assert!(!is_usable(Ipv4Addr::new(169, 254, 1, 1)));
        assert!(!is_usable(Ipv4Addr::UNSPECIFIED));
        assert!(is_usable(Ipv4Addr::new(192, 168, 1, 10)));
    }

    #[test]
    fn filters_virtual_names() {
        assert!(is_virtual_name("docker0"));
        assert!(is_virtual_name("br-8281c60214a3"));
        assert!(is_virtual_name("tailscale0"));
        assert!(!is_virtual_name("wlan0"));
        assert!(!is_virtual_name("enp3s0"));
    }
}
