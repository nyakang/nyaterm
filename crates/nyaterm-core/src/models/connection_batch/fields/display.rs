//! Canonical strings for batch comparison. Password state and SPICE proxy
//! masking are supplied by the desktop adapter.
use super::BatchFieldKey;
use crate::models::{
    ConnectionType, SavedConnection, SftpCwdFollowMode, SshAlgorithmMode, SshProfile,
    SshTerminalType,
};
fn bool_text(value: bool) -> String {
    if value { "true".into() } else { "false".into() }
}

/// Human-readable label for the read-only endpoint list. Endpoint values are
/// configuration, never secrets.
fn match_endpoint_label(endpoint: &crate::SshAgentEndpoint) -> String {
    match endpoint {
        crate::SshAgentEndpoint::Auto => "Auto".to_string(),
        crate::SshAgentEndpoint::Environment { variable } => {
            format!("Environment ({variable})")
        }
        crate::SshAgentEndpoint::UnixSocket { path } => format!("Socket ({path})"),
        crate::SshAgentEndpoint::WindowsOpenSsh => "Windows OpenSSH".to_string(),
        crate::SshAgentEndpoint::Pageant => "Pageant".to_string(),
    }
}

fn endpoint_values(config: &ConnectionType) -> Option<(&str, u16, &str)> {
    match config {
        ConnectionType::Spice {
            endpoint, username, ..
        } => Some((
            "",
            endpoint.tls_port.or(endpoint.port).unwrap_or(0),
            username,
        )),
        ConnectionType::Et {
            host,
            port,
            username,
            ..
        }
        | ConnectionType::Mosh {
            host,
            port,
            username,
            ..
        }
        | ConnectionType::Sftp {
            host,
            port,
            username,
            ..
        }
        | ConnectionType::Ssh {
            host,
            port,
            username,
            ..
        }
        | ConnectionType::Telnet {
            host,
            port,
            username,
            ..
        }
        | ConnectionType::Rdp {
            host,
            port,
            username,
            ..
        }
        | ConnectionType::Ftp {
            host,
            port,
            username,
            ..
        }
        | ConnectionType::Vnc {
            host,
            port,
            username,
            ..
        } => Some((host.as_str(), *port, username.as_str())),
        _ => None,
    }
}

