use nyaterm_ui::icons::{CONNECTION_ICON_OPTIONS, resolve_connection_icon};
mod credentials;
mod groups;
mod selectors;

use self::credentials::connection_editor_agent_identity_picker;
use self::groups::{
    ConnectionEditorGroupControlArgs, ConnectionEditorGroupMenuOption,
    connection_editor_group_control, connection_editor_group_display_label,
    connection_editor_group_menu_options, connection_group_path_label,
};
use self::selectors::{
    connection_editor_select_id, connection_editor_select_is_searchable,
    connection_editor_select_keys, connection_editor_select_search_placeholder,
};
pub(in crate::features::pages::connections) use groups::ordered_connection_groups;

use crate::models::ConnectionEditorFocusTarget;
mod android;
mod authentication;
mod browser;
mod et;
mod ftp;
mod layout;
mod local;
mod mosh;
pub(in crate::features) mod options;
mod rdp;
mod recording;
mod serial;
mod spice;
mod ssh;
mod tags;
mod telnet;
mod vnc;

use rust_i18n::t;

use std::collections::{HashMap, HashSet};

use gpui::{
    AnyElement, App, Context, Entity, IntoElement, SharedString, div,
    prelude::{
        FluentBuilder, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled,
    },
    px, rgb, rgba,
};
use nyaterm_core::{SavedConnection, truncate_preview};
use nyaterm_ui::{
    NyaInput, NyaPopover, NyaScrollable, NyaSelectGroup, NyaSelectOption, NyaSelectState,
    NyaSwitch, NyaTooltip,
};

use self::browser::connection_editor_browser_section;
use self::ftp::connection_editor_ftp_section;
use self::local::connection_editor_local_section;
use self::rdp::connection_editor_rdp_section;
use self::serial::connection_editor_serial_section;
use self::ssh::{
    SshConnectionSectionLabels, SshConnectionSectionOptions, connection_editor_ssh_section,
};
use self::telnet::connection_editor_telnet_section;
use self::vnc::connection_editor_vnc_section;
use super::super::list::{
    ConnectionEditorChoice, ConnectionEditorFields, PostLoginControls, editor_field,
};
use crate::features::selects::NO_SELECTION_VALUE;
use crate::features::{
    NyaTermApp, text_inputs::ORDINARY_INPUT_SHELL_PADDING_X_PX,
    text_inputs::ordinary_input_focus_ring, text_inputs::ordinary_input_shell_border_color,
    view_widgets::modal_dialog_shell, view_widgets::themed_icon,
};
use crate::models::{
    ConnectionEditorField, ConnectionEditorSection, ConnectionEditorSelect, ConnectionEditorState,
    ConnectionKindTab,
};

#[derive(Clone, Copy)]
struct ConnectionEditorSectionContext<'a> {
    palette: crate::theme::ThemePalette,
    editor: &'a ConnectionEditorState,
    fields: &'a ConnectionEditorFields,
    baud_popover_open: bool,
    narrow: bool,
}

impl NyaTermApp {
    pub(in crate::features) fn connection_editor_panel(
        &mut self,
        editor: ConnectionEditorState,
        viewport: (f32, f32),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.connection_editor_surface(editor, false, viewport, cx)
    }

    pub(in crate::features) fn connection_editor_window_view(
        &mut self,
        editor: ConnectionEditorState,
        viewport: (f32, f32),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.connection_editor_surface(editor, true, viewport, cx)
    }

    pub(in crate::features) fn proxy_select_groups(&self) -> Vec<NyaSelectGroup> {
        self.tunnel_state
            .proxy_groups()
            .iter()
            .map(|group| NyaSelectGroup::new(group.id.clone(), group.name.clone(), 0))
            .collect()
    }

    pub(in crate::features) fn jump_select_groups(&self) -> Vec<NyaSelectGroup> {
        ordered_connection_groups(self.connection_state.groups())
            .into_iter()
            .map(|(group, depth)| NyaSelectGroup::new(group.id, group.name, depth))
            .collect()
    }

