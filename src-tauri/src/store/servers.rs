//! The server list as it lies in `servers.json`. Field names follow the spec and the UI (camelCase).
//! Missing fields take their defaults, so an older or hand-edited file still loads.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerConfig {
    pub servers: Vec<Server>,
    /// Group order in the sidebar.
    pub groups: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyMode {
    #[default]
    Auto,
    File,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Server {
    /// Stable id: everything internal points to it, so renaming the code keeps all memory.
    pub id: String,
    pub code: String,
    pub group: String,
    pub description: String,
    pub host: String,
    pub port: u16,
    /// A saved card, not a host name or a copy of its credentials. Absent means direct.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jump_server_id: Option<String>,
    pub users: Vec<ServerUser>,
    pub default_user: String,
    pub key_mode: KeyMode,
    pub key_file: String,
    /// Password-only server; the password itself is in the OS keychain, never here.
    pub auth_pass: bool,
    pub start_dir: String,
    pub keepalive: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tunnels: Vec<Tunnel>,
}

impl Default for Server {
    fn default() -> Self {
        Self {
            id: String::new(),
            code: String::new(),
            group: String::new(),
            description: String::new(),
            host: String::new(),
            port: 22,
            jump_server_id: None,
            users: Vec::new(),
            default_user: String::new(),
            key_mode: KeyMode::Auto,
            key_file: String::new(),
            auth_pass: false,
            start_dir: String::new(),
            keepalive: 30,
            tunnels: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ServerUser {
    pub name: String,
    /// `auto` follows the server's key mode; otherwise a key file name from ~/.ssh.
    pub key: String,
}

/// No server id, credentials or runtime port in a preset: its parent owns it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tunnel {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub local_host: String,
    pub local_port: u16,
    pub remote_host: String,
    pub remote_port: u16,
    #[serde(default)]
    pub auto_start: bool,
}

impl Tunnel {
    pub fn validate(&self) -> Result<(), &'static str> {
        let host = &self.remote_host;
        let dns = host.len() <= 253
            && host.trim_end_matches('.').bytes().any(|b| b.is_ascii_alphabetic())
            && host.strip_suffix('.').unwrap_or(host).split('.').all(|label| {
                (1..=63).contains(&label.len())
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            });
        if self.kind != "local" || self.local_host != "127.0.0.1" || self.remote_port == 0
            || (!dns && host.parse::<std::net::IpAddr>().is_err())
            || self.id.is_empty() || self.id.len() > 128 || !self.id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            || self.name.len() > 256 || self.name.trim().is_empty()
            || self.name.chars().any(|c| c.is_control() || matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')) {
            return Err("invalid local tunnel");
        }
        Ok(())
    }
}

impl ServerConfig {
    pub fn check_tunnels(&self) -> Result<(), &'static str> {
        let mut ids = std::collections::HashSet::new();
        for tunnel in self.servers.iter().flat_map(|s| &s.tunnels) {
            tunnel.validate()?;
            if !ids.insert(&tunnel.id) {
                return Err("duplicate tunnel id");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn legacy_cards_and_local_only_presets() {
        let mut cfg: ServerConfig = serde_json::from_value(json!({"servers":[{"id":"a"},{"id":"b"}]})).unwrap();
        assert!(cfg.servers[0].tunnels.is_empty());
        assert!(serde_json::to_value(&cfg).unwrap()["servers"][0].get("tunnels").is_none());
        let data = json!({"id":"db","name":"DB","type":"local","localHost":"127.0.0.1","localPort":0,"remoteHost":"db.internal","remotePort":65535});
        let preset: Tunnel = serde_json::from_value(data.clone()).unwrap();
        cfg.servers[0].tunnels.push(preset.clone());
        assert!(cfg.check_tunnels().is_ok());
        cfg.servers[1].tunnels.push(preset);
        assert!(cfg.check_tunnels().is_err());
        for (key, value) in [
            ("localHost", json!("0.0.0.0")),
            ("localHost", json!("localhost")),
            ("type", json!("remote")),
            ("localPort", json!(65536)),
            ("remotePort", json!(0)),
            ("remotePort", json!(-1)),
        ] {
            let mut bad = data.clone();
            bad[key] = value;
            assert!(!serde_json::from_value::<Tunnel>(bad).is_ok_and(|t| t.validate().is_ok()));
        }
        for host in ["https://db", "db:80", "db\u{200b}", "x y", "a\n", ":::", "a..b", "-host", "127.1.1.999"] {
            let mut bad = data.clone();
            bad["remoteHost"] = json!(host);
            assert!(serde_json::from_value::<Tunnel>(bad).unwrap().validate().is_err());
        }
    }
}
