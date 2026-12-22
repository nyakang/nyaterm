use crate::features::NyaTermApp;
use crate::features::runtime_jobs::{SessionStartSuccess, submit_session_start_job};
use crate::features::session::SavedConnectionStartOptions;
use crate::features::session::session_runtime::PendingSessionStartRegistration;
use crate::features::session::session_runtime::start::config::credentials::StoreSshAgentKeyProvider;
use crate::features::session::session_runtime::start::config::ssh::{
    build_ssh_session_config_with_context, map_agent_forwarding_config, map_login_agent_endpoint,
};
use crate::models::{SessionLaunchConfig, SftpLaunchConfig};
use futures::channel::oneshot;
use gpui::Context;
use nyaterm_core::{AiExecutionProfile, ConnectionType, SavedConnection, uuid};
use nyaterm_transport::{SessionKind, SshAgentStoredKeyProvider, open_ssh_multiplex_handle};
use std::sync::Arc;

impl NyaTermApp {
    pub(in crate::features) fn begin_background_saved_ssh_start(
        &mut self,
        connection: SavedConnection,
        ai_execution_profile: AiExecutionProfile,
        options: SavedConnectionStartOptions,
        cx: &mut Context<Self>,
    ) {
        self.begin_background_saved_ssh_or_sftp_start(
            connection,
            ai_execution_profile,
            options,
            None,
            cx,
        );
    }

    /// Start the file-only variant of an SSH connection.
    ///
    /// `initial_directories` is `(remote, local)`; empty entries keep the login
    /// and default local directory.
    pub(in crate::features) fn begin_background_saved_sftp_start(
        &mut self,
        connection: SavedConnection,
        options: SavedConnectionStartOptions,
        initial_directories: (String, String),
        cx: &mut Context<Self>,
    ) {
        self.begin_background_saved_ssh_or_sftp_start(
            connection,
            AiExecutionProfile::Disabled,
            options,
            Some(initial_directories),
            cx,
        );
    }