    fn connection_editor_select_entity(
        &mut self,
        select_key: ConnectionEditorSelect,
        choices: &[ConnectionEditorChoice],
        placeholder: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> Entity<NyaSelectState> {
        let options = Self::connection_editor_select_options(choices);
        let selected_value = choices.iter().find(|choice| choice.selected).map(|choice| {
            choice
                .value
                .clone()
                .unwrap_or_else(|| NO_SELECTION_VALUE.to_string())
        });
        let select = self.select_entity(
            connection_editor_select_id(select_key),
            options,
            selected_value,
            false,
            cx,
        );
        let searchable = connection_editor_select_is_searchable(select_key);
        let search_placeholder = connection_editor_select_search_placeholder(select_key);
        select.update(cx, |select, cx| {
            select.set_placeholder(placeholder, cx);
            select.set_searchable(searchable, cx);
            select.set_search_placeholder(search_placeholder, cx);
        });
        select
    }

    fn connection_editor_select_options(
        choices: &[ConnectionEditorChoice],
    ) -> Vec<NyaSelectOption> {
        choices
            .iter()
            .map(|choice| {
                let mut option = NyaSelectOption::new(
                    choice
                        .value
                        .clone()
                        .unwrap_or_else(|| NO_SELECTION_VALUE.to_string()),
                    choice.label.clone(),
                )
                .pinned(choice.value.is_none())
                .group_id(choice.group_id.clone())
                .disabled(choice.disabled);
                if let Some(search_text) = choice.search_text.as_ref() {
                    option = option.search_text(search_text.clone());
                }
                if let Some(subtitle) = choice.subtitle.as_ref() {
                    option = option.subtitle(subtitle.clone());
                }
                option
            })
            .collect()
    }

    fn connection_editor_surface(
        &mut self,
        editor: ConnectionEditorState,
        native_window: bool,
        viewport: (f32, f32),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if editor.defaults_mode && self.connection_state.editor_save_in_flight() {
            return div()
                .w_full()
                .h(px(viewport.1.min(680.)))
                .flex()
                .items_center()
                .justify_center()
                .child(t!("common.loading"))
                .into_any_element();
        }
        self.connection_state.ensure_editor_post_login_fields(cx);
        self.connection_state
            .ensure_editor_forwarding_endpoint_fields(cx);
        self.connection_state
            .sync_editor_password_input_for_render(cx);
        let password_disabled =
            editor.kind == ConnectionKindTab::Vnc && editor.vnc_security.mode == "none";
        if let Some(input) = self
            .connection_state
            .editor_fields()
            .get(&ConnectionEditorField::Password)
        {
            input.update(cx, |state, cx| state.set_disabled(password_disabled, cx));
        }
        for (field, disabled) in [
            (
                ConnectionEditorField::SftpShellDetectionTimeout,
                editor.kind == ConnectionKindTab::Ssh && !editor.sftp_enabled,
            ),
            (
                ConnectionEditorField::RdpReconnectAttempts,
                editor.kind == ConnectionKindTab::Rdp && !editor.rdp_reconnect.enabled,
            ),
            (
                ConnectionEditorField::VncReconnectAttempts,
                editor.kind == ConnectionKindTab::Vnc && !editor.vnc_reconnect.enabled,
            ),
        ] {
            if let Some(entity) = self
                .connection_state
                .editor_number_fields()
                .get(&field)
                .cloned()
            {
                entity.update(cx, |entity, cx| entity.set_disabled(disabled, cx));
            }
        }
        let palette = self.theme_palette();
        let title = if editor.defaults_mode {
            t!("menu.defaultSessionSettings")
        } else if editor.id.is_some() {
            t!("dialog.editConnection")
        } else {
            t!("dialog.newConnection")
        };
        let name_label = t!("dialog.connectionName");
        let description_label = t!("dialog.description");
        let group_title = t!("dialog.group");
        let none_label = t!("dialog.none");
        let icon_label = t!("dialog.icon");
        let icon_auto_detect_label = t!("dialog.iconAutoDetect");
        let icon_auto_detect_hint = t!("dialog.iconAutoDetectTooltip");
        let icon_auto_detect = editor.icon_auto_detect;
        let icon_auto_detect_enabled = editor.kind == ConnectionKindTab::Ssh
            && editor.ssh_profile == nyaterm_core::SshProfile::Standard;
        let icon_auto_detect_hint = if editor.kind != ConnectionKindTab::Ssh
            || editor.ssh_profile == nyaterm_core::SshProfile::NetworkDevice
        {
            t!("dialog.iconAutoDetectNetworkDeviceTooltip").to_string()
        } else {
            icon_auto_detect_hint.to_string()
        };
        let group_options = connection_editor_group_menu_options(
            self.connection_state.groups(),
            &editor,
            none_label.clone(),
            t!("dialog.newGroup"),
        );
        let group_parent_id = if editor.pending_group_name.is_some() {
            editor.pending_group_parent_id.as_deref()
        } else {
            editor.group_id.as_deref()
        };
        let group_parent_hint = group_parent_id
            .and_then(|id| connection_group_path_label(self.connection_state.groups(), id))
            .map(|path| t!("dialog.newGroupParentHint", group = path).to_string())
            .unwrap_or_else(|| t!("dialog.newGroupRootHint").to_string());
        let key_label = editor
            .key_id
            .as_deref()
            .and_then(|id| {
                self.security
                    .ssh_keys()
                    .iter()
                    .find(|key| key.id == id)
                    .map(|key| key.name.clone())
            })
            .unwrap_or_else(|| none_label.to_string());
        let password_label = editor
            .account_id
            .as_ref()
            .filter(|_| editor.kind.uses_account_identity())
            .or(editor.password_id.as_ref())
            .and_then(|id| {
                self.security
                    .passwords()
                    .iter()
                    .find(|password| password.id == id.as_str())
                    .map(|password| password.name.clone())
            })
            .unwrap_or_else(|| t!("dialog.selectPassword").to_string());
        let otp_label = editor
            .otp_id
            .as_deref()
            .and_then(|id| {
                self.security
                    .otp_entries()
                    .iter()
                    .find(|entry| entry.id == id)
                    .map(|entry| {
                        if entry.issuer.is_empty() {
                            entry.username.clone()
                        } else if entry.username.is_empty() {
                            entry.issuer.clone()
                        } else {
                            format!("{} ({})", entry.issuer, entry.username)
                        }
                    })
            })
            .unwrap_or_else(|| t!("dialog.noOtp").to_string());
        let proxy_label = editor
            .proxy_id
            .as_deref()
            .and_then(|id| {
                self.tunnel_state
                    .proxies()
                    .iter()
                    .find(|proxy| proxy.id == id)
                    .map(|proxy| {
                        if proxy.protocol == "proxycommand" {
                            let command = proxy.command.as_deref().unwrap_or("").trim();
                            if command.is_empty() {
                                format!("{} · {}", proxy.name, proxy.protocol.to_ascii_uppercase())
                            } else {
                                format!(
                                    "{} · {} {}",
                                    proxy.name,
                                    proxy.protocol.to_ascii_uppercase(),
                                    truncate_preview(command, 18)
                                )
                            }
                        } else {
                            format!(
                                "{} · {} {}:{}",
                                proxy.name,
                                proxy.protocol.to_ascii_uppercase(),
                                proxy.host,
                                proxy.port
                            )
                        }
                    })
            })
            .unwrap_or_else(|| t!("dialog.noProxy").to_string());
        let jump_label = editor
            .proxy_jump_id
            .as_deref()
            .and_then(|id| {
                self.connection_state
                    .connections()
                    .iter()
                    .find(|connection| connection.id == id)
                    .map(|connection| connection.name.clone())
            })
            .unwrap_or_else(|| t!("dialog.noProxyJump").to_string());
        let auth_options = options::ssh_auth_choices(&editor.auth_mode);
        let key_options =
            options::ssh_key_choices(self.security.ssh_keys(), editor.key_id.as_deref());
        // The account picker and the legacy name-only picker must both read the
        // slot the current protocol's reference lives in, or a chosen account
        // never shows as selected.
        let (password_selected, password_reference) = if editor.kind.uses_account_identity() {
            (editor.account_id.as_deref(), editor.account_id.as_ref())
        } else {
            (editor.password_id.as_deref(), editor.password_id.as_ref())
        };
        let password_none_selected = editor.account_id.is_none() && editor.password_id.is_none();
        let password_options = options::password_choices(
            self.security.passwords(),
            password_selected,
            password_none_selected,
            password_reference.map(String::as_str),
        );
        let account_options = options::account_choices(
            self.security.passwords(),
            password_selected,
            password_none_selected,
            password_reference.map(String::as_str),
        );
        let account_placeholder = if editor.account_id.is_none() {
            t!("authForm.manualIdentity").to_string()
        } else {
            password_label.clone()
        };
        let otp_options =
            options::otp_choices(self.security.otp_entries(), editor.otp_id.as_deref());
        let proxy_options =
            options::proxy_choices(self.tunnel_state.proxies(), editor.proxy_id.as_deref());
        let jump_options = options::proxy_jump_choices(
            self.connection_state.connections(),
            editor.id.as_deref(),
            editor.proxy_jump_id.as_deref(),
        );
        let backspace_options = options::backspace_choices(&editor.backspace_mode);
        let telnet_enter_options = options::telnet_enter_choices(&editor.telnet_enter_mode);
        let sftp_pipeline_options =
            options::sftp_pipeline_depth_choices(editor.sftp_pipeline_depth);
        let encoding_options = options::encoding_choices(&editor.encoding);
        let ssh_profile_options = options::ssh_profile_choices(editor.ssh_profile);
        let ssh_terminal_options =
            options::ssh_terminal_type_choices(editor.ssh_profile, editor.terminal_type);
        let rdp_backend_options =
            options::rdp_backend_choices(&editor.rdp_backend, editor.uses_mstsc_rdp());
        let rdp_certificate_options =
            options::rdp_certificate_policy_choices(&editor.rdp_security.certificate_policy);
        let rdp_display_options = options::rdp_display_mode_choices(&editor.rdp_display.mode);
        let rdp_audio_options = options::rdp_audio_choices(&editor.rdp_redirection.audio);
        let vnc_security_options = options::vnc_security_choices(&editor.vnc_security.mode);
        let vnc_scale_options = options::vnc_scale_choices(&editor.vnc_display.scale_mode);
        let recording_mode = editor
            .recording
            .as_ref()
            .and_then(|settings| settings.mode)
            .unwrap_or(nyaterm_core::RecordingMode::Transcript);
        let recording_mode_options = options::recording_mode_choices(recording_mode);
        let sftp_cwd_options = options::sftp_cwd_follow_choices(&editor.sftp_cwd_follow_mode);
        let sftp_filename_encoding_options =
            options::sftp_filename_encoding_choices(&editor.sftp_filename_encoding);
        let ftp_passive_options = options::ftp_passive_mode_choices(&editor.ftp_passive_mode);
        let ftp_filename_encoding_options =
            options::ftp_filename_encoding_choices(&editor.ftp_filename_encoding);
        let ftp_security_options = options::ftp_security_mode_choices(&editor.ftp_security_mode);
        let ftp_tls_version_options = options::ftp_tls_version_choices(&editor.ftp_tls_version);
        let browser_open_mode_options =
            options::browser_open_mode_choices(&editor.browser_open_mode);
        let ssh_algorithm_mode_options =
            options::ssh_algorithm_mode_choices(&editor.ssh_algorithm_mode);
        let serial_port_options = options::editor_serial_port_choices(
            self.connection_state.serial_ports(),
            &self.serial_ports_in_use(),
            &editor.serial_port,
            editor.serial_prompt_port,
        );
        let baud_options = options::baud_rate_choices(&editor.baud_rate);
        let data_bits_options = options::data_bits_choices(&editor.data_bits);
        let parity_options = options::parity_choices(&editor.parity);
        let flow_control_options = options::flow_control_choices(editor.flow_control.as_str());
        let stop_bits_options = options::stop_bits_choices(&editor.stop_bits);
        let policy_options =
            options::ssh_agent_forwarding_policy_choices(&editor.agent_forwarding_config.policy);
        let ssh_agent_endpoint_options =
            options::ssh_agent_endpoint_choices(&editor.agent_endpoint);
        let shell_label = match editor.shell_path.as_str() {
            "powershell.exe" => t!("dialog.shellPowerShell"),
            "cmd.exe" => t!("dialog.shellCmd"),
            "bash" => t!("dialog.shellBash"),
            "wsl.exe" => t!("dialog.shellWsl"),
            "wt.exe" => t!("dialog.shellWindowsTerminal"),
            _ => t!("dialog.shellCustom"),
        };
        let shell_options = options::shell_choices(&editor.shell_path);
        let serial_port_placeholder = if self.connection_state.serial_ports_loading() {
            t!("dialog.loadingSerialPorts").to_string()
        } else if let Some(error) = self.connection_state.serial_ports_error() {
            format!("{}: {error}", t!("dialog.serialPortsLoadFailed"))
        } else if self.connection_state.serial_ports().is_empty() {
            t!("dialog.noSerialPortsFound").to_string()
        } else {
            t!("dialog.selectSerialPort").to_string()
        };
        let mut selects = HashMap::new();
        for (select_key, choices, placeholder) in [
            (
                ConnectionEditorSelect::SavedPassword,
                password_options.as_slice(),
                password_label.clone(),
            ),
            (
                ConnectionEditorSelect::Account,
                account_options.as_slice(),
                account_placeholder,
            ),
            (
                ConnectionEditorSelect::SshKey,
                key_options.as_slice(),
                key_label.clone(),
            ),
            (
                ConnectionEditorSelect::Otp,
                otp_options.as_slice(),
                otp_label.clone(),
            ),
            (
                ConnectionEditorSelect::Proxy,
                proxy_options.as_slice(),
                proxy_label.clone(),
            ),
            (
                ConnectionEditorSelect::ProxyJump,
                jump_options.as_slice(),
                jump_label.clone(),
            ),
            (
                ConnectionEditorSelect::Backspace,
                backspace_options.as_slice(),
                String::new(),
            ),
            (
                ConnectionEditorSelect::Encoding,
                encoding_options.as_slice(),
                t!("connection.encodingFollowGlobal").to_string(),
            ),
            (
                ConnectionEditorSelect::FtpPassiveMode,
                ftp_passive_options.as_slice(),
                String::new(),
            ),
            (
                ConnectionEditorSelect::FtpFilenameEncoding,
                ftp_filename_encoding_options.as_slice(),
                String::new(),
            ),
            (
                ConnectionEditorSelect::FtpSecurityMode,
                ftp_security_options.as_slice(),
                String::new(),
            ),
            (
                ConnectionEditorSelect::FtpTlsVersion,
                ftp_tls_version_options.as_slice(),
                String::new(),
            ),
            (
                ConnectionEditorSelect::BrowserOpenMode,
                browser_open_mode_options.as_slice(),
                String::new(),
            ),
            (
                ConnectionEditorSelect::SftpCwdFollowMode,
                sftp_cwd_options.as_slice(),
                String::new(),
            ),
            (
                ConnectionEditorSelect::SftpPipelineDepth,
                sftp_pipeline_options.as_slice(),
                t!("dialog.sftpPipelineAutomatic").to_string(),
            ),
            (
                ConnectionEditorSelect::SftpFilenameEncoding,
                sftp_filename_encoding_options.as_slice(),
                t!("dialog.sftpFilenameEncodingFollowTerminal").to_string(),
            ),
            (
                ConnectionEditorSelect::SshAlgorithmMode,
                ssh_algorithm_mode_options.as_slice(),
                String::new(),
            ),
            (
                ConnectionEditorSelect::SshAgentEndpoint,
                ssh_agent_endpoint_options.as_slice(),
                t!("dialog.sshAgentAuto").to_string(),
            ),
            (
                ConnectionEditorSelect::SshAgentForwardingPolicy,
                policy_options.as_slice(),
                t!("dialog.sshAgentPolicyAllowlist").to_string(),
            ),
            (
                ConnectionEditorSelect::SshProfile,
                ssh_profile_options.as_slice(),
                String::new(),
            ),
            (
                ConnectionEditorSelect::SshTerminalType,
                ssh_terminal_options.as_slice(),
                String::new(),
            ),
            (
                ConnectionEditorSelect::RdpBackend,
                rdp_backend_options.as_slice(),
                String::new(),
            ),
            (
                ConnectionEditorSelect::RdpCertificatePolicy,
                rdp_certificate_options.as_slice(),
                String::new(),
            ),
            (
                ConnectionEditorSelect::RdpDisplayMode,
                rdp_display_options.as_slice(),
                String::new(),
            ),
            (
                ConnectionEditorSelect::RdpAudio,
                rdp_audio_options.as_slice(),
                String::new(),
            ),
            (
                ConnectionEditorSelect::VncSecurityMode,
                vnc_security_options.as_slice(),
                String::new(),
            ),
            (
                ConnectionEditorSelect::VncScaleMode,
                vnc_scale_options.as_slice(),
                String::new(),
            ),
            (
                ConnectionEditorSelect::RecordingMode,
                recording_mode_options.as_slice(),
                String::new(),
            ),
            (
                ConnectionEditorSelect::TelnetEnterMode,
                telnet_enter_options.as_slice(),
                "CR (\\r)".to_string(),
            ),
            (
                ConnectionEditorSelect::Shell,
                shell_options.as_slice(),
                shell_label.to_string(),
            ),
            (
                ConnectionEditorSelect::SerialPort,
                serial_port_options.as_slice(),
                serial_port_placeholder,
            ),
            (
                ConnectionEditorSelect::BaudRate,
                baud_options.as_slice(),
                t!("dialog.customBaudRate").to_string(),
            ),
            (
                ConnectionEditorSelect::DataBits,
                data_bits_options.as_slice(),
                String::new(),
            ),
            (
                ConnectionEditorSelect::Parity,
                parity_options.as_slice(),
                String::new(),
            ),
            (
                ConnectionEditorSelect::FlowControl,
                flow_control_options.as_slice(),
                String::new(),
            ),
            (
                ConnectionEditorSelect::StopBits,
                stop_bits_options.as_slice(),
                String::new(),
            ),
        ] {
            let select = self.connection_editor_select_entity(select_key, choices, placeholder, cx);
            let disabled = matches!(
                select_key,
                ConnectionEditorSelect::SftpCwdFollowMode
                    | ConnectionEditorSelect::SftpFilenameEncoding
                    | ConnectionEditorSelect::SftpPipelineDepth
            ) && !editor.sftp_enabled
                || select_key == ConnectionEditorSelect::FtpFilenameEncoding
                    && editor.ftp_filename_encoding_mode != "custom"
                || select_key == ConnectionEditorSelect::SavedPassword && password_disabled
                || select_key == ConnectionEditorSelect::SerialPort
                    && self.connection_state.serial_ports_loading();
            select.update(cx, |select, cx| {
                match select_key {
                    ConnectionEditorSelect::Proxy => {
                        select.set_groups(self.proxy_select_groups(), cx)
                    }
                    ConnectionEditorSelect::ProxyJump => {
                        select.set_groups(editor_jump_groups(&group_options), cx)
                    }
                    _ => {}
                }
                select.set_disabled(disabled, cx);
            });
            selects.insert(select_key, select);
        }
        let forwarding_endpoint_selects = editor
            .agent_forwarding_config
            .sources
            .external_agent_endpoints
            .iter()
            .enumerate()
            .map(|(index, endpoint)| {
                let choices = options::ssh_agent_endpoint_choices(endpoint);
                let options = Self::connection_editor_select_options(&choices);
                let selected_value = Some(options::ssh_agent_endpoint_value(endpoint).to_string());
                let select = self.select_entity(
                    format!("connection-editor-ssh-agent-forwarding-endpoint-{index}"),
                    options,
                    selected_value,
                    false,
                    cx,
                );
                (index, select)
            })
            .collect();
        let mut post_login_selects = HashMap::new();
        for (step_index, step) in editor.post_login_steps.iter().enumerate() {
            let multi_branch = step.candidates.len() > 1;
            for (candidate_index, candidate) in step.candidates.iter().enumerate() {
                let match_key = format!(
                    "connection-editor-post-login-step-{step_index}-candidate-{candidate_index}-match"
                );
                let match_options = vec![
                    NyaSelectOption::new("text", t!("dialog.postLoginMatchText")),
                    NyaSelectOption::new("regex", t!("dialog.postLoginMatchRegex")),
                    NyaSelectOption::new("immediate", t!("dialog.postLoginMatchImmediate"))
                        .disabled(multi_branch),
                ];
                let selected_match = match candidate.match_mode {
                    nyaterm_core::PostLoginMatchMode::Text => "text",
                    nyaterm_core::PostLoginMatchMode::Regex => "regex",
                    nyaterm_core::PostLoginMatchMode::Immediate => "immediate",
                };
                let match_select = self.select_entity(
                    match_key.clone(),
                    match_options,
                    Some(selected_match.to_string()),
                    false,
                    cx,
                );
                post_login_selects.insert(match_key, match_select);

                let kind_key = format!(
                    "connection-editor-post-login-step-{step_index}-candidate-{candidate_index}-kind"
                );
                let kind_options = vec![
                    NyaSelectOption::new("literal", t!("dialog.postLoginSendText")),
                    NyaSelectOption::new("password", t!("dialog.postLoginSendPassword")),
                    NyaSelectOption::new("otp", t!("dialog.postLoginSendOtp")),
                ];
                let selected_kind = match candidate.send {
                    nyaterm_core::PostLoginSend::Literal(_) => "literal",
                    nyaterm_core::PostLoginSend::Password { .. } => "password",
                    nyaterm_core::PostLoginSend::Otp { .. } => "otp",
                };
                let kind_select = self.select_entity(
                    kind_key.clone(),
                    kind_options,
                    Some(selected_kind.to_string()),
                    false,
                    cx,
                );
                post_login_selects.insert(kind_key, kind_select);

                let credential_key = format!(
                    "connection-editor-post-login-step-{step_index}-candidate-{candidate_index}-credential"
                );
                let (options, selected, placeholder) = match &candidate.send {
                    nyaterm_core::PostLoginSend::Password {
                        credential_id,
                        account_id,
                    } => {
                        let options = self
                            .security
                            .credentials()
                            .iter()
                            .flat_map(|entry| entry.prompt_candidates(self.security.passwords()))
                            .filter(|entry| entry.enabled && entry.has_password)
                            .map(|entry| {
                                NyaSelectOption::new(
                                    format!(
                                        "password:{}|{}",
                                        entry.id,
                                        entry.account_id.clone().unwrap_or_default()
                                    ),
                                    if entry.username.is_empty() {
                                        entry.name.clone()
                                    } else {
                                        format!("{} ({})", entry.name, entry.username)
                                    },
                                )
                            })
                            .collect::<Vec<_>>();
                        let selected = (!credential_id.trim().is_empty()).then(|| {
                            format!(
                                "password:{credential_id}|{}",
                                account_id.as_deref().unwrap_or_default()
                            )
                        });
                        (options, selected, t!("dialog.selectPassword").to_string())
                    }
                    nyaterm_core::PostLoginSend::Otp { otp_id } => {
                        let options = self
                            .security
                            .otp_entries()
                            .iter()
                            .filter(|entry| entry.has_secret)
                            .map(|entry| {
                                let label = if entry.issuer.is_empty() {
                                    entry.username.clone()
                                } else if entry.username.is_empty() {
                                    entry.issuer.clone()
                                } else {
                                    format!("{} ({})", entry.issuer, entry.username)
                                };
                                NyaSelectOption::new(format!("otp:{}", entry.id), label)
                            })
                            .collect::<Vec<_>>();
                        let selected = (!otp_id.trim().is_empty()).then(|| format!("otp:{otp_id}"));
                        (options, selected, t!("dialog.selectOtp").to_string())
                    }
                    nyaterm_core::PostLoginSend::Literal(_) => (Vec::new(), None, String::new()),
                };
                if !options.is_empty() {
                    let select =
                        self.select_entity(credential_key.clone(), options, selected, false, cx);
                    select.update(cx, |select, cx| {
                        select.set_placeholder(placeholder, cx);
                    });
                    post_login_selects.insert(credential_key, select);
                }
            }
        }
        let forwarding_endpoint_fields = self
            .connection_state
            .editor_forwarding_endpoint_fields()
            .clone();
        let mut fields = ConnectionEditorFields::new(
            self.effective_ui_metrics(),
            self.connection_state.editor_fields().clone(),
            self.connection_state.editor_number_fields().clone(),
            selects,
            forwarding_endpoint_selects,
            forwarding_endpoint_fields,
            PostLoginControls {
                fields: self.connection_state.editor_post_login_fields().clone(),
                selects: post_login_selects,
            },
        );
        let targets = self
            .connection_state
            .editor_fields()
            .keys()
            .chain(self.connection_state.editor_number_fields().keys())
            .copied()
            .map(ConnectionEditorFocusTarget::Field)
            .chain(
                connection_editor_select_keys()
                    .into_iter()
                    .map(ConnectionEditorFocusTarget::Select),
            )
            .chain(
                self.connection_state
                    .editor_forwarding_endpoint_fields()
                    .keys()
                    .map(
                        |(index, field)| ConnectionEditorFocusTarget::ForwardingEndpoint {
                            index: *index,
                            field: *field,
                        },
                    ),
            )
            .collect::<Vec<_>>();
        fields.anchors = targets
            .into_iter()
            .map(|target| (target, self.connection_state.editor_anchor(target)))
            .collect();
        let scroll = self.connection_state.editor_scroll();
        let heading_anchor = self
            .connection_state
            .editor_anchor(ConnectionEditorFocusTarget::Heading);
        // Resolve from the same slot the picker writes. Reading the legacy
        // slot here made a selected FTP account look missing and rendered the
        // "saved account was not found" error under the picker.
        let account_id = if editor.kind.uses_account_identity() {
            editor.account_id.as_deref()
        } else {
            editor.password_id.as_deref()
        };
        fields.account = account_id
            .and_then(|id| {
                self.security
                    .passwords()
                    .iter()
                    .find(|entry| entry.id == id)
            })
            .cloned();
        fields.account_password_locked =
            self.settings.summary().has_master_password && !self.security.secrets_unlocked();
        fields.errors = editor.field_errors.clone();
        let icon_key = editor.icon.as_deref();
        let icon_def = resolve_connection_icon(icon_key, editor.kind.label());
        let icon_picker_open = self.connection_state.editor_icon_picker_is_open();
        let group_select_open = self.connection_state.editor_group_select_is_open();
        let agent_identity_picker_open =
            self.connection_state.editor_agent_identity_picker_is_open();
        let credential_overlay = self.connection_state.editor_credential_overlay();
        let baud_popover_open = self.connection_state.editor_baud_popover_is_open();
        let save_enabled = !self.connection_state.editor_save_in_flight();
        let test_running = self.connection_state.editor_test_in_flight();
        let test_supported = !editor.defaults_mode
            && crate::features::connections::connection_kind_supports_test(editor.kind);
        let test_enabled = test_supported && save_enabled && !test_running;
        let test_disabled_reason =
            (!test_supported).then(|| t!("dialog.testConnectionUnavailable").to_string());
        let width = if native_window {
            viewport.0
        } else {
            (viewport.0 - 26.).min(900.)
        };
        let height = if native_window {
            viewport.1
        } else {
            (viewport.1 - 26.).min(680.)
        };
        let wide = width >= 760.;
        let navigation_width = if wide { 188. } else { 136. };
        let narrow = width - navigation_width < 480.;
        let mut retained = vec![editor.kind];
        if let Some(original) = editor.id.as_ref().and_then(|id| {
            self.connection_state
                .connections()
                .iter()
                .find(|connection| &connection.id == id)
        }) {
            retained.push(ConnectionKindTab::from_connection_type(&original.config));
        }
        let protocol_kinds = ConnectionKindTab::editor_types(
            &self.settings.summary().connection_type_layout,
            editor.defaults_mode,
            &retained,
        );
        let protocol_select = self.select_entity(
            "connection-editor-kind",
            protocol_kinds
                .iter()
                .map(|kind| NyaSelectOption::new(kind.persistence_id(), kind.display_label()))
                .collect(),
            Some(editor.kind.persistence_id().to_string()),
            false,
            cx,
        );
        let modified_sections = connection_editor_modified_sections(&editor);
        let section_focus = self.connection_state.editor_section_focus();
        let section_context = ConnectionEditorSectionContext {
            palette,
            editor: &editor,
            fields: &fields,
            baud_popover_open,
            narrow,
        };
        let custom_icons = self
            .connection_state
            .custom_icons
            .records
            .iter()
            .filter_map(|record| {
                self.connection_state
                    .custom_icons
                    .images
                    .get(&record.id)
                    .cloned()
                    .map(|image| (record.clone(), image))
            })
            .collect::<Vec<_>>();
        let custom_selected = editor
            .icon
            .as_ref()
            .filter(|id| {
                self.connection_state
                    .custom_icons
                    .records
                    .iter()
                    .any(|record| &record.id == *id)
            })
            .cloned();
        let icon_rows = (CONNECTION_ICON_OPTIONS.len() + custom_icons.len()).div_ceil(7);
        // Every icon cell is 28 px, with a 4 px gap between rows.
        let icon_grid_height = icon_rows * 28 + icon_rows.saturating_sub(1) * 4;
        // Show up to ten rows before scrolling.
        let icon_viewport_height = icon_grid_height.min(316) as f32;
        let mut icon_grid = div()
            .grid()
            .grid_cols(7)
            .gap_1()
            .pr_4()
            .debug_selector(|| "connection-editor-icon-grid".to_string());
        for (index, icon_key) in CONNECTION_ICON_OPTIONS.iter().copied().enumerate() {
            let icon = resolve_connection_icon(Some(icon_key), editor.kind.label());
            // Match the trigger's resolved icon, including protocol fallbacks
            // and legacy aliases, without treating a custom icon as a default.
            let selected = custom_selected.is_none() && icon == icon_def;
            icon_grid = icon_grid.child(
                div()
                    .id(SharedString::from(format!("connection-icon-{icon_key}")))
                    .size(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_sm()
                    .cursor_pointer()
                    .bg(if selected {
                        rgba((palette.primary << 8) | 0x26)
                    } else {
                        rgba(0x00000000)
                    })
                    .border_1()
                    .border_color(if selected {
                        rgb(palette.primary)
                    } else {
                        rgba(0x00000000)
                    })
                    .hover(|this| this.bg(rgb(palette.hover)))
                    .when(index == 6, |this| {
                        this.debug_selector(|| "connection-editor-icon-rightmost".to_string())
                    })
                    .when(selected, |this| {
                        this.debug_selector(move || {
                            format!("connection-editor-icon-selected-{icon_key}")
                        })
                    })
                    .child(themed_icon(palette, icon, false, 16.))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_connection_editor_icon(Some(icon_key), cx);
                    })),
            );
        }
        for (index, (record, image)) in custom_icons.into_iter().enumerate() {
            let id = record.id.clone();
            let selected = editor.icon.as_deref() == Some(record.id.as_str());
            icon_grid = icon_grid.child(
                div()
                    .id(SharedString::from(format!("custom-icon-{}", record.id)))
                    .size(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_sm()
                    .cursor_pointer()
                    .bg(if selected {
                        rgba((palette.primary << 8) | 0x26)
                    } else {
                        rgba(0x00000000)
                    })
                    .border_1()
                    .border_color(if selected {
                        rgb(palette.primary)
                    } else {
                        rgba(0x00000000)
                    })
                    .hover(|this| this.bg(rgb(palette.hover)))
                    .when(index == 0, |this| {
                        this.debug_selector(|| "connection-editor-custom-icon-first".to_string())
                    })
                    .tooltip(move |window, cx| {
                        NyaTooltip::new(record.name.clone()).build(window, cx)
                    })
                    .child(
                        div()
                            .size(px(16.))
                            .when(index == 0, |this| {
                                this.debug_selector(|| {
                                    "connection-editor-custom-image-first".to_string()
                                })
                            })
                            .child(gpui::img(image).size(px(16.))),
                    )
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.set_connection_editor_icon(Some(&id), cx)
                    })),
            );
        }
        let selected_image = editor
            .icon
            .as_ref()
            .and_then(|id| self.connection_state.custom_icons.images.get(id))
            .cloned();
        let icon_picker_trigger = div()
            .id("connection-editor-icon-trigger")
            .size(px(32.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_sm()
            .border_1()
            .border_color(if icon_picker_open {
                rgb(palette.primary)
            } else {
                rgb(palette.border)
            })
            .bg(rgb(palette.input_surface()))
            .cursor_pointer()
            .hover(|this| this.bg(rgb(palette.hover)))
            .child(if let Some(image) = selected_image {
                gpui::img(image).size(px(17.)).into_any_element()
            } else {
                themed_icon(palette, icon_def, false, 17.).into_any_element()
            });
        let icon_picker_content = div()
            .debug_selector(|| "connection-editor-icon-popover-content".to_string())
            .occlude()
            .flex()
            .flex_col()
            // Seven 28 px icons plus gaps and a separate 16 px scrollbar track.
            .w(px(256.))
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface))
            .shadow_lg()
            .child(
                div()
                    .h(px(icon_viewport_height))
                    .overflow_y_scrollbar()
                    .child(icon_grid),
            )
            .child(
                nyaterm_ui::NyaButton::new("import-custom-icon", t!("dialog.importCustomIcon"))
                    .on_click(cx.listener(|app, _, window, cx| {
                        app.import_connection_custom_icon(window, cx)
                    })),
            )
            .when_some(custom_selected, |this, id| {
                this.child(
                    nyaterm_ui::NyaButton::new("delete-custom-icon", t!("dialog.deleteCustomIcon"))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.delete_connection_custom_icon(id.clone(), cx)
                        })),
                )
            })
            .when(editor.kind.is_ssh_backed(), |this| {
                this.child(
                    div()
                        .id("connection-editor-icon-auto-detect")
                        .debug_selector(|| "connection-editor-icon-auto-detect".to_string())
                        .mt_2()
                        .pt_2()
                        .border_t_1()
                        .border_color(rgb(palette.border))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .opacity(if icon_auto_detect_enabled { 1.0 } else { 0.55 })
                        .when(icon_auto_detect_enabled, |this| {
                            this.cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.set_connection_editor_icon_auto_detect(
                                        !icon_auto_detect,
                                        cx,
                                    );
                                }))
                        })
                        .when(!icon_auto_detect_enabled, |this| {
                            let tooltip = icon_auto_detect_hint.clone();
                            this.tooltip(move |window, cx| {
                                NyaTooltip::new(tooltip.clone()).build(window, cx)
                            })
                        })
                        .child(
                            div()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(palette.text))
                                        .child(icon_auto_detect_label),
                                )
                                .child(
                                    div()
                                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                        .text_color(rgb(palette.text_dimmed))
                                        .child(icon_auto_detect_hint),
                                ),
                        )
                        .child(
                            NyaSwitch::new("connection-editor-icon-auto-detect-switch")
                                .checked(icon_auto_detect)
                                .disabled(!icon_auto_detect_enabled),
                        ),
                )
            });
        let icon_picker = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(icon_label),
            )
            .child(
                NyaPopover::new(
                    "connection-editor-icon-popover",
                    icon_picker_trigger,
                    icon_picker_content,
                )
                .appearance(false)
                .open(icon_picker_open)
                .on_open_change(cx.listener(|this, open, _, cx| {
                    this.set_connection_icon_picker_open(*open, cx);
                })),
            );

        let section_body = div()
            .w_full()
            .max_w(px(640.))
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .id("connection-editor-section-heading")
                    .anchor_scroll(Some(heading_anchor))
                    .track_focus(&section_focus)
                    .tab_index(-1)
                    .debug_selector(|| "connection-editor-section-title".to_string())
                    .text_size(nyaterm_ui::typography::UI_PAGE_TITLE_REMS)
                    .font_weight(nyaterm_ui::typography::UI_WEIGHT_HEADING)
                    .text_color(rgb(palette.text))
                    .child(editor.section.label()),
            )
            .when(editor.section == ConnectionEditorSection::Basic, |this| {
                this.child(
                    div()
                        .flex()
                        .when(!narrow, |this| this.flex_wrap())
                        .when(narrow, |this| this.flex_col())
                        .items_end()
                        .when(narrow, |this| this.items_stretch())
                        .gap_3()
                        .child(icon_picker)
                        .child(div().min_w(px(192.)).flex_1().child(editor_field(
                            palette,
                            name_label,
                            ConnectionEditorField::Name,
                            &fields,
                            cx,
                        )))
                        .child(
                            div()
                                .min_w(px(192.))
                                .when(!narrow, |this| this.max_w(px(288.)))
                                .flex_1()
                                .child(connection_editor_group_control(
                                    ConnectionEditorGroupControlArgs {
                                        palette,
                                        label: group_title,
                                        display_label: connection_editor_group_display_label(
                                            self.connection_state.groups(),
                                            &editor,
                                            none_label,
                                            t!("dialog.newGroup"),
                                        ),
                                        select_open: group_select_open,
                                        trigger_bounds: self
                                            .connection_state
                                            .editor_group_select_trigger_bounds(),
                                        parent_hint: group_parent_hint.clone(),
                                        choices: &group_options,
                                        fields: &fields,
                                    },
                                    cx,
                                )),
                        ),
                )
            })
            .when(editor.kind.is_ssh_backed(), |this| {
                this.child(connection_editor_ssh_section(
                    section_context,
                    SshConnectionSectionLabels {
                        otp: otp_label.clone(),
                        proxy: proxy_label.clone(),
                        jump: jump_label.clone(),
                    },
                    SshConnectionSectionOptions { auth: auth_options },
                    cx,
                ))
            })
            .when(editor.kind == ConnectionKindTab::Adb, |this| {
                let snapshot = self.android.device_snapshot();
                this.child(android::section(self, section_context, snapshot, cx))
            })
            .when(editor.kind == ConnectionKindTab::Local, |this| {
                this.child(connection_editor_local_section(section_context, cx))
            })
            .when(editor.kind == ConnectionKindTab::Telnet, |this| {
                this.child(connection_editor_telnet_section(section_context, cx))
            })
            .when(editor.kind == ConnectionKindTab::Serial, |this| {
                this.child(connection_editor_serial_section(section_context, cx))
            })
            .when(editor.kind == ConnectionKindTab::Rdp, |this| {
                this.child(connection_editor_rdp_section(section_context, cx))
            })
            .when(editor.kind == ConnectionKindTab::Spice, |this| {
                this.child(spice::section(section_context, cx))
            })
            .when(editor.kind == ConnectionKindTab::Vnc, |this| {
                this.child(connection_editor_vnc_section(section_context, cx))
            })
            .when(editor.kind == ConnectionKindTab::Ftp, |this| {
                this.child(connection_editor_ftp_section(section_context, cx))
            })
            .when(editor.kind == ConnectionKindTab::Browser, |this| {
                this.child(connection_editor_browser_section(section_context, cx))
            })
            .when(editor.section == ConnectionEditorSection::Basic, |this| {
                this.child(tags::connection_tags_field(palette, &editor, &fields, cx))
            })
            .when(editor.section == ConnectionEditorSection::Basic, |this| {
                this.child(connection_description_field(
                    palette,
                    description_label,
                    &fields,
                    cx,
                ))
            });

        let content = div()
            .id(SharedString::from(format!(
                "connection-editor-scroll-{}",
                editor.section.id()
            )))
            .debug_selector(|| "connection-editor-scroll".to_string())
            .relative()
            .min_w_0()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .on_scroll(cx.listener(|this, _: &gpui::ScrollEvent, window, cx| {
                if this.connection_editor_select_menu_is_focused(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .when(narrow, |this| this.px_4().py_4())
            .when(!narrow, |this| this.px_6().py_5())
            .child(section_body);
        let card = layout::connection_editor_frame(
            layout::ConnectionEditorFrame {
                palette,
                chrome: layout::EditorChrome {
                    kind: editor.kind,
                    section: editor.section,
                    defaults_mode: editor.defaults_mode,
                    save_enabled,
                    test_enabled,
                    test_running,
                },
                title,
                content: content.into_any_element(),
                navigation_focus: self.connection_state.editor_navigation_focus(),
                editor_focus: self.connection_state.editor_focus_handle(),
                scroll,
                native_window,
                height,
                wide,
                navigation_width,
                protocol_select,
                protocol_kinds,
                modified_sections,
                validation_error: editor.error.clone(),
                test_disabled_reason,
            },
            cx,
        );
        let surface = div()
            .relative()
            .w_full()
            .when(native_window, |this| this.size_full())
            .overflow_hidden()
            .bg(rgb(palette.bg))
            .child(card)
            .when(agent_identity_picker_open, |this| {
                this.child(connection_editor_agent_identity_picker(
                    palette, &editor, cx,
                ))
            })
            .when_some(credential_overlay, |this, overlay| {
                this.child(self.connection_editor_credential_manager(overlay, cx))
            });
        if native_window {
            surface.into_any_element()
        } else {
            modal_dialog_shell(
                palette,
                self.shell_surface_color(palette.bg),
                "connection-editor-modal",
                900.,
                surface,
            )
            .into_any_element()
        }
    }
}

// Reuse the editor's sorted groups, omitting the empty and pending choices.
fn editor_jump_groups(options: &[ConnectionEditorGroupMenuOption]) -> Vec<NyaSelectGroup> {
    options
        .iter()
        .filter(|group| !group.disabled)
        .filter_map(|group| {
            Some(NyaSelectGroup::new(
                group.value.clone()?,
                group.label.clone(),
                group.depth,
            ))
        })
        .collect()
}

/// Non-basic sections whose fields differ from protocol defaults, surfaced as
/// subtle dot badges in the editor sidebar.
fn connection_editor_modified_sections(
    editor: &ConnectionEditorState,
) -> Vec<ConnectionEditorSection> {
    let mut modified = Vec::new();
    let sections = ConnectionEditorSection::for_kind(editor.kind, editor.defaults_mode);
    for &section in sections {
        let is_modified = match section {
            ConnectionEditorSection::Basic | ConnectionEditorSection::Serial => false,
            ConnectionEditorSection::Network => {
                editor.proxy_id.is_some()
                    || editor.proxy_jump_id.is_some()
                    || (editor.kind == ConnectionKindTab::Spice
                        && !editor.spice.proxy.trim().is_empty())
            }
            ConnectionEditorSection::Terminal => match editor.kind {
                ConnectionKindTab::Ssh => {
                    editor.ssh_profile != nyaterm_core::SshProfile::Standard
                        || editor.terminal_type.is_some()
                        || !editor.encoding.trim().is_empty()
                        || editor.ssh_compatibility_mode
                        || editor.dynamic_tab_title
                        || editor.backspace_mode != "del"
                        || editor.recording.is_some()
                }
                ConnectionKindTab::Mosh => {
                    editor.backspace_mode != "del"
                        || editor.dynamic_tab_title
                        || editor.recording.is_some()
                }
                ConnectionKindTab::Et => {
                    !editor.encoding.trim().is_empty()
                        || editor.backspace_mode != "del"
                        || editor.dynamic_tab_title
                        || editor.recording.is_some()
                }
                ConnectionKindTab::Local => {
                    !editor.encoding.trim().is_empty()
                        || editor.dynamic_tab_title
                        || editor.recording.is_some()
                }
                ConnectionKindTab::Telnet => {
                    editor.backspace_mode != "del"
                        || editor.telnet_enter_mode != "cr"
                        || !editor.encoding.trim().is_empty()
                        || editor.recording.is_some()
                }
                ConnectionKindTab::Serial => {
                    editor.backspace_mode != "ctrl_h"
                        || !editor.encoding.trim().is_empty()
                        || editor.disable_raw_colors
                        || editor.recording.is_some()
                }
                _ => false,
            },
            ConnectionEditorSection::Sftp => {
                !editor.sftp_enabled
                    || editor.sftp_compatibility_mode
                    || editor.sftp_cwd_follow_mode != "shell_integration"
                    || editor.sftp_shell_detection_timeout_ms != "3000"
                    || !editor.sftp_filename_encoding.trim().is_empty()
                    || editor.sftp_pipeline_depth.is_some()
                    || !editor.sftp_initial_directory.trim().is_empty()
                    || !editor.sftp_local_initial_directory.trim().is_empty()
            }
            ConnectionEditorSection::Forwarding => {
                editor.agent_forwarding_config.enabled || editor.x11_forwarding
            }
            ConnectionEditorSection::PostLogin => {
                editor.post_login_enabled
                    || editor.post_login_interactive_enabled
                    || !editor.post_login_command.trim().is_empty()
                    || !editor.post_login_steps.is_empty()
            }
            ConnectionEditorSection::Algorithms => {
                editor.ssh_algorithm_mode != "compatible" || editor.allow_short_rsa_host_keys
            }
            ConnectionEditorSection::AutoLogin => {
                !editor.telnet_auto_login_enabled
                    || !editor.telnet_auto_login_send_wake_enter
                    || editor.telnet_auto_login_timeout_ms != "60000"
                    || editor.telnet_auto_login_max_retries != "0"
                    || !editor
                        .telnet_auto_login_username_prompt_regex
                        .trim()
                        .is_empty()
                    || !editor
                        .telnet_auto_login_password_prompt_regex
                        .trim()
                        .is_empty()
                    || !editor
                        .telnet_auto_login_success_prompt_regex
                        .trim()
                        .is_empty()
                    || !editor
                        .telnet_auto_login_failure_prompt_regex
                        .trim()
                        .is_empty()
            }
            ConnectionEditorSection::Compatibility => {
                editor.raw_tcp_cli
                    || editor.local_echo
                    || editor.local_line_edit
                    || editor.force_character_at_a_time
                    || !editor.send_naws
                    || !editor.send_sga
                    || editor.telnet_keep_alive_interval_secs
                        != nyaterm_core::models::connection::DEFAULT_TELNET_KEEP_ALIVE_INTERVAL_SECS
                            .to_string()
            }
            ConnectionEditorSection::Security => match editor.kind {
                ConnectionKindTab::Rdp => {
                    editor.rdp_security != nyaterm_core::RdpSecuritySettings::default()
                }
                ConnectionKindTab::Vnc => {
                    editor.vnc_security != nyaterm_core::VncSecuritySettings::default()
                }
                ConnectionKindTab::Spice => {
                    editor.spice.settings.security
                        != nyaterm_core::spice::settings::SpiceSecuritySettings::default()
                        || !editor.spice.ca_pem.trim().is_empty()
                        || !editor.spice.certificate_subject.trim().is_empty()
                }
                _ => false,
            },
            ConnectionEditorSection::Display => match editor.kind {
                ConnectionKindTab::Rdp => {
                    editor.rdp_display != nyaterm_core::RdpDisplaySettings::default()
                }
                ConnectionKindTab::Vnc => {
                    editor.vnc_display != nyaterm_core::VncDisplaySettings::default()
                }
                ConnectionKindTab::Spice => {
                    let defaults = nyaterm_core::spice::settings::SpiceSettings::default();
                    editor.spice.settings.dynamic_resolution != defaults.dynamic_resolution
                        || editor.spice.settings.fit_window != defaults.fit_window
                        || editor.spice.settings.view_only != defaults.view_only
                }
                _ => false,
            },
            ConnectionEditorSection::Session => match editor.kind {
                ConnectionKindTab::Rdp => {
                    editor.rdp_backend != "builtin"
                        || editor.rdp_swap_control_command
                        || editor.rdp_reconnect != nyaterm_core::RdpReconnectSettings::default()
                        || editor.rdp_redirection != nyaterm_core::RdpRedirectionSettings::default()
                }
                ConnectionKindTab::Vnc => {
                    editor.vnc_clipboard != nyaterm_core::VncClipboardSettings::default()
                        || !editor.vnc_shared
                        || editor.vnc_view_only
                        || editor.vnc_reconnect != nyaterm_core::VncReconnectSettings::default()
                }
                ConnectionKindTab::Spice => {
                    let defaults = nyaterm_core::spice::settings::SpiceSettings::default();
                    editor.spice.settings.clipboard != defaults.clipboard
                        || editor.spice.settings.audio_playback != defaults.audio_playback
                        || editor.spice.settings.file_transfer != defaults.file_transfer
                        || editor.spice.reconnect_attempts.trim() != "5"
                }
                _ => false,
            },
            ConnectionEditorSection::Charset => editor.ftp_filename_encoding_mode != "auto",
            ConnectionEditorSection::Advanced => {
                editor.ftp_passive_mode != "auto"
                    || editor.ftp_ascii_mode
                    || editor.ftp_security_mode != "none"
                    || editor.ftp_tls_version != "auto"
                    || !editor.ftp_initial_directory.trim().is_empty()
                    || !editor.ftp_local_initial_directory.trim().is_empty()
                    || editor.ftp_connect_timeout_ms != "15000"
            }
            ConnectionEditorSection::AndroidScreen => editor.android_screen != Default::default(),
        };
        if is_modified {
            modified.push(section);
        }
    }
    modified
}

fn connection_description_field(
    palette: crate::theme::ThemePalette,
    label: impl Into<SharedString>,
    fields: &ConnectionEditorFields,
    cx: &App,
) -> impl IntoElement {
    let label: SharedString = label.into();
    let entity = fields.get(&ConnectionEditorField::Description);
    let handle = entity.map(|field| field.read(cx).focus_handle());
    let focused = entity.is_some_and(|field| field.read(cx).has_focus());
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(rgb(palette.text_muted))
                .child(label),
        )
        .child(
            div()
                .id("connection-editor-description")
                .debug_selector(|| "connection-editor-description".to_string())
                // Fixed: in a flex column the box would otherwise shrink to
                // whatever space the form had left, cutting a row in half.
                .h(px(56.))
                .flex_none()
                .min_w_0()
                .overflow_hidden()
                .rounded_sm()
                .border_1()
                .border_color(ordinary_input_shell_border_color(palette, focused))
                .when(focused, |this| {
                    this.shadow(ordinary_input_focus_ring(palette))
                })
                .bg(rgb(palette.input_surface()))
                .px(px(ORDINARY_INPUT_SHELL_PADDING_X_PX))
                // Textarea supplies its own top padding; adding shell padding
                // here pushes the first line toward the center of this short box.
                .cursor_text()
                .when_some(handle, |this, handle| {
                    this.on_click(move |_, window, cx| {
                        window.focus(&handle, cx);
                    })
                })
                .children(entity.map(NyaInput::new)),
        )
}

fn connection_proxy_jump_would_cycle(
    connections: &[SavedConnection],
    current_id: Option<&str>,
    candidate: &SavedConnection,
) -> bool {
    let Some(current_id) = current_id else {
        return false;
    };
    let mut seen = HashSet::new();
    let mut next_id = Some(candidate.id.clone());
    while let Some(id) = next_id {
        if id == current_id || !seen.insert(id.clone()) {
            return true;
        }
        next_id = connections
            .iter()
            .find(|connection| connection.id == id)
            .and_then(|connection| connection.network.as_ref())
            .and_then(|network| network.proxy_jump_id.clone());
    }
    false
}

#[cfg(test)]
mod tests;

impl layout::EditorFrameHost for NyaTermApp {
    fn editor_frame_select_section(
        &mut self,
        section: ConnectionEditorSection,
        focus_navigation: bool,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        self.set_connection_editor_section(section, cx);
        if focus_navigation {
            window.focus(&self.connection_state.editor_navigation_focus(), cx);
        }
    }

    fn editor_frame_select_kind(
        &mut self,
        kind: ConnectionKindTab,
        _window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        self.set_connection_editor_kind(kind, cx);
    }

    fn editor_frame_navigation_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> bool {
        let Some((kind, section, defaults_mode)) = self
            .connection_state
            .active_editor_draft()
            .map(|editor| (editor.kind, editor.section, editor.defaults_mode))
        else {
            return false;
        };
        let sections = ConnectionEditorSection::for_kind(kind, defaults_mode);
        let index = sections
            .iter()
            .position(|candidate| *candidate == section)
            .unwrap_or(0);
        let next = match event.keystroke.key.as_str() {
            "up" => Some(index.saturating_sub(1)),
            "down" => Some((index + 1).min(sections.len() - 1)),
            "home" => Some(0),
            "end" => Some(sections.len() - 1),
            "tab" if !event.keystroke.modifiers.shift => {
                window.focus(&self.connection_state.editor_section_focus(), cx);
                window.focus_next(cx);
                return true;
            }
            _ => return false,
        };
        let Some(index) = next else {
            return false;
        };
        self.set_connection_editor_section(sections[index], cx);
        true
    }

    fn editor_frame_key_down(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> bool {
        if event.keystroke.key != "escape" && self.connection_editor_select_is_focused(window, cx) {
            return false;
        }
        self.handle_connection_editor_key_down(event, window, cx)
    }

    fn editor_frame_save(&mut self, window: &mut gpui::Window, cx: &mut gpui::Context<Self>) {
        self.save_connection_editor(window, cx);
    }

    fn editor_frame_test_connection(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        self.test_connection_editor(window, cx);
    }

    fn editor_frame_cancel(&mut self, _window: &mut gpui::Window, cx: &mut gpui::Context<Self>) {
        self.close_connection_editor(cx);
    }
}
