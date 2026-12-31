use std::collections::HashSet;

use nyaterm_remote_desktop::{RDP_ALL_DRIVES, parse_rdp_drive_letters};
use nyaterm_ui::ChildWindowSlot;

use super::super::connection_runtime::ConnectionEditorToggle;
use super::password::STORED_PASSWORD_PLACEHOLDER;
use crate::models::{
    ConnectionEditorField, ConnectionEditorPasswordSource, ConnectionEditorSelect,
    ConnectionEditorSshAlgorithmTab, ConnectionEditorState, ConnectionGroupEditorState,
    ConnectionKindTab, ConnectionPasswordEdit, local_drive_letters,
};

pub(super) fn clear_connection_editor_runtime_state(
    draft: &mut Option<ConnectionEditorState>,
    icon_picker_open: &mut bool,
    group_select_open: &mut bool,
    window: &mut ChildWindowSlot,
) {
    *icon_picker_open = false;
    *group_select_open = false;
    *draft = None;
    window.clear();
}

pub(super) fn select_saved_connection_after_editor_save(
    selected_ids: &mut HashSet<String>,
    last_selected_id: &mut Option<String>,
    expanded_group_ids: &mut HashSet<String>,
    connection_id: String,
    group_id: Option<String>,
) {
    selected_ids.clear();
    selected_ids.insert(connection_id.clone());
    *last_selected_id = Some(connection_id);
    if let Some(group_id) = group_id {
        expanded_group_ids.insert(group_id);
    }
}

pub(super) fn connection_editor_inline_panel_draft(
    draft: &Option<ConnectionEditorState>,
    has_window: bool,
    window_open_pending: bool,
) -> Option<ConnectionEditorState> {
    if has_window || window_open_pending {
        return None;
    }
    draft.clone()
}

