use super::to_value;
use crate::features::NyaTermApp;
use crate::features::formatting::recent_terminal_output;
use crate::features::mcp::server::rpc_failure;
use nyaterm_core::capabilities::{CapabilityScopeSnapshot, CapabilitySession};
use nyaterm_core::models::connection::{AiExecutionProfile, ConnectionType};
use nyaterm_core::models::sessions::Group;
use nyaterm_mcp_protocol::{
    ConnectionListResult, ConnectionSummary, EnvironmentResult, RpcError, SessionGetResult,
    SessionSummary, TerminalRecentOutputResult,
};
use nyaterm_transport::SessionKind;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

impl NyaTermApp {
    pub(in crate::features) fn mcp_live_sessions(&self) -> Vec<CapabilitySession> {
        self.session
            .ordered_sessions()
            .into_iter()
            .filter(|session| !self.session.is_disconnected(&session.id))
            .map(|session| CapabilitySession {
                id: session.id,
                owner_window_label: Some(self.mcp.owner_window_label.clone()),
                live: true,
            })
            .collect()
    }

    pub(super) fn mcp_environment(
        &self,
        scope: &CapabilityScopeSnapshot,
        owner: &str,
        extended: bool,
    ) -> Result<Value, RpcError> {
        let mut sessions = self
            .session
            .ordered_sessions()
            .into_iter()
            .filter(|session| scope.session_ids.contains(&session.id))
            .map(|session| SessionSummary {
                source_connection_id: extended
                    .then(|| {
                        self.session
                            .metadata(&session.id)
                            .and_then(|m| m.source_connection_id.clone())
                    })
                    .flatten(),
                terminal_state: extended.then(|| {
                    if self.session.is_disconnected(&session.id) {
                        return nyaterm_mcp_protocol::TerminalAvailability::Disconnected;
                    }
                    self.mcp
                        .capabilities
                        .terminal_executions
                        .availability(&session.id)
                }),
                terminal_job_id: extended
                    .then(|| {
                        self.mcp
                            .capabilities
                            .terminal_executions
                            .owned_job_id(&session.id, owner)
                    })
                    .flatten(),
                id: session.id.clone(),
                name: self
                    .session
                    .display_name(&session.id)
                    .unwrap_or(session.name),
                r#type: session_kind_name(session.kind).to_string(),
                connected: !self.session.is_disconnected(&session.id),
            })
            .collect::<Vec<_>>();
        sessions.sort_by(|left, right| left.name.cmp(&right.name).then(left.id.cmp(&right.id)));
        let active_session_id = self
            .session
            .active_id()
            .filter(|session_id| scope.session_ids.contains(*session_id))
            .map(str::to_string);
        to_value(EnvironmentResult {
            active_session_id,
            default_session_id: scope.default_session_id.clone(),
            sessions,
        })
    }

    pub(super) fn mcp_connection_list(&self) -> Result<Value, RpcError> {
        let groups = self
            .connection_state
            .groups()
            .iter()
            .map(|group| (group.id.as_str(), group))
            .collect::<HashMap<_, _>>();
        let mut connections = self
            .connection_state
            .connections()
            .iter()
            .filter_map(|connection| {
                connection_type_name(&connection.config).map(|kind| ConnectionSummary {
                    id: connection.id.clone(),
                    name: connection.name.clone(),
                    r#type: kind.to_string(),
                    group_path: connection_group_path(connection.group_id.as_deref(), &groups),
                })
            })
            .collect::<Vec<_>>();
        connections.sort_by(|left, right| {
            left.group_path
                .cmp(&right.group_path)
                .then(left.name.cmp(&right.name))
                .then(left.id.cmp(&right.id))
        });
        to_value(ConnectionListResult { connections })
    }

