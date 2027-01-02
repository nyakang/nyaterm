use super::super::text::non_empty_optional;
use super::super::validation::ConnectionEditorValidationError;
use super::android;
use super::auth;
use super::browser;
use super::ftp;
use super::remote_desktop;
use super::ssh;
use super::terminal;
use super::values::parse_sftp_cwd_follow_mode;
use super::values::parse_ssh_algorithm_mode;
use crate::models::ConnectionEditorState;
use crate::models::ConnectionKindTab;
use nyaterm_core::ConnectionNetwork;
use nyaterm_core::ConnectionPostLogin;
use nyaterm_core::ConnectionType;
use nyaterm_core::SavedConnection;
use nyaterm_core::SftpSettings;
use nyaterm_core::SshAlgorithmMode;
use nyaterm_core::SshAlgorithmPreferences;
use nyaterm_core::uuid;

pub(in crate::features::connections::connection_runtime) fn build_saved_connection_from_editor(
    editor: &ConnectionEditorState,
) -> Result<SavedConnection, ConnectionEditorValidationError> {
    if editor.route.incomplete()
        && editor
            .sections()
            .contains(&crate::models::ConnectionEditorSection::Network)
    {
        return Err(ConnectionEditorValidationError::RouteRequired);
    }
    if editor.android_unsupported {
        return Err(ConnectionEditorValidationError::AndroidUnsupported);
    }
    if editor.kind == ConnectionKindTab::Et {
        let settings = editor
            .et
            .settings()
            .map_err(ConnectionEditorValidationError::EtInvalid)?;
        let mut ssh = editor.clone();
        ssh.kind = ConnectionKindTab::Ssh;
        ssh.ssh_profile = nyaterm_core::SshProfile::Standard;
        ssh.x11_forwarding = false;
        ssh.agent_forwarding_config = Default::default();
        ssh.sftp_cwd_follow_mode = "off".into();
        let mut connection = build_saved_connection_from_editor(&ssh)?;
        let ConnectionType::Ssh {
            host,
            port,
            username,
            backspace_mode,
            ai_execution_profile,
            auth_agent_endpoint,
            auth_agent_policy,
            dynamic_tab_title,
            ..
        } = connection.config
        else {
            unreachable!()
        };
        connection.config = ConnectionType::Et {
            host,
            port,
            username,
            backspace_mode,
            ai_execution_profile,
            auth_agent_endpoint,
            auth_agent_policy,
            dynamic_tab_title,
            et: settings,
            encoding: editor.encoding.clone(),
        };
        return Ok(connection);
    }
    if editor.kind == ConnectionKindTab::Mosh {
        let settings = editor
            .mosh
            .settings()
            .map_err(ConnectionEditorValidationError::MoshInvalid)?;
        let mut ssh = editor.clone();
        ssh.kind = ConnectionKindTab::Ssh;
        ssh.encoding = "UTF-8".into();
        ssh.ssh_profile = nyaterm_core::SshProfile::Standard;
        ssh.x11_forwarding = false;
        ssh.agent_forwarding_config = Default::default();
        ssh.sftp_cwd_follow_mode = "off".into();
        let mut connection = build_saved_connection_from_editor(&ssh)?;
        let ConnectionType::Ssh {
            host,
            port,
            username,
            backspace_mode,
            ai_execution_profile,
            auth_agent_endpoint,
            auth_agent_policy,
            dynamic_tab_title,
            ..
        } = connection.config
        else {
            unreachable!()
        };
        connection.config = ConnectionType::Mosh {
            host,
            port,
            username,
            backspace_mode,
            ai_execution_profile,
            auth_agent_endpoint,
            auth_agent_policy,
            dynamic_tab_title,
            mosh: settings,
        };
        return Ok(connection);
    }
    let config = match editor.kind {
        ConnectionKindTab::Et | ConnectionKindTab::Mosh => unreachable!("handled above"),
        ConnectionKindTab::Ssh => ssh::build(editor)?,
        ConnectionKindTab::Sftp => ssh::build(editor)?,
        ConnectionKindTab::Local | ConnectionKindTab::Telnet | ConnectionKindTab::Serial => {
            terminal::build(editor)?
        }
        ConnectionKindTab::Rdp | ConnectionKindTab::Spice | ConnectionKindTab::Vnc => {
            remote_desktop::build(editor)?
        }
        ConnectionKindTab::Adb => android::build(editor)?,
        ConnectionKindTab::Ftp => ftp::build(editor)?,
        ConnectionKindTab::Browser => browser::build(editor)?,
    };

    ssh::validate(editor)?;

    let name = if editor.name.trim().is_empty() {
        match &config {
            ConnectionType::Et { host, port, .. }
            | ConnectionType::Mosh { host, port, .. }
            | ConnectionType::Ssh { host, port, .. }
            | ConnectionType::Telnet { host, port, .. }
            | ConnectionType::Rdp { host, port, .. }
            | ConnectionType::Vnc { host, port, .. }
            | ConnectionType::Ftp { host, port, .. }
            | ConnectionType::Sftp { host, port, .. } => {
                format!("{host}:{port}")
            }
            ConnectionType::LocalTerminal { .. } => "Local Terminal".to_string(),
            // A browser connection is titled by the host it opens, never by the
            // full address: the path and query routinely carry session tokens.
            ConnectionType::Browser { url, .. } => nyaterm_core::browser::browser_url_host(url)
                .map(str::to_string)
                .unwrap_or_else(|| "Web console".to_string()),
            // The device and rate name the connection, the same way a quick
            // serial link is titled. A connection that asks for the device when
            // connecting has none yet, and an empty title would leave the list
            // showing a blank row.
            ConnectionType::Serial {
                port_name,
                baud_rate,
                ..
            } => crate::models::serial_connection_name(port_name, &baud_rate.to_string())
                .unwrap_or_else(|| crate::models::SERIAL_FALLBACK_NAME.to_string()),
            ConnectionType::Adb { device, .. } => device.serial(),
            ConnectionType::Spice { endpoint, .. } => endpoint.host.expose_secret().to_owned(),
        }
    } else {
        editor.name.trim().to_string()
    };

    let auth = auth::build(editor);

    let network = match editor.kind {
        ConnectionKindTab::Ssh
        | ConnectionKindTab::Sftp
        | ConnectionKindTab::Telnet
        | ConnectionKindTab::Rdp
        | ConnectionKindTab::Vnc
        | ConnectionKindTab::Spice
        | ConnectionKindTab::Browser
        | ConnectionKindTab::Ftp => {
            let proxy_id = editor
                .proxy_id
                .clone()
                .filter(|value| !value.trim().is_empty());
            let proxy_jump_id = editor
                .proxy_jump_id
                .clone()
                .filter(|value| !value.trim().is_empty());
            let host_key_alias = editor
                .host_key_alias
                .clone()
                .filter(|value| !value.trim().is_empty());
            if proxy_id.is_some() || proxy_jump_id.is_some() || host_key_alias.is_some() {
                Some(ConnectionNetwork {
                    proxy_id,
                    proxy_jump_id,
                    host_key_alias,
                })
            } else {
                None
            }
        }
        _ => None,
    };

    let command_active = editor.post_login_enabled && !editor.post_login_interactive_enabled;
    let interactive_active = editor.post_login_enabled && editor.post_login_interactive_enabled;
    let post_login = if matches!(
        editor.kind,
        ConnectionKindTab::Ssh | ConnectionKindTab::Local
    ) && (command_active
        || interactive_active
        || editor.post_login_interpret_escapes
        || !editor.post_login_command.trim().is_empty()
        || !editor.post_login_steps.is_empty())
    {
        use nyaterm_core::models::connection::validation;
        validation::validate_post_login_command(command_active, &editor.post_login_command)?;
        let delay_ms = editor
            .post_login_delay_ms
            .trim()
            .parse::<u64>()
            .map_err(|_| ConnectionEditorValidationError::PostLoginDelayInvalid)?;
        validation::validate_post_login_delay(delay_ms)?;
        validation::validate_post_login_steps(interactive_active, &editor.post_login_steps)?;
        Some(ConnectionPostLogin {
            interpret_escapes: editor.post_login_interpret_escapes,
            enabled: command_active,
            command: editor.post_login_command.clone(),
            delay_ms,
            interactive_enabled: interactive_active,
            steps: editor.post_login_steps.clone(),
        })
    } else {
        None
    };
    let ssh_algorithms =
        if editor.kind == ConnectionKindTab::Ssh || editor.kind == ConnectionKindTab::Sftp {
            let preferences = SshAlgorithmPreferences {
                mode: parse_ssh_algorithm_mode(&editor.ssh_algorithm_mode),
                kex: editor.ssh_algorithm_kex.clone(),
                ciphers: editor.ssh_algorithm_ciphers.clone(),
                macs: editor.ssh_algorithm_macs.clone(),
                host_keys: editor.ssh_algorithm_host_keys.clone(),
            };
            let preferences =
                (preferences != SshAlgorithmPreferences::default()).then_some(preferences);
            let transport_preferences = preferences.as_ref().map(|preferences| {
                nyaterm_transport::SshAlgorithmPreferences {
                    mode: match preferences.mode {
                        SshAlgorithmMode::Compatible => {
                            nyaterm_transport::SshAlgorithmMode::Compatible
                        }
                        SshAlgorithmMode::Secure => nyaterm_transport::SshAlgorithmMode::Secure,
                        SshAlgorithmMode::Custom => nyaterm_transport::SshAlgorithmMode::Custom,
                    },
                    kex: preferences.kex.clone(),
                    ciphers: preferences.ciphers.clone(),
                    macs: preferences.macs.clone(),
                    host_keys: preferences.host_keys.clone(),
                }
            });
            nyaterm_transport::validate_ssh_algorithm_preferences(transport_preferences.as_ref())
                .map_err(ConnectionEditorValidationError::SshAlgorithms)?;
            preferences
        } else {
            None
        };
    let sftp = if editor.kind == ConnectionKindTab::Ssh || editor.kind == ConnectionKindTab::Sftp {
        SftpSettings {
            compatibility_mode: editor.sftp_compatibility_mode,
            pipeline_depth: editor.sftp_pipeline_depth,
            extra: editor.sftp_extra.clone(),
            // The SFTP connection type is the file session itself; its shared
            // switch cannot be off or the start policy rejects the session.
            enabled: editor.kind == ConnectionKindTab::Sftp || editor.sftp_enabled,
            cwd_follow_mode: if editor.kind == ConnectionKindTab::Sftp {
                // No shell exists to follow.
                nyaterm_core::SftpCwdFollowMode::Off
            } else {
                parse_sftp_cwd_follow_mode(&editor.sftp_cwd_follow_mode)
            },
            shell_detection_timeout_ms: editor
                .sftp_shell_detection_timeout_ms
                .trim()
                .parse::<u64>()
                .unwrap_or(3000)
                .clamp(100, 60_000),
            filename_encoding: editor.sftp_filename_encoding.clone(),
        }
    } else {
        SftpSettings::default()
    };

    Ok(SavedConnection {
        extensions: if editor.kind == ConnectionKindTab::Ssh {
            nyaterm_core::models::sessions::ConnectionExtensions::default()
                .with_docker_relay_enabled(editor.docker_relay_enabled)
        } else {
            Default::default()
        },
        tags: editor.tags.clone(),
        id: editor.id.clone().unwrap_or_else(uuid),
        name,
        config,
        group_id: editor
            .group_id
            .clone()
            .filter(|value| !value.trim().is_empty()),
        description: non_empty_optional(&editor.description),
        tree_order: None,
        sort_order: 0,
        icon: editor.icon.clone().filter(|value| !value.trim().is_empty()),
        // Only SSH sessions report a remote system, so nothing else can be
        // auto-detected; persist the flag explicitly rather than relying on the
        // "unset means enabled while blank" default, which would flip once the
        // user chose an icon.
        icon_auto_detect: Some(editor.kind == ConnectionKindTab::Ssh && editor.icon_auto_detect),
        auth,
        network,
        post_login,
        // RDP does not expose recording controls, but an existing hidden value
        // remains part of the compatibility-sensitive saved connection.
        recording: editor.recording.clone(),
        ssh_algorithms,
        allow_short_rsa_host_keys: (editor.kind == ConnectionKindTab::Ssh
            || editor.kind == ConnectionKindTab::Sftp)
            && editor.allow_short_rsa_host_keys,
        ssh_compatibility_mode: (editor.kind == ConnectionKindTab::Ssh
            || editor.kind == ConnectionKindTab::Sftp)
            && editor.ssh_compatibility_mode,
        ssh_profile: if editor.kind == ConnectionKindTab::Ssh {
            editor.ssh_profile
        } else {
            Default::default()
        },
        terminal_type: (editor.kind == ConnectionKindTab::Ssh)
            .then_some(editor.terminal_type)
            .flatten(),
        sftp,
        // The connection editor does not surface asset facts; monitoring
        // populates them separately via the atomic merge storage API, so a
        // freshly built connection starts with no asset metadata.
        asset: None,
        created_at_ms: None,
        updated_at_ms: None,
        last_used_at_ms: None,
    })
}
