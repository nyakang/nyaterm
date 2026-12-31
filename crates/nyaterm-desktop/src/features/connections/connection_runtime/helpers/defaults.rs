use super::editor_conversion::build_saved_connection_from_editor;
use super::validation::ConnectionEditorValidationError;
use crate::models::ConnectionEditorState;
use crate::models::ConnectionKindTab;
use nyaterm_core::SavedConnection;
use nyaterm_core::uuid;

/// Stable storage key for a connection kind's default session settings.
pub(in crate::features::connections::connection_runtime) fn default_session_settings_kind_id(
    kind: ConnectionKindTab,
) -> &'static str {
    kind.persistence_id()
}

/// Build the persisted payload of a "default session settings" draft.
///
/// The shared builder validates identity fields the defaults editor never
/// shows, so placeholder identity values satisfy it and are stripped from the
/// result. Everything the user configured on the non-basic tabs survives.
pub(in crate::features::connections::connection_runtime) fn build_default_session_settings(
    editor: &ConnectionEditorState,
) -> Result<SavedConnection, ConnectionEditorValidationError> {
    let mut draft = editor.clone();
    if draft.host.trim().is_empty() {
        draft.host = "127.0.0.1".to_string();
    }
    if draft.kind == ConnectionKindTab::Local && draft.shell_path.trim().is_empty() {
        draft.shell_path = "default".to_string();
    }
    if draft.kind == ConnectionKindTab::Serial && draft.serial_port.trim().is_empty() {
        draft.serial_port = "default".to_string();
    }
    let mut built = build_saved_connection_from_editor(&draft)?;
    built.id = editor.id.clone().unwrap_or_else(uuid);
    built.name = String::new();
    built.allow_short_rsa_host_keys = false;
    built.group_id = None;
    built.description = None;
    built.tags = Vec::new();
    built.icon = None;
    built.icon_auto_detect = None;
    built.asset = None;
    built.last_used_at_ms = None;
    Ok(built)
}

