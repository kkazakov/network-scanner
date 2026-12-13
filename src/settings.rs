use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub const DEFAULT_PORTS: [u16; 5] = [22, 80, 443, 8080, 554];
pub const DEFAULT_TIMEOUT_MS: u64 = 2000;
pub const TIMEOUT_MIN_MS: u64 = 50;
pub const TIMEOUT_MAX_MS: u64 = 60_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::System, Theme::Light, Theme::Dark];

    pub fn index(self) -> u32 {
        match self {
            Theme::System => 0,
            Theme::Light => 1,
            Theme::Dark => 2,
        }
    }

    pub fn from_index(index: u32) -> Self {
        match index {
            1 => Theme::Light,
            2 => Theme::Dark,
            _ => Theme::System,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Theme::System => "Follow system",
            Theme::Light => "Light",
            Theme::Dark => "Dark",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub ports: Vec<u16>,
    pub connect_timeout_ms: u64,
    pub theme: Theme,
    /// Manual display names keyed by lower-case MAC address.
    pub names: std::collections::BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            ports: DEFAULT_PORTS.to_vec(),
            connect_timeout_ms: DEFAULT_TIMEOUT_MS,
            theme: Theme::System,
            names: std::collections::BTreeMap::new(),
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        let Some(path) = config_path() else {
            return Self::default();
        };
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        let mut settings: Self = toml::from_str(&text).unwrap_or_default();
        settings.normalize();
        settings
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(path) = config_path() else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = toml::to_string(self).map_err(std::io::Error::other)?;
        std::fs::write(path, text)
    }

    pub fn normalize(&mut self) {
        self.ports.retain(|port| (1..=u16::MAX).contains(port));
        self.ports.sort_unstable();
        self.ports.dedup();
        self.connect_timeout_ms = self
            .connect_timeout_ms
            .clamp(TIMEOUT_MIN_MS, TIMEOUT_MAX_MS);
    }
}

/// `$XDG_CONFIG_HOME/network-scanner/config.toml`, falling back to `~/.config`.
pub fn config_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(base.join("network-scanner").join("config.toml"))
}

pub fn parse_ports(text: &str) -> Result<Vec<u16>, String> {
    let mut ports = Vec::new();
    for part in text.split(|c: char| c == ',' || c.is_whitespace()) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let port: u16 = part.parse().map_err(|_| format!("invalid port: {part}"))?;
        if port == 0 {
            return Err(format!("invalid port: {part}"));
        }
        ports.push(port);
    }
    ports.sort_unstable();
    ports.dedup();
    Ok(ports)
}

pub fn format_ports(ports: &[u16]) -> String {
    ports
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_spec() {
        let settings = Settings::default();
        assert_eq!(settings.ports, vec![22, 80, 443, 8080, 554]);
        assert_eq!(settings.connect_timeout_ms, 2000);
    }

    #[test]
    fn parses_port_lists() {
        assert_eq!(
            parse_ports("22, 80 443,8080 554").unwrap(),
            vec![22, 80, 443, 554, 8080]
        );
        assert_eq!(parse_ports("80,80,80").unwrap(), vec![80]);
        assert_eq!(parse_ports("").unwrap(), Vec::<u16>::new());
        assert!(parse_ports("0").is_err());
        assert!(parse_ports("65536").is_err());
        assert!(parse_ports("http").is_err());
        assert!(parse_ports("22,,80").is_ok());
    }

    #[test]
    fn normalizes_settings() {
        let mut settings = Settings {
            ports: vec![8080, 0, 443, 443],
            connect_timeout_ms: 1,
            theme: Theme::Dark,
            names: Default::default(),
        };
        settings.normalize();
        assert_eq!(settings.ports, vec![443, 8080]);
        assert_eq!(settings.connect_timeout_ms, TIMEOUT_MIN_MS);
        assert_eq!(settings.theme, Theme::Dark);
    }

    #[test]
    fn theme_roundtrips_and_defaults() {
        let settings = Settings::default();
        assert_eq!(settings.theme, Theme::System);
        let text = toml::to_string(&settings).unwrap();
        assert!(text.contains("theme = \"system\""));
        let parsed: Settings = toml::from_str("ports = [22]\nconnect_timeout_ms = 1000\n").unwrap();
        assert_eq!(parsed.theme, Theme::System);
        assert_eq!(Theme::from_index(1), Theme::Light);
        assert_eq!(Theme::from_index(9), Theme::System);
    }

    #[test]
    fn serializes_roundtrip() {
        let settings = Settings::default();
        let text = toml::to_string(&settings).unwrap();
        let parsed: Settings = toml::from_str(&text).unwrap();
        assert_eq!(parsed, settings);
    }

    #[test]
    fn names_roundtrip_and_default_empty() {
        let mut settings = Settings::default();
        assert!(settings.names.is_empty());
        settings
            .names
            .insert("aa:bb:cc:dd:ee:ff".into(), "Office NAS".into());
        let text = toml::to_string(&settings).unwrap();
        let parsed: Settings = toml::from_str(&text).unwrap();
        assert_eq!(parsed, settings);
        // Old config files without a names table still load.
        let old: Settings = toml::from_str("ports = [22]\n").unwrap();
        assert!(old.names.is_empty());
    }

    #[test]
    fn formats_ports() {
        assert_eq!(format_ports(&[22, 80, 443]), "22, 80, 443");
        assert_eq!(format_ports(&[]), "");
    }
}
