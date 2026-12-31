use nyaterm_core::models::network::TunnelConfig;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum NetworkTab {
    #[default]
    Tunnels,
    Proxies,
}

impl NetworkTab {
    pub fn section_key(self, id: &str) -> String {
        match self {
            Self::Tunnels => format!("tunnel:{id}"),
            Self::Proxies => format!("proxy:{id}"),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Tunnels => "Tunnels",
            Self::Proxies => "Proxies",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkGroupEditorState {
    pub tab: NetworkTab,
    pub id: Option<String>,
    pub name: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkTunnelEditorField {
    Name,
    BindAddress,
    ListenPort,
    TargetHost,
    TargetPort,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkTunnelEditorState {
    pub is_copy: bool,
    pub id: Option<String>,
    pub is_open: bool,
    pub name: String,
    pub tunnel_type: String,
    pub connection_id: Option<String>,
    pub listen_port: String,
    pub target_host: String,
    pub target_port: String,
    pub auto_open: bool,
    pub bind_address: String,
    pub group_id: Option<String>,
    pub focused_field: NetworkTunnelEditorField,
    pub error: Option<String>,
}

impl NetworkTunnelEditorState {
    pub fn from_tunnel(tunnel: TunnelConfig, id: Option<String>) -> Self {
        let bind_address = tunnel.effective_bind_address();
        Self {
            is_copy: false,
            id,
            is_open: tunnel.is_open,
            name: tunnel.name,
            tunnel_type: match tunnel.tunnel_type.as_str() {
                "remote" | "dynamic" => tunnel.tunnel_type,
                _ => "local".to_string(),
            },
            connection_id: tunnel.connection_id,
            listen_port: if tunnel.listen_port == 0 {
                String::new()
            } else {
                tunnel.listen_port.to_string()
            },
            target_host: if tunnel.target_host.trim().is_empty() {
                "127.0.0.1".to_string()
            } else {
                tunnel.target_host
            },
            target_port: if tunnel.target_port == 0 {
                String::new()
            } else {
                tunnel.target_port.to_string()
            },
            auto_open: tunnel.auto_open,
            bind_address,
            group_id: tunnel.group_id,
            focused_field: NetworkTunnelEditorField::Name,
            error: None,
        }
    }

    pub fn for_copy(tunnel: TunnelConfig) -> Self {
        let mut editor = Self::from_tunnel(tunnel, None);
        editor.is_copy = true;
        editor.name = format!("{} (copy)", editor.name);
        editor.is_open = false;
        editor.auto_open = false;
        editor
    }

    pub fn is_dynamic(&self) -> bool {
        self.tunnel_type == "dynamic"
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkProxyEditorField {
    Name,
    Host,
    Port,
    Command,
    Username,
    Password,
}

#[derive(Clone, PartialEq, Eq)]
pub struct NetworkProxyEditorState {
    pub id: Option<String>,
    pub name: String,
    pub protocol: String,
    pub host: String,
    pub port: String,
    pub command: String,
    pub username: String,
    pub password: nyaterm_core::SecretString,
    pub existing_password: Option<nyaterm_core::SecretString>,
    pub password_id: Option<String>,
    pub group_id: Option<String>,
    pub focused_field: NetworkProxyEditorField,
    pub error: Option<String>,
}

impl std::fmt::Debug for NetworkProxyEditorState {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("NetworkProxyEditorState")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("protocol", &self.protocol)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("command", &"<redacted>")
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .field("existing_password", &"<redacted>")
            .field("password_id", &self.password_id)
            .field("group_id", &self.group_id)
            .field("focused_field", &self.focused_field)
            .field("error", &self.error)
            .finish()
    }
}

impl NetworkProxyEditorState {
    pub fn is_proxy_command(&self) -> bool {
        self.protocol == "proxycommand"
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TunnelHealthStatus {
    Open,
    Retrying,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunnelRuntimeSnapshot {
    pub bind_host: String,
    pub listen_port: u16,
    pub status: TunnelHealthStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TunnelBatchProgressView {
    pub done: usize,
    pub total: usize,
}

pub fn tunnel_is_supported(tunnel: &TunnelConfig) -> bool {
    matches!(tunnel.tunnel_type.as_str(), "local" | "remote" | "dynamic")
}

pub fn tunnel_name(tunnel: &TunnelConfig) -> String {
    if tunnel.name.trim().is_empty() {
        tunnel.id.clone()
    } else {
        tunnel.name.clone()
    }
}

pub fn tunnel_endpoint(tunnel: &TunnelConfig, listen: &str) -> String {
    match tunnel.tunnel_type.as_str() {
        "dynamic" => format!("{listen} SOCKS5"),
        "remote" => format!(
            "remote {} -> {}:{}",
            tunnel.listen_port, tunnel.target_host, tunnel.target_port
        ),
        _ => format!("{listen} -> {}:{}", tunnel.target_host, tunnel.target_port),
    }
}

pub fn proxy_protocol_label(protocol: &str) -> &'static str {
    match protocol {
        "socks5" => "SOCKS5",
        "http" => "HTTP",
        "proxycommand" => "ProxyCommand",
        _ => "Proxy",
    }
}

#[cfg(test)]
mod tests {
    use nyaterm_core::models::network::TunnelConfig;

    use crate::models::{
        NetworkProxyEditorField, NetworkProxyEditorState, NetworkTunnelEditorState,
    };

    #[test]
    fn tunnel_copy_preserves_configuration_without_identity_or_activation() {
        for tunnel_type in ["local", "remote", "dynamic"] {
            let source = TunnelConfig {
                id: "source".into(),
                name: "Development".into(),
                tunnel_type: tunnel_type.into(),
                connection_id: Some("gateway".into()),
                listen_port: 8080,
                target_host: "10.0.0.5".into(),
                target_port: if tunnel_type == "dynamic" { 0 } else { 80 },
                is_open: true,
                auto_open: true,
                bind_localhost: false,
                bind_address: Some("192.168.1.20".into()),
                group_id: Some("development".into()),
            };
            let mut copy = NetworkTunnelEditorState::for_copy(source.clone());
            assert!(copy.is_copy);
            assert_eq!(copy.id, None);
            assert!(!copy.is_open);
            assert!(!copy.auto_open);
            assert_eq!(copy.name, "Development (copy)");
            assert_eq!(copy.tunnel_type, source.tunnel_type);
            assert_eq!(copy.connection_id, source.connection_id);
            assert_eq!(copy.listen_port, "8080");
            assert_eq!(copy.target_host, source.target_host);
            assert_eq!(
                copy.target_port,
                if tunnel_type == "dynamic" { "" } else { "80" }
            );
            assert_eq!(copy.bind_address, source.effective_bind_address());
            assert_eq!(copy.group_id, source.group_id);
            copy.name = "Edited copy".into();
            copy.target_host = "10.0.0.6".into();
            assert_eq!(source.name, "Development");
            assert_eq!(source.target_host, "10.0.0.5");
        }
    }

    #[test]
    fn tunnel_editor_keeps_existing_identity_and_flags_but_new_draft_has_no_identity() {
        let source = TunnelConfig {
            id: "existing".into(),
            is_open: true,
            auto_open: true,
            ..TunnelConfig::default()
        };
        let edit = NetworkTunnelEditorState::from_tunnel(source, Some("existing".into()));
        assert_eq!(edit.id.as_deref(), Some("existing"));
        assert!(edit.is_open && edit.auto_open);
        assert!(!edit.is_copy);
        let new = NetworkTunnelEditorState::from_tunnel(TunnelConfig::default(), None);
        assert_eq!(new.id, None);
        assert!(!new.is_copy && !new.is_open && !new.auto_open);
        assert!(new.listen_port.is_empty());
        assert!(new.target_port.is_empty());
        assert_eq!(new.target_host, "127.0.0.1");
    }

    #[test]
    fn proxy_editor_debug_output_redacts_password_and_command() {
        let secret = "nya-proxy-secret-never-log";
        let state = NetworkProxyEditorState {
            id: None,
            name: "Test".to_string(),
            protocol: "proxycommand".to_string(),
            host: "localhost".to_string(),
            port: "22".to_string(),
            command: secret.to_string(),
            username: "tester".to_string(),
            password: secret.to_string().into(),
            existing_password: Some(secret.to_string().into()),
            password_id: None,
            group_id: None,
            focused_field: NetworkProxyEditorField::Name,
            error: None,
        };
        let output = format!("{state:?}");

        assert!(!output.contains(secret));
        assert!(output.contains("<redacted>"));
    }
}