pub fn field_display_value(
    default_icon: &str,
    connection: &SavedConnection,
    field: BatchFieldKey,
) -> Option<String> {
    let is_ssh = connection.config.is_ssh_backed();
    let supports_post_login =
        is_ssh || matches!(connection.config, ConnectionType::LocalTerminal { .. });
    match field {
        BatchFieldKey::EtServerPath => match &connection.config {
            ConnectionType::Et { et, .. } => Some(et.server_path.clone()),
            _ => None,
        },
        BatchFieldKey::MoshServerPath => match &connection.config {
            ConnectionType::Mosh { mosh, .. } => Some(mosh.server_path.clone()),
            _ => None,
        },
        BatchFieldKey::EtTcpHost => match &connection.config {
            ConnectionType::Et { et, .. } => Some(et.tcp_host.clone()),
            _ => None,
        },
        BatchFieldKey::MoshUdpHost => match &connection.config {
            ConnectionType::Mosh { mosh, .. } => Some(mosh.udp_host.clone()),
            _ => None,
        },
        BatchFieldKey::EtTcpPort => match &connection.config {
            ConnectionType::Et { et, .. } => Some(et.tcp_port.to_string()),
            _ => None,
        },
        BatchFieldKey::MoshPortStart => match &connection.config {
            ConnectionType::Mosh { mosh, .. } => Some(mosh.udp_port_start.to_string()),
            _ => None,
        },
        BatchFieldKey::MoshPortEnd => match &connection.config {
            ConnectionType::Mosh { mosh, .. } => Some(mosh.udp_port_end.to_string()),
            _ => None,
        },
        BatchFieldKey::MoshPrediction => match &connection.config {
            ConnectionType::Mosh { mosh, .. } => Some(
                match mosh.prediction {
                    crate::mosh::MoshPrediction::Adaptive => "adaptive",
                    crate::mosh::MoshPrediction::Always => "always",
                    crate::mosh::MoshPrediction::Never => "never",
                }
                .to_owned(),
            ),
            _ => None,
        },

        BatchFieldKey::Name => Some(connection.name.clone()),
        BatchFieldKey::SpiceTcpPort => match &connection.config {
            ConnectionType::Spice { endpoint, .. } => {
                Some(endpoint.port.map(|p| p.to_string()).unwrap_or_default())
            }
            _ => None,
        },
        BatchFieldKey::SpiceTlsPort => match &connection.config {
            ConnectionType::Spice { endpoint, .. } => {
                Some(endpoint.tls_port.map(|p| p.to_string()).unwrap_or_default())
            }
            _ => None,
        },
        BatchFieldKey::SpiceHttpProxy => None,
        BatchFieldKey::SpiceCaPem => match &connection.config {
            ConnectionType::Spice {
                endpoint: _,
                settings,
                ..
            } => Some(settings.security.ca_pem.clone().unwrap_or_default()),
            _ => None,
        },
        BatchFieldKey::SpiceCertificateSubject => match &connection.config {
            ConnectionType::Spice {
                endpoint: _,
                settings,
                ..
            } => Some(
                settings
                    .security
                    .certificate_subject
                    .clone()
                    .unwrap_or_default(),
            ),
            _ => None,
        },
        BatchFieldKey::SpiceRequireTls => match &connection.config {
            ConnectionType::Spice {
                endpoint: _,
                settings,
                ..
            } => Some(bool_text(settings.security.require_tls)),
            _ => None,
        },
        BatchFieldKey::SpiceDynamicResolution => match &connection.config {
            ConnectionType::Spice {
                endpoint: _,
                settings,
                ..
            } => Some(bool_text(settings.dynamic_resolution)),
            _ => None,
        },
        BatchFieldKey::SpiceFitWindow => match &connection.config {
            ConnectionType::Spice {
                endpoint: _,
                settings,
                ..
            } => Some(bool_text(settings.fit_window)),
            _ => None,
        },
        BatchFieldKey::SpiceViewOnly => match &connection.config {
            ConnectionType::Spice {
                endpoint: _,
                settings,
                ..
            } => Some(bool_text(settings.view_only)),
            _ => None,
        },
        BatchFieldKey::SpiceClipboardToGuest => match &connection.config {
            ConnectionType::Spice {
                endpoint: _,
                settings,
                ..
            } => Some(bool_text(settings.clipboard.can_send())),
            _ => None,
        },
        BatchFieldKey::SpiceClipboardFromGuest => match &connection.config {
            ConnectionType::Spice {
                endpoint: _,
                settings,
                ..
            } => Some(bool_text(settings.clipboard.can_receive())),
            _ => None,
        },
        BatchFieldKey::SpiceAudioPlayback => match &connection.config {
            ConnectionType::Spice {
                endpoint: _,
                settings,
                ..
            } => Some(bool_text(settings.audio_playback)),
            _ => None,
        },
        BatchFieldKey::SpiceFileTransfer => match &connection.config {
            ConnectionType::Spice {
                endpoint: _,
                settings,
                ..
            } => Some(bool_text(settings.file_transfer)),
            _ => None,
        },
        BatchFieldKey::SpiceReconnectAttempts => match &connection.config {
            ConnectionType::Spice {
                endpoint: _,
                settings,
                ..
            } => Some(settings.reconnect_attempts.to_string()),
            _ => None,
        },
        BatchFieldKey::Tags => Some(connection.tags.join(", ")),
        BatchFieldKey::Host if matches!(connection.config, ConnectionType::Spice { .. }) => None,
        BatchFieldKey::Host => {
            endpoint_values(&connection.config).map(|(host, _, _)| host.to_string())
        }
        BatchFieldKey::Account => Some(
            connection
                .auth
                .as_ref()
                .and_then(|auth| auth.saved_account_id())
                .unwrap_or_default()
                .to_string(),
        ),
        BatchFieldKey::Password => None,
        BatchFieldKey::AuthMode => Some(
            connection
                .auth
                .as_ref()
                .map(|auth| auth.mode.clone())
                .filter(|mode| !mode.is_empty())
                .unwrap_or_else(|| "password".to_string()),
        ),
        BatchFieldKey::Otp => Some(
            connection
                .auth
                .as_ref()
                .and_then(|auth| auth.otp_id.as_deref())
                .unwrap_or_default()
                .to_string(),
        ),
        BatchFieldKey::OtpAutoFill => Some(bool_text(
            connection
                .auth
                .as_ref()
                .is_some_and(|auth| auth.auto_fill_otp),
        )),
        BatchFieldKey::Key => Some(
            connection
                .auth
                .as_ref()
                .and_then(|auth| auth.key_id.as_deref())
                .unwrap_or_default()
                .to_string(),
        ),
        BatchFieldKey::SshAuthAgentEndpoint => match &connection.config {
            ConnectionType::Et {
                auth_agent_endpoint,
                ..
            }
            | ConnectionType::Mosh {
                auth_agent_endpoint,
                ..
            }
            | ConnectionType::Sftp {
                auth_agent_endpoint,
                ..
            }
            | ConnectionType::Ssh {
                auth_agent_endpoint,
                ..
            } => Some(match auth_agent_endpoint {
                None | Some(crate::SshAgentEndpoint::Auto) => "auto".to_string(),
                Some(crate::SshAgentEndpoint::Environment { .. }) => "environment".to_string(),
                Some(crate::SshAgentEndpoint::UnixSocket { .. }) => "unix_socket".to_string(),
                Some(crate::SshAgentEndpoint::Pageant) => "pageant".to_string(),
                Some(crate::SshAgentEndpoint::WindowsOpenSsh) => "windows_openssh".to_string(),
            }),
            _ => None,
        },
        // Both text fields stay applicable for SSH even when the endpoint type
        // currently selects the other one: the user may switch the type and the
        // value has to be editable in the same draft.
        BatchFieldKey::SshAuthAgentEnvironment => match &connection.config {
            ConnectionType::Et {
                auth_agent_endpoint,
                ..
            }
            | ConnectionType::Mosh {
                auth_agent_endpoint,
                ..
            }
            | ConnectionType::Sftp {
                auth_agent_endpoint,
                ..
            }
            | ConnectionType::Ssh {
                auth_agent_endpoint,
                ..
            } => Some(match auth_agent_endpoint {
                Some(crate::SshAgentEndpoint::Environment { variable }) => variable.clone(),
                _ => String::new(),
            }),
            _ => None,
        },
        BatchFieldKey::SshAuthAgentSocket => match &connection.config {
            ConnectionType::Et {
                auth_agent_endpoint,
                ..
            }
            | ConnectionType::Mosh {
                auth_agent_endpoint,
                ..
            }
            | ConnectionType::Sftp {
                auth_agent_endpoint,
                ..
            }
            | ConnectionType::Ssh {
                auth_agent_endpoint,
                ..
            } => Some(match auth_agent_endpoint {
                Some(crate::SshAgentEndpoint::UnixSocket { path }) => path.clone(),
                _ => String::new(),
            }),
            _ => None,
        },
        BatchFieldKey::Proxy => Some(
            connection
                .network
                .as_ref()
                .and_then(|network| network.proxy_id.as_deref())
                .unwrap_or_default()
                .to_string(),
        ),
        BatchFieldKey::ProxyJump => Some(
            connection
                .network
                .as_ref()
                .and_then(|network| network.proxy_jump_id.as_deref())
                .unwrap_or_default()
                .to_string(),
        ),
        BatchFieldKey::ShellPath => match &connection.config {
            ConnectionType::LocalTerminal { shell_path, .. } => Some(shell_path.clone()),
            _ => None,
        },
        BatchFieldKey::ShellArgs => match &connection.config {
            ConnectionType::LocalTerminal { shell_args, .. } => Some(shell_args.clone()),
            _ => None,
        },
        BatchFieldKey::WorkingDir => match &connection.config {
            ConnectionType::LocalTerminal { working_dir, .. } => {
                Some(working_dir.clone().unwrap_or_default())
            }
            _ => None,
        },
        BatchFieldKey::SerialPort => match &connection.config {
            ConnectionType::Serial { port_name, .. } => Some(port_name.clone()),
            _ => None,
        },
        BatchFieldKey::BaudRate => match &connection.config {
            ConnectionType::Serial { baud_rate, .. } => Some(baud_rate.to_string()),
            _ => None,
        },
        BatchFieldKey::DataBits => match &connection.config {
            ConnectionType::Serial { data_bits, .. } => Some(data_bits.to_string()),
            _ => None,
        },
        BatchFieldKey::Parity => match &connection.config {
            ConnectionType::Serial { parity, .. } => Some(parity.clone()),
            _ => None,
        },
        BatchFieldKey::StopBits => match &connection.config {
            ConnectionType::Serial { stop_bits, .. } => Some(stop_bits.clone()),
            _ => None,
        },
        BatchFieldKey::FlowControl => match &connection.config {
            ConnectionType::Serial { flow_control, .. } => Some(flow_control.as_str().to_string()),
            _ => None,
        },
        BatchFieldKey::TelnetRawTcp => match &connection.config {
            ConnectionType::Telnet { raw_tcp_cli, .. } => Some(bool_text(*raw_tcp_cli)),
            _ => None,
        },
        BatchFieldKey::TelnetKeepAlive => match &connection.config {
            ConnectionType::Telnet {
                keep_alive_interval_secs,
                ..
            } => Some(keep_alive_interval_secs.to_string()),
            _ => None,
        },
        BatchFieldKey::TelnetLocalEcho => match &connection.config {
            ConnectionType::Telnet { local_echo, .. } => Some(bool_text(*local_echo)),
            _ => None,
        },
        BatchFieldKey::TelnetLocalLineEdit => match &connection.config {
            ConnectionType::Telnet {
                local_line_edit, ..
            } => Some(bool_text(*local_line_edit)),
            _ => None,
        },
        BatchFieldKey::TelnetForceChar => match &connection.config {
            ConnectionType::Telnet {
                force_character_at_a_time,
                ..
            } => Some(bool_text(*force_character_at_a_time)),
            _ => None,
        },
        BatchFieldKey::TelnetSendNaws => match &connection.config {
            ConnectionType::Telnet { send_naws, .. } => Some(bool_text(*send_naws)),
            _ => None,
        },
        BatchFieldKey::TelnetSendSga => match &connection.config {
            ConnectionType::Telnet { send_sga, .. } => Some(bool_text(*send_sga)),
            _ => None,
        },
        BatchFieldKey::TelnetEnterMode => match &connection.config {
            ConnectionType::Telnet { enter_mode, .. } => Some(enter_mode.clone()),
            _ => None,
        },
        BatchFieldKey::TelnetAutoLoginEnabled => match &connection.config {
            ConnectionType::Telnet { auto_login, .. } => Some(bool_text(auto_login.enabled)),
            _ => None,
        },
        BatchFieldKey::TelnetAutoLoginWake => match &connection.config {
            ConnectionType::Telnet { auto_login, .. } => {
                Some(bool_text(auto_login.send_wake_enter))
            }
            _ => None,
        },
        BatchFieldKey::TelnetAutoLoginTimeout => match &connection.config {
            ConnectionType::Telnet { auto_login, .. } => Some(auto_login.timeout_ms.to_string()),
            _ => None,
        },
        BatchFieldKey::TelnetAutoLoginRetries => match &connection.config {
            ConnectionType::Telnet { auto_login, .. } => Some(auto_login.max_retries.to_string()),
            _ => None,
        },
        BatchFieldKey::TelnetAutoLoginUserPrompt => match &connection.config {
            ConnectionType::Telnet { auto_login, .. } => {
                Some(auto_login.username_prompt_regex.clone().unwrap_or_default())
            }
            _ => None,
        },
        BatchFieldKey::TelnetAutoLoginPasswordPrompt => match &connection.config {
            ConnectionType::Telnet { auto_login, .. } => {
                Some(auto_login.password_prompt_regex.clone().unwrap_or_default())
            }
            _ => None,
        },
        BatchFieldKey::TelnetAutoLoginSuccessPrompt => match &connection.config {
            ConnectionType::Telnet { auto_login, .. } => {
                Some(auto_login.success_prompt_regex.clone().unwrap_or_default())
            }
            _ => None,
        },
        BatchFieldKey::TelnetAutoLoginFailurePrompt => match &connection.config {
            ConnectionType::Telnet { auto_login, .. } => {
                Some(auto_login.failure_prompt_regex.clone().unwrap_or_default())
            }
            _ => None,
        },
        BatchFieldKey::RdpDomain => match &connection.config {
            ConnectionType::Rdp { domain, .. } => Some(domain.clone()),
            _ => None,
        },
        BatchFieldKey::RdpBackend => match &connection.config {
            ConnectionType::Rdp { backend, .. } => Some(backend.clone()),
            _ => None,
        },
        BatchFieldKey::RdpDisplayMode => match &connection.config {
            ConnectionType::Rdp { display, .. } => Some(display.mode.clone()),
            _ => None,
        },
        BatchFieldKey::RdpWidth => match &connection.config {
            ConnectionType::Rdp { display, .. } => Some(display.width.to_string()),
            _ => None,
        },
        BatchFieldKey::RdpHeight => match &connection.config {
            ConnectionType::Rdp { display, .. } => Some(display.height.to_string()),
            _ => None,
        },
        BatchFieldKey::RdpWallpaper => match &connection.config {
            ConnectionType::Rdp { display, .. } => Some(bool_text(display.display_wallpaper)),
            _ => None,
        },
        BatchFieldKey::RdpThemes => match &connection.config {
            ConnectionType::Rdp { display, .. } => Some(bool_text(display.display_themes)),
            _ => None,
        },
        BatchFieldKey::RdpFontSmoothing => match &connection.config {
            ConnectionType::Rdp { display, .. } => Some(bool_text(display.enable_font_smoothing)),
            _ => None,
        },
        BatchFieldKey::RdpDesktopComposition => match &connection.config {
            ConnectionType::Rdp { display, .. } => {
                Some(bool_text(display.enable_desktop_composition))
            }
            _ => None,
        },
        BatchFieldKey::RdpDisableFullWindowDrag => match &connection.config {
            ConnectionType::Rdp { display, .. } => {
                Some(bool_text(display.disable_full_window_drag))
            }
            _ => None,
        },
        BatchFieldKey::RdpDisableMenuAnimations => match &connection.config {
            ConnectionType::Rdp { display, .. } => Some(bool_text(display.disable_menu_animations)),
            _ => None,
        },
        BatchFieldKey::RdpDisableCursorShadow => match &connection.config {
            ConnectionType::Rdp { display, .. } => Some(bool_text(display.disable_cursor_shadow)),
            _ => None,
        },
        BatchFieldKey::RdpDisableCursorBlinking => match &connection.config {
            ConnectionType::Rdp { display, .. } => Some(bool_text(display.disable_cursor_blinking)),
            _ => None,
        },
        BatchFieldKey::RdpAutoReconnect => match &connection.config {
            ConnectionType::Rdp { reconnect, .. } => Some(bool_text(reconnect.enabled)),
            _ => None,
        },
        BatchFieldKey::RdpReconnectAttempts => match &connection.config {
            ConnectionType::Rdp { reconnect, .. } => Some(reconnect.max_attempts.to_string()),
            _ => None,
        },
        BatchFieldKey::RdpRedirectClipboard => match &connection.config {
            ConnectionType::Rdp { redirection, .. } => Some(bool_text(redirection.clipboard)),
            _ => None,
        },
        BatchFieldKey::RdpRedirectDrives => match &connection.config {
            ConnectionType::Rdp { redirection, .. } => Some(bool_text(redirection.drives)),
            _ => None,
        },
        BatchFieldKey::RdpDriveLetters => match &connection.config {
            ConnectionType::Rdp { redirection, .. } => Some(redirection.drive_letters.clone()),
            _ => None,
        },
        BatchFieldKey::RdpCustomDrivePath => match &connection.config {
            ConnectionType::Rdp { redirection, .. } => Some(redirection.custom_drive_path.clone()),
            _ => None,
        },
        BatchFieldKey::RdpRedirectPrinters => match &connection.config {
            ConnectionType::Rdp { redirection, .. } => Some(bool_text(redirection.printers)),
            _ => None,
        },
        BatchFieldKey::RdpRedirectPorts => match &connection.config {
            ConnectionType::Rdp { redirection, .. } => Some(bool_text(redirection.ports)),
            _ => None,
        },
        BatchFieldKey::RdpRedirectSmartcards => match &connection.config {
            ConnectionType::Rdp { redirection, .. } => Some(bool_text(redirection.smartcards)),
            _ => None,
        },
        BatchFieldKey::RdpRedirectMicrophone => match &connection.config {
            ConnectionType::Rdp { redirection, .. } => Some(bool_text(redirection.microphone)),
            _ => None,
        },
        BatchFieldKey::RdpRedirectWebauthn => match &connection.config {
            ConnectionType::Rdp { redirection, .. } => Some(bool_text(redirection.webauthn)),
            _ => None,
        },
        BatchFieldKey::RdpAudio => match &connection.config {
            ConnectionType::Rdp { redirection, .. } => Some(redirection.audio.clone()),
            _ => None,
        },
        BatchFieldKey::VncScaleMode => match &connection.config {
            ConnectionType::Vnc { display, .. } => Some(display.scale_mode.clone()),
            _ => None,
        },
        BatchFieldKey::VncClipboard => match &connection.config {
            ConnectionType::Vnc { clipboard, .. } => Some(bool_text(clipboard.enabled)),
            _ => None,
        },
        BatchFieldKey::VncShared => match &connection.config {
            ConnectionType::Vnc { shared, .. } => Some(bool_text(*shared)),
            _ => None,
        },
        BatchFieldKey::VncViewOnly => match &connection.config {
            ConnectionType::Vnc { view_only, .. } => Some(bool_text(*view_only)),
            _ => None,
        },
        BatchFieldKey::VncReconnect => match &connection.config {
            ConnectionType::Vnc { reconnect, .. } => Some(bool_text(reconnect.enabled)),
            _ => None,
        },
        BatchFieldKey::VncReconnectAttempts => match &connection.config {
            ConnectionType::Vnc { reconnect, .. } => Some(reconnect.max_attempts.to_string()),
            _ => None,
        },
        BatchFieldKey::AdbSerial => match &connection.config {
            ConnectionType::Adb { device, .. } => Some(device.serial()),
            _ => None,
        },
        BatchFieldKey::AdbDirectory => match &connection.config {
            ConnectionType::Adb { directory, .. } => Some(directory.clone()),
            _ => None,
        },
        BatchFieldKey::AdbScreenQuality => match &connection.config {
            ConnectionType::Adb { screen, .. } => Some(
                crate::models::android::ScreenQualityPreset::ALL
                    .into_iter()
                    .find(|preset| preset.matches(*screen))
                    .map(|preset| match preset {
                        crate::models::android::ScreenQualityPreset::Smooth => "smooth",
                        crate::models::android::ScreenQualityPreset::Balanced => "balanced",
                        crate::models::android::ScreenQualityPreset::Sharp => "sharp",
                    })
                    .unwrap_or("custom")
                    .to_string(),
            ),
            _ => None,
        },
        BatchFieldKey::AdbScreenMaxSize => match &connection.config {
            ConnectionType::Adb { screen, .. } => Some(screen.max_size.to_string()),
            _ => None,
        },
        BatchFieldKey::AdbScreenFps => match &connection.config {
            ConnectionType::Adb { screen, .. } => Some(screen.max_fps.to_string()),
            _ => None,
        },
        BatchFieldKey::AdbScreenBitRate => match &connection.config {
            ConnectionType::Adb { screen, .. } => Some(screen.bit_rate.to_string()),
            _ => None,
        },
        BatchFieldKey::AdbScreenPowerOn => match &connection.config {
            ConnectionType::Adb { screen, .. } => Some(bool_text(screen.power_on)),
            _ => None,
        },
        BatchFieldKey::AdbScreenOrientation => match &connection.config {
            ConnectionType::Adb { screen, .. } => {
                Some(screen.capture_orientation.server_value().to_string())
            }
            _ => None,
        },
        BatchFieldKey::FtpInitialDirectory => match &connection.config {
            ConnectionType::Ftp {
                initial_directory, ..
            } => Some(initial_directory.clone()),
            _ => None,
        },
        BatchFieldKey::FtpLocalInitialDirectory => match &connection.config {
            ConnectionType::Ftp {
                local_initial_directory,
                ..
            } => Some(local_initial_directory.clone()),
            _ => None,
        },
        BatchFieldKey::FtpPassiveMode => match &connection.config {
            ConnectionType::Ftp { passive_mode, .. } => Some(passive_mode.clone()),
            _ => None,
        },
        BatchFieldKey::FtpFilenameEncodingMode => match &connection.config {
            ConnectionType::Ftp {
                ftp_filename_encoding_mode,
                ..
            } => Some(ftp_filename_encoding_mode.clone()),
            _ => None,
        },
        BatchFieldKey::FtpFilenameEncoding => match &connection.config {
            ConnectionType::Ftp {
                ftp_filename_encoding,
                ..
            } => Some(ftp_filename_encoding.clone()),
            _ => None,
        },
        BatchFieldKey::FtpAsciiMode => match &connection.config {
            ConnectionType::Ftp { ftp_ascii_mode, .. } => Some(bool_text(*ftp_ascii_mode)),
            _ => None,
        },
        BatchFieldKey::FtpSecurityMode => match &connection.config {
            ConnectionType::Ftp {
                ftp_security_mode, ..
            } => Some(ftp_security_mode.clone()),
            _ => None,
        },
        BatchFieldKey::FtpTlsVersion => match &connection.config {
            ConnectionType::Ftp {
                ftp_tls_version, ..
            } => Some(ftp_tls_version.clone()),
            _ => None,
        },
        BatchFieldKey::FtpConnectTimeout => match &connection.config {
            ConnectionType::Ftp {
                connect_timeout_ms, ..
            } => Some(connect_timeout_ms.to_string()),
            _ => None,
        },
        BatchFieldKey::RecordingUseGlobal => Some(bool_text(connection.recording.is_none())),
        BatchFieldKey::RecordingAutoStart => Some(bool_text(
            connection
                .recording
                .as_ref()
                .and_then(|recording| recording.auto_start)
                .unwrap_or(false),
        )),
        BatchFieldKey::RecordingMode => Some(
            match connection
                .recording
                .as_ref()
                .and_then(|recording| recording.mode)
            {
                Some(crate::RecordingMode::Raw) => "raw",
                Some(crate::RecordingMode::Asciicast) => "asciicast",
                _ => "transcript",
            }
            .to_string(),
        ),
        BatchFieldKey::AgentExternal => {
            agent_forwarding_value(connection, |sources, _| bool_text(sources.external_agent))
        }
        BatchFieldKey::AgentStoredKeys => {
            agent_forwarding_value(connection, |sources, _| bool_text(sources.stored_keys))
        }
        BatchFieldKey::AgentPolicy => agent_forwarding_value(connection, |_, config| {
            match config.policy {
                crate::SshAgentForwardingPolicy::All => "all",
                crate::SshAgentForwardingPolicy::Allowlist { .. } => "allowlist",
            }
            .to_string()
        }),
        // The endpoint list is a composite read-only surface, so it keeps a
        // descriptive summary instead of a single scalar control value.
        BatchFieldKey::AgentEndpoints => agent_forwarding_value(connection, |sources, _| {
            sources
                .external_agent_endpoints
                .iter()
                .map(match_endpoint_label)
                .collect::<Vec<_>>()
                .join(", ")
        }),
        BatchFieldKey::Group => Some(connection.group_id.clone().unwrap_or_default()),
        BatchFieldKey::Description => Some(connection.description.clone().unwrap_or_default()),
        BatchFieldKey::Icon => Some(
            connection
                .icon
                .clone()
                .unwrap_or_else(|| default_icon.to_owned()),
        ),
        BatchFieldKey::IconAutoDetect => Some(bool_text(connection.icon_auto_detect_enabled())),
        BatchFieldKey::Port => {
            endpoint_values(&connection.config).map(|(_, port, _)| port.to_string())
        }
        BatchFieldKey::Username => {
            endpoint_values(&connection.config).map(|(_, _, username)| username.to_string())
        }
        BatchFieldKey::Encoding => config_encoding(&connection.config).map(str::to_string),
        BatchFieldKey::Backspace => config_backspace(&connection.config).map(str::to_string),
        BatchFieldKey::SshProfile => {
            if !is_ssh {
                return None;
            }
            Some(match connection.ssh_profile {
                SshProfile::Standard => "standard".to_string(),
                SshProfile::NetworkDevice => "network_device".to_string(),
            })
        }
        BatchFieldKey::TerminalType => {
            if !is_ssh {
                return None;
            }
            Some(
                connection
                    .terminal_type
                    .map(SshTerminalType::as_str)
                    .unwrap_or_default()
                    .to_string(),
            )
        }
        BatchFieldKey::SshCompatibility => {
            if !is_ssh {
                return None;
            }
            Some(bool_text(connection.ssh_compatibility_mode))
        }
        BatchFieldKey::DynamicTabTitle => {
            config_dynamic_tab_title(&connection.config).map(bool_text)
        }
        BatchFieldKey::SftpEnabled => {
            if !is_ssh {
                return None;
            }
            Some(bool_text(connection.sftp.enabled))
        }
        BatchFieldKey::SftpCompatibility => {
            if !is_ssh {
                return None;
            }
            Some(bool_text(connection.sftp.compatibility_mode))
        }
        BatchFieldKey::SftpCwdFollow => {
            if !is_ssh {
                return None;
            }
            Some(
                match connection.sftp.cwd_follow_mode {
                    SftpCwdFollowMode::Off => "off",
                    SftpCwdFollowMode::ShellIntegration => "shell_integration",
                    SftpCwdFollowMode::RcFile => "rc_file",
                }
                .to_string(),
            )
        }
        BatchFieldKey::SftpShellTimeout => {
            if !is_ssh {
                return None;
            }
            Some(connection.sftp.shell_detection_timeout_ms.to_string())
        }
        BatchFieldKey::SftpFilenameEncoding => {
            if !is_ssh {
                return None;
            }
            Some(connection.sftp.filename_encoding.clone())
        }
        BatchFieldKey::SftpPipelineDepth => {
            if !is_ssh {
                return None;
            }
            Some(
                connection
                    .sftp
                    .pipeline_depth
                    .map(|depth| depth.to_string())
                    .unwrap_or_default(),
            )
        }
        BatchFieldKey::X11 => match &connection.config {
            ConnectionType::Ssh { x11_forwarding, .. } => Some(bool_text(*x11_forwarding)),
            _ => None,
        },
        BatchFieldKey::AgentForwarding => match &connection.config {
            ConnectionType::Ssh {
                agent_forwarding_config,
                legacy_agent_forwarding,
                ..
            } => Some(bool_text(
                agent_forwarding_config
                    .as_ref()
                    .map(|config| config.enabled)
                    .or(*legacy_agent_forwarding)
                    .unwrap_or(false),
            )),
            _ => None,
        },
        BatchFieldKey::PostLoginEnabled => {
            if !supports_post_login {
                return None;
            }
            Some(bool_text(
                connection
                    .post_login
                    .as_ref()
                    .is_some_and(|login| login.enabled),
            ))
        }
        BatchFieldKey::PostLoginInterpretEscapes => {
            if !supports_post_login {
                return None;
            }
            Some(bool_text(
                connection
                    .post_login
                    .as_ref()
                    .is_some_and(|login| login.interpret_escapes),
            ))
        }
        BatchFieldKey::PostLoginCommand => {
            if !supports_post_login {
                return None;
            }
            Some(
                connection
                    .post_login
                    .as_ref()
                    .map(|login| login.command.clone())
                    .unwrap_or_default(),
            )
        }
        BatchFieldKey::PostLoginDelay => {
            if !supports_post_login {
                return None;
            }
            Some(
                connection
                    .post_login
                    .as_ref()
                    .map(|login| login.delay_ms)
                    .unwrap_or_default()
                    .to_string(),
            )
        }
        BatchFieldKey::SshAlgorithmMode => {
            if !is_ssh {
                return None;
            }
            Some(
                match connection
                    .ssh_algorithms
                    .as_ref()
                    .map(|algorithms| algorithms.mode.clone())
                    .unwrap_or_default()
                {
                    SshAlgorithmMode::Compatible => "compatible",
                    SshAlgorithmMode::Secure => "secure",
                    SshAlgorithmMode::Custom => "custom",
                }
                .to_string(),
            )
        }
        BatchFieldKey::SshKex => ssh_algorithm_list(connection, |algorithms| &algorithms.kex),
        BatchFieldKey::SshCiphers => {
            ssh_algorithm_list(connection, |algorithms| &algorithms.ciphers)
        }
        BatchFieldKey::SshMacs => ssh_algorithm_list(connection, |algorithms| &algorithms.macs),
        BatchFieldKey::SshHostKeys => {
            ssh_algorithm_list(connection, |algorithms| &algorithms.host_keys)
        }
        BatchFieldKey::AllowShortRsaHostKeys => {
            if !is_ssh {
                return None;
            }
            Some(bool_text(connection.allow_short_rsa_host_keys))
        }
        BatchFieldKey::RdpUseNla => match &connection.config {
            ConnectionType::Rdp { security, .. } => Some(bool_text(security.use_nla)),
            _ => None,
        },
        BatchFieldKey::RdpCertificatePolicy => match &connection.config {
            ConnectionType::Rdp { security, .. } => Some(security.certificate_policy.clone()),
            _ => None,
        },
        BatchFieldKey::RdpAdminSession => match &connection.config {
            ConnectionType::Rdp { security, .. } => {
                Some(bool_text(security.administrative_session))
            }
            _ => None,
        },
        BatchFieldKey::VncSecurityMode => match &connection.config {
            ConnectionType::Vnc { security, .. } => Some(security.mode.clone()),
            _ => None,
        },
    }
}

