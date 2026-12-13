use std::net::Ipv4Addr;

use hickory_resolver::proto::rr::RData;
use hickory_resolver::{TokioResolver, proto::rr::RecordType};

/// Reverse DNS through the system resolver.
#[derive(Clone)]
pub struct Dns {
    resolver: TokioResolver,
}

impl Dns {
    pub fn new() -> Option<Self> {
        let resolver = TokioResolver::builder_tokio().ok()?.build().ok()?;
        Some(Self { resolver })
    }

    pub async fn lookup(&self, ip: Ipv4Addr) -> Option<String> {
        let name = reverse_name(ip);
        let lookup =
            tokio::time::timeout(crate::scan::DNS_TIMEOUT, self.resolver.reverse_lookup(name))
                .await
                .ok()?
                .ok()?;
        debug_assert_eq!(lookup.query().query_type(), RecordType::PTR);
        for record in lookup.answers() {
            if let RData::PTR(ptr) = &record.data {
                let name = ptr.to_utf8();
                let name = name.trim_end_matches('.').to_string();
                if !name.is_empty() {
                    return Some(name);
                }
            }
        }
        None
    }
}

/// `180.88.168.192.in-addr.arpa.`
pub fn reverse_name(ip: Ipv4Addr) -> String {
    let [a, b, c, d] = ip.octets();
    format!("{d}.{c}.{b}.{a}.in-addr.arpa.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_reverse_names() {
        assert_eq!(
            reverse_name(Ipv4Addr::new(192, 168, 88, 180)),
            "180.88.168.192.in-addr.arpa."
        );
        assert_eq!(
            reverse_name(Ipv4Addr::new(10, 0, 0, 1)),
            "1.0.0.10.in-addr.arpa."
        );
    }
}
