use super::super::validation::ConnectionEditorValidationError;
use super::super::validation::parse_port;
use super::values::editor_encoding_to_saved;
use super::values::encoding_to_editor_value;
use crate::models::ConnectionEditorState;
use crate::models::ConnectionKindTab;
use nyaterm_core::AiExecutionProfile;
use nyaterm_core::ConnectionType;
use nyaterm_core::SshAgentEndpointValidationError;
use nyaterm_core::models::connection::validation;
use nyaterm_core::validate_ssh_agent_endpoint;
use nyaterm_core::validate_ssh_agent_forwarding_config;

pub(super) fn restore(editor: &mut ConnectionEditorState, config: ConnectionType) {
    match config {
        ConnectionType::Et {
            host,
            port,
            username,
            backspace_mode,
            auth_agent_endpoint,
            auth_agent_policy,
            dynamic_tab_title,
            et,
            encoding,
            ..
        } => {
            editor.host = host;
            editor.port = port.to_string();
            editor.username = username;
            editor.backspace_mode = backspace_mode;
            editor.agent_endpoint = auth_agent_endpoint.unwrap_or_default();
            editor.agent_auth_policy = auth_agent_policy;
            editor.dynamic_tab_title = dynamic_tab_title;
            editor.et = et.into();
            editor.encoding = encoding;
        }
        ConnectionType::Mosh {
            host,
            port,
            username,
            backspace_mode,
            auth_agent_endpoint,
            auth_agent_policy,
            dynamic_tab_title,
            mosh,
            ..
        } => {
            editor.host = host;
            editor.port = port.to_string();
            editor.username = username;
            editor.backspace_mode = backspace_mode;
            editor.agent_endpoint = auth_agent_endpoint.unwrap_or_default();
            editor.agent_auth_policy = auth_agent_policy;
            editor.dynamic_tab_title = dynamic_tab_title;
            editor.mosh = mosh.into();
            editor.encoding = "UTF-8".into();
        }
        ConnectionType::Ssh {
            host,
            port,
            username,
            backspace_mode,
            x11_forwarding,
            dynamic_tab_title,
            auth_agent_endpoint,
            auth_agent_policy,
            agent_forwarding_config,
            encoding,
            ..
        } => {
            editor.host = host;
            editor.port = port.to_string();
            editor.username = username;
            editor.backspace_mode = backspace_mode;
            editor.x11_forwarding = x11_forwarding;
            editor.dynamic_tab_title = dynamic_tab_title;
            // Preserve foreign-platform endpoints so editing unrelated fields
            // on another device does not erase the original Agent settings.
            editor.agent_endpoint = auth_agent_endpoint.unwrap_or_default();
            editor.agent_auth_policy = auth_agent_policy;
            editor.agent_forwarding_config = agent_forwarding_config.unwrap_or_default();
            editor.agent_allow_all_confirmed = editor.agent_forwarding_config.enabled
                && matches!(
                    editor.agent_forwarding_config.policy,
                    nyaterm_core::SshAgentForwardingPolicy::All
                );
            editor.agent_forwarding_endpoint_index = 0;
            editor.encoding = encoding_to_editor_value(&encoding);
        }
        ConnectionType::Sftp {
            host,
            port,
            username,
            initial_directory,
            local_initial_directory,
            auth_agent_endpoint,
            auth_agent_policy,
            encoding,
        } => {
            editor.host = host;
            editor.port = port.to_string();
            editor.username = username;
            editor.sftp_initial_directory = initial_directory;
            editor.sftp_local_initial_directory = local_initial_directory;
            editor.agent_endpoint = auth_agent_endpoint.unwrap_or_default();
            editor.agent_auth_policy = auth_agent_policy;
            editor.encoding = encoding_to_editor_value(&encoding);
            // The type owns the file session; the shared switch is implied.
            editor.sftp_enabled = true;
        }
        _ => unreachable!("conversion dispatcher selects the protocol"),
    }
}