pub(super) fn set_connection_editor_icon(
    draft: &mut Option<ConnectionEditorState>,
    icon: Option<&str>,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    editor.icon = icon
        .map(str::trim)
        .filter(|icon| !icon.is_empty())
        .map(ToOwned::to_owned);
    // Choosing an icon by hand is an explicit decision, so stop letting the
    // remote system overwrite it. Clearing the icon hands control back.
    editor.icon_auto_detect = editor.icon.is_none();
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn set_connection_editor_icon_auto_detect(
    draft: &mut Option<ConnectionEditorState>,
    enabled: bool,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    if editor.icon_auto_detect == enabled {
        return false;
    }
    editor.icon_auto_detect = enabled;
    true
}

/// Identify a device-derived name when switching away from the serial kind.
fn name_restates_device(name: &str, port: &str, baud_rate: &str) -> bool {
    crate::models::serial_name_restates_device(name, port, baud_rate.parse().unwrap_or_default())
}

/// Forget a title that only restated the device, unless the user typed it.
///
/// Switching kind would otherwise carry `COM7 @ 115200` into an SSH draft as if
/// it were the name the user chose there.
pub(in crate::features) fn drop_device_name(
    editor: &mut ConnectionEditorState,
    previous_port: &str,
    previous_baud_rate: &str,
) {
    if name_restates_device(&editor.name, previous_port, previous_baud_rate) {
        editor.name.clear();
    }
}

/// Title a brand-new serial draft shows before any device is picked for it.
///
/// The first device in the list counts as picked, so the title is there from the
/// moment the serial tab opens rather than only after a manual change.
pub(in crate::features) fn adopt_serial_device_name(editor: &mut ConnectionEditorState) {
    if editor.defaults_mode
        || editor.id.is_some()
        || editor.kind != ConnectionKindTab::Serial
        || !editor.name.trim().is_empty()
    {
        return;
    }
    editor.name = crate::models::serial_connection_name(&editor.serial_port, &editor.baud_rate)
        .unwrap_or_default();
}

pub(super) fn set_connection_editor_select_value(
    draft: &mut Option<ConnectionEditorState>,
    select: ConnectionEditorSelect,
    value: Option<String>,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    match select {
        ConnectionEditorSelect::Authentication => {
            editor.auth_mode = value.unwrap_or_else(|| "password".to_string());
        }
        ConnectionEditorSelect::SshAgentEndpoint => {
            editor.agent_endpoint = match value.as_deref() {
                Some("environment") => nyaterm_core::SshAgentEndpoint::Environment {
                    variable: "SSH_AUTH_SOCK".to_string(),
                },
                Some("pageant") => nyaterm_core::SshAgentEndpoint::Pageant,
                Some("windows_openssh") => nyaterm_core::SshAgentEndpoint::WindowsOpenSsh,
                Some("unix_socket") => nyaterm_core::SshAgentEndpoint::UnixSocket {
                    path: String::new(),
                },
                _ => nyaterm_core::SshAgentEndpoint::Auto,
            };
        }
        ConnectionEditorSelect::SshAgentForwardingPolicy => {
            editor.agent_forwarding_config.policy = match value.as_deref() {
                Some("all") => {
                    editor.agent_allow_all_confirmed = false;
                    nyaterm_core::SshAgentForwardingPolicy::All
                }
                _ => nyaterm_core::SshAgentForwardingPolicy::Allowlist {
                    fingerprints: match &editor.agent_forwarding_config.policy {
                        nyaterm_core::SshAgentForwardingPolicy::Allowlist { fingerprints } => {
                            fingerprints.clone()
                        }
                        nyaterm_core::SshAgentForwardingPolicy::All => Vec::new(),
                    },
                },
            };
        }
        ConnectionEditorSelect::FtpPassiveMode => {
            editor.ftp_passive_mode = value.unwrap_or_else(|| "auto".to_string());
        }
        ConnectionEditorSelect::BrowserOpenMode => {
            // The draft holds the stored string, not the parsed enum, so a value
            // written by a newer build survives unless the user picks another.
            editor.browser_open_mode = value
                .unwrap_or_else(|| nyaterm_core::browser::BrowserOpenMode::STORED_AUTO.to_string());
        }
        ConnectionEditorSelect::FtpFilenameEncodingMode => {
            editor.ftp_filename_encoding_mode = value.unwrap_or_else(|| "auto".to_string());
        }
        ConnectionEditorSelect::FtpFilenameEncoding => {
            editor.ftp_filename_encoding = value.unwrap_or_else(|| "UTF-8".to_string());
        }
        ConnectionEditorSelect::FtpSecurityMode => {
            let mode = value
                .unwrap_or_else(|| "none".to_string())
                .trim()
                .to_ascii_lowercase();
            let port = editor.port.trim().to_string();
            if mode == "implicit" && (port.is_empty() || port == "21") {
                editor.port = "990".to_string();
            } else if mode != "implicit" && port == "990" {
                editor.port = "21".to_string();
            }
            editor.ftp_security_mode = mode;
        }
        ConnectionEditorSelect::FtpTlsVersion => {
            editor.ftp_tls_version = value.unwrap_or_else(|| "auto".to_string());
        }
        ConnectionEditorSelect::Group => {
            editor.group_id = value;
            editor.new_group_name.clear();
            editor.pending_group_name = None;
            editor.pending_group_parent_id = None;
            editor.focused_field = ConnectionEditorField::Name;
        }
        ConnectionEditorSelect::SavedPassword => {
            if editor.kind.uses_account_identity() {
                editor.account_id = value;
                editor.password_id = None;
            } else {
                editor.password_id = value;
            }
        }
        ConnectionEditorSelect::Account => {
            editor.account_id = value;
            editor.password_id = None;
        }
        ConnectionEditorSelect::SshKey => editor.key_id = value,
        ConnectionEditorSelect::Otp => {
            editor.otp_id = value;
            if editor.otp_id.is_none() {
                editor.auto_fill_otp = false;
            }
        }
        ConnectionEditorSelect::Proxy => editor.choose_proxy(value),
        ConnectionEditorSelect::ProxyJump => editor.choose_jump(value),
        ConnectionEditorSelect::Backspace => {
            editor.backspace_mode = value.unwrap_or_else(|| "del".to_string());
        }
        ConnectionEditorSelect::Encoding => {
            editor.encoding = value.filter(|value| value != "global").unwrap_or_default();
        }
        ConnectionEditorSelect::SftpCwdFollowMode => {
            editor.sftp_cwd_follow_mode = value.unwrap_or_else(|| "shell_integration".to_string());
        }
        ConnectionEditorSelect::SftpPipelineDepth => {
            editor.sftp_pipeline_depth = value
                .and_then(|value| value.parse::<u32>().ok())
                .map(|value| value.clamp(4, 64));
        }
        ConnectionEditorSelect::SftpFilenameEncoding => {
            editor.sftp_filename_encoding = value
                .filter(|value| value != "terminal")
                .unwrap_or_default();
        }
        ConnectionEditorSelect::SshAlgorithmMode => {
            let mode = value.unwrap_or_else(|| "compatible".to_string());
            if mode == "gm" {
                let preset = &nyaterm_transport::supported_ssh_algorithms().gm;
                editor.ssh_algorithm_kex.clone_from(&preset.kex);
                editor.ssh_algorithm_ciphers.clone_from(&preset.ciphers);
                editor.ssh_algorithm_macs.clone_from(&preset.macs);
                editor.ssh_algorithm_host_keys.clone_from(&preset.host_keys);
            } else if mode == "custom" {
                let defaults = &nyaterm_transport::supported_ssh_algorithms().compatible;
                if editor.ssh_algorithm_kex.is_empty() {
                    editor.ssh_algorithm_kex.clone_from(&defaults.kex);
                }
                if editor.ssh_algorithm_ciphers.is_empty() {
                    editor.ssh_algorithm_ciphers.clone_from(&defaults.ciphers);
                }
                if editor.ssh_algorithm_macs.is_empty() {
                    editor.ssh_algorithm_macs.clone_from(&defaults.macs);
                }
                if editor.ssh_algorithm_host_keys.is_empty() {
                    editor
                        .ssh_algorithm_host_keys
                        .clone_from(&defaults.host_keys);
                }
            } else {
                editor.ssh_algorithm_kex.clear();
                editor.ssh_algorithm_ciphers.clear();
                editor.ssh_algorithm_macs.clear();
                editor.ssh_algorithm_host_keys.clear();
            }
            // "gm" is an editor action, never a persisted algorithm mode.
            editor.ssh_algorithm_mode = if mode == "gm" { "custom".into() } else { mode };
        }
        ConnectionEditorSelect::SshProfile => {
            editor.ssh_profile = match value.as_deref() {
                Some("network_device") => nyaterm_core::SshProfile::NetworkDevice,
                _ => nyaterm_core::SshProfile::Standard,
            };
        }
        ConnectionEditorSelect::SshTerminalType => {
            editor.terminal_type = match value.as_deref() {
                Some("xterm-256color") => Some(nyaterm_core::SshTerminalType::Xterm256Color),
                Some("xterm") => Some(nyaterm_core::SshTerminalType::Xterm),
                Some("vt100") => Some(nyaterm_core::SshTerminalType::Vt100),
                Some("vt220") => Some(nyaterm_core::SshTerminalType::Vt220),
                Some("ansi") => Some(nyaterm_core::SshTerminalType::Ansi),
                Some("linux") => Some(nyaterm_core::SshTerminalType::Linux),
                _ => None,
            };
        }
        ConnectionEditorSelect::RdpBackend => {
            let value = value.unwrap_or_else(|| "builtin".to_string());
            if !cfg!(windows) && matches!(value.as_str(), "windows" | "mstsc") {
                return false;
            }
            editor.rdp_backend = value;
            editor.normalize_rdp_backend_settings();
        }
        ConnectionEditorSelect::RdpCertificatePolicy => {
            if !editor.uses_windows_rdp() {
                editor.rdp_security.certificate_policy =
                    value.unwrap_or_else(|| "prompt".to_string());
            }
        }
        ConnectionEditorSelect::RdpDisplayMode => {
            editor.rdp_display.mode = value.unwrap_or_else(|| "fit-window".to_string());
        }
        ConnectionEditorSelect::RdpAudio => {
            editor.rdp_redirection.audio = value.unwrap_or_else(|| "no_audio".to_string());
        }
        ConnectionEditorSelect::VncSecurityMode => {
            editor.vnc_security.mode = value.unwrap_or_else(|| "auto".to_string());
        }
        ConnectionEditorSelect::VncScaleMode => {
            editor.vnc_display.scale_mode = value.unwrap_or_else(|| "fit".to_string());
        }
        ConnectionEditorSelect::RecordingAutoStart => {
            editor
                .recording
                .get_or_insert_with(Default::default)
                .auto_start = match value.as_deref() {
                Some("on") => Some(true),
                Some("off") => Some(false),
                _ => None,
            };
        }
        ConnectionEditorSelect::RecordingMode => {
            editor.recording.get_or_insert_with(Default::default).mode = match value.as_deref() {
                Some("raw") => Some(nyaterm_core::RecordingMode::Raw),
                Some("asciicast") => Some(nyaterm_core::RecordingMode::Asciicast),
                Some("transcript") => Some(nyaterm_core::RecordingMode::Transcript),
                _ => None,
            };
        }
        ConnectionEditorSelect::TelnetEnterMode => {
            editor.telnet_enter_mode = value.unwrap_or_else(|| "cr".to_string());
        }
        ConnectionEditorSelect::LocalAiExecutionProfile => {
            use nyaterm_core::AiExecutionProfile;
            editor.local_ai_execution_profile = match value.as_deref() {
                Some("auto") => AiExecutionProfile::Auto,
                Some("posix") => AiExecutionProfile::Posix,
                Some("powershell") => AiExecutionProfile::Powershell,
                Some("cmd") => AiExecutionProfile::Cmd,
                Some("send_only") => AiExecutionProfile::SendOnly,
                Some("disabled") => AiExecutionProfile::Disabled,
                _ => return false,
            };
        }
        ConnectionEditorSelect::Shell => {
            editor.shell_path = value.unwrap_or_else(|| "powershell.exe".to_string());
        }
        ConnectionEditorSelect::SerialPort => {
            match value.as_deref() {
                // The saved device stays as the connect-time default; the flag is
                // what decides whether the user is asked at all.
                Some(crate::models::SERIAL_PORT_ASK_AT_CONNECT) => {
                    editor.serial_prompt_port = true;
                }
                port => {
                    editor.serial_prompt_port = false;
                    editor.serial_port = port.unwrap_or_default().to_string();
                }
            }
        }
        ConnectionEditorSelect::BaudRate => {
            editor.baud_rate = value.unwrap_or_else(|| "115200".to_string());
        }
        ConnectionEditorSelect::DataBits => {
            editor.data_bits = value.unwrap_or_else(|| "8".to_string());
        }
        ConnectionEditorSelect::Parity => {
            editor.parity = value.unwrap_or_else(|| "none".to_string());
        }
        ConnectionEditorSelect::FlowControl => {
            use nyaterm_core::models::connection::SerialFlowControl;
            editor.flow_control = match value.as_deref() {
                Some("software") => SerialFlowControl::Software,
                Some("hardware") => SerialFlowControl::Hardware,
                _ => SerialFlowControl::None,
            };
        }
        ConnectionEditorSelect::StopBits => {
            editor.stop_bits = value.unwrap_or_else(|| "1".to_string());
        }
    }
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn set_connection_editor_password_source(
    draft: &mut Option<ConnectionEditorState>,
    source: ConnectionEditorPasswordSource,
    explicit: bool,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    editor.password_source = source;
    if explicit {
        editor.password_source_touched = true;
        editor.password_source_demoted = false;
    }
    editor.error = None;
    editor.field_errors.clear();
    true
}

fn ssh_algorithm_values_mut(
    editor: &mut ConnectionEditorState,
    tab: ConnectionEditorSshAlgorithmTab,
) -> &mut Vec<String> {
    match tab {
        ConnectionEditorSshAlgorithmTab::KeyExchange => &mut editor.ssh_algorithm_kex,
        ConnectionEditorSshAlgorithmTab::Ciphers => &mut editor.ssh_algorithm_ciphers,
        ConnectionEditorSshAlgorithmTab::Macs => &mut editor.ssh_algorithm_macs,
        ConnectionEditorSshAlgorithmTab::HostKeys => &mut editor.ssh_algorithm_host_keys,
    }
}

fn ssh_algorithm_is_supported(tab: ConnectionEditorSshAlgorithmTab, id: &str) -> bool {
    let supported = nyaterm_transport::supported_ssh_algorithms();
    let options = match tab {
        ConnectionEditorSshAlgorithmTab::KeyExchange => &supported.kex,
        ConnectionEditorSshAlgorithmTab::Ciphers => &supported.ciphers,
        ConnectionEditorSshAlgorithmTab::Macs => &supported.macs,
        ConnectionEditorSshAlgorithmTab::HostKeys => &supported.host_keys,
    };
    options.iter().any(|option| option.id == id)
}

pub(super) fn set_connection_editor_ssh_algorithm_tab(
    draft: &mut Option<ConnectionEditorState>,
    tab: ConnectionEditorSshAlgorithmTab,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    if editor.ssh_algorithm_tab == tab {
        return false;
    }
    editor.ssh_algorithm_tab = tab;
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn set_connection_editor_ssh_algorithm_enabled(
    draft: &mut Option<ConnectionEditorState>,
    tab: ConnectionEditorSshAlgorithmTab,
    id: &str,
    enabled: bool,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    if editor.ssh_algorithm_mode != "custom" {
        return false;
    }
    let values = ssh_algorithm_values_mut(editor, tab);
    let position = values.iter().position(|value| value == id);
    if enabled {
        if position.is_some() || !ssh_algorithm_is_supported(tab, id) {
            return false;
        }
        values.push(id.to_string());
    } else {
        let Some(position) = position else {
            return false;
        };
        if values.len() <= 1 {
            return false;
        }
        values.remove(position);
    }
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn move_connection_editor_ssh_algorithm(
    draft: &mut Option<ConnectionEditorState>,
    tab: ConnectionEditorSshAlgorithmTab,
    id: &str,
    direction: i8,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    if editor.ssh_algorithm_mode != "custom" {
        return false;
    }
    let values = ssh_algorithm_values_mut(editor, tab);
    let Some(index) = values.iter().position(|value| value == id) else {
        return false;
    };
    let target = if direction < 0 {
        index.checked_sub(1)
    } else if direction > 0 && index + 1 < values.len() {
        Some(index + 1)
    } else {
        None
    };
    let Some(target) = target else {
        return false;
    };
    values.swap(index, target);
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn add_connection_editor_agent_endpoint(
    draft: &mut Option<ConnectionEditorState>,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    if editor
        .agent_forwarding_config
        .sources
        .external_agent_endpoints
        .len()
        >= nyaterm_core::MAX_SSH_AGENT_FORWARDING_ENDPOINTS
    {
        return false;
    }
    editor
        .agent_forwarding_config
        .sources
        .external_agent_endpoints
        .push(nyaterm_core::SshAgentEndpoint::Auto);
    editor.agent_forwarding_config.sources.external_agent = true;
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn select_connection_editor_agent_endpoint(
    draft: &mut Option<ConnectionEditorState>,
    index: usize,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    if index
        >= editor
            .agent_forwarding_config
            .sources
            .external_agent_endpoints
            .len()
    {
        return false;
    }
    editor.agent_forwarding_endpoint_index = index;
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn set_connection_editor_agent_endpoint_type(
    draft: &mut Option<ConnectionEditorState>,
    index: usize,
    value: &str,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    let Some(endpoint) = editor
        .agent_forwarding_config
        .sources
        .external_agent_endpoints
        .get_mut(index)
    else {
        return false;
    };
    *endpoint = match value {
        "environment" => nyaterm_core::SshAgentEndpoint::Environment {
            variable: "SSH_AUTH_SOCK".to_string(),
        },
        "unix_socket" => nyaterm_core::SshAgentEndpoint::UnixSocket {
            path: String::new(),
        },
        "pageant" => nyaterm_core::SshAgentEndpoint::Pageant,
        "windows_openssh" => nyaterm_core::SshAgentEndpoint::WindowsOpenSsh,
        _ => nyaterm_core::SshAgentEndpoint::Auto,
    };
    editor.agent_forwarding_endpoint_index = index;
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn remove_connection_editor_agent_endpoint(
    draft: &mut Option<ConnectionEditorState>,
    index: usize,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    let endpoints = &mut editor
        .agent_forwarding_config
        .sources
        .external_agent_endpoints;
    if index >= endpoints.len() {
        return false;
    }
    endpoints.remove(index);
    editor.agent_forwarding_endpoint_index = editor
        .agent_forwarding_endpoint_index
        .min(endpoints.len().saturating_sub(1));
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn move_connection_editor_agent_endpoint(
    draft: &mut Option<ConnectionEditorState>,
    index: usize,
    direction: i8,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    let endpoints = &mut editor
        .agent_forwarding_config
        .sources
        .external_agent_endpoints;
    let target = if direction < 0 {
        index.checked_sub(1)
    } else if direction > 0 && index + 1 < endpoints.len() {
        Some(index + 1)
    } else {
        None
    };
    let Some(target) = target else {
        return false;
    };
    endpoints.swap(index, target);
    editor.agent_forwarding_endpoint_index = target;
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn toggle_connection_editor_agent_allowlist_fingerprint(
    draft: &mut Option<ConnectionEditorState>,
    fingerprint: &str,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    let limit = match editor.agent_picker_purpose {
        crate::models::connections::AgentIdentityPickerPurpose::Authentication => {
            nyaterm_core::models::connection::agent_auth::MAX_SSH_AGENT_AUTH_IDENTITIES
        }
        crate::models::connections::AgentIdentityPickerPurpose::Forwarding => {
            nyaterm_core::MAX_SSH_AGENT_FORWARDING_IDENTITIES
        }
    };
    let fingerprints = match editor.agent_picker_purpose {
        crate::models::connections::AgentIdentityPickerPurpose::Authentication => {
            let nyaterm_core::models::connection::agent_auth::SshAgentAuthPolicy::Allowlist {
                fingerprints,
            } = &mut editor.agent_auth_policy
            else {
                return false;
            };
            fingerprints
        }
        crate::models::connections::AgentIdentityPickerPurpose::Forwarding => {
            let nyaterm_core::SshAgentForwardingPolicy::Allowlist { fingerprints } =
                &mut editor.agent_forwarding_config.policy
            else {
                return false;
            };
            fingerprints
        }
    };
    let fingerprint = fingerprint.trim();
    if fingerprint.is_empty() {
        return false;
    }
    if let Some(index) = fingerprints.iter().position(|value| value == fingerprint) {
        fingerprints.remove(index);
    } else if fingerprints.len() < limit {
        fingerprints.push(fingerprint.to_string());
    } else {
        return false;
    }
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn set_connection_editor_kind(
    draft: &mut Option<ConnectionEditorState>,
    kind: ConnectionKindTab,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    editor.kind = kind;
    if kind == ConnectionKindTab::Sftp {
        // The SFTP connection type *is* the file session, so its shared
        // `sftp.enabled` switch is implied and never user-editable.
        editor.sftp_enabled = true;
    }
    if editor.defaults_mode {
        // The basic tab does not exist in defaults mode; land on its first
        // replacement instead.
        editor.section = crate::models::ConnectionEditorSection::for_kind(kind, true)
            .first()
            .copied()
            .unwrap_or(crate::models::ConnectionEditorSection::Network);
        editor.focused_field = ConnectionEditorField::Port;
    } else {
        editor.section = crate::models::ConnectionEditorSection::Basic;
        editor.focused_field = ConnectionEditorField::Name;
    }
    editor.port = match kind {
        ConnectionKindTab::Et
        | ConnectionKindTab::Mosh
        | ConnectionKindTab::Ssh
        | ConnectionKindTab::Sftp => {
            if editor.port.trim().is_empty() || editor.port == "23" {
                "22".to_string()
            } else {
                editor.port.clone()
            }
        }
        ConnectionKindTab::Telnet => {
            if editor.port.trim().is_empty() || editor.port == "22" {
                "23".to_string()
            } else {
                editor.port.clone()
            }
        }
        ConnectionKindTab::Ftp => {
            if editor.port.trim().is_empty()
                || editor.port == "22"
                || editor.port == "23"
                || editor.port == "3389"
                || editor.port == "5900"
            {
                "21".to_string()
            } else {
                editor.port.clone()
            }
        }
        ConnectionKindTab::Rdp => {
            if editor.port.trim().is_empty() || editor.port == "22" || editor.port == "23" {
                "3389".to_string()
            } else {
                editor.port.clone()
            }
        }
        ConnectionKindTab::Adb => "5555".to_string(),
        ConnectionKindTab::Spice => "5901".to_string(),
        ConnectionKindTab::Vnc => {
            if editor.port.trim().is_empty()
                || editor.port == "22"
                || editor.port == "23"
                || editor.port == "3389"
            {
                "5900".to_string()
            } else {
                editor.port.clone()
            }
        }
        _ => editor.port.clone(),
    };
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn commit_connection_editor_new_group(
    draft: &mut Option<ConnectionEditorState>,
    required_message: String,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    let name = editor.new_group_name.trim().to_string();
    if name.is_empty() {
        editor.error = Some(required_message);
        return true;
    }
    editor.pending_group_parent_id = if editor.pending_group_name.is_some() {
        editor.pending_group_parent_id.clone()
    } else {
        editor.group_id.clone()
    };
    editor.pending_group_name = Some(name);
    editor.group_id = None;
    editor.new_group_name.clear();
    editor.focused_field = ConnectionEditorField::Name;
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn set_connection_editor_serial_prompt_baud_rate(
    draft: &mut Option<ConnectionEditorState>,
    ask: bool,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    if editor.serial_prompt_baud_rate == ask {
        return false;
    }
    editor.serial_prompt_baud_rate = ask;
    true
}

pub(super) fn toggle_connection_editor_flag(
    draft: &mut Option<ConnectionEditorState>,
    flag: ConnectionEditorToggle,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    match flag {
        ConnectionEditorToggle::AutoFillOtp => {
            editor.auto_fill_otp = editor.otp_id.is_some() && !editor.auto_fill_otp;
        }
        ConnectionEditorToggle::DynamicTabTitle => {
            editor.dynamic_tab_title = !editor.dynamic_tab_title;
        }
        ConnectionEditorToggle::AllowShortRsaHostKeys => {
            editor.allow_short_rsa_host_keys = !editor.allow_short_rsa_host_keys;
        }
        ConnectionEditorToggle::SshCompatibilityMode => {
            editor.ssh_compatibility_mode = !editor.ssh_compatibility_mode;
        }
        ConnectionEditorToggle::X11 => editor.x11_forwarding = !editor.x11_forwarding,
        ConnectionEditorToggle::AgentForwarding => {
            editor.agent_forwarding_config.enabled = !editor.agent_forwarding_config.enabled;
            if editor.agent_forwarding_config.enabled
                && matches!(
                    editor.agent_forwarding_config.policy,
                    nyaterm_core::SshAgentForwardingPolicy::All
                )
            {
                editor.agent_allow_all_confirmed = false;
            }
        }
        ConnectionEditorToggle::AgentExternal => {
            let enabled = !editor.agent_forwarding_config.sources.external_agent;
            editor.agent_forwarding_config.sources.external_agent = enabled;
            // Match the Tauri form by seeding the common platform endpoint the
            // first time external Agent forwarding is enabled.
            if enabled
                && editor
                    .agent_forwarding_config
                    .sources
                    .external_agent_endpoints
                    .is_empty()
            {
                editor
                    .agent_forwarding_config
                    .sources
                    .external_agent_endpoints
                    .push(default_ssh_agent_forwarding_endpoint());
                editor.agent_forwarding_endpoint_index = 0;
            }
        }
        ConnectionEditorToggle::AgentStoredKeys => {
            editor.agent_forwarding_config.sources.stored_keys =
                !editor.agent_forwarding_config.sources.stored_keys;
        }
        ConnectionEditorToggle::SftpEnabled => editor.sftp_enabled = !editor.sftp_enabled,
        ConnectionEditorToggle::SftpCompatibilityMode => {
            editor.sftp_compatibility_mode = !editor.sftp_compatibility_mode;
        }
        ConnectionEditorToggle::FtpAsciiMode => editor.ftp_ascii_mode = !editor.ftp_ascii_mode,
        ConnectionEditorToggle::DisableSerialRawColors => {
            editor.disable_raw_colors = !editor.disable_raw_colors;
        }
        ConnectionEditorToggle::RawTcp => {
            editor.raw_tcp_cli = !editor.raw_tcp_cli;
        }
        ConnectionEditorToggle::BrowserAllowInvalidCertificates => {
            editor.browser_allow_invalid_certificates = !editor.browser_allow_invalid_certificates;
        }
        ConnectionEditorToggle::LocalEcho => editor.local_echo = !editor.local_echo,
        ConnectionEditorToggle::LocalLineEdit => {
            editor.local_line_edit = !editor.local_line_edit;
        }
        ConnectionEditorToggle::ForceCharacterAtATime => {
            editor.force_character_at_a_time = !editor.force_character_at_a_time;
        }
        ConnectionEditorToggle::SendNaws => {
            if !editor.raw_tcp_cli {
                editor.send_naws = !editor.send_naws;
            }
        }
        ConnectionEditorToggle::SendSga => {
            if !editor.raw_tcp_cli {
                editor.send_sga = !editor.send_sga;
            }
        }
        ConnectionEditorToggle::TelnetAutoLoginEnabled => {
            editor.telnet_auto_login_enabled = !editor.telnet_auto_login_enabled;
        }
        ConnectionEditorToggle::TelnetAutoLoginSendWakeEnter => {
            editor.telnet_auto_login_send_wake_enter = !editor.telnet_auto_login_send_wake_enter;
        }
        ConnectionEditorToggle::PostLoginInterpretEscapes => {
            editor.post_login_interpret_escapes = !editor.post_login_interpret_escapes;
        }
        ConnectionEditorToggle::PostLogin => {
            editor.post_login_enabled = !editor.post_login_enabled;
            if editor.post_login_enabled
                && editor.post_login_interactive_enabled
                && editor.post_login_steps.is_empty()
            {
                editor.post_login_steps.push(default_post_login_step());
            }
        }
        ConnectionEditorToggle::RdpUseNla => {
            editor.rdp_security.use_nla = !editor.rdp_security.use_nla;
        }
        ConnectionEditorToggle::RdpAdministrativeSession => {
            editor.rdp_security.administrative_session =
                !editor.rdp_security.administrative_session;
        }
        ConnectionEditorToggle::RdpSwapControlCommand => {
            editor.rdp_swap_control_command = !editor.rdp_swap_control_command;
        }
        ConnectionEditorToggle::RdpRedirectDrives => {
            editor.rdp_redirection.drives = !editor.rdp_redirection.drives;
        }
        ConnectionEditorToggle::RdpCustomDriveToggled => {
            // Checking the box seeds a usable default path; unchecking clears
            // it so the share is not announced. An empty string is the single
            // source of truth for "custom directory disabled".
            editor.rdp_redirection.custom_drive_path =
                if editor.rdp_redirection.custom_drive_path.trim().is_empty() {
                    dirs::home_dir()
                        .map(|path| path.to_string_lossy().into_owned())
                        .unwrap_or_default()
                } else {
                    String::new()
                };
        }
        ConnectionEditorToggle::RdpRedirectDriveLetter(letter) => {
            // Toggle within the drives the editor actually shows. Expanding a
            // wildcard to all 26 letters would advertise drives absent on this
            // machine, which appear as inaccessible in the remote session.
            let available = local_drive_letters();
            let mut selected: Vec<char> =
                if editor.rdp_redirection.drive_letters.trim() == RDP_ALL_DRIVES {
                    available.clone()
                } else {
                    parse_rdp_drive_letters(&editor.rdp_redirection.drive_letters)
                        .into_iter()
                        .filter(|value| available.contains(value))
                        .collect()
                };
            if let Some(index) = selected.iter().position(|value| *value == letter) {
                selected.remove(index);
            } else {
                selected.push(letter);
                selected.sort_unstable();
            }
            editor.rdp_redirection.drive_letters = if !selected.is_empty() && selected == available
            {
                RDP_ALL_DRIVES.to_string()
            } else {
                selected.into_iter().collect()
            };
        }
        ConnectionEditorToggle::RdpRedirectPrinters => {
            editor.rdp_redirection.printers = !editor.rdp_redirection.printers;
        }
        ConnectionEditorToggle::RdpRedirectPorts => {
            editor.rdp_redirection.ports = !editor.rdp_redirection.ports;
        }
        ConnectionEditorToggle::RdpRedirectSmartcards => {
            editor.rdp_redirection.smartcards = !editor.rdp_redirection.smartcards;
        }
        ConnectionEditorToggle::RdpRedirectMicrophone => {
            editor.rdp_redirection.microphone = !editor.rdp_redirection.microphone;
        }
        ConnectionEditorToggle::RdpRedirectClipboard => {
            editor.rdp_redirection.clipboard = !editor.rdp_redirection.clipboard;
            // Keep the legacy mode field in sync so the built-in helper sees it.
            editor.rdp_clipboard.mode = if editor.rdp_redirection.clipboard {
                "text-and-files".to_string()
            } else {
                "disabled".to_string()
            };
        }
        ConnectionEditorToggle::RdpReconnect => {
            editor.rdp_reconnect.enabled = !editor.rdp_reconnect.enabled;
        }
        ConnectionEditorToggle::RdpGraphicsPipeline => {
            editor.rdp_display.graphics_pipeline = !editor.rdp_display.graphics_pipeline;
        }
        ConnectionEditorToggle::RdpDisplayWallpaper => {
            editor.rdp_display.display_wallpaper = !editor.rdp_display.display_wallpaper;
        }
        ConnectionEditorToggle::RdpDisplayThemes => {
            editor.rdp_display.display_themes = !editor.rdp_display.display_themes;
        }
        ConnectionEditorToggle::RdpFontSmoothing => {
            editor.rdp_display.enable_font_smoothing = !editor.rdp_display.enable_font_smoothing;
        }
        ConnectionEditorToggle::RdpDesktopComposition => {
            editor.rdp_display.enable_desktop_composition =
                !editor.rdp_display.enable_desktop_composition;
        }
        // The four below are stored in the same direction the remote protocol
        // reads them: switching them on asks the server to stop drawing the effect.
        ConnectionEditorToggle::RdpFullWindowDrag => {
            editor.rdp_display.disable_full_window_drag =
                !editor.rdp_display.disable_full_window_drag;
        }
        ConnectionEditorToggle::RdpMenuAnimations => {
            editor.rdp_display.disable_menu_animations =
                !editor.rdp_display.disable_menu_animations;
        }
        ConnectionEditorToggle::RdpCursorShadow => {
            editor.rdp_display.disable_cursor_shadow = !editor.rdp_display.disable_cursor_shadow;
        }
        ConnectionEditorToggle::RdpCursorBlinking => {
            editor.rdp_display.disable_cursor_blinking =
                !editor.rdp_display.disable_cursor_blinking;
        }
        ConnectionEditorToggle::SpiceRequireTls => {
            editor.spice.settings.security.require_tls = !editor.spice.settings.security.require_tls
        }
        ConnectionEditorToggle::SpiceDynamicResolution => {
            editor.spice.settings.dynamic_resolution = !editor.spice.settings.dynamic_resolution
        }
        ConnectionEditorToggle::SpiceFitWindow => {
            editor.spice.settings.fit_window = !editor.spice.settings.fit_window
        }
        ConnectionEditorToggle::SpiceViewOnly => {
            editor.spice.settings.view_only = !editor.spice.settings.view_only
        }
        ConnectionEditorToggle::SpiceAudio => {
            editor.spice.settings.audio_playback = !editor.spice.settings.audio_playback
        }
        ConnectionEditorToggle::SpiceFileTransfer => {
            editor.spice.settings.file_transfer = !editor.spice.settings.file_transfer
        }
        ConnectionEditorToggle::SpiceClipboardToGuest
        | ConnectionEditorToggle::SpiceClipboardFromGuest => {
            use nyaterm_core::spice::settings::SpiceClipboardMode;
            let current = editor.spice.settings.clipboard;
            let send =
                current.can_send() ^ matches!(flag, ConnectionEditorToggle::SpiceClipboardToGuest);
            let receive = current.can_receive()
                ^ matches!(flag, ConnectionEditorToggle::SpiceClipboardFromGuest);
            editor.spice.settings.clipboard = match (send, receive) {
                (true, true) => SpiceClipboardMode::Bidirectional,
                (true, false) => SpiceClipboardMode::ToGuest,
                (false, true) => SpiceClipboardMode::FromGuest,
                (false, false) => SpiceClipboardMode::Disabled,
            };
        }
        ConnectionEditorToggle::VncClipboard => {
            editor.vnc_clipboard.enabled = !editor.vnc_clipboard.enabled;
        }
        ConnectionEditorToggle::VncReconnect => {
            editor.vnc_reconnect.enabled = !editor.vnc_reconnect.enabled;
        }
        ConnectionEditorToggle::VncShared => {
            editor.vnc_shared = !editor.vnc_shared;
        }
        ConnectionEditorToggle::VncViewOnly => {
            editor.vnc_view_only = !editor.vnc_view_only;
        }
        ConnectionEditorToggle::RecordingUseGlobal => {
            if editor.recording.is_some() {
                editor.recording = None;
            } else {
                editor.recording = Some(Default::default());
            }
        }
    }
    editor.error = None;
    editor.field_errors.clear();
    true
}

fn default_ssh_agent_forwarding_endpoint() -> nyaterm_core::SshAgentEndpoint {
    #[cfg(windows)]
    {
        nyaterm_core::SshAgentEndpoint::WindowsOpenSsh
    }
    #[cfg(not(windows))]
    {
        nyaterm_core::SshAgentEndpoint::Environment {
            variable: "SSH_AUTH_SOCK".to_string(),
        }
    }
}

pub(super) fn insert_connection_editor_description_newline(
    draft: &mut Option<ConnectionEditorState>,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    if editor.focused_field != ConnectionEditorField::Description {
        return false;
    }
    editor.description.push('\n');
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn set_connection_editor_error(
    draft: &mut Option<ConnectionEditorState>,
    error: String,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    editor.error = Some(error);
    true
}

pub(super) fn apply_connection_editor_shell_path(
    draft: &mut Option<ConnectionEditorState>,
    shell_path: String,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    editor.shell_path = shell_path;
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn apply_connection_editor_working_dir(
    draft: &mut Option<ConnectionEditorState>,
    working_dir: String,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    editor.working_dir = working_dir;
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn apply_connection_editor_custom_drive_path(
    draft: &mut Option<ConnectionEditorState>,
    path: String,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    editor.rdp_redirection.custom_drive_path = path;
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn set_connection_group_editor_error(
    draft: &mut Option<ConnectionGroupEditorState>,
    error: String,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    editor.error = Some(error);
    true
}

/// Which draft strings become editable fields, and which are secrets.
///
/// Driven off the draft rather than a fixed list so a field that does not apply
/// to the current kind is simply never built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ConnectionEditorPlaceholder {
    Empty,
    I18n(&'static str),
    Literal(&'static str),
}

pub(super) fn editor_field_seeds(
    draft: &ConnectionEditorState,
) -> Vec<(
    ConnectionEditorField,
    String,
    bool,
    ConnectionEditorPlaceholder,
)> {
    use ConnectionEditorPlaceholder::{Empty, I18n, Literal};

    vec![
        (
            ConnectionEditorField::EtServerPath,
            draft.et.server_path.clone(),
            false,
            Literal("etterminal"),
        ),
        (
            ConnectionEditorField::EtTcpHost,
            draft.et.tcp_host.clone(),
            false,
            Empty,
        ),
        (
            ConnectionEditorField::EtTcpPort,
            draft.et.tcp_port.clone(),
            false,
            Literal("2022"),
        ),
        (
            ConnectionEditorField::MoshServerPath,
            draft.mosh.server_path.clone(),
            false,
            Literal("mosh-server"),
        ),
        (
            ConnectionEditorField::MoshUdpHost,
            draft.mosh.udp_host.clone(),
            false,
            Empty,
        ),
        (
            ConnectionEditorField::MoshPortStart,
            draft.mosh.port_start.clone(),
            false,
            Literal("60000"),
        ),
        (
            ConnectionEditorField::MoshPortEnd,
            draft.mosh.port_end.clone(),
            false,
            Literal("61000"),
        ),
        (
            ConnectionEditorField::AndroidMaxSize,
            draft.android_screen.max_size.to_string(),
            false,
            Literal("1280"),
        ),
        (
            ConnectionEditorField::AndroidFps,
            draft.android_screen.max_fps.to_string(),
            false,
            Literal("30"),
        ),
        (
            ConnectionEditorField::AndroidBitRate,
            (f64::from(draft.android_screen.bit_rate) / 1_000_000.0).to_string(),
            false,
            Literal("8"),
        ),
        (
            ConnectionEditorField::Name,
            draft.name.clone(),
            false,
            Empty,
        ),
        (
            ConnectionEditorField::NewTag,
            draft.new_tag.clone(),
            false,
            if draft.tags.is_empty() {
                I18n("dialog.tagsPlaceholder")
            } else {
                Empty
            },
        ),
        (
            ConnectionEditorField::Description,
            draft.description.clone(),
            false,
            I18n("dialog.descriptionPlaceholder"),
        ),
        (
            ConnectionEditorField::NewGroupName,
            draft.new_group_name.clone(),
            false,
            I18n("dialog.newGroupPlaceholder"),
        ),
        (
            ConnectionEditorField::Host,
            draft.host.clone(),
            false,
            Literal("192.168.1.100"),
        ),
        (
            ConnectionEditorField::BrowserUrl,
            draft.browser_url.clone(),
            false,
            Literal("https://192.168.1.1"),
        ),
        (
            ConnectionEditorField::Port,
            draft.port.clone(),
            false,
            Empty,
        ),
        (
            ConnectionEditorField::FtpInitialDirectory,
            draft.ftp_initial_directory.clone(),
            false,
            Empty,
        ),
        (
            ConnectionEditorField::FtpLocalInitialDirectory,
            draft.ftp_local_initial_directory.clone(),
            false,
            Empty,
        ),
        (
            ConnectionEditorField::FtpConnectTimeout,
            draft.ftp_connect_timeout_ms.clone(),
            false,
            Literal("15000"),
        ),
        (
            ConnectionEditorField::SftpInitialDirectory,
            draft.sftp_initial_directory.clone(),
            false,
            Literal("/var/www"),
        ),
        (
            ConnectionEditorField::SftpLocalInitialDirectory,
            draft.sftp_local_initial_directory.clone(),
            false,
            Empty,
        ),
        (
            ConnectionEditorField::Username,
            draft.username.clone(),
            false,
            Empty,
        ),
        (
            ConnectionEditorField::AgentEnvironmentVariable,
            match &draft.agent_endpoint {
                nyaterm_core::SshAgentEndpoint::Environment { variable } => variable.clone(),
                _ => "SSH_AUTH_SOCK".to_string(),
            },
            false,
            Literal("SSH_AUTH_SOCK"),
        ),
        (
            ConnectionEditorField::AgentUnixSocket,
            match &draft.agent_endpoint {
                nyaterm_core::SshAgentEndpoint::UnixSocket { path } => path.clone(),
                _ => String::new(),
            },
            false,
            Literal("/path/to/agent.sock"),
        ),
        (
            ConnectionEditorField::AgentForwardingEnvironmentVariable,
            forwarding_environment_variable(draft),
            false,
            Literal("SSH_AUTH_SOCK"),
        ),
        (
            ConnectionEditorField::AgentForwardingSocketPath,
            forwarding_socket_path(draft),
            false,
            Literal("/path/to/agent.sock"),
        ),
        (
            ConnectionEditorField::Domain,
            draft.domain.clone(),
            false,
            Empty,
        ),
        (
            ConnectionEditorField::Password,
            draft.password.expose_secret().to_owned(),
            true,
            if (draft.existing_password.is_some() || draft.existing_password_locked)
                && draft.password_edit == ConnectionPasswordEdit::Keep
                && draft.password.is_empty()
            {
                Literal(STORED_PASSWORD_PLACEHOLDER)
            } else {
                I18n("authForm.connectionPasswordEnter")
            },
        ),
        (
            ConnectionEditorField::ShellPath,
            draft.shell_path.clone(),
            false,
            I18n("dialog.shellPathPlaceholder"),
        ),
        (
            ConnectionEditorField::ShellArgs,
            draft.shell_args.clone(),
            false,
            I18n("dialog.shellArgsPlaceholder"),
        ),
        (
            ConnectionEditorField::WorkingDir,
            draft.working_dir.clone(),
            false,
            match draft.kind {
                ConnectionKindTab::Adb if draft.android_mtp => Literal("/"),
                ConnectionKindTab::Adb => I18n("android.directoryPlaceholder"),
                _ => I18n("dialog.workingDirPlaceholder"),
            },
        ),
        (
            ConnectionEditorField::SerialPort,
            draft.serial_port.clone(),
            false,
            I18n("dialog.serialPortPlaceholder"),
        ),
        (
            ConnectionEditorField::BaudRate,
            draft.baud_rate.clone(),
            false,
            I18n("dialog.customBaudRatePlaceholder"),
        ),
        (
            ConnectionEditorField::PostLoginCommand,
            draft.post_login_command.clone(),
            false,
            Literal("cd /opt/app"),
        ),
        (
            ConnectionEditorField::PostLoginDelay,
            draft.post_login_delay_ms.clone(),
            false,
            Empty,
        ),
        (
            ConnectionEditorField::SftpShellDetectionTimeout,
            draft.sftp_shell_detection_timeout_ms.clone(),
            false,
            Empty,
        ),
        (
            ConnectionEditorField::TelnetKeepAliveInterval,
            draft.telnet_keep_alive_interval_secs.clone(),
            false,
            Empty,
        ),
        (
            ConnectionEditorField::TelnetAutoLoginTimeout,
            draft.telnet_auto_login_timeout_ms.clone(),
            false,
            Empty,
        ),
        (
            ConnectionEditorField::TelnetAutoLoginUsernamePrompt,
            draft.telnet_auto_login_username_prompt_regex.clone(),
            false,
            I18n("dialog.telnetAutoLoginUsernamePromptPlaceholder"),
        ),
        (
            ConnectionEditorField::TelnetAutoLoginPasswordPrompt,
            draft.telnet_auto_login_password_prompt_regex.clone(),
            false,
            I18n("dialog.telnetAutoLoginPasswordPromptPlaceholder"),
        ),
        (
            ConnectionEditorField::TelnetAutoLoginSuccessPrompt,
            draft.telnet_auto_login_success_prompt_regex.clone(),
            false,
            I18n("dialog.telnetAutoLoginSuccessPromptPlaceholder"),
        ),
        (
            ConnectionEditorField::TelnetAutoLoginFailurePrompt,
            draft.telnet_auto_login_failure_prompt_regex.clone(),
            false,
            I18n("dialog.telnetAutoLoginFailurePromptPlaceholder"),
        ),
        (
            ConnectionEditorField::TelnetAutoLoginMaxRetries,
            draft.telnet_auto_login_max_retries.clone(),
            false,
            Empty,
        ),
        (
            ConnectionEditorField::RdpDisplayWidth,
            draft.rdp_display.width.to_string(),
            false,
            Empty,
        ),
        (
            ConnectionEditorField::RdpDisplayHeight,
            draft.rdp_display.height.to_string(),
            false,
            Empty,
        ),
        (
            ConnectionEditorField::RdpCustomDrivePath,
            // Linux/macOS have no letters: show the directory that will
            // actually be mapped, defaulting to home for legacy sessions.
            if draft.rdp_redirection.custom_drive_path.trim().is_empty() && !cfg!(windows) {
                dirs::home_dir()
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_default()
            } else {
                draft.rdp_redirection.custom_drive_path.clone()
            },
            false,
            I18n("dialog.rdpCustomDrivePlaceholder"),
        ),
        (
            ConnectionEditorField::RdpReconnectAttempts,
            draft.rdp_reconnect.max_attempts.to_string(),
            false,
            Empty,
        ),
        (
            ConnectionEditorField::SpiceTcpPort,
            draft.spice.tcp_port.clone(),
            false,
            Empty,
        ),
        (
            ConnectionEditorField::SpiceTlsPort,
            draft.spice.tls_port.clone(),
            false,
            Empty,
        ),
        (
            ConnectionEditorField::SpiceProxy,
            draft.spice.proxy.clone(),
            false,
            Empty,
        ),
        (
            ConnectionEditorField::SpiceCaPem,
            draft.spice.ca_pem.clone(),
            false,
            I18n("spice.caPemPlaceholder"),
        ),
        (
            ConnectionEditorField::SpiceCertificateSubject,
            draft.spice.certificate_subject.clone(),
            false,
            I18n("spice.certificateSubjectPlaceholder"),
        ),
        (
            ConnectionEditorField::SpiceReconnectAttempts,
            draft.spice.reconnect_attempts.clone(),
            false,
            Empty,
        ),
        (
            ConnectionEditorField::VncReconnectAttempts,
            draft.vnc_reconnect.max_attempts.to_string(),
            false,
            Empty,
        ),
    ]
}

pub(super) fn forwarding_endpoint_field_seeds(
    draft: &ConnectionEditorState,
) -> Vec<(usize, ConnectionEditorField, String, &'static str)> {
    draft
        .agent_forwarding_config
        .sources
        .external_agent_endpoints
        .iter()
        .enumerate()
        .filter_map(|(index, endpoint)| match endpoint {
            nyaterm_core::SshAgentEndpoint::Environment { variable } => Some((
                index,
                ConnectionEditorField::AgentForwardingEnvironmentVariable,
                variable.clone(),
                "SSH_AUTH_SOCK",
            )),
            nyaterm_core::SshAgentEndpoint::UnixSocket { path } => Some((
                index,
                ConnectionEditorField::AgentForwardingSocketPath,
                path.clone(),
                "/path/to/agent.sock",
            )),
            _ => None,
        })
        .collect()
}

pub(super) fn set_connection_editor_forwarding_endpoint_field(
    draft: &mut Option<ConnectionEditorState>,
    index: usize,
    field: ConnectionEditorField,
    text: String,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    let Some(endpoint) = editor
        .agent_forwarding_config
        .sources
        .external_agent_endpoints
        .get_mut(index)
    else {
        return false;
    };
    *endpoint = match field {
        ConnectionEditorField::AgentForwardingEnvironmentVariable => {
            nyaterm_core::SshAgentEndpoint::Environment { variable: text }
        }
        ConnectionEditorField::AgentForwardingSocketPath => {
            nyaterm_core::SshAgentEndpoint::UnixSocket { path: text }
        }
        _ => return false,
    };
    editor.error = None;
    editor.field_errors.clear();
    true
}

fn selected_forwarding_endpoint(
    draft: &ConnectionEditorState,
) -> Option<&nyaterm_core::SshAgentEndpoint> {
    draft
        .agent_forwarding_config
        .sources
        .external_agent_endpoints
        .get(draft.agent_forwarding_endpoint_index)
}

fn forwarding_environment_variable(draft: &ConnectionEditorState) -> String {
    match selected_forwarding_endpoint(draft) {
        Some(nyaterm_core::SshAgentEndpoint::Environment { variable }) => variable.clone(),
        _ => "SSH_AUTH_SOCK".to_string(),
    }
}

fn forwarding_socket_path(draft: &ConnectionEditorState) -> String {
    match selected_forwarding_endpoint(draft) {
        Some(nyaterm_core::SshAgentEndpoint::UnixSocket { path }) => path.clone(),
        _ => String::new(),
    }
}

/// Write an edited field back into the draft, clearing any stale validation.
///
/// Previously the error was cleared when a field took focus; a field now takes
/// focus on its own, so the edit itself is what says the message is out of date.
pub(super) fn set_connection_editor_field_text(
    draft: &mut ConnectionEditorState,
    field: ConnectionEditorField,
    text: String,
) {
    draft.error = None;
    draft.field_errors.clear();
    match field {
        ConnectionEditorField::Name => draft.name = text,
        ConnectionEditorField::NewTag => draft.new_tag = text,
        ConnectionEditorField::Description => draft.description = text,
        ConnectionEditorField::NewGroupName => draft.new_group_name = text,
        ConnectionEditorField::EtServerPath => draft.et.server_path = text,
        ConnectionEditorField::EtTcpHost => draft.et.tcp_host = text,
        ConnectionEditorField::EtTcpPort => draft.et.tcp_port = text,
        ConnectionEditorField::MoshServerPath => draft.mosh.server_path = text,
        ConnectionEditorField::MoshUdpHost => draft.mosh.udp_host = text,
        ConnectionEditorField::MoshPortStart => draft.mosh.port_start = text,
        ConnectionEditorField::MoshPortEnd => draft.mosh.port_end = text,
        ConnectionEditorField::Host => draft.host = text,
        // Stored exactly as typed; normalization happens on save, so the user's
        // spelling is not rewritten under the cursor.
        ConnectionEditorField::BrowserUrl => draft.browser_url = text,
        ConnectionEditorField::Port => draft.port = text,
        ConnectionEditorField::Username => {
            let changed = draft.username != text;
            draft.username = text;
            if changed && draft.account_id.is_some() && draft.kind.uses_account_identity() {
                draft.username_source = nyaterm_core::ConnectionUsernameSource::Connection;
            }
        }
        ConnectionEditorField::FtpInitialDirectory => draft.ftp_initial_directory = text,
        ConnectionEditorField::FtpLocalInitialDirectory => {
            draft.ftp_local_initial_directory = text;
        }
        ConnectionEditorField::FtpConnectTimeout => draft.ftp_connect_timeout_ms = text,
        ConnectionEditorField::SftpInitialDirectory => draft.sftp_initial_directory = text,
        ConnectionEditorField::SftpLocalInitialDirectory => {
            draft.sftp_local_initial_directory = text;
        }
        ConnectionEditorField::AgentEnvironmentVariable => {
            draft.agent_endpoint = nyaterm_core::SshAgentEndpoint::Environment { variable: text };
        }
        ConnectionEditorField::AgentUnixSocket => {
            draft.agent_endpoint = nyaterm_core::SshAgentEndpoint::UnixSocket { path: text };
        }
        ConnectionEditorField::AgentForwardingEnvironmentVariable => {
            if let Some(endpoint) = draft
                .agent_forwarding_config
                .sources
                .external_agent_endpoints
                .get_mut(draft.agent_forwarding_endpoint_index)
            {
                *endpoint = nyaterm_core::SshAgentEndpoint::Environment { variable: text };
            }
        }
        ConnectionEditorField::AgentForwardingSocketPath => {
            if let Some(endpoint) = draft
                .agent_forwarding_config
                .sources
                .external_agent_endpoints
                .get_mut(draft.agent_forwarding_endpoint_index)
            {
                *endpoint = nyaterm_core::SshAgentEndpoint::UnixSocket { path: text };
            }
        }
        ConnectionEditorField::Domain => draft.domain = text,
        ConnectionEditorField::Password => {
            if draft.password_account_id().is_some() || draft.password.expose_secret() == text {
                return;
            }
            draft.password_edit = if text.is_empty() {
                ConnectionPasswordEdit::Remove
            } else {
                ConnectionPasswordEdit::Replace
            };
            draft.password = text.into();
            draft.password_source = ConnectionEditorPasswordSource::Direct;
        }
        ConnectionEditorField::ShellPath => draft.shell_path = text,
        ConnectionEditorField::ShellArgs => draft.shell_args = text,
        ConnectionEditorField::WorkingDir => draft.working_dir = text,
        ConnectionEditorField::AndroidMaxSize => {
            draft.android_screen.max_size = text.parse().unwrap_or(0)
        }
        ConnectionEditorField::AndroidFps => {
            draft.android_screen.max_fps = text.parse().unwrap_or(0)
        }
        ConnectionEditorField::AndroidBitRate => {
            draft.android_screen.bit_rate = text
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v >= 0.1 && *v <= 100.0)
                .map(|v| (v * 1_000_000.0).round() as u32)
                .unwrap_or(0)
        }
        ConnectionEditorField::SerialPort => draft.serial_port = text,
        ConnectionEditorField::BaudRate => draft.baud_rate = text,
        ConnectionEditorField::PostLoginCommand => draft.post_login_command = text,
        ConnectionEditorField::PostLoginDelay => draft.post_login_delay_ms = text,
        ConnectionEditorField::SftpShellDetectionTimeout => {
            draft.sftp_shell_detection_timeout_ms = text
        }
        ConnectionEditorField::TelnetKeepAliveInterval => {
            draft.telnet_keep_alive_interval_secs = text;
        }
        ConnectionEditorField::TelnetAutoLoginTimeout => {
            draft.telnet_auto_login_timeout_ms = text;
        }
        ConnectionEditorField::TelnetAutoLoginUsernamePrompt => {
            draft.telnet_auto_login_username_prompt_regex = text;
        }
        ConnectionEditorField::TelnetAutoLoginPasswordPrompt => {
            draft.telnet_auto_login_password_prompt_regex = text;
        }
        ConnectionEditorField::TelnetAutoLoginSuccessPrompt => {
            draft.telnet_auto_login_success_prompt_regex = text;
        }
        ConnectionEditorField::TelnetAutoLoginFailurePrompt => {
            draft.telnet_auto_login_failure_prompt_regex = text;
        }
        ConnectionEditorField::TelnetAutoLoginMaxRetries => {
            draft.telnet_auto_login_max_retries = text;
        }
        ConnectionEditorField::RdpDisplayWidth => {
            if let Ok(value) = text.parse() {
                draft.rdp_display.width = value;
            }
        }
        ConnectionEditorField::RdpDisplayHeight => {
            if let Ok(value) = text.parse() {
                draft.rdp_display.height = value;
            }
        }
        ConnectionEditorField::RdpCustomDrivePath => {
            draft.rdp_redirection.custom_drive_path = text;
        }
        ConnectionEditorField::RdpReconnectAttempts => {
            if let Ok(value) = text.parse() {
                draft.rdp_reconnect.max_attempts = value;
            }
        }
        ConnectionEditorField::SpiceTcpPort => draft.spice.tcp_port = text,
        ConnectionEditorField::SpiceTlsPort => draft.spice.tls_port = text,
        ConnectionEditorField::SpiceProxy => draft.spice.proxy = text,
        ConnectionEditorField::SpiceCaPem => draft.spice.ca_pem = text,
        ConnectionEditorField::SpiceCertificateSubject => draft.spice.certificate_subject = text,
        ConnectionEditorField::SpiceReconnectAttempts => draft.spice.reconnect_attempts = text,
        ConnectionEditorField::VncReconnectAttempts => {
            if let Ok(value) = text.parse() {
                draft.vnc_reconnect.max_attempts = value;
            }
        }
    }
}

fn default_post_login_step() -> nyaterm_core::PostLoginStep {
    nyaterm_core::PostLoginStep {
        candidates: vec![nyaterm_core::PostLoginCandidate::default()],
        timeout_ms: 30_000,
        optional: false,
    }
}

pub(super) fn post_login_field_seeds(
    draft: &ConnectionEditorState,
) -> Vec<(String, String, ConnectionEditorPlaceholder)> {
    use ConnectionEditorPlaceholder::{I18n, Literal};

    draft
        .post_login_steps
        .iter()
        .enumerate()
        .flat_map(|(step_index, step)| {
            let mut values = vec![(
                format!("post-login-step-{step_index}-timeout"),
                step.timeout_ms.to_string(),
                Literal("30000"),
            )];
            for (candidate_index, candidate) in step.candidates.iter().enumerate() {
                let pattern_placeholder = match candidate.match_mode {
                    nyaterm_core::PostLoginMatchMode::Regex => {
                        I18n("dialog.postLoginRegexPlaceholder")
                    }
                    _ => I18n("dialog.postLoginPatternPlaceholder"),
                };
                values.push((
                    format!("post-login-step-{step_index}-candidate-{candidate_index}-pattern"),
                    candidate.pattern.clone(),
                    pattern_placeholder,
                ));
                if let nyaterm_core::PostLoginSend::Literal(value) = &candidate.send {
                    values.push((
                        format!("post-login-step-{step_index}-candidate-{candidate_index}-send"),
                        value.clone(),
                        I18n("dialog.postLoginSendPlaceholder"),
                    ));
                }
            }
            values
        })
        .collect()
}

pub(super) fn post_login_timeout_for_key(
    draft: &ConnectionEditorState,
    key: &str,
) -> Option<String> {
    let rest = key.strip_prefix("post-login-step-")?;
    let mut parts = rest.split('-');
    let step_index = parts.next()?.parse::<usize>().ok()?;
    if parts.next() != Some("timeout") || parts.next().is_some() {
        return None;
    }
    draft
        .post_login_steps
        .get(step_index)
        .map(|step| step.timeout_ms.to_string())
}

pub(super) fn set_connection_editor_post_login_interactive(
    draft: &mut Option<ConnectionEditorState>,
    interactive: bool,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    if editor.post_login_interactive_enabled == interactive
        && (!interactive || !editor.post_login_steps.is_empty())
    {
        return false;
    }
    editor.post_login_interactive_enabled = interactive;
    if interactive && editor.post_login_steps.is_empty() {
        editor.post_login_steps.push(default_post_login_step());
    }
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn set_connection_editor_post_login_field(
    draft: &mut Option<ConnectionEditorState>,
    key: &str,
    text: String,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    let Some(rest) = key.strip_prefix("post-login-step-") else {
        return false;
    };
    let mut parts = rest.split('-');
    let Ok(step_index) = parts.next().unwrap_or_default().parse::<usize>() else {
        return false;
    };
    let kind = parts.next();
    if kind != Some("candidate") {
        if kind == Some("timeout") {
            let Some(step) = editor.post_login_steps.get_mut(step_index) else {
                return false;
            };
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return false;
            }
            let Ok(value) = trimmed.parse::<u64>() else {
                return false;
            };
            step.timeout_ms = value.min(86_400_000);
            editor.error = None;
            editor.field_errors.clear();
            return true;
        }
        return false;
    }
    let Ok(candidate_index) = parts.next().unwrap_or_default().parse::<usize>() else {
        return false;
    };
    let Some(step) = editor.post_login_steps.get_mut(step_index) else {
        return false;
    };
    let Some(candidate) = step.candidates.get_mut(candidate_index) else {
        return false;
    };
    match parts.next() {
        Some("pattern") => candidate.pattern = text,
        Some("send") => {
            if let nyaterm_core::PostLoginSend::Literal(value) = &mut candidate.send {
                *value = text;
            } else {
                return false;
            }
        }
        _ => return false,
    }
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn add_connection_editor_post_login_step(
    draft: &mut Option<ConnectionEditorState>,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    editor.post_login_steps.push(default_post_login_step());
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn move_connection_editor_post_login_step(
    draft: &mut Option<ConnectionEditorState>,
    index: usize,
    direction: i8,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    let target = if direction < 0 {
        index.checked_sub(1)
    } else if direction > 0 && index + 1 < editor.post_login_steps.len() {
        Some(index + 1)
    } else {
        None
    };
    let Some(target) = target else {
        return false;
    };
    editor.post_login_steps.swap(index, target);
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn remove_connection_editor_post_login_step(
    draft: &mut Option<ConnectionEditorState>,
    index: usize,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    if editor.post_login_steps.len() <= 1 || index >= editor.post_login_steps.len() {
        return false;
    }
    editor.post_login_steps.remove(index);
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn add_connection_editor_post_login_candidate(
    draft: &mut Option<ConnectionEditorState>,
    step_index: usize,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    let Some(step) = editor.post_login_steps.get_mut(step_index) else {
        return false;
    };
    if step
        .candidates
        .iter()
        .any(|candidate| candidate.match_mode == nyaterm_core::PostLoginMatchMode::Immediate)
    {
        return false;
    }
    step.candidates
        .push(nyaterm_core::PostLoginCandidate::default());
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn move_connection_editor_post_login_candidate(
    draft: &mut Option<ConnectionEditorState>,
    step_index: usize,
    candidate_index: usize,
    direction: i8,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    let Some(step) = editor.post_login_steps.get_mut(step_index) else {
        return false;
    };
    let target = if direction < 0 {
        candidate_index.checked_sub(1)
    } else if direction > 0 && candidate_index + 1 < step.candidates.len() {
        Some(candidate_index + 1)
    } else {
        None
    };
    let Some(target) = target else {
        return false;
    };
    step.candidates.swap(candidate_index, target);
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn remove_connection_editor_post_login_candidate(
    draft: &mut Option<ConnectionEditorState>,
    step_index: usize,
    candidate_index: usize,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    let Some(step) = editor.post_login_steps.get_mut(step_index) else {
        return false;
    };
    if step.candidates.len() <= 1 || candidate_index >= step.candidates.len() {
        return false;
    }
    step.candidates.remove(candidate_index);
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn set_connection_editor_post_login_candidate_mode(
    draft: &mut Option<ConnectionEditorState>,
    step_index: usize,
    candidate_index: usize,
    mode: nyaterm_core::PostLoginMatchMode,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    let Some(step) = editor.post_login_steps.get_mut(step_index) else {
        return false;
    };
    if mode == nyaterm_core::PostLoginMatchMode::Immediate && step.candidates.len() > 1 {
        return false;
    }
    let Some(candidate) = step.candidates.get_mut(candidate_index) else {
        return false;
    };
    if candidate.match_mode == mode {
        return false;
    }
    candidate.match_mode = mode;
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn set_connection_editor_post_login_credential(
    draft: &mut Option<ConnectionEditorState>,
    step_index: usize,
    candidate_index: usize,
    value: &str,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    let Some(candidate) = editor
        .post_login_steps
        .get_mut(step_index)
        .and_then(|step| step.candidates.get_mut(candidate_index))
    else {
        return false;
    };
    candidate.send = if let Some(value) = value.strip_prefix("password:") {
        let Some((credential_id, account_id)) = value.split_once('|') else {
            return false;
        };
        nyaterm_core::PostLoginSend::Password {
            credential_id: credential_id.to_string(),
            account_id: (!account_id.is_empty()).then(|| account_id.to_string()),
        }
    } else if let Some(id) = value.strip_prefix("otp:") {
        nyaterm_core::PostLoginSend::Otp {
            otp_id: id.to_string(),
        }
    } else {
        return false;
    };
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn set_connection_editor_post_login_send_kind(
    draft: &mut Option<ConnectionEditorState>,
    step_index: usize,
    candidate_index: usize,
    kind: &str,
    default_password: Option<(String, Option<String>)>,
    default_otp: Option<String>,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    let Some(candidate) = editor
        .post_login_steps
        .get_mut(step_index)
        .and_then(|step| step.candidates.get_mut(candidate_index))
    else {
        return false;
    };
    let next = match kind {
        "literal" => {
            if matches!(candidate.send, nyaterm_core::PostLoginSend::Literal(_)) {
                return false;
            }
            nyaterm_core::PostLoginSend::Literal(String::new())
        }
        "password" => {
            if matches!(candidate.send, nyaterm_core::PostLoginSend::Password { .. }) {
                return false;
            }
            let (credential_id, account_id) = default_password.unwrap_or_default();
            nyaterm_core::PostLoginSend::Password {
                credential_id,
                account_id,
            }
        }
        "otp" => {
            if matches!(candidate.send, nyaterm_core::PostLoginSend::Otp { .. }) {
                return false;
            }
            nyaterm_core::PostLoginSend::Otp {
                otp_id: default_otp.unwrap_or_default(),
            }
        }
        _ => return false,
    };
    candidate.send = next;
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn toggle_connection_editor_post_login_append_enter(
    draft: &mut Option<ConnectionEditorState>,
    step_index: usize,
    candidate_index: usize,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    let Some(candidate) = editor
        .post_login_steps
        .get_mut(step_index)
        .and_then(|step| step.candidates.get_mut(candidate_index))
    else {
        return false;
    };
    candidate.append_enter = !candidate.append_enter;
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn toggle_connection_editor_post_login_interpret_escapes(
    draft: &mut Option<ConnectionEditorState>,
    step_index: usize,
    candidate_index: usize,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    let Some(candidate) = editor
        .post_login_steps
        .get_mut(step_index)
        .and_then(|step| step.candidates.get_mut(candidate_index))
    else {
        return false;
    };
    candidate.interpret_escapes = !candidate.interpret_escapes;
    editor.error = None;
    editor.field_errors.clear();
    true
}

pub(super) fn set_connection_editor_post_login_optional(
    draft: &mut Option<ConnectionEditorState>,
    step_index: usize,
) -> bool {
    let Some(editor) = draft.as_mut() else {
        return false;
    };
    let Some(step) = editor.post_login_steps.get_mut(step_index) else {
        return false;
    };
    step.optional = !step.optional;
    editor.error = None;
    editor.field_errors.clear();
    true
}
