//! Interaction and validation for a single mounted profile editor.
use crate::models::NetworkGroupEditorState;
use crate::models::{
    NetworkProxyEditorField as ProxyField, NetworkProxyEditorState, NetworkTab,
    NetworkTunnelEditorField as TunnelField, NetworkTunnelEditorState,
};
use nyaterm_core::{ProxyConfig, TunnelConfig, uuid};
use std::{collections::HashSet, net::IpAddr};

pub(crate) mod controls;
#[cfg(test)]
mod tests;

#[derive(Default)]
pub struct NetworkPageState {
    pub tab: NetworkTab,
    expanded_sections: HashSet<String>,
}

impl NetworkPageState {
    pub fn section_is_expanded(&self, key: &str) -> bool {
        self.expanded_sections.contains(key)
    }

    pub fn toggle_section(&mut self, key: String) -> bool {
        if self.expanded_sections.remove(&key) {
            return false;
        }
        self.expanded_sections.insert(key)
    }

    pub fn remove_group(&mut self, tab: NetworkTab, id: &str) {
        self.expanded_sections.remove(&tab.section_key(id));
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ProfileDraft {
    Tunnel(NetworkTunnelEditorState),
    Proxy(NetworkProxyEditorState),
}

impl ProfileDraft {
    pub fn tab(&self) -> NetworkTab {
        match self {
            Self::Tunnel(_) => NetworkTab::Tunnels,
            Self::Proxy(_) => NetworkTab::Proxies,
        }
    }

    pub fn id(&self) -> Option<&str> {
        match self {
            Self::Tunnel(editor) => editor.id.as_deref(),
            Self::Proxy(editor) => editor.id.as_deref(),
        }
    }

    pub fn invalidate(active: &mut Option<Self>, tab: NetworkTab, removed: &[String]) -> bool {
        active
            .take_if(|draft| {
                draft.tab() == tab
                    && draft
                        .id()
                        .is_some_and(|id| removed.iter().any(|item| item == id))
            })
            .is_some()
    }

    pub fn set_group(&mut self, group: Option<String>) {
        match self {
            Self::Tunnel(editor) => editor.group_id = group,
            Self::Proxy(editor) => editor.group_id = group,
        }
        self.set_error(None);
    }

    pub fn set_error(&mut self, message: Option<String>) {
        match self {
            Self::Tunnel(editor) => editor.error = message,
            Self::Proxy(editor) => editor.error = message,
        }
    }
}

fn parse_port(value: &str) -> Option<u16> {
    value.trim().parse().ok().filter(|port| *port > 0)
}

fn replace_port(current: &mut String, text: &str) {
    current.clear();
    current.extend(text.chars().filter(char::is_ascii_digit));
}

impl NetworkTunnelEditorState {
    /// Only endpoint fields affect the preview.
    pub fn edit(&mut self, field: TunnelField, text: &str) -> bool {
        self.focused_field = field;
        match field {
            TunnelField::Name => text.clone_into(&mut self.name),
            TunnelField::BindAddress => text.clone_into(&mut self.bind_address),
            TunnelField::ListenPort => replace_port(&mut self.listen_port, text),
            TunnelField::TargetHost => text.clone_into(&mut self.target_host),
            TunnelField::TargetPort => replace_port(&mut self.target_port, text),
        }
        self.error.take().is_some() || field != TunnelField::Name
    }

    pub fn set_type(&mut self, value: &str) {
        self.tunnel_type = match value {
            "remote" | "dynamic" => value,
            _ => "local",
        }
        .into();
        if self.is_dynamic()
            && matches!(
                self.focused_field,
                TunnelField::TargetHost | TunnelField::TargetPort
            )
        {
            self.focused_field = TunnelField::ListenPort;
        }
        self.error = None;
    }

    pub fn set_connection(&mut self, id: Option<String>) {
        self.connection_id = id;
        self.error = None;
    }

    pub fn toggle_auto_open(&mut self) {
        self.auto_open = !self.auto_open;
        self.error = None;
    }

    pub fn validated(
        &self,
        has_ssh: impl FnOnce(&str) -> bool,
        has_group: impl FnOnce(&str) -> bool,
    ) -> Result<TunnelConfig, &'static str> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("Tunnel name is required");
        }
        let id = self
            .connection_id
            .as_deref()
            .ok_or("SSH connection is required")?;
        if !has_ssh(id) {
            return Err("Selected SSH connection is missing");
        }
        let listen_port = parse_port(&self.listen_port).ok_or("Listen port must be 1-65535")?;
        let bind_address = self.bind_address.trim();
        if bind_address.parse::<IpAddr>().is_err() {
            return Err("Bind address must be a valid IPv4 or IPv6 address");
        }
        let (target_host, target_port) = if self.is_dynamic() {
            ("127.0.0.1", 0)
        } else {
            let host = self.target_host.trim();
            if host.is_empty() {
                return Err("Target host is required");
            }
            (
                host,
                parse_port(&self.target_port).ok_or("Target port must be 1-65535")?,
            )
        };
        let mut tunnel = TunnelConfig {
            id: self.id.clone().unwrap_or_else(uuid),
            name: name.into(),
            tunnel_type: self.tunnel_type.clone(),
            connection_id: Some(id.to_owned()),
            listen_port,
            target_host: target_host.to_owned(),
            target_port,
            is_open: self.is_open,
            auto_open: self.auto_open,
            bind_localhost: true,
            bind_address: None,
            group_id: self
                .group_id
                .as_deref()
                .filter(|id| has_group(id))
                .map(str::to_owned),
        };
        tunnel.set_bind_address(bind_address.to_owned());
        Ok(tunnel)
    }
}

