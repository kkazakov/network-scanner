use std::cmp::Ordering;
use std::net::Ipv4Addr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowStatus {
    Alive,
    New,
    Missing,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChangedFields {
    pub hostname: bool,
    pub ports: bool,
    pub mac: bool,
    pub vendor: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortKey {
    Ip,
    Name,
    Ports,
    Ping,
    Mac,
    Vendor,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub ip: Ipv4Addr,
    pub hostname: Option<String>,
    /// Manual display name keyed by MAC address; wins over the hostname.
    pub custom_name: Option<String>,
    pub open_ports: Vec<u16>,
    pub ping_ms: Option<f64>,
    pub mac: Option<String>,
    pub vendor: Option<String>,
    pub status: RowStatus,
    pub changed: ChangedFields,
    pub first_seen: u64,
    pub last_seen: u64,
}

impl Row {
    pub fn hostname_text(&self) -> String {
        self.hostname.clone().unwrap_or_default()
    }

    /// Display name: the manual name when set, otherwise the discovered hostname.
    pub fn name_text(&self) -> String {
        self.custom_name
            .as_deref()
            .or(self.hostname.as_deref())
            .unwrap_or_default()
            .to_string()
    }

    pub fn ports_text(&self) -> String {
        self.open_ports
            .iter()
            .map(u16::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub fn ping_text(&self) -> String {
        match self.ping_ms {
            Some(ms) => format!("{ms:.1} ms"),
            None => String::new(),
        }
    }

    pub fn mac_text(&self) -> String {
        self.mac.clone().unwrap_or_default()
    }

    pub fn vendor_text(&self) -> String {
        self.vendor.clone().unwrap_or_default()
    }
}

/// Best browser URL for a host: 80, then 443, then 8080, then plain HTTP.
pub fn browser_url(row: &Row) -> String {
    if row.open_ports.contains(&80) {
        format!("http://{}", row.ip)
    } else if row.open_ports.contains(&443) {
        format!("https://{}", row.ip)
    } else if row.open_ports.contains(&8080) {
        format!("http://{}:8080", row.ip)
    } else {
        format!("http://{}", row.ip)
    }
}

pub fn compare(left: &Row, right: &Row, key: SortKey) -> Ordering {
    let primary = match key {
        SortKey::Ip => left.ip.cmp(&right.ip),
        SortKey::Name => {
            let (name, other) = (left.name_text(), right.name_text());
            option_cmp(Some(name.as_str()), Some(other.as_str()), |a, b| {
                a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase())
            })
        }
        SortKey::Ports => (left.open_ports.len(), left.open_ports.first())
            .cmp(&(right.open_ports.len(), right.open_ports.first())),
        SortKey::Ping => option_cmp(left.ping_ms.as_ref(), right.ping_ms.as_ref(), |a, b| {
            a.partial_cmp(b).unwrap_or(Ordering::Equal)
        }),
        SortKey::Mac => option_cmp(left.mac.as_deref(), right.mac.as_deref(), str::cmp),
        SortKey::Vendor => option_cmp(left.vendor.as_deref(), right.vendor.as_deref(), |a, b| {
            a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase())
        }),
    };
    primary.then_with(|| left.ip.cmp(&right.ip))
}

/// Empty values sort as the smallest value.
fn option_cmp<T: ?Sized>(
    left: Option<&T>,
    right: Option<&T>,
    compare: impl FnOnce(&T, &T) -> Ordering,
) -> Ordering {
    match (left, right) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(left), Some(right)) => compare(left, right),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(ip: [u8; 4]) -> Row {
        Row {
            ip: Ipv4Addr::from(ip),
            hostname: None,
            custom_name: None,
            open_ports: Vec::new(),
            ping_ms: None,
            mac: None,
            vendor: None,
            status: RowStatus::Alive,
            changed: ChangedFields::default(),
            first_seen: 1,
            last_seen: 1,
        }
    }

    #[test]
    fn ip_sorting_is_numeric() {
        let a = row([192, 168, 1, 9]);
        let b = row([192, 168, 1, 10]);
        assert_eq!(compare(&a, &b, SortKey::Ip), Ordering::Less);
        assert_eq!(compare(&b, &a, SortKey::Ip), Ordering::Greater);
    }

    #[test]
    fn empty_values_sort_smallest() {
        let mut empty = row([10, 0, 0, 1]);
        let mut filled = row([10, 0, 0, 2]);
        filled.ping_ms = Some(5.0);
        empty.ping_ms = None;
        assert_eq!(compare(&empty, &filled, SortKey::Ping), Ordering::Less);
        assert_eq!(compare(&filled, &empty, SortKey::Ping), Ordering::Greater);
    }

    #[test]
    fn equal_keys_fall_back_to_ip() {
        let mut a = row([10, 0, 0, 2]);
        let mut b = row([10, 0, 0, 1]);
        a.ping_ms = Some(3.0);
        b.ping_ms = Some(3.0);
        assert_eq!(compare(&a, &b, SortKey::Ping), Ordering::Greater);
    }

    #[test]
    fn name_compare_is_case_insensitive() {
        let mut a = row([10, 0, 0, 1]);
        let mut b = row([10, 0, 0, 2]);
        a.hostname = Some("Alpha".into());
        b.hostname = Some("beta".into());
        assert_eq!(compare(&a, &b, SortKey::Name), Ordering::Less);
    }

    #[test]
    fn custom_name_wins_over_hostname() {
        let mut row = row([10, 0, 0, 1]);
        row.hostname = Some("alpha.lan".into());
        assert_eq!(row.name_text(), "alpha.lan");
        row.custom_name = Some("Office NAS".into());
        assert_eq!(row.name_text(), "Office NAS");
    }

    #[test]
    fn name_sort_uses_custom_name() {
        let mut a = row([10, 0, 0, 1]);
        let mut b = row([10, 0, 0, 2]);
        a.hostname = Some("zeta.lan".into());
        b.hostname = Some("beta.lan".into());
        a.custom_name = Some("Alpha".into());
        assert_eq!(compare(&a, &b, SortKey::Name), Ordering::Less);
    }

    #[test]
    fn browser_url_prefers_common_ports() {
        let mut row = row([192, 168, 1, 10]);
        assert_eq!(browser_url(&row), "http://192.168.1.10");
        row.open_ports = vec![8080];
        assert_eq!(browser_url(&row), "http://192.168.1.10:8080");
        row.open_ports = vec![443, 8080];
        assert_eq!(browser_url(&row), "https://192.168.1.10");
        row.open_ports = vec![80, 443, 8080];
        assert_eq!(browser_url(&row), "http://192.168.1.10");
    }

    #[test]
    fn ports_sort_by_count_then_first() {
        let mut a = row([10, 0, 0, 1]);
        let mut b = row([10, 0, 0, 2]);
        a.open_ports = vec![80];
        b.open_ports = vec![22, 80];
        assert_eq!(compare(&a, &b, SortKey::Ports), Ordering::Less);
    }
}
