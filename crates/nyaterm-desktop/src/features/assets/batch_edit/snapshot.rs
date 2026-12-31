//! Only display options cross the catalog boundary. Never retain credential
//! records or a second copy of the connection catalog in the editor.
use super::{AssetBatchEditDraft, BatchFieldKey, basis::select_initial_value, options};
use crate::features::NyaTermApp;
use nyaterm_core::{ConnectionBatchKind, models::SshProfile};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaSelectGroup, NyaSelectOption};

pub(super) struct AssetBatchEditSnapshot {
    pub(super) choices: Vec<(BatchFieldKey, Vec<NyaSelectOption>)>,
    pub(super) proxies: Vec<NyaSelectGroup>,
    pub(super) jumps: Vec<NyaSelectGroup>,
}

impl AssetBatchEditSnapshot {
    pub(super) fn project(app: &NyaTermApp, draft: &AssetBatchEditDraft) -> Self {
        let selected_value =
            |field: BatchFieldKey| select_initial_value(draft, field).unwrap_or_default();
        let selected_ids = draft.ids();
        let account_kind = draft.display_kind();
        let terminal_profile = if selected_value(BatchFieldKey::SshProfile) == "network_device" {
            SshProfile::NetworkDevice
        } else {
            SshProfile::Standard
        };
        // Each protocol offers exactly the modes its editor offers; broad
        // options would let the batch write a mode the connection cannot use.
        let auth_options = match account_kind {
            Some(ConnectionBatchKind::Ssh | ConnectionBatchKind::Sftp) => vec![
                nyaterm_ui::NyaSelectOption::new("password", t!("dialog.password")),
                nyaterm_ui::NyaSelectOption::new("key", t!("dialog.privateKey")),
                nyaterm_ui::NyaSelectOption::new("agent", t!("dialog.sshAgent")),
                nyaterm_ui::NyaSelectOption::new("none", t!("dialog.noAuthentication")),
            ],
            Some(ConnectionBatchKind::Ftp) => vec![
                nyaterm_ui::NyaSelectOption::new("password", t!("dialog.password")),
                nyaterm_ui::NyaSelectOption::new("none", t!("dialog.ftpAnonymousLogin")),
            ],
            _ => vec![
                nyaterm_ui::NyaSelectOption::new("password", t!("dialog.password")),
                nyaterm_ui::NyaSelectOption::new("none", t!("dialog.noAuthentication")),
            ],
        };
        let choices = vec![
            (BatchFieldKey::AuthMode, auth_options),
            (
                BatchFieldKey::Group,
                options::group_select_options(app.connection_state.groups()),
            ),
            (BatchFieldKey::Icon, {
                let mut icons = options::icon_select_options();
                icons.extend(
                    app.connection_state
                        .custom_icons
                        .records
                        .iter()
                        .map(|icon| {
                            nyaterm_ui::NyaSelectOption::new(icon.id.clone(), icon.name.clone())
                        }),
                );
                icons
            }),
            (
                BatchFieldKey::MoshPrediction,
                vec![
                    nyaterm_ui::NyaSelectOption::new("adaptive", t!("mosh.adaptive")),
                    nyaterm_ui::NyaSelectOption::new("always", t!("mosh.always")),
                    nyaterm_ui::NyaSelectOption::new("never", t!("mosh.never")),
                ],
            ),
            (BatchFieldKey::Encoding, options::encoding_select_options()),
            (
                BatchFieldKey::Backspace,
                options::backspace_select_options(),
            ),
            (
                BatchFieldKey::SshProfile,
                options::ssh_profile_select_options(),
            ),
            (
                BatchFieldKey::TerminalType,
                options::terminal_type_select_options(terminal_profile),
            ),
            (
                BatchFieldKey::SftpCwdFollow,
                options::sftp_cwd_follow_select_options(),
            ),
            (
                BatchFieldKey::SftpFilenameEncoding,
                options::sftp_filename_encoding_select_options(),
            ),
            (
                BatchFieldKey::SftpPipelineDepth,
                options::sftp_pipeline_depth_select_options(&selected_value(
                    BatchFieldKey::SftpPipelineDepth,
                )),
            ),
            (
                BatchFieldKey::SshAlgorithmMode,
                options::ssh_algorithm_mode_select_options(),
            ),
            (
                BatchFieldKey::RdpCertificatePolicy,
                options::rdp_certificate_policy_select_options(),
            ),
            (
                BatchFieldKey::VncSecurityMode,
                options::vnc_security_select_options(),
            ),
            (
                BatchFieldKey::Account,
                options::account_select_options(
                    app.security.passwords(),
                    account_kind,
                    &selected_value(BatchFieldKey::Account),
                ),
            ),
            (
                BatchFieldKey::Key,
                options::key_select_options(
                    app.security.ssh_keys(),
                    &selected_value(BatchFieldKey::Key),
                ),
            ),
            (
                BatchFieldKey::Otp,
                options::otp_select_options(
                    app.security.otp_entries(),
                    &selected_value(BatchFieldKey::Otp),
                ),
            ),
            (
                BatchFieldKey::Proxy,
                options::proxy_select_options(
                    app.tunnel_state.proxies(),
                    &selected_value(BatchFieldKey::Proxy),
                ),
            ),
            (
                BatchFieldKey::ProxyJump,
                options::proxy_jump_select_options(
                    app.connection_state.connections(),
                    &selected_value(BatchFieldKey::ProxyJump),
                    selected_ids,
                ),
            ),
            (
                BatchFieldKey::SshAuthAgentEndpoint,
                options::ssh_agent_endpoint_select_options(&selected_value(
                    BatchFieldKey::SshAuthAgentEndpoint,
                )),
            ),
            (
                BatchFieldKey::AgentPolicy,
                options::ssh_agent_policy_select_options(&selected_value(
                    BatchFieldKey::AgentPolicy,
                )),
            ),
            (
                BatchFieldKey::RdpBackend,
                options::rdp_backend_select_options(&selected_value(BatchFieldKey::RdpBackend)),
            ),
            (
                BatchFieldKey::RdpDisplayMode,
                options::rdp_display_mode_select_options(&selected_value(
                    BatchFieldKey::RdpDisplayMode,
                )),
            ),
            (
                BatchFieldKey::RdpAudio,
                options::rdp_audio_select_options(&selected_value(BatchFieldKey::RdpAudio)),
            ),
            (
                BatchFieldKey::VncScaleMode,
                options::vnc_scale_select_options(&selected_value(BatchFieldKey::VncScaleMode)),
            ),
            (
                BatchFieldKey::RecordingMode,
                options::recording_mode_select_options(&selected_value(
                    BatchFieldKey::RecordingMode,
                )),
            ),
            (
                BatchFieldKey::SerialPort,
                options::serial_port_select_options(
                    app.connection_state.serial_ports(),
                    &app.serial_ports_in_use(),
                    &selected_value(BatchFieldKey::SerialPort),
                ),
            ),
            (
                BatchFieldKey::BaudRate,
                options::baud_rate_select_options(&selected_value(BatchFieldKey::BaudRate)),
            ),
            (
                BatchFieldKey::DataBits,
                options::data_bits_select_options(&selected_value(BatchFieldKey::DataBits)),
            ),
            (
                BatchFieldKey::Parity,
                options::parity_select_options(&selected_value(BatchFieldKey::Parity)),
            ),
            (
                BatchFieldKey::StopBits,
                options::stop_bits_select_options(&selected_value(BatchFieldKey::StopBits)),
            ),
            (
                BatchFieldKey::FlowControl,
                options::flow_control_select_options(&selected_value(BatchFieldKey::FlowControl)),
            ),
            (
                BatchFieldKey::TelnetEnterMode,
                options::telnet_enter_select_options(&selected_value(
                    BatchFieldKey::TelnetEnterMode,
                )),
            ),
            (
                BatchFieldKey::AdbScreenQuality,
                options::android_quality_select_options(),
            ),
            (
                BatchFieldKey::AdbScreenOrientation,
                options::android_orientation_select_options(),
            ),
            (
                BatchFieldKey::FtpPassiveMode,
                options::ftp_passive_select_options(&selected_value(BatchFieldKey::FtpPassiveMode)),
            ),
            (
                BatchFieldKey::FtpFilenameEncodingMode,
                options::ftp_filename_encoding_mode_select_options(),
            ),
            (
                BatchFieldKey::FtpFilenameEncoding,
                options::ftp_filename_encoding_select_options(&selected_value(
                    BatchFieldKey::FtpFilenameEncoding,
                )),
            ),
            (
                BatchFieldKey::FtpSecurityMode,
                options::ftp_security_select_options(&selected_value(
                    BatchFieldKey::FtpSecurityMode,
                )),
            ),
            (
                BatchFieldKey::FtpTlsVersion,
                options::ftp_tls_select_options(&selected_value(BatchFieldKey::FtpTlsVersion)),
            ),
        ];
        Self {
            choices,
            proxies: app.proxy_select_groups(),
            jumps: app.jump_select_groups(),
        }
    }
}