    pub(super) fn mcp_session_get(
        &self,
        scope: &CapabilityScopeSnapshot,
        session_id: &str,
        owner: &str,
        extended: bool,
    ) -> Result<Value, RpcError> {
        scope
            .require(session_id)
            .map_err(|error| rpc_failure("scope_denied", &error.to_string()))?;
        let session = self.session.session_info(session_id).ok_or_else(|| {
            rpc_failure("invalid_argument", "The requested session is unavailable.")
        })?;
        let metadata = self.session.metadata(session_id).ok_or_else(|| {
            rpc_failure("invalid_argument", "The requested session is unavailable.")
        })?;
        to_value(SessionGetResult {
            source_connection_id: extended
                .then(|| metadata.source_connection_id.clone())
                .flatten(),
            terminal_state: extended.then(|| {
                if self.session.is_disconnected(session_id) {
                    return nyaterm_mcp_protocol::TerminalAvailability::Disconnected;
                }
                self.mcp
                    .capabilities
                    .terminal_executions
                    .availability(session_id)
            }),
            terminal_job_id: extended
                .then(|| {
                    self.mcp
                        .capabilities
                        .terminal_executions
                        .owned_job_id(session_id, owner)
                })
                .flatten(),
            id: session.id.clone(),
            name: self
                .session
                .display_name(&session.id)
                .unwrap_or(session.name),
            r#type: session_kind_name(session.kind).to_string(),
            connected: !metadata.disconnected,
            cwd: self.session.cwd(session_id).map(str::to_string),
            terminal_execution: execution_profile_name(if session.kind == SessionKind::LocalPty {
                self.ai_execution_profile_for_session(session_id)
            } else {
                metadata.ai_execution_profile
            })
            .to_string(),
            sftp_available: matches!(
                session.kind,
                SessionKind::Ssh | SessionKind::Mosh | SessionKind::Et
            ) && metadata.ssh_config.is_some()
                && !metadata.disconnected,
        })
    }

    pub(super) fn mcp_recent_output(
        &self,
        scope: &CapabilityScopeSnapshot,
        session_id: &str,
        lines: usize,
    ) -> Result<Value, RpcError> {
        scope
            .require(session_id)
            .map_err(|error| rpc_failure("scope_denied", &error.to_string()))?;
        let output = recent_terminal_output(
            self.terminal_buffer_tail_for_session(session_id),
            lines.clamp(1, 500),
        );
        to_value(TerminalRecentOutputResult {
            session_id: session_id.to_string(),
            output,
        })
    }
}

fn session_kind_name(kind: SessionKind) -> &'static str {
    match kind {
        SessionKind::LocalPty => "local",
        SessionKind::Ssh => "ssh",
        SessionKind::Et => "et",
        SessionKind::Mosh => "mosh",
        SessionKind::Telnet => "telnet",
        SessionKind::RawTcp => "raw_tcp",
        SessionKind::Serial => "serial",
        SessionKind::Rdp => "rdp",
        SessionKind::Vnc => "vnc",
        SessionKind::Spice => "spice",
        SessionKind::AdbShell => "adb_shell",
        SessionKind::AdbFiles => "adb_files",
        SessionKind::AdbScreen => "adb_screen",
        SessionKind::Ftp => "ftp",
    }
}

fn execution_profile_name(profile: AiExecutionProfile) -> &'static str {
    match profile {
        AiExecutionProfile::Disabled => "disabled",
        AiExecutionProfile::Auto | AiExecutionProfile::SendOnly => "send_only",
        AiExecutionProfile::Posix => "posix",
        AiExecutionProfile::Powershell => "powershell",
        AiExecutionProfile::Cmd => "cmd",
    }
}

pub(in crate::features) fn connection_type_name(
    connection: &ConnectionType,
) -> Option<&'static str> {
    match connection {
        ConnectionType::Ssh { .. } => Some("ssh"),
        ConnectionType::Sftp { .. } => Some("sftp"),
        ConnectionType::Et { .. } => Some("et"),
        ConnectionType::Mosh { .. } => Some("mosh"),
        ConnectionType::LocalTerminal { .. } => Some("local_terminal"),
        ConnectionType::Telnet { .. } => Some("telnet"),
        ConnectionType::Serial { .. } => Some("serial"),
        ConnectionType::Adb { .. } => Some("adb"),
        ConnectionType::Rdp { .. }
        | ConnectionType::Vnc { .. }
        | ConnectionType::Spice { .. }
        | ConnectionType::Ftp { .. }
        | ConnectionType::Browser { .. } => None,
    }
}

pub(in crate::features) fn connection_group_path(
    group_id: Option<&str>,
    groups: &HashMap<&str, &Group>,
) -> Vec<String> {
    let mut path = Vec::new();
    let mut visited = HashSet::new();
    let mut current = group_id;
    while let Some(id) = current {
        if !visited.insert(id.to_string()) {
            break;
        }
        let Some(group) = groups.get(id) else {
            break;
        };
        path.push(group.name.clone());
        current = group.parent_id.as_deref();
    }
    path.reverse();
    path
}
