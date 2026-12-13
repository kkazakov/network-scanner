use std::collections::HashMap;
use std::sync::LazyLock;

/// IEEE MA-L registry bundled at build time.
const OUI_CSV: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/oui.csv"));

static OUI: LazyLock<HashMap<[u8; 3], Box<str>>> = LazyLock::new(load);

pub fn vendor(mac: &[u8; 6]) -> Option<&'static str> {
    OUI.get(&[mac[0], mac[1], mac[2]]).map(|name| name.as_ref())
}

fn load() -> HashMap<[u8; 3], Box<str>> {
    parse(OUI_CSV)
}

fn parse(csv: &str) -> HashMap<[u8; 3], Box<str>> {
    let mut vendors = HashMap::with_capacity(40_000);
    for line in csv.lines().skip(1) {
        let fields = split_csv(line);
        if fields.len() < 3 || fields[0] != "MA-L" {
            continue;
        }
        let assignment = &fields[1];
        if assignment.len() != 6 {
            continue;
        }
        let Ok(prefix) = u32::from_str_radix(assignment, 16) else {
            continue;
        };
        let name = fields[2].trim();
        if name.is_empty() {
            continue;
        }
        let mac = [(prefix >> 16) as u8, (prefix >> 8) as u8, prefix as u8];
        vendors.insert(mac, name.into());
    }
    vendors
}

fn split_csv(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '"' if quoted => {
                if chars.peek() == Some(&'"') {
                    current.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            }
            '"' if !quoted && current.is_empty() => quoted = true,
            ',' if !quoted => fields.push(std::mem::take(&mut current)),
            _ => current.push(character),
        }
    }
    fields.push(current);
    fields
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ma_l_entries() {
        let csv = "Registry,Assignment,Organization Name,Organization Address\n\
                   MA-L,286FB9,\"Nokia Shanghai Bell Co., Ltd.\",\"Somewhere\"\n\
                   MA-L,001122,Acme,Somewhere\n\
                   MA-M,00112233,Other,Somwhere\n";
        let vendors = parse(csv);
        assert_eq!(vendors.len(), 2);
        let mac = [0x28, 0x6f, 0xb9, 0, 0, 0];
        assert_eq!(
            vendors
                .get(&[mac[0], mac[1], mac[2]])
                .map(|name| name.as_ref()),
            Some("Nokia Shanghai Bell Co., Ltd.")
        );
    }

    #[test]
    fn ignores_malformed_lines() {
        let csv = "Registry,Assignment,Organization Name,Organization Address\n\
                   MA-L,12,Short,\n\
                   MA-L,GGGGGG,Bad,\n\
                   ,,\n";
        assert!(parse(csv).is_empty());
    }

    #[test]
    fn splits_quoted_fields() {
        assert_eq!(
            split_csv("MA-L,001122,\"Acme, Inc.\",\"Street 1\""),
            vec!["MA-L", "001122", "Acme, Inc.", "Street 1"]
        );
        assert_eq!(
            split_csv("MA-L,001122,\"Say \"\"hi\"\"\",x"),
            vec!["MA-L", "001122", "Say \"hi\"", "x"]
        );
    }

    #[test]
    fn bundled_database_has_known_vendor() {
        // Apple, Inc. owns 00:03:93 and many others.
        assert!(vendor(&[0x00, 0x03, 0x93, 0x00, 0x00, 0x00]).is_some());
        assert!(vendor(&[0xff, 0xff, 0xff, 0x00, 0x00, 0x00]).is_none());
    }
}
