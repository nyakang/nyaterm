use crate::features::session::NativeHostKeyVerifier;
use crate::features::session::session_runtime::start::config::SshSessionConfigBuildContext;
use crate::features::session::session_runtime::start::config::credentials::{
    StoreSshAgentKeyProvider, load_ssh_account_auth_with_context, load_ssh_key_auth_with_context,
};
use crate::features::session::session_runtime::start::config::routes::{
    load_proxy_config_with_context, load_proxy_jump_config_with_context,
};
use nyaterm_core::{
    ConnectionType, SavedConnection, SftpCwdFollowMode, SftpSettings,
    SshAgentForwardingConfig as CoreSshAgentForwardingConfig, SshAlgorithmMode,
    SshAlgorithmPreferences, SshProfile, normalize_ssh_agent_endpoint, resolve_ssh_terminal_type,
};
use nyaterm_store::StoreDomain;
use nyaterm_transport::{SshSessionConfig, SshSessionProfile};
use std::sync::Arc;

pub(in crate::features::session::session_runtime::start) fn build_ssh_session_config_with_context(
    connection: &SavedConnection,
    visited_proxy_jumps: &mut Vec<String>,
    context: &SshSessionConfigBuildContext,
) -> Result<SshSessionConfig, String> {
    // Resolve saved connections afresh, including reconnects and jump hosts.
    // Capture the optimistic-write baseline in the same store-owner request.
    let id = connection.id.clone();
    let (fresh, snapshot, missing_otp) = context
        .store
        .request_fn(StoreDomain::Security, move |store| {
            let fresh = store.get_connection(&id)?;
            let snapshot = if fresh.is_some() {
                Some(store.runtime_connection_snapshot(&id)?)
            } else {
                None
            };
            let missing_otp = if let Some(id) = fresh
                .as_ref()
                .and_then(|saved| saved.auth.as_ref())
                .and_then(|auth| auth.otp_id.as_deref())
                .filter(|id| !id.is_empty())
            {
                store.load_otp_entry_by_id(id)?.is_none()
            } else {
                false
            };
            Ok((fresh, snapshot, missing_otp))
        })
        .map_err(|error| error.to_string())?;
    if missing_otp {
        return Err(nyaterm_i18n::t!("settings.syncMissingOtp").to_string());
    }
    let connection = fresh.as_ref().unwrap_or(connection);
    let ConnectionType::Ssh {
        host,
        port,
        username,
        backspace_mode,
        ai_execution_profile: _,
        x11_forwarding,
        auth_agent_endpoint,
        auth_agent_policy,
        agent_forwarding_config,
        encoding,
        ..
    } = connection.config.ssh_bootstrap_config()
    else {
        return Err("only SSH connections can be used for SSH sessions".to_string());
    };
    let auth = connection.auth.clone().unwrap_or_default();
    let allow_none_auth = auth.mode == "none";
    let (username, password) = load_ssh_account_auth_with_context(context, &auth, &username)?;
    let key_auth = load_ssh_key_auth_with_context(context, auth.key_id.as_deref(), &auth.mode)?;
    let proxy_jump = load_proxy_jump_config_with_context(context, connection, visited_proxy_jumps)?;
    let proxy = load_proxy_config_with_context(context, connection)?;
    let encoding = nyaterm_core::character_encoding::CharacterEncoding::resolve_connection(
        &encoding,
        &context.default_encoding,
    )
    .map_err(crate::features::terminal::encoding_error_text)?
    .label()
    .to_string();
    let host_key_alias = connection.network.as_ref().and_then(|network| {
        network
            .host_key_alias
            .clone()
            .filter(|value| !value.trim().is_empty())
    });

    Ok(SshSessionConfig {
        runtime_mode: Default::default(),
        attempt: context.attempt.clone(),
        name: connection.name.clone(),
        host,
        port,
        host_key_alias,
        username,
        password,
        key_auth: key_auth.clone(),
        security_keys: Some(context.security_keys.clone()),
        agent_auth: auth.mode == "agent",
        agent_auth_policy: auth_agent_policy,
        agent_endpoint: map_login_agent_endpoint(auth_agent_endpoint.unwrap_or_default()),
        agent_forwarding: agent_forwarding_config
            .as_ref()
            .is_some_and(|config| config.enabled),
        agent_forwarding_config: agent_forwarding_config.map(map_agent_forwarding_config),
        otp_id: auth.otp_id.clone().filter(|value| !value.trim().is_empty()),
        auto_fill_otp: auth.auto_fill_otp,
        proxy_jump,
        proxy,
        allow_none_auth,
        backspace_mode,
        allow_short_rsa_host_keys: connection.allow_short_rsa_host_keys,
        ssh_compatibility_mode: connection.ssh_compatibility_mode,
        profile: match connection.ssh_profile {
            SshProfile::Standard => SshSessionProfile::Standard,
            SshProfile::NetworkDevice => SshSessionProfile::NetworkDevice,
        },
        term: resolve_ssh_terminal_type(connection.ssh_profile, connection.terminal_type)
            .as_str()
            .to_string(),
        x11_forwarding,
        x11_display: context.x11_display.clone(),
        x11_provider: None,
        docker_relay: if matches!(connection.config, ConnectionType::Ssh { .. }) {
            let policy = context.relay_policy.clone();
            let id = connection.id.clone();
            let opted_in = connection.extensions.docker_relay_enabled();
            let reader = policy.clone();
            let key = id.clone();
            Some(nyaterm_transport::DockerRelayBinding {
                enabled: Arc::new(move || reader.enabled_for(&key, opted_in)),
                attach: Arc::new(move |config, ssh| policy.attach(&id, opted_in, config, ssh)),
            })
        } else {
            None
        },
        x11_connection: None,
        encoding,
        ssh_algorithms: connection
            .ssh_algorithms
            .as_ref()
            .map(map_ssh_algorithm_preferences),
        sftp: map_sftp_settings(&connection.sftp),
        terminal_shell_integration: context.terminal_shell_integration,
        deferred_pty: true,
        keep_alive_interval_secs: context.keep_alive_interval_secs,
        keep_alive_mode: context.keep_alive_mode,
        post_login: connection.post_login.clone(),
        cols: 80,
        rows: 24,
        pixel_width: 0,
        pixel_height: 0,
        host_key_verifier: Some(Arc::new(NativeHostKeyVerifier {
            store: context.store.clone(),
            policy: context.host_key_policy.clone(),
            prompt_broker: context.host_key_prompts.clone(),
            persist_known_hosts: context.persist_known_hosts,
        })),
        credential_provider: Some(Arc::new(
            context
                .credential_prompts
                .for_attempt(context.attempt.clone())
                .for_connection(
                    snapshot,
                    auth.saved_account_id().map(str::to_owned),
                    auth.key_id.clone(),
                    key_auth,
                ),
        )),
        agent_prompt_provider: Some(context.agent_prompts.clone()),
        agent_stored_key_provider: Some(Arc::new(StoreSshAgentKeyProvider {
            store: context.store.clone(),
        })),
        otp_provider: Some(context.otp_provider.clone()),
    })
}
pub(in crate::features::session::session_runtime::start) fn map_agent_forwarding_config(
    config: CoreSshAgentForwardingConfig,
) -> nyaterm_transport::SshAgentForwardingConfig {
    nyaterm_transport::SshAgentForwardingConfig {
        enabled: config.enabled,
        sources: nyaterm_transport::SshAgentForwardingSources {
            external_agent: config.sources.external_agent,
            external_agent_endpoints: config
                .sources
                .external_agent_endpoints
                .into_iter()
                .map(map_runtime_agent_endpoint)
                .collect(),
            stored_keys: config.sources.stored_keys,
        },
        policy: match config.policy {
            nyaterm_core::SshAgentForwardingPolicy::All => {
                nyaterm_transport::SshAgentForwardingPolicy::All
            }
            nyaterm_core::SshAgentForwardingPolicy::Allowlist { fingerprints } => {
                nyaterm_transport::SshAgentForwardingPolicy::Allowlist { fingerprints }
            }
        },
    }
}
pub(in crate::features::session::session_runtime::start) fn map_runtime_agent_endpoint(
    endpoint: nyaterm_core::SshAgentEndpoint,
) -> nyaterm_transport::SshAgentEndpoint {
    match endpoint {
        nyaterm_core::SshAgentEndpoint::Auto => nyaterm_transport::SshAgentEndpoint::Auto,
        nyaterm_core::SshAgentEndpoint::Environment { variable } => {
            nyaterm_transport::SshAgentEndpoint::Environment { variable }
        }
        nyaterm_core::SshAgentEndpoint::UnixSocket { path } => {
            nyaterm_transport::SshAgentEndpoint::UnixSocket { path }
        }
        nyaterm_core::SshAgentEndpoint::Pageant => nyaterm_transport::SshAgentEndpoint::Pageant,
        nyaterm_core::SshAgentEndpoint::WindowsOpenSsh => {
            nyaterm_transport::SshAgentEndpoint::WindowsOpenSsh
        }
    }
}
pub(in crate::features::session::session_runtime::start) fn map_ssh_algorithm_preferences(
    preferences: &SshAlgorithmPreferences,
) -> nyaterm_transport::SshAlgorithmPreferences {
    nyaterm_transport::SshAlgorithmPreferences {
        mode: match preferences.mode {
            SshAlgorithmMode::Compatible => nyaterm_transport::SshAlgorithmMode::Compatible,
            SshAlgorithmMode::Secure => nyaterm_transport::SshAlgorithmMode::Secure,
            SshAlgorithmMode::Custom => nyaterm_transport::SshAlgorithmMode::Custom,
        },
        kex: preferences.kex.clone(),
        ciphers: preferences.ciphers.clone(),
        macs: preferences.macs.clone(),
        host_keys: preferences.host_keys.clone(),
    }
}
pub(in crate::features::session::session_runtime::start) fn map_sftp_settings(
    settings: &SftpSettings,
) -> nyaterm_transport::SftpSettings {
    nyaterm_transport::SftpSettings {
        compatibility_mode: settings.compatibility_mode,
        pipeline_depth: settings.pipeline_depth,
        enabled: settings.enabled,
        cwd_follow_mode: match settings.cwd_follow_mode {
            SftpCwdFollowMode::Off => nyaterm_transport::SftpCwdFollowMode::Off,
            SftpCwdFollowMode::ShellIntegration => {
                nyaterm_transport::SftpCwdFollowMode::ShellIntegration
            }
            SftpCwdFollowMode::RcFile => nyaterm_transport::SftpCwdFollowMode::RcFile,
        },
        shell_detection_timeout_ms: settings.shell_detection_timeout_ms,
        filename_encoding: settings.filename_encoding.clone(),
    }
}
pub(in crate::features::session::session_runtime::start) fn map_login_agent_endpoint(
    endpoint: nyaterm_core::SshAgentEndpoint,
) -> nyaterm_transport::SshAgentEndpoint {
    match normalize_ssh_agent_endpoint(endpoint) {
        nyaterm_core::SshAgentEndpoint::Auto => nyaterm_transport::SshAgentEndpoint::Auto,
        nyaterm_core::SshAgentEndpoint::Environment { variable } => {
            nyaterm_transport::SshAgentEndpoint::Environment { variable }
        }
        nyaterm_core::SshAgentEndpoint::UnixSocket { path } => {
            nyaterm_transport::SshAgentEndpoint::UnixSocket { path }
        }
        nyaterm_core::SshAgentEndpoint::Pageant => nyaterm_transport::SshAgentEndpoint::Pageant,
        nyaterm_core::SshAgentEndpoint::WindowsOpenSsh => {
            nyaterm_transport::SshAgentEndpoint::WindowsOpenSsh
        }
    }
}
