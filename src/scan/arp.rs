use std::net::Ipv4Addr;

/// Reads a complete neighbour entry for `ip` from `/proc/net/arp`.
pub fn lookup(ip: Ipv4Addr) -> Option<[u8; 6]> {
    let table = std::fs::read_to_string("/proc/net/arp").ok()?;
    parse(&table, ip)
}

fn parse(table: &str, ip: Ipv4Addr) -> Option<[u8; 6]> {
    for line in table.lines().skip(1) {
        let mut fields = line.split_whitespace();
        let Some(address) = fields.next() else {
            continue;
        };
        let Some(_hw_type) = fields.next() else {
            continue;
        };
        let Some(flags) = fields.next() else {
            continue;
        };
        let Some(hardware) = fields.next() else {
            continue;
        };
        let Ok(address) = address.parse::<Ipv4Addr>() else {
            continue;
        };
        if address != ip {
            continue;
        }
        let Ok(flags) = u32::from_str_radix(flags.trim_start_matches("0x"), 16) else {
            continue;
        };
        if flags & 0x2 == 0 {
            continue;
        }
        let Some(mac) = parse_mac(hardware) else {
            continue;
        };
        if mac != [0u8; 6] {
            return Some(mac);
        }
    }
    None
}

pub fn parse_mac(text: &str) -> Option<[u8; 6]> {
    let mut mac = [0u8; 6];
    let mut parts = text.split(':');
    for octet in &mut mac {
        let part = parts.next()?;
        if part.len() != 2 {
            return None;
        }
        *octet = u8::from_str_radix(part, 16).ok()?;
    }
    parts.next().is_none().then_some(mac)
}

pub fn format_mac(mac: &[u8; 6]) -> String {
    mac.iter()
        .map(|octet| format!("{octet:02x}"))
        .collect::<Vec<_>>()
        .join(":")
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str =
        "IP address       HW type     Flags       HW address            Mask     Device\n";

    #[test]
    fn parses_complete_entries() {
        let table = format!(
            "{HEADER}192.168.88.1     0x1         0x2         00:11:22:33:44:55     *        wlan0\n"
        );
        assert_eq!(
            parse(&table, Ipv4Addr::new(192, 168, 88, 1)),
            Some([0x00, 0x11, 0x22, 0x33, 0x44, 0x55])
        );
    }

    #[test]
    fn skips_incomplete_entries() {
        let table = format!(
            "{HEADER}192.168.88.1     0x1         0x0         00:00:00:00:00:00     *        wlan0\n"
        );
        assert_eq!(parse(&table, Ipv4Addr::new(192, 168, 88, 1)), None);
    }

    #[test]
    fn skips_other_addresses() {
        let table = format!(
            "{HEADER}192.168.88.2     0x1         0x2         aa:bb:cc:dd:ee:ff     *        wlan0\n"
        );
        assert_eq!(parse(&table, Ipv4Addr::new(192, 168, 88, 3)), None);
    }

    #[test]
    fn parses_and_formats_mac() {
        assert_eq!(
            parse_mac("aa:bb:cc:dd:ee:ff"),
            Some([0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff])
        );
        assert_eq!(parse_mac("aa:bb:cc:dd:ee"), None);
        assert_eq!(parse_mac("aa:bb:cc:dd:ee:ff:00"), None);
        assert_eq!(parse_mac("zz:bb:cc:dd:ee:ff"), None);
        assert_eq!(
            format_mac(&[0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f]),
            "0a:0b:0c:0d:0e:0f"
        );
    }
}