/// Copy saved default session settings onto a fresh new-connection draft.
///
/// Basic info never carries over: identity, addressing, and credentials live
/// on the basic tab, which defaults mode hides on purpose, so every new
/// connection still starts with empty identity fields.
pub(in crate::features::connections::connection_runtime) fn apply_session_defaults(
    defaults: &ConnectionEditorState,
    editor: &mut ConnectionEditorState,
) {
    if defaults.kind != editor.kind {
        return;
    }
    editor.mosh = defaults.mosh.clone();
    editor.et = defaults.et.clone();
    editor.route = Default::default();
    if editor.kind == ConnectionKindTab::Spice {
        editor.spice = defaults.spice.clone();
    }
    editor.proxy_id = defaults.proxy_id.clone();
    editor.proxy_jump_id = defaults.proxy_jump_id.clone();
    editor.agent_endpoint = defaults.agent_endpoint.clone();
    editor.agent_forwarding_config = defaults.agent_forwarding_config.clone();
    // A persisted policy never substitutes for consent in this draft.
    editor.agent_allow_all_confirmed = false;
    editor.agent_forwarding_endpoint_index = 0;
    editor.backspace_mode = defaults.backspace_mode.clone();
    editor.encoding = defaults.encoding.clone();
    editor.local_ai_execution_profile = defaults.local_ai_execution_profile;
    editor.x11_forwarding = defaults.x11_forwarding;
    editor.dynamic_tab_title = defaults.dynamic_tab_title;
    editor.terminal_type = defaults.terminal_type;
    editor.ssh_compatibility_mode = defaults.ssh_compatibility_mode;
    editor.ssh_profile = defaults.ssh_profile;
    // A template must not opt every new connection into weak host keys.
    editor.allow_short_rsa_host_keys = false;
    editor.sftp_enabled = defaults.sftp_enabled;
    editor.sftp_compatibility_mode = defaults.sftp_compatibility_mode;
    editor.sftp_cwd_follow_mode = defaults.sftp_cwd_follow_mode.clone();
    editor.sftp_shell_detection_timeout_ms = defaults.sftp_shell_detection_timeout_ms.clone();
    editor.sftp_pipeline_depth = defaults.sftp_pipeline_depth;
    editor.sftp_extra = defaults.sftp_extra.clone();
    editor.sftp_filename_encoding = defaults.sftp_filename_encoding.clone();
    editor.ssh_algorithm_mode = defaults.ssh_algorithm_mode.clone();
    editor.ssh_algorithm_kex = defaults.ssh_algorithm_kex.clone();
    editor.ssh_algorithm_ciphers = defaults.ssh_algorithm_ciphers.clone();
    editor.ssh_algorithm_macs = defaults.ssh_algorithm_macs.clone();
    editor.ssh_algorithm_host_keys = defaults.ssh_algorithm_host_keys.clone();
    editor.post_login_enabled = defaults.post_login_enabled;
    editor.post_login_interpret_escapes = defaults.post_login_interpret_escapes;
    editor.post_login_command = defaults.post_login_command.clone();
    editor.post_login_delay_ms = defaults.post_login_delay_ms.clone();
    editor.raw_tcp_cli = defaults.raw_tcp_cli;
    editor.telnet_enter_mode = defaults.telnet_enter_mode.clone();
    editor.local_echo = defaults.local_echo;
    editor.local_line_edit = defaults.local_line_edit;
    editor.force_character_at_a_time = defaults.force_character_at_a_time;
    editor.send_naws = defaults.send_naws;
    editor.send_sga = defaults.send_sga;
    editor.telnet_keep_alive_interval_secs = defaults.telnet_keep_alive_interval_secs.clone();
    editor.telnet_auto_login_enabled = defaults.telnet_auto_login_enabled;
    editor.telnet_auto_login_send_wake_enter = defaults.telnet_auto_login_send_wake_enter;
    editor.telnet_auto_login_timeout_ms = defaults.telnet_auto_login_timeout_ms.clone();
    editor.telnet_auto_login_username_prompt_regex =
        defaults.telnet_auto_login_username_prompt_regex.clone();
    editor.telnet_auto_login_password_prompt_regex =
        defaults.telnet_auto_login_password_prompt_regex.clone();
    editor.telnet_auto_login_success_prompt_regex =
        defaults.telnet_auto_login_success_prompt_regex.clone();
    editor.telnet_auto_login_failure_prompt_regex =
        defaults.telnet_auto_login_failure_prompt_regex.clone();
    editor.telnet_auto_login_max_retries = defaults.telnet_auto_login_max_retries.clone();
    if editor.defaults_mode {
        editor.port = defaults.port.clone();
    }
    editor.baud_rate = defaults.baud_rate.clone();
    editor.data_bits = defaults.data_bits.clone();
    editor.parity = defaults.parity.clone();
    editor.flow_control = defaults.flow_control;
    editor.stop_bits = defaults.stop_bits.clone();
    editor.rdp_backend = defaults.rdp_backend.clone();
    editor.rdp_security = defaults.rdp_security.clone();
    editor.rdp_display = defaults.rdp_display.clone();
    editor.rdp_clipboard = defaults.rdp_clipboard.clone();
    editor.rdp_redirection = defaults.rdp_redirection.clone();
    editor.rdp_reconnect = defaults.rdp_reconnect.clone();
    editor.vnc_security = defaults.vnc_security.clone();
    editor.vnc_display = defaults.vnc_display.clone();
    editor.vnc_clipboard = defaults.vnc_clipboard.clone();
    editor.vnc_reconnect = defaults.vnc_reconnect.clone();
    editor.vnc_shared = defaults.vnc_shared;
    editor.vnc_view_only = defaults.vnc_view_only;
    editor.android_screen = defaults.android_screen;
    editor.recording = defaults.recording.clone();
}