impl NetworkProxyEditorState {
    pub fn from_proxy(proxy: ProxyConfig, id: Option<String>) -> Self {
        Self {
            id,
            name: proxy.name,
            protocol: match proxy.protocol.as_str() {
                "http" | "proxycommand" => proxy.protocol,
                _ => "socks5".to_string(),
            },
            host: if proxy.host.trim().is_empty() {
                "127.0.0.1".into()
            } else {
                proxy.host
            },
            port: if proxy.port == 0 {
                String::new()
            } else {
                proxy.port.to_string()
            },
            command: proxy.command.unwrap_or_default(),
            username: proxy.username.unwrap_or_default(),
            password: Default::default(),
            existing_password: proxy.password,
            password_id: proxy.password_id,
            group_id: proxy.group_id,
            focused_field: ProxyField::Name,
            error: None,
        }
    }

    /// Ordinary proxy edits only need to redraw the panel when an error disappears.
    pub fn edit(&mut self, field: ProxyField, text: &str) -> bool {
        self.focused_field = field;
        match field {
            ProxyField::Name => text.clone_into(&mut self.name),
            ProxyField::Host => text.clone_into(&mut self.host),
            ProxyField::Port => replace_port(&mut self.port, text),
            ProxyField::Command => text.clone_into(&mut self.command),
            ProxyField::Username => text.clone_into(&mut self.username),
            ProxyField::Password => self.password = text.to_owned().into(),
        }
        self.error.take().is_some()
    }

    pub fn set_protocol(&mut self, value: &str) {
        self.protocol = match value {
            "http" | "proxycommand" => value,
            _ => "socks5",
        }
        .into();
        self.focused_field = match (self.is_proxy_command(), self.focused_field) {
            (
                true,
                ProxyField::Host | ProxyField::Port | ProxyField::Username | ProxyField::Password,
            ) => ProxyField::Command,
            (false, ProxyField::Command) => ProxyField::Host,
            (_, field) => field,
        };
        self.error = None;
    }

    pub fn validated(
        &self,
        has_group: impl FnOnce(&str) -> bool,
    ) -> Result<ProxyConfig, &'static str> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("Proxy name is required");
        }
        let host = self.host.trim();
        let (command, port) = if self.is_proxy_command() {
            let command = self.command.trim();
            if command.is_empty() {
                return Err("ProxyCommand is required");
            }
            (
                Some(command.to_owned()),
                self.port.trim().parse().unwrap_or(0),
            )
        } else {
            if host.is_empty() {
                return Err("Proxy host is required");
            }
            (
                None,
                parse_port(&self.port).ok_or("Proxy port must be 1-65535")?,
            )
        };
        let username = self.username.trim();
        let password = if self.password.is_empty() {
            self.existing_password.clone()
        } else {
            Some(self.password.clone())
        };
        let password_id = if password.is_none() {
            self.password_id.clone()
        } else {
            None
        };
        Ok(ProxyConfig {
            id: self.id.clone().unwrap_or_else(uuid),
            name: name.into(),
            protocol: self.protocol.clone(),
            host: host.into(),
            port,
            command,
            username: (!username.is_empty()).then(|| username.to_owned()),
            password,
            password_id,
            group_id: self
                .group_id
                .as_deref()
                .filter(|id| has_group(id))
                .map(str::to_owned),
        })
    }
}

pub fn invalidate_group(
    draft: &mut Option<NetworkGroupEditorState>,
    tab: NetworkTab,
    id: &str,
) -> bool {
    draft
        .take_if(|draft| draft.tab == tab && draft.id.as_deref() == Some(id))
        .is_some()
}
/// Write the group draft's name.
pub fn set_network_group_editor_name(
    group_editor: &mut Option<NetworkGroupEditorState>,
    text: String,
) -> bool {
    let Some(editor) = group_editor.as_mut() else {
        return false;
    };
    editor.name = text;
    editor.error = None;
    true
}

pub fn set_network_group_editor_error(
    group_editor: &mut Option<NetworkGroupEditorState>,
    error: String,
) -> bool {
    let Some(editor) = group_editor.as_mut() else {
        return false;
    };
    editor.error = Some(error);
    true
}

#[cfg(test)]
mod group_tests {
    use super::{set_network_group_editor_error, set_network_group_editor_name};
    use crate::models::{NetworkGroupEditorState, NetworkTab};
    #[test]
    fn network_group_editor_name_updates_name_and_clears_error() {
        let mut group_editor = Some(NetworkGroupEditorState {
            tab: NetworkTab::Tunnels,
            id: Some("group-a".to_string()),
            name: "prod".to_string(),
            error: Some("stale validation".to_string()),
        });

        assert!(set_network_group_editor_name(
            &mut group_editor,
            "staging".to_string()
        ));

        let editor = group_editor.expect("network group editor remains open");
        assert_eq!(editor.name, "staging");
        assert_eq!(editor.error, None);
    }

    #[test]
    fn set_network_group_editor_error_updates_active_draft() {
        let mut group_editor = Some(NetworkGroupEditorState {
            tab: NetworkTab::Proxies,
            id: None,
            name: String::new(),
            error: None,
        });

        assert!(set_network_group_editor_error(
            &mut group_editor,
            "Group name is required".to_string()
        ));

        assert_eq!(
            group_editor.and_then(|editor| editor.error),
            Some("Group name is required".to_string())
        );
    }
}
