pub mod routes;

use serde::{Deserialize, Serialize};

use crate::SecretString;

use super::{
    default_proxy_host, default_proxy_port, default_proxy_protocol, default_true,
    default_tunnel_target_host, default_tunnel_type, uuid_v4,
};

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct ConnectionNetwork {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_jump_id: Option<String>,
    /// OpenSSH lookup identity used instead of the network destination.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_key_alias: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TunnelConfig {
    #[serde(default = "uuid_v4")]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_tunnel_type")]
    pub tunnel_type: String,
    #[serde(default)]
    pub connection_id: Option<String>,
    #[serde(default)]
    pub listen_port: u16,
    #[serde(default = "default_tunnel_target_host")]
    pub target_host: String,
    #[serde(default)]
    pub target_port: u16,
    #[serde(default)]
    pub is_open: bool,
    #[serde(default)]
    pub auto_open: bool,
    #[serde(default = "default_true")]
    pub bind_localhost: bool,
    /// Optional explicit listener address. `None` preserves the legacy
    /// `bind_localhost` representation used by older NyaTerm versions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bind_address: Option<String>,
    #[serde(default)]
    pub group_id: Option<String>,
}

impl Default for TunnelConfig {
    fn default() -> Self {
        Self {
            id: uuid_v4(),
            name: String::new(),
            tunnel_type: default_tunnel_type(),
            connection_id: None,
            listen_port: 0,
            target_host: default_tunnel_target_host(),
            target_port: 0,
            is_open: false,
            auto_open: false,
            bind_localhost: true,
            bind_address: None,
            group_id: None,
        }
    }
}

impl TunnelConfig {
    /// Return the listener address while accepting legacy tunnel records.
    pub fn effective_bind_address(&self) -> String {
        self.bind_address
            .as_deref()
            .map(str::trim)
            .filter(|address| !address.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| {
                if self.bind_localhost {
                    "127.0.0.1".to_string()
                } else {
                    "0.0.0.0".to_string()
                }
            })
    }

    /// Set the canonical address and keep a safe legacy fallback for older
    /// versions that only understand `bind_localhost`.
    pub fn set_bind_address(&mut self, address: String) {
        let address = address.trim().to_string();
        self.bind_localhost = address == "127.0.0.1" || address == "::1";
        self.bind_address = Some(address);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TunnelGroup {
    #[serde(default = "uuid_v4")]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub sort_order: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct TunnelsConfig {
    #[serde(default)]
    pub tunnels: Vec<TunnelConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct TunnelGroupsConfig {
    #[serde(default)]
    pub groups: Vec<TunnelGroup>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProxyConfig {
    #[serde(default = "uuid_v4")]
    pub id: String,
    pub name: String,
    #[serde(default = "default_proxy_protocol")]
    pub protocol: String,
    #[serde(default = "default_proxy_host")]
    pub host: String,
    #[serde(default = "default_proxy_port")]
    pub port: u16,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub password: Option<SecretString>,
    #[serde(default)]
    pub password_id: Option<String>,
    #[serde(default)]
    pub group_id: Option<String>,
}

impl std::fmt::Debug for ProxyConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProxyConfig")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("protocol", &self.protocol)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("command", &self.command.as_ref().map(|_| "<redacted>"))
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("password_id", &self.password_id)
            .field("group_id", &self.group_id)
            .finish()
    }
}

impl Default for ProxyConfig {
    fn default() -> Self {
        Self {
            id: uuid_v4(),
            name: String::new(),
            protocol: default_proxy_protocol(),
            host: default_proxy_host(),
            port: default_proxy_port(),
            command: None,
            username: None,
            password: None,
            password_id: None,
            group_id: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::TunnelConfig;

    #[test]
    fn legacy_bind_flag_maps_to_the_previous_addresses() {
        let localhost = serde_json::from_value::<TunnelConfig>(serde_json::json!({
            "id": "local",
            "bind_localhost": true
        }))
        .expect("legacy localhost tunnel");
        assert_eq!(localhost.effective_bind_address(), "127.0.0.1");

        let all_interfaces = serde_json::from_value::<TunnelConfig>(serde_json::json!({
            "id": "all",
            "bind_localhost": false
        }))
        .expect("legacy all-interface tunnel");
        assert_eq!(all_interfaces.effective_bind_address(), "0.0.0.0");
    }

    #[test]
    fn explicit_ipv4_and_ipv6_addresses_round_trip() {
        for address in ["192.168.1.20", "::1", "2001:db8::20"] {
            let mut tunnel = TunnelConfig::default();
            tunnel.set_bind_address(address.to_string());
            let encoded = serde_json::to_value(&tunnel).expect("encode tunnel");
            assert_eq!(encoded["bind_address"], address);
            let decoded: TunnelConfig = serde_json::from_value(encoded).expect("decode tunnel");
            assert_eq!(decoded.effective_bind_address(), address);
        }
    }

    #[test]
    fn blank_explicit_address_falls_back_to_legacy_flag() {
        let tunnel = TunnelConfig {
            bind_localhost: false,
            bind_address: Some("  ".to_string()),
            ..TunnelConfig::default()
        };
        assert_eq!(tunnel.effective_bind_address(), "0.0.0.0");
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProxyGroup {
    #[serde(default = "uuid_v4")]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub sort_order: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct ProxyGroupsConfig {
    #[serde(default)]
    pub groups: Vec<ProxyGroup>,
}