pub(super) fn build(
    editor: &ConnectionEditorState,
) -> Result<ConnectionType, ConnectionEditorValidationError> {
    Ok(match editor.kind {
        ConnectionKindTab::Ssh => {
            let host = editor.host.trim().to_string();
            if host.is_empty() {
                return Err(ConnectionEditorValidationError::HostRequired);
            }
            let port = parse_port(&editor.port)?;
            let username = editor.username.trim().to_string();
            if username.is_empty()
                && !(editor.account_id.is_some()
                    && editor.username_source == nyaterm_core::ConnectionUsernameSource::Account)
            {
                return Err(ConnectionEditorValidationError::UsernameRequired);
            }
            ConnectionType::Ssh {
                host,
                port,
                username,
                backspace_mode: nyaterm_core::terminal::connection_input::BackspaceMode::parse(
                    &editor.backspace_mode,
                )
                .persistence_id()
                .to_string(),
                ai_execution_profile: AiExecutionProfile::Auto,
                x11_forwarding: editor.x11_forwarding,
                auth_agent_policy: editor.agent_auth_policy.clone(),
                auth_agent_endpoint: (editor.auth_mode == "agent"
                    || editor.agent_endpoint != nyaterm_core::SshAgentEndpoint::default())
                .then(|| editor.agent_endpoint.clone()),
                agent_forwarding_config: (editor.agent_forwarding_config
                    != nyaterm_core::SshAgentForwardingConfig::default())
                .then(|| editor.agent_forwarding_config.clone()),
                legacy_agent_forwarding: None,
                encoding: editor_encoding_to_saved(&editor.encoding),
                dynamic_tab_title: editor.dynamic_tab_title,
            }
        }
        ConnectionKindTab::Sftp => {
            let host = editor.host.trim().to_string();
            if host.is_empty() {
                return Err(ConnectionEditorValidationError::HostRequired);
            }
            let port = parse_port(&editor.port)?;
            let username = editor.username.trim().to_string();
            if username.is_empty()
                && !(editor.account_id.is_some()
                    && editor.username_source == nyaterm_core::ConnectionUsernameSource::Account)
            {
                return Err(ConnectionEditorValidationError::UsernameRequired);
            }
            ConnectionType::Sftp {
                host,
                port,
                username,
                initial_directory: editor.sftp_initial_directory.trim().to_string(),
                local_initial_directory: editor.sftp_local_initial_directory.trim().to_string(),
                auth_agent_policy: editor.agent_auth_policy.clone(),
                auth_agent_endpoint: (editor.auth_mode == "agent"
                    || editor.agent_endpoint != nyaterm_core::SshAgentEndpoint::default())
                .then(|| editor.agent_endpoint.clone()),
                encoding: editor_encoding_to_saved(&editor.encoding),
            }
        }
        _ => unreachable!("conversion dispatcher selects the protocol"),
    })
}

pub(super) fn validate(
    editor: &ConnectionEditorState,
) -> Result<(), ConnectionEditorValidationError> {
    if editor.kind == ConnectionKindTab::Ssh || editor.kind == ConnectionKindTab::Sftp {
        // Endpoint drafts are used only by Agent authentication or forwarding.
        // Hidden values left after changing auth mode must not block saving.
        editor
            .agent_auth_policy
            .validate()
            .map_err(|_| ConnectionEditorValidationError::SshAgentAuthPolicy)?;
        if editor.auth_mode == "agent" {
            validate_ssh_agent_endpoint(&editor.agent_endpoint)
                .map_err(ConnectionEditorValidationError::SshAgentEndpoint)?;
        }
        validate_ssh_agent_forwarding_config(&editor.agent_forwarding_config).map_err(|error| {
            let mut seen = std::collections::HashSet::new();
            let endpoint_index = match error {
                SshAgentEndpointValidationError::Empty
                | SshAgentEndpointValidationError::Invalid
                | SshAgentEndpointValidationError::TooLong
                | SshAgentEndpointValidationError::DuplicateEndpoint => editor
                    .agent_forwarding_config
                    .sources
                    .external_agent_endpoints
                    .iter()
                    .position(|endpoint| {
                        validate_ssh_agent_endpoint(endpoint).is_err()
                            || !seen.insert(nyaterm_core::ssh_agent_endpoint_key(endpoint))
                    }),
                _ => None,
            };
            ConnectionEditorValidationError::SshAgentForwarding {
                error,
                endpoint_index,
            }
        })?;
        validation::validate_post_login_command(
            editor.post_login_enabled,
            &editor.post_login_command,
        )?;
        let delay = editor
            .post_login_delay_ms
            .trim()
            .parse::<u64>()
            .map_err(|_| ConnectionEditorValidationError::PostLoginDelayInvalid)?;
        validation::validate_post_login_delay(delay)?;
        let sftp_timeout = editor
            .sftp_shell_detection_timeout_ms
            .trim()
            .parse::<u64>()
            .map_err(|_| ConnectionEditorValidationError::SftpShellDetectionTimeoutInvalid)?;
        validation::validate_sftp_detection_timeout(sftp_timeout)?;
    }

    Ok(())
}