    fn begin_background_saved_ssh_or_sftp_start(
        &mut self,
        connection: SavedConnection,
        ai_execution_profile: AiExecutionProfile,
        options: SavedConnectionStartOptions,
        sftp_initial_directories: Option<(String, String)>,
        cx: &mut Context<Self>,
    ) {
        if self.remote_start_blocked_by_configuration_replacement(cx) {
            self.complete_mcp_session_open_failure(
                options.mcp_open_operation_id.as_deref().unwrap_or(""),
                "configuration replacement",
            );
            self.fail_start_preparation(&options, "configuration replacement".into(), cx);
            return;
        }

        let SavedConnectionStartOptions {
            android_view: _,
            mcp_open_operation_id,
            ssh_runtime_mode,
            custom_name,
            tab_color,
            locked,
            after_session_id,
            insert_index,
            seed_output,
            startup_command,
            reconnect_session_id,
            workspace_split,
            tab_placement,
            serial_selection: _,
            suppress_serial_prompt: _,
            request_id,
        } = options;
        let is_et = matches!(connection.config, ConnectionType::Et { .. });
        let is_mosh = matches!(connection.config, ConnectionType::Mosh { .. });
        let kind = if is_et {
            SessionKind::Et
        } else if is_mosh {
            SessionKind::Mosh
        } else {
            SessionKind::Ssh
        };
        let connection_name = connection.name.clone();
        let source_connection_id = Some(connection.id.clone());
        let geometry_session_hint = after_session_id
            .as_deref()
            .or(reconnect_session_id.as_deref());
        let desired_geometry =
            self.desired_terminal_resize_geometry_for_session_hint(geometry_session_hint);
        let mut build_context = self.ssh_session_config_build_context();
        let multiplex_key = format!("ssh-session:{}", uuid());
        let request_id = self.register_pending_session_start(
            PendingSessionStartRegistration {
                request_id,
                mcp_open_operation_id,
                requested_ssh_runtime_mode: ssh_runtime_mode,
                connection_name: connection_name.clone(),
                launch_config: None,
                kind,
                ai_execution_profile,
                custom_name,
                tab_color,
                locked,
                after_session_id,
                insert_index,
                seed_output,
                startup_command,
                multiplex_key: Some(multiplex_key.clone()),
                source_connection_id,
                reconnect_session_id,
                workspace_split,
                tab_placement,
                status_message: format!("connecting to {connection_name}"),
                append_start_log: true,
            },
            cx,
        );

        let session_manager = self.session.manager_handle();
        let ssh_connections = self.session.ssh_connection_pool();
        let session_start_tx = self.session.start.sender();
        build_context.attempt = self.session.start.attempt(&request_id);
        build_context.host_key_prompts = Arc::new(
            build_context
                .host_key_prompts
                .for_attempt(build_context.attempt.clone()),
        );
        build_context.credential_prompts = Arc::new(
            build_context
                .credential_prompts
                .for_attempt(build_context.attempt.clone()),
        );
        let request_id_for_worker = request_id.clone();
        let x11 = self.x11_startup(cx);
        submit_session_start_job(
            &self.blocking_jobs,
            "ssh-session-start",
            request_id_for_worker,
            connection_name,
            kind,
            session_start_tx,
            move || {
                let et_settings = if is_et {
                    let id = connection.id.clone();
                    let fresh = build_context
                        .store
                        .request_fn(nyaterm_store::StoreDomain::Connections, move |store| {
                            store.get_connection(&id)
                        })
                        .map_err(|error| error.to_string())?;
                    match fresh.as_ref().unwrap_or(&connection).config.clone() {
                        ConnectionType::Et { et, .. } => Some(et),
                        _ => return Err("saved connection protocol changed".into()),
                    }
                } else {
                    None
                };
                let mosh_settings = if is_mosh {
                    let id = connection.id.clone();
                    let fresh = build_context
                        .store
                        .request_fn(nyaterm_store::StoreDomain::Connections, move |store| {
                            store.get_connection(&id)
                        })
                        .map_err(|error| error.to_string())?;
                    match fresh.as_ref().unwrap_or(&connection).config.clone() {
                        ConnectionType::Mosh { mosh, .. } => Some(mosh),
                        _ => return Err("saved connection protocol changed".into()),
                    }
                } else {
                    None
                };
                let mut config = build_ssh_session_config_with_context(
                    &connection,
                    &mut Vec::new(),
                    &build_context,
                )?;
                if sftp_initial_directories.is_some() {
                    // The SFTP connection type is file-only: never let a stale
                    // option or a restored tab ask the server for a shell.
                    config.runtime_mode = nyaterm_core::models::ssh_runtime::SshRuntimeMode::Sftp;
                    // The file subsystem is the session itself, so a record that
                    // somehow carries it disabled must not fail the start policy.
                    config.sftp.enabled = true;
                    config.sftp.cwd_follow_mode = nyaterm_transport::SftpCwdFollowMode::Off;
                } else if let Some(mode) = ssh_runtime_mode.filter(|_| !is_mosh && !is_et) {
                    config.runtime_mode = mode;
                }
                if is_mosh || is_et {
                    config.runtime_mode =
                        nyaterm_core::models::ssh_runtime::SshRuntimeMode::Standard;
                }
                config.deferred_pty = true;
                config.apply_runtime_policy()?;
                x11.prepare(&mut config)?;
                if let Some(geometry) = desired_geometry {
                    config.cols = geometry.cols;
                    config.rows = geometry.rows;
                    config.pixel_width = geometry.pixel_width;
                    config.pixel_height = geometry.pixel_height;
                }
                if is_mosh || is_et {
                    config.deferred_pty = false;
                    config.terminal_shell_integration = false;
                    config.sftp.cwd_follow_mode = nyaterm_transport::SftpCwdFollowMode::Off;
                    if is_mosh {
                        config.encoding = "UTF-8".into();
                    }
                }
                let multiplex =
                    open_ssh_multiplex_handle(config.clone()).map_err(|error| error.to_string())?;
                let connection = ssh_connections.register(multiplex_key, multiplex);
                if let Some(settings) = et_settings {
                    let et = nyaterm_transport::et::EtSessionConfig {
                        ssh: config,
                        settings,
                    };
                    let info = session_manager
                        .create_et_session(et.clone(), connection.handle())
                        .map_err(|error| error.to_string())?;
                    return Ok(SessionStartSuccess::ssh(
                        Arc::clone(&session_manager),
                        info,
                        connection,
                        Some(SessionLaunchConfig::Et(Box::new(et))),
                    ));
                }
                if let Some(settings) = mosh_settings {
                    let mosh = nyaterm_transport::mosh::MoshSessionConfig {
                        ssh: config,
                        settings,
                    };
                    let info = session_manager
                        .create_mosh_session(mosh.clone(), connection.handle())
                        .map_err(|error| error.to_string())?;
                    return Ok(SessionStartSuccess::ssh(
                        Arc::clone(&session_manager),
                        info,
                        connection,
                        Some(SessionLaunchConfig::Mosh(Box::new(mosh))),
                    ));
                }
                let session_info = session_manager
                    .create_ssh_session_with_multiplex(config.clone(), connection.handle())
                    .map_err(|error| error.to_string())?;
                config.x11_connection = None;
                config.x11_provider = None;
                let launch_config = match sftp_initial_directories {
                    Some((initial_directory, local_initial_directory)) => {
                        SessionLaunchConfig::Sftp(Box::new(SftpLaunchConfig {
                            ssh: Box::new(config),
                            initial_directory,
                            local_initial_directory,
                        }))
                    }
                    None => SessionLaunchConfig::Ssh(Box::new(config)),
                };
                Ok(SessionStartSuccess::ssh(
                    Arc::clone(&session_manager),
                    session_info,
                    connection,
                    Some(launch_config),
                ))
            },
        );
    }
    pub(in crate::features) fn refresh_connection_editor_agent_preview(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let Some((generation, editor)) = self.connection_state.begin_editor_agent_preview() else {
            return;
        };
        let runtime_config = map_agent_forwarding_config(editor.agent_forwarding_config);
        let provider: Arc<dyn SshAgentStoredKeyProvider> = Arc::new(StoreSshAgentKeyProvider {
            store: self.store_blocking_client(),
        });
        cx.notify();
        let (sender, receiver) = oneshot::channel();
        if let Err(error) = self
            .blocking_jobs
            .submit_detached("ssh-agent-preview", move |_| {
                let preview = match editor.agent_picker_purpose {
                    crate::models::connections::AgentIdentityPickerPurpose::Authentication => {
                        nyaterm_transport::ssh_agent_preview::preview_login_identities_blocking(
                            &map_login_agent_endpoint(editor.agent_endpoint),
                        )
                    }
                    crate::models::connections::AgentIdentityPickerPurpose::Forwarding => {
                        nyaterm_transport::preview_identities_blocking(
                            &runtime_config,
                            Some(provider),
                        )
                    }
                };
                let _ = sender.send(preview);
            })
        {
            tracing::error!(%error, "failed to queue SSH Agent preview job");
            self.connection_state.set_editor_agent_preview(
                generation,
                nyaterm_transport::SshAgentIdentityPreviewResponse::default(),
            );
            cx.notify();
            return;
        }
        cx.spawn(async move |this, cx| {
            let preview = receiver.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                if this
                    .connection_state
                    .set_editor_agent_preview(generation, preview)
                {
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