fn ssh_algorithm_list(
    connection: &SavedConnection,
    pick: impl Fn(&crate::SshAlgorithmPreferences) -> &[String],
) -> Option<String> {
    if !matches!(&connection.config, ConnectionType::Ssh { .. }) {
        return None;
    }
    let list = connection
        .ssh_algorithms
        .as_ref()
        .map(&pick)
        .unwrap_or_default();
    Some(list.join(", "))
}

fn config_encoding(config: &ConnectionType) -> Option<&str> {
    match config {
        ConnectionType::Et { encoding, .. }
        | ConnectionType::Ssh { encoding, .. }
        | ConnectionType::LocalTerminal { encoding, .. }
        | ConnectionType::Telnet { encoding, .. }
        | ConnectionType::Serial { encoding, .. } => Some(encoding.as_str()),
        _ => None,
    }
}

fn config_backspace(config: &ConnectionType) -> Option<&str> {
    match config {
        ConnectionType::Et { backspace_mode, .. }
        | ConnectionType::Mosh { backspace_mode, .. }
        | ConnectionType::Ssh { backspace_mode, .. }
        | ConnectionType::Telnet { backspace_mode, .. }
        | ConnectionType::Serial { backspace_mode, .. } => Some(backspace_mode.as_str()),
        _ => None,
    }
}

fn config_dynamic_tab_title(config: &ConnectionType) -> Option<bool> {
    match config {
        ConnectionType::Ssh {
            dynamic_tab_title, ..
        }
        | ConnectionType::LocalTerminal {
            dynamic_tab_title, ..
        } => Some(*dynamic_tab_title),
        _ => None,
    }
}

fn agent_forwarding_value<T>(
    connection: &SavedConnection,
    read: impl Fn(&crate::SshAgentForwardingSources, &crate::SshAgentForwardingConfig) -> T,
) -> Option<T> {
    match &connection.config {
        ConnectionType::Ssh {
            agent_forwarding_config,
            ..
        } => {
            let default = crate::SshAgentForwardingConfig::default();
            let config = agent_forwarding_config.as_ref().unwrap_or(&default);
            Some(read(&config.sources, config))
        }
        _ => None,
    }
}
