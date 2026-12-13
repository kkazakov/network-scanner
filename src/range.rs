use std::net::Ipv4Addr;

/// Inclusive IPv4 address range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub from: Ipv4Addr,
    pub to: Ipv4Addr,
}

impl Range {
    /// Builds an inclusive range. Endpoints must be ordered.
    pub fn new(from: Ipv4Addr, to: Ipv4Addr) -> Self {
        assert!(from <= to, "range endpoints out of order");
        Self { from, to }
    }

    /// Builds a range only when the endpoints are ordered.
    pub fn checked(from: Ipv4Addr, to: Ipv4Addr) -> Option<Self> {
        (from <= to).then_some(Self { from, to })
    }

    /// Network and broadcast address for `ip` under `prefix`.
    pub fn from_network(ip: Ipv4Addr, prefix: u8) -> Self {
        let mask = u32::from(prefix_mask(prefix));
        let ip = u32::from(ip);
        let network = ip & mask;
        let broadcast = network | !mask;
        Self {
            from: Ipv4Addr::from(network),
            to: Ipv4Addr::from(broadcast),
        }
    }

    pub fn len(&self) -> u64 {
        u64::from(u32::from(self.to)) - u64::from(u32::from(self.from)) + 1
    }

    pub fn iter(&self) -> impl Iterator<Item = Ipv4Addr> + '_ {
        (u32::from(self.from)..=u32::from(self.to)).map(Ipv4Addr::from)
    }
}

pub fn parse_ip(text: &str) -> Option<Ipv4Addr> {
    text.trim().parse().ok()
}

/// Lowest prefix offered in the mask dropdown.
pub const COMMON_PREFIX_MIN: u8 = 8;

/// Dropdown label for a prefix, e.g. `255.255.255.0 (/24)`.
pub fn mask_label(prefix: u8) -> String {
    format!("{} (/{prefix})", prefix_mask(prefix))
}
pub fn prefix_mask(prefix: u8) -> Ipv4Addr {
    let prefix = prefix.min(32);
    let bits = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    };
    Ipv4Addr::from(bits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_prefixes_with_masks() {
        assert_eq!(mask_label(24), "255.255.255.0 (/24)");
        assert_eq!(mask_label(25), "255.255.255.128 (/25)");
        assert_eq!(mask_label(32), "255.255.255.255 (/32)");
    }

    #[test]
    fn builds_network_range() {
        let range = Range::from_network(Ipv4Addr::new(192, 168, 88, 180), 24);
        assert_eq!(range.from, Ipv4Addr::new(192, 168, 88, 0));
        assert_eq!(range.to, Ipv4Addr::new(192, 168, 88, 255));
        assert_eq!(range.len(), 256);
    }

    #[test]
    fn iterates_inclusively() {
        let range = Range::new(
            Ipv4Addr::new(192, 168, 1, 254),
            Ipv4Addr::new(192, 168, 1, 255),
        );
        let hosts: Vec<_> = range.iter().collect();
        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts[0], Ipv4Addr::new(192, 168, 1, 254));
        assert_eq!(hosts[1], Ipv4Addr::new(192, 168, 1, 255));
    }

    #[test]
    fn prefix_mask_edges() {
        assert_eq!(prefix_mask(0), Ipv4Addr::UNSPECIFIED);
        assert_eq!(prefix_mask(32), Ipv4Addr::new(255, 255, 255, 255));
        assert_eq!(prefix_mask(31), Ipv4Addr::new(255, 255, 255, 254));
    }
}
