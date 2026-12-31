use std::path::PathBuf;

use gpui::{Context, Window};

use crate::features::formatting::short_id;
use crate::features::{NyaTermApp, session::SavedConnectionStartOptions};
use crate::models::{SessionLaunchConfig, StartupCommandRequest};

use super::session_runtime::{MultiplexSshStartRequest, SessionStartFocusTarget};
use nyaterm_core::models::connection::serial_prompt::SerialConnectSelection;

const RECONNECTING_BANNER: &str = "\r\n\x1b[36m[Reconnecting…]\x1b[0m\r\n";

impl NyaTermApp {
    pub(in crate::features) fn duplicate_active_session(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.duplicate_active_session_with_startup(None, window, cx);
    }

    pub(in crate::features) fn duplicate_active_session_with_startup(
        &mut self,
        startup_command: Option<StartupCommandRequest>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.duplicate_active_session_with_options(startup_command, None, window, cx);
    }

    pub(in crate::features) fn duplicate_active_local_session_in_directory(
        &mut self,
        working_dir: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.duplicate_active_session_with_options(None, Some(working_dir), window, cx);
    }

    fn duplicate_active_session_with_options(
        &mut self,
        startup_command: Option<StartupCommandRequest>,
        working_dir: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session.start_has_active_pending() || self.session.start_has_active_failed() {
            self.shell
                .set_status("select a connected session before duplicating".to_string());
            cx.notify();
            return;
        }
        let Some(source_session_id) = self.session.active_id_owned() else {
            self.shell
                .set_status("no active session to duplicate".to_string());
            cx.notify();
            return;
        };
        if crate::models::is_playback_session_id(&source_session_id) {
            self.shell
                .set_status(nyaterm_i18n::t!("recording.readOnly").to_string());
            cx.notify();
            return;
        }
        let Some(metadata) = self.session.metadata(&source_session_id).cloned() else {
            self.shell
                .set_status("active session cannot be duplicated".to_string());
            cx.notify();
            return;
        };
        let custom_name = self
            .session
            .custom_name(&source_session_id)
            .map(str::to_string);
        let custom_color = self.session.tab_color(&source_session_id);
        let workspace_split = self.session.start_take_pending_workspace_split();

        match metadata.launch_config_for_restart() {
            SessionLaunchConfig::AdbShell(config) => {
                self.request_android_view(
                    config,
                    nyaterm_core::models::android::AndroidViewKind::Shell,
                    SavedConnectionStartOptions {
                        custom_name,
                        tab_color: custom_color,
                        after_session_id: Some(source_session_id),
                        workspace_split,
                        ..Default::default()
                    },
                    cx,
                );
            }
            SessionLaunchConfig::AdbFiles(config) | SessionLaunchConfig::AdbScreen(config) => {
                let kind = match metadata.launch_config {
                    SessionLaunchConfig::AdbFiles(_) => {
                        nyaterm_core::models::android::AndroidViewKind::Files
                    }
                    _ => nyaterm_core::models::android::AndroidViewKind::Screen,
                };
                self.request_android_view(
                    config,
                    kind,
                    SavedConnectionStartOptions {
                        workspace_split,
                        ..Default::default()
                    },
                    cx,
                );
            }
            SessionLaunchConfig::Local(mut config) => {
                if let Some(working_dir) = working_dir {
                    config.working_dir = Some(working_dir);
                }
                self.apply_desired_geometry_to_local_config(&mut config);
                self.begin_background_session_start(
                    format!("{} duplicate", config.name),
                    SessionLaunchConfig::Local(config),
                    metadata.source_connection_id.clone(),
                    metadata.ai_execution_profile,
                    SavedConnectionStartOptions {
                        custom_name,
                        tab_color: custom_color,
                        after_session_id: Some(source_session_id),
                        startup_command,
                        workspace_split: workspace_split.clone(),
                        ..Default::default()
                    },
                    cx,
                );
            }
            SessionLaunchConfig::Et(config) => {
                self.begin_background_session_start(
                    format!("{} duplicate", config.ssh.name),
                    SessionLaunchConfig::Et(config),
                    metadata.source_connection_id.clone(),
                    metadata.ai_execution_profile,
                    SavedConnectionStartOptions {
                        custom_name,
                        tab_color: custom_color,
                        after_session_id: Some(source_session_id),
                        startup_command,
                        workspace_split: workspace_split.clone(),
                        ..Default::default()
                    },
                    cx,
                );
            }
            SessionLaunchConfig::Mosh(config) => {
                self.begin_background_session_start(
                    format!("{} duplicate", config.ssh.name),
                    SessionLaunchConfig::Mosh(config),
                    metadata.source_connection_id.clone(),
                    metadata.ai_execution_profile,
                    SavedConnectionStartOptions {
                        custom_name,
                        tab_color: custom_color,
                        after_session_id: Some(source_session_id),
                        startup_command,
                        workspace_split: workspace_split.clone(),
                        ..Default::default()
                    },
                    cx,
                );
            }
            SessionLaunchConfig::Telnet(config) => {
                self.begin_background_session_start(
                    format!("{} duplicate", config.name),
                    SessionLaunchConfig::Telnet(config),
                    metadata.source_connection_id.clone(),
                    metadata.ai_execution_profile,
                    SavedConnectionStartOptions {
                        custom_name,
                        tab_color: custom_color,
                        after_session_id: Some(source_session_id),
                        startup_command,
                        workspace_split: workspace_split.clone(),
                        ..Default::default()
                    },
                    cx,
                );
            }
            SessionLaunchConfig::Serial(config) => {
                self.begin_background_session_start(
                    format!("{} duplicate", config.name),
                    SessionLaunchConfig::Serial(config),
                    metadata.source_connection_id.clone(),
                    metadata.ai_execution_profile,
                    SavedConnectionStartOptions {
                        custom_name,
                        tab_color: custom_color,
                        after_session_id: Some(source_session_id),
                        startup_command,
                        workspace_split: workspace_split.clone(),
                        ..Default::default()
                    },
                    cx,
                );
            }
            SessionLaunchConfig::Ssh(config) => {
                let startup_command = startup_command
                    .or_else(|| self.inherited_directory_startup_command(&source_session_id));
                self.begin_background_ssh_start(
                    format!("{} duplicate", config.name),
                    *config,
                    metadata.source_connection_id.clone(),
                    metadata.ai_execution_profile,
                    SavedConnectionStartOptions {
                        custom_name,
                        tab_color: custom_color,
                        after_session_id: Some(source_session_id),
                        startup_command,
                        workspace_split: workspace_split.clone(),
                        ..Default::default()
                    },
                    cx,
                );
            }
            SessionLaunchConfig::Rdp(_)
            | SessionLaunchConfig::Vnc(_)
            | SessionLaunchConfig::Spice(_) => {
                self.shell
                    .set_status("remote desktop duplication is not available".to_string());
                self.shell.show_workspace();
                cx.notify();
                return;
            }
            SessionLaunchConfig::Ftp(config) => {
                self.begin_background_session_start(
                    format!("{} duplicate", config.name),
                    SessionLaunchConfig::Ftp(config),
                    metadata.source_connection_id.clone(),
                    metadata.ai_execution_profile,
                    SavedConnectionStartOptions {
                        custom_name,
                        tab_color: custom_color,
                        after_session_id: Some(source_session_id),
                        workspace_split: workspace_split.clone(),
                        ..Default::default()
                    },
                    cx,
                );
            }
            // SFTP is file-only: a duplicate keeps the same transport mode and
            // never carries an inherited startup command.
            SessionLaunchConfig::Sftp(config) => {
                self.begin_background_session_start(
                    format!("{} duplicate", config.ssh.name),
                    SessionLaunchConfig::Sftp(config),
                    metadata.source_connection_id.clone(),
                    metadata.ai_execution_profile,
                    SavedConnectionStartOptions {
                        custom_name,
                        tab_color: custom_color,
                        after_session_id: Some(source_session_id),
                        workspace_split: workspace_split.clone(),
                        ..Default::default()
                    },
                    cx,
                );
            }
        }
        self.shell.show_workspace();
        if self.session.start_has_active_pending() {
            self.focus_user_started_session_surface(SessionStartFocusTarget::Terminal, window, cx);
        }
        cx.notify();
    }

    pub(in crate::features) fn multiplex_active_ssh_session(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.multiplex_active_ssh_session_with_startup(None, window, cx);
    }

    pub(in crate::features) fn multiplex_active_ssh_session_with_startup(
        &mut self,
        startup_command: Option<StartupCommandRequest>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session.start_has_active_pending() || self.session.start_has_active_failed() {
            self.shell
                .set_status("select a connected session before multiplexing".to_string());
            cx.notify();
            return;
        }
        let Some(source_session_id) = self.session.active_id_owned() else {
            self.shell
                .set_status("no active SSH session to multiplex".to_string());
            cx.notify();
            return;
        };
        let Some(metadata) = self.session.metadata(&source_session_id).cloned() else {
            self.shell
                .set_status("active session cannot be multiplexed".to_string());
            cx.notify();
            return;
        };
        let SessionLaunchConfig::Ssh(config) = metadata.launch_config_for_restart() else {
            self.shell
                .set_status("active session is not SSH".to_string());
            cx.notify();
            return;
        };
        let startup_command = startup_command
            .or_else(|| self.inherited_directory_startup_command(&source_session_id));
        let existing_multiplex_key = metadata.ssh_multiplex_key.clone();
        let existing_multiplex = self.session.ssh_connection_for_session(&source_session_id);
        let custom_name = self
            .session
            .custom_name(&source_session_id)
            .map(str::to_string);
        let custom_color = self.session.tab_color(&source_session_id);
        self.begin_background_multiplex_ssh_start(
            MultiplexSshStartRequest {
                connection_name: format!("{} multiplex", config.name),
                config: *config,
                source_connection_id: metadata.source_connection_id.clone(),
                ai_execution_profile: metadata.ai_execution_profile,
                options: SavedConnectionStartOptions {
                    custom_name,
                    tab_color: custom_color,
                    after_session_id: Some(source_session_id),
                    startup_command,
                    ..Default::default()
                },
                existing_multiplex,
                existing_multiplex_key,
            },
            cx,
        );
        self.shell.show_workspace();
        if self.session.start_has_active_pending() {
            self.focus_user_started_session_surface(SessionStartFocusTarget::Terminal, window, cx);
        }
        cx.notify();
    }

    pub(in crate::features) fn reconnect_active_session(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(source_session_id) = self.session.active_id_owned() else {
            self.shell
                .set_status("no active session to reconnect".to_string());
            cx.notify();
            return;
        };
        self.reconnect_session(source_session_id, window, cx);
    }

    /// Close the backend session but keep the tab for reconnect (Tauri Disconnect).
    pub(in crate::features) fn disconnect_session(
        &mut self,
        session_id: String,
        cx: &mut Context<Self>,
    ) {
        if crate::models::is_playback_session_id(&session_id) {
            self.shell
                .set_status(nyaterm_i18n::t!("recording.readOnly").to_string());
            cx.notify();
            return;
        }
        self.stop_plugin_observer(&session_id, "Disconnected");
        self.stop_scripts_for_session(&session_id, cx);
        if self.session.session_is_busy(&session_id) {
            self.shell
                .set_status("session action already in progress".to_string());
            cx.notify();
            return;
        }
        if self.session.is_disconnected(&session_id) {
            self.shell
                .set_status("session already disconnected".to_string());
            cx.notify();
            return;
        }
        if !self.session.has_session(&session_id) {
            self.shell
                .set_status("session no longer exists".to_string());
            cx.notify();
            return;
        }

        self.session.begin_disconnect_action(session_id.clone());
        // Backend may already be gone (race with Exited); still mark disconnected.
        if matches!(
            self.android.kind(&session_id),
            Some(
                nyaterm_core::models::android::AndroidViewKind::Files
                    | nyaterm_core::models::android::AndroidViewKind::Screen
            )
        ) {
            self.android.release_inputs(&session_id);
            self.android.stop_screen(&session_id);
        } else if self.remote_desktop.is_session(&session_id) {
            let _ = self.close_remote_desktop_runtime(&session_id, cx);
        } else if self
            .session
            .session_info(&session_id)
            .is_some_and(|info| info.kind == nyaterm_transport::SessionKind::Ftp)
        {
            // Close sockets even while background jobs retain the service.
            self.ftp.remove_session(&session_id);
        } else if let Err(error) = self.session.manager().close_detached(&session_id) {
            self.session.finish_busy_action(&session_id);
            self.shell.set_status(format!(
                "could not disconnect {}: {error}",
                short_id(&session_id)
            ));
            cx.notify();
            return;
        }
        self.disconnect_recording_for_session(&session_id);
        self.mark_session_disconnected(&session_id, cx);
        self.session.finish_busy_action(&session_id);
        self.shell
            .set_status(format!("disconnected {}", short_id(&session_id)));
        cx.notify();
    }

    pub(in crate::features) fn mark_session_disconnected(
        &mut self,
        session_id: &str,
        cx: &mut Context<Self>,
    ) {
        self.terminal.cancel_pending_automatic_input(session_id);
        self.cancel_file_sudo_for_sessions(&[session_id.to_owned()], cx);
        self.cancel_native_runs_for_disconnected_session(session_id, cx);
        self.commands.cancel_staged_quick_command(session_id);
        self.terminal.disconnect_shell_editing_session(session_id);
        self.clear_terminal_mouse_report_for_session(session_id);
        self.terminal.clear_session_pressed_keys(session_id);
        self.transfer.clear_file_clipboard_for_session(session_id);
        let rollback = self.transfer.invalidate_browser_navigation(session_id);
        self.transfer.cancel_tree_session_requests(session_id);
        if self.session.active_id() == Some(session_id) {
            if let Some(snapshot) = rollback {
                self.restore_transfer_browser_navigation(snapshot);
            }
            self.transfer.clear_pending_cwd_sync();
            self.defer_transfer_panel_snapshot_flush(cx);
        }
        self.transfer.cancel_bulk_jobs_for_session(session_id);
        self.clear_zmodem_session(session_id, cx);
        self.reconcile_bulk_transfer_jobs();
        self.transfer.directory_browser.invalidate_endpoint(
            &crate::features::file_manager::PaneEndpoint::Session(session_id.to_string()),
        );
        self.session.remove_remote_file_service(session_id);
        let Some(update) = self.session.mark_session_disconnected(session_id) else {
            return;
        };
        if update.already_disconnected {
            return;
        }
        self.sync_serial_dialogs(cx);
        if self.android.kind(session_id).is_some() {
            self.sync_android_discovery(cx);
        }
        self.close_terminal_executions_for_session(session_id, cx);
        if self
            .session
            .notices
            .get(session_id)
            .is_none_or(|notices| !notices.contains("disconnected"))
        {
            self.publish_session_notice(
                session_id,
                crate::features::session::notices::SessionNoticeKind::Disconnected(String::new()),
            );
        }
        let banner = "\r\n\x1b[31m[Session disconnected]\x1b[0m\r\n\x1b[33m[Press Enter to reconnect]\x1b[0m\r\n";
        let encoding = self
            .session
            .metadata(session_id)
            .and_then(|metadata| metadata.effective_encoding())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| self.settings.summary().interaction_default_encoding.clone());
        let scrollback_limit = self.terminal_scrollback_line_limit();
        self.terminal.append_session_text_or_create(
            session_id,
            &encoding,
            scrollback_limit,
            banner,
        );

        if self.session.active_id() == Some(session_id) {
            self.terminal.clear_active_session_assist();
        }
        self.prune_workspace_split();
        self.mark_file_manager_session_disconnected(session_id, true, cx);
        cx.notify();
    }

    /// Reconnect a disconnected tab (or force-recreate a live one) by id.
    pub(in crate::features) fn reconnect_session(
        &mut self,
        session_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reconnect_session_with_serial_selection(session_id, None, window, cx);
    }

    pub(in crate::features) fn reconnect_session_with_serial_selection(
        &mut self,
        session_id: String,
        serial_selection: Option<SerialConnectSelection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if crate::models::is_playback_session_id(&session_id) {
            self.shell
                .set_status(nyaterm_i18n::t!("recording.readOnly").to_string());
            cx.notify();
            return;
        }
        if self.terminal_local_mode_session() == Some(session_id.as_str()) {
            self.exit_terminal_local_mode(cx);
        }
        self.terminal.cancel_pending_automatic_input(&session_id);
        if self.session.session_is_busy(&session_id) {
            self.shell
                .set_status("session action already in progress".to_string());
            cx.notify();
            return;
        }
        if self.session.start_reconnect_is_pending(&session_id)
            || self.remote_desktop.start_is_pending(&session_id)
        {
            self.shell
                .set_status("session is already reconnecting".to_string());
            cx.notify();
            return;
        }
        if !self.session.has_session(&session_id) {
            self.shell
                .set_status("session cannot be reconnected".to_string());
            cx.notify();
            return;
        }
        let metadata = self
            .session
            .metadata(&session_id)
            .cloned()
            .expect("existing session metadata");
        if !matches!(metadata.launch_config, SessionLaunchConfig::Local(_))
            && self.remote_start_blocked_by_configuration_replacement(cx)
        {
            return;
        }
        let saved = if let Some(id) = metadata.source_connection_id.as_ref() {
            let Some(connection) = self
                .connection_state
                .connections()
                .iter()
                .find(|connection| &connection.id == id)
                .cloned()
            else {
                self.shell
                    .set_status(nyaterm_i18n::t!("terminal.savedConnectionDeleted"));
                cx.notify();
                return;
            };
            if !metadata
                .launch_config
                .matches_saved_protocol(&connection.config)
            {
                self.shell
                    .set_status(nyaterm_i18n::t!("terminal.savedConnectionProtocolChanged"));
                cx.notify();
                return;
            }
            Some(connection)
        } else {
            None
        };
        if matches!(
            metadata.launch_config,
            SessionLaunchConfig::Rdp(_)
                | SessionLaunchConfig::Vnc(_)
                | SessionLaunchConfig::Spice(_)
        ) {
            // An explicit disconnect removes the remote view but keeps the tab.
            // Route preparation and credential prompts need a fresh start token.
            if !self.remote_desktop.is_session(&session_id) {
                self.remote_desktop.insert_disconnected(session_id.clone());
            }
            self.retry_rdp_runtime(&session_id, cx);
            return;
        }
        // Enumeration cannot prove whether custom paths or symlinks can open.
        // Retry the last resolved configuration on the worker before offering
        // another device; a failed selection must survive the next retry.
        let offer_serial_selection = serial_selection.is_none();
        let serial_config = match &metadata.launch_config {
            SessionLaunchConfig::Serial(config) => {
                let mut config = self
                    .session
                    .start
                    .serial_reconnect_config(&session_id)
                    .unwrap_or(config)
                    .clone();
                if let Some(selection) = serial_selection {
                    config.port_name = selection.port_name;
                    config.baud_rate = selection.baud_rate;
                }
                if self
                    .session
                    .serial_ports_in_use(Some(&session_id), None)
                    .contains(config.port_name.trim())
                {
                    self.shell
                        .set_status(nyaterm_i18n::t!("dialog.serialPortInUse"));
                    cx.notify();
                    return;
                }
                Some(config)
            }
            _ => None,
        };
        self.remote_ops.clear_stats_sample(&session_id);
        self.session.begin_reconnect_action(session_id.clone());
        self.session.start.clear_active_selection();
        let old_id = session_id;
        self.session.start.clear_reconnect_failure(&old_id);
        self.session.notices.begin_reconnect(&old_id);
        let source_index = self
            .session
            .session_index(&old_id)
            .unwrap_or(self.session.session_order_len());
        let custom_name = self.session.custom_name(&old_id).map(str::to_string);
        let custom_color = self.session.tab_color(&old_id);
        let restore_cwd = saved.as_ref().is_none_or(|connection| {
            metadata
                .launch_config
                .same_saved_remote_endpoint(connection)
        });
        let locked = self.session.tab_is_locked(&old_id);
        let reconnect_cwd_command = self
            .settings
            .summary()
            .terminal_reconnect_restore_cwd
            .then(|| restore_cwd.then(|| self.session.cwd(&old_id)).flatten())
            .flatten()
            .and_then(nyaterm_transport::build_ssh_reconnect_cwd_command);
        self.session.clear_cwd(&old_id);
        if let Some(snapshot) = self.transfer.invalidate_browser_navigation(&old_id)
            && self.session.active_id() == Some(old_id.as_str())
        {
            self.restore_transfer_browser_navigation(snapshot);
        }
        if self.session.active_id() == Some(old_id.as_str()) {
            self.transfer.clear_pending_cwd_sync();
            self.defer_transfer_panel_snapshot_flush(cx);
        }
        // Tauri: write cyan reconnecting line into the buffer before recreating.
        self.terminal
            .append_existing_session_text(&old_id, RECONNECTING_BANNER);

        // Close live backend if still present.
        if self.remote_desktop.is_session(&old_id) {
            let _ = self.close_remote_desktop_runtime(&old_id, cx);
        } else {
            if !crate::models::is_playback_session_id(&old_id) {
                let _ = self.session.manager().close(&old_id);
            }
        }
        self.disconnect_recording_for_session(&old_id);
        self.clear_terminal_mouse_report_for_session(&old_id);
        self.terminal.clear_session_pressed_keys(&old_id);
        self.transfer.clear_file_clipboard_for_session(&old_id);
        let Some(metadata) = self.session.metadata(&old_id).cloned() else {
            self.session.finish_busy_action(&old_id);
            self.shell
                .set_status("session cannot be reconnected".to_string());
            cx.notify();
            return;
        };
        self.commands.cancel_staged_quick_command(&old_id);
        self.session.mark_session_disconnected(&old_id);
        self.close_terminal_executions_for_session(&old_id, cx);
        let android_view = match &metadata.launch_config {
            SessionLaunchConfig::AdbShell(_) => {
                Some(nyaterm_core::models::android::AndroidViewKind::Shell)
            }
            SessionLaunchConfig::AdbFiles(_) => {
                Some(nyaterm_core::models::android::AndroidViewKind::Files)
            }
            SessionLaunchConfig::AdbScreen(_) => {
                Some(nyaterm_core::models::android::AndroidViewKind::Screen)
            }
            _ => None,
        };
        if let Some(connection) = saved.filter(|_| serial_config.is_none()) {
            let ssh_runtime_mode = metadata.ssh_runtime_mode();
            self.continue_saved_connection_start(
                connection,
                SavedConnectionStartOptions {
                    ssh_runtime_mode,
                    android_view,
                    custom_name,
                    tab_color: custom_color,
                    locked,
                    insert_index: Some(source_index),
                    reconnect_session_id: Some(old_id.clone()),
                    startup_command: reconnect_cwd_command
                        .map(|command| StartupCommandRequest::explicit(command, 0)),
                    ..Default::default()
                },
                cx,
            );
            self.session.finish_busy_action(&old_id);
            self.shell.show_workspace();
            if self.session.active_id() == Some(old_id.as_str())
                && self.session.start_reconnect_is_pending(&old_id)
            {
                self.focus_user_started_session_surface(
                    SessionStartFocusTarget::Terminal,
                    window,
                    cx,
                );
            }
            cx.notify();
            return;
        }
        let launch_config = serial_config
            .map(SessionLaunchConfig::Serial)
            .unwrap_or_else(|| metadata.launch_config_for_restart());
        let source_connection_id = metadata.source_connection_id;
        let ai_execution_profile = metadata.ai_execution_profile;
        match launch_config {
            SessionLaunchConfig::AdbShell(config)
            | SessionLaunchConfig::AdbFiles(config)
            | SessionLaunchConfig::AdbScreen(config) => {
                if config.temporary {
                    self.start_adb_target(
                        config,
                        SavedConnectionStartOptions {
                            custom_name,
                            tab_color: custom_color,
                            locked,
                            insert_index: Some(source_index),
                            reconnect_session_id: Some(old_id.clone()),
                            ..Default::default()
                        },
                        android_view.expect("ADB view"),
                        cx,
                    );
                } else {
                    self.shell
                        .set_status(nyaterm_i18n::t!("android.connectionUnavailable").into_owned());
                }
            }
            SessionLaunchConfig::Local(mut config) => {
                self.apply_desired_geometry_to_local_config(&mut config);
                self.begin_background_session_start(
                    format!("{} reconnect", config.name),
                    SessionLaunchConfig::Local(config),
                    source_connection_id,
                    ai_execution_profile,
                    SavedConnectionStartOptions {
                        custom_name,
                        tab_color: custom_color,
                        locked,
                        insert_index: Some(source_index),
                        reconnect_session_id: Some(old_id.clone()),
                        ..Default::default()
                    },
                    cx,
                );
            }
            SessionLaunchConfig::Et(config) => {
                self.begin_background_session_start(
                    format!("{} reconnect", config.ssh.name),
                    SessionLaunchConfig::Et(config),
                    source_connection_id,
                    ai_execution_profile,
                    SavedConnectionStartOptions {
                        custom_name,
                        tab_color: custom_color,
                        locked,
                        insert_index: Some(source_index),
                        startup_command: reconnect_cwd_command.map(|command| {
                            crate::models::StartupCommandRequest::explicit(command, 0)
                        }),
                        reconnect_session_id: Some(old_id.clone()),
                        ..Default::default()
                    },
                    cx,
                );
            }
            SessionLaunchConfig::Mosh(config) => {
                self.begin_background_session_start(
                    format!("{} reconnect", config.ssh.name),
                    SessionLaunchConfig::Mosh(config),
                    source_connection_id,
                    ai_execution_profile,
                    SavedConnectionStartOptions {
                        custom_name,
                        tab_color: custom_color,
                        locked,
                        insert_index: Some(source_index),
                        startup_command: reconnect_cwd_command.map(|command| {
                            crate::models::StartupCommandRequest::explicit(command, 0)
                        }),
                        reconnect_session_id: Some(old_id.clone()),
                        ..Default::default()
                    },
                    cx,
                );
            }
            SessionLaunchConfig::Telnet(config) => {
                self.begin_background_session_start(
                    format!("{} reconnect", config.name),
                    SessionLaunchConfig::Telnet(config),
                    source_connection_id,
                    ai_execution_profile,
                    SavedConnectionStartOptions {
                        custom_name,
                        tab_color: custom_color,
                        locked,
                        insert_index: Some(source_index),
                        startup_command: reconnect_cwd_command.map(|command| {
                            crate::models::StartupCommandRequest::explicit(command, 0)
                        }),
                        reconnect_session_id: Some(old_id.clone()),
                        ..Default::default()
                    },
                    cx,
                );
            }
            SessionLaunchConfig::Serial(config) => {
                self.begin_background_session_start(
                    format!("{} reconnect", config.name),
                    SessionLaunchConfig::Serial(config),
                    source_connection_id,
                    ai_execution_profile,
                    SavedConnectionStartOptions {
                        custom_name,
                        tab_color: custom_color,
                        locked,
                        insert_index: Some(source_index),
                        reconnect_session_id: Some(old_id.clone()),
                        ..Default::default()
                    },
                    cx,
                );
                if offer_serial_selection {
                    self.session.start.allow_serial_reconnect_selection(&old_id);
                }
            }
            SessionLaunchConfig::Ssh(config) => {
                self.begin_background_ssh_start(
                    format!("{} reconnect", config.name),
                    *config,
                    source_connection_id,
                    ai_execution_profile,
                    SavedConnectionStartOptions {
                        custom_name,
                        tab_color: custom_color,
                        locked,
                        insert_index: Some(source_index),
                        reconnect_session_id: Some(old_id.clone()),
                        ..Default::default()
                    },
                    cx,
                );
            }
            SessionLaunchConfig::Rdp(_)
            | SessionLaunchConfig::Vnc(_)
            | SessionLaunchConfig::Spice(_) => {
                self.session.finish_busy_action(&old_id);
                self.shell
                    .set_status("Use Retry in the remote desktop view to reconnect".to_string());
            }
            SessionLaunchConfig::Ftp(config) => {
                self.begin_background_session_start(
                    format!("{} reconnect", config.name),
                    SessionLaunchConfig::Ftp(config),
                    source_connection_id,
                    ai_execution_profile,
                    SavedConnectionStartOptions {
                        custom_name,
                        tab_color: custom_color,
                        locked,
                        insert_index: Some(source_index),
                        reconnect_session_id: Some(old_id.clone()),
                        ..Default::default()
                    },
                    cx,
                );
            }
            SessionLaunchConfig::Sftp(config) => {
                self.begin_background_session_start(
                    format!("{} reconnect", config.ssh.name),
                    SessionLaunchConfig::Sftp(config),
                    source_connection_id,
                    ai_execution_profile,
                    SavedConnectionStartOptions {
                        custom_name,
                        tab_color: custom_color,
                        locked,
                        insert_index: Some(source_index),
                        reconnect_session_id: Some(old_id.clone()),
                        ..Default::default()
                    },
                    cx,
                );
            }
        }
        // Tauri clears busy when reconnect action returns (even if SSH still connecting).
        self.session.finish_busy_action(&old_id);
        self.session.retain_busy_actions_for_live_sessions();
        self.shell.show_workspace();
        if self.session.active_id() == Some(old_id.as_str())
            && self.session.start_reconnect_is_pending(&old_id)
        {
            self.focus_user_started_session_surface(SessionStartFocusTarget::Terminal, window, cx);
        }
        cx.notify();
    }

    pub(in crate::features) fn migrate_reconnected_session_state(
        &mut self,
        old_id: &str,
        new_id: &str,
        cx: &mut Context<Self>,
    ) {
        self.session.start.clear_reconnect_failure(old_id);
        if old_id != new_id {
            self.session.notices.clear(old_id);
        }
        let encoding = self
            .session
            .metadata(new_id)
            .and_then(|metadata| metadata.effective_encoding())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| self.settings.summary().interaction_default_encoding.clone());
        self.terminal.rekey_session_view(old_id, new_id, &encoding);
        self.terminal
            .move_session_surface_bounds(old_id, new_id.to_string());
        self.terminal.move_search_session_state(old_id, new_id);
        self.session.replace_session_order_id(old_id, new_id);
        self.session.clear_cwd(old_id);
        if let Some(snapshot) = self.transfer.invalidate_browser_navigation(old_id)
            && self.session.active_id() == Some(old_id)
        {
            self.restore_transfer_browser_navigation(snapshot);
        }
        self.transfer.replace_session_id(old_id, new_id);
        self.file_manager.replace_session_id(old_id, new_id, cx);
        self.mark_file_manager_session_disconnected(new_id, false, cx);
        self.session.migrate_session_presentation(old_id, new_id);

        self.shell.replace_workspace_session_id(old_id, new_id);
        self.shell.replace_terminal_window_tab_id(old_id, new_id);
        self.sync_input.replace_session_id(old_id, new_id);
        if self.session.active_id() == Some(old_id) {
            self.activate_session_id(new_id, cx);
        } else if self.session.active_id() == Some(new_id) {
            self.restore_transfer_browser_session_cache(new_id, cx);
            if self.transfer_browser_is_visible() {
                self.sync_transfer_browser_to_cwd(
                    crate::models::TransferCwdSyncReason::Automatic,
                    cx,
                );
            }
        }
        self.sync_workspace_split_from_active_tab();
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;
    use nyaterm_terminal::TerminalScreen;
    use nyaterm_transport::SshSessionConfig;

    use super::RECONNECTING_BANNER;
    use crate::features::test_support::{
        app_with_visible_local_session, session_focus_test_window,
    };
    use crate::models::{SessionLaunchConfig, StartupCommandRequest};
    use crate::test_support::TestConfigDir;

    #[test]
    fn saved_telnet_reconnect_uses_current_catalog_and_retains_tab_properties() {
        let root = TestConfigDir::new("nyaterm-reconnect-current-catalog");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "source");
        let cx = &mut session_focus_test_window(&mut cx, &app);
        cx.update(|window, cx| app.update(cx, |app, cx| {
            let metadata = app.session.metadata_mut("source").unwrap();
            metadata.launch_config = SessionLaunchConfig::Telnet(nyaterm_transport::TelnetSessionConfig {
                host: "old.example".into(), ..Default::default()
            });
            metadata.source_connection_id = Some("saved".into());
            metadata.disconnected = true;
            let saved: nyaterm_core::SavedConnection = serde_json::from_value(serde_json::json!({
                "id":"saved", "name":"Updated", "type":"telnet", "host":"127.0.0.1", "port":0,
                "username":"new-user"
            })).unwrap();
            app.connection_state.replace_loaded(vec![saved], vec![]);
            app.session.set_custom_name("source".into(), "My tab".into());
            app.session.set_tab_color("source", Some(0x123456));
            app.session.set_tab_locked("source", true);
            app.reconnect_session("source".into(), window, cx);
            let pending = app.session.start.pending_entries().next().unwrap().1;
            let Some(SessionLaunchConfig::Telnet(config)) = &pending.launch_config else { panic!("expected Telnet"); };
            assert_eq!(config.host, "127.0.0.1");
            assert_eq!(config.port, 0);
            assert_eq!(config.username, "new-user");
            assert_eq!(pending.custom_name.as_deref(), Some("My tab"));
            assert_eq!(pending.tab_color, Some(0x123456));
            assert!(pending.locked);
            assert_eq!(pending.reconnect_session_id.as_deref(), Some("source"));
            assert!(pending.startup_command.is_none());
        }));
    }

    #[test]
    fn deleted_or_changed_saved_source_keeps_the_disconnected_tab_without_starting() {
        for changed_protocol in [false, true] {
            let root = TestConfigDir::new("nyaterm-reconnect-invalid-source");
            let mut cx = TestAppContext::single();
            let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
            let app = app_with_visible_local_session(&mut cx, root.path(), "source");
            let cx = &mut session_focus_test_window(&mut cx, &app);
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    let metadata = app.session.metadata_mut("source").unwrap();
                    metadata.source_connection_id = Some("saved".into());
                    metadata.disconnected = true;
                    if changed_protocol {
                        let saved = serde_json::from_value(serde_json::json!({
                            "id":"saved", "name":"Changed", "type":"ssh", "host":"new.example"
                        }))
                        .unwrap();
                        app.connection_state.replace_loaded(vec![saved], vec![]);
                    }
                    app.reconnect_session("source".into(), window, cx);
                    assert!(!app.session.start_is_busy());
                    assert!(app.session.metadata("source").unwrap().disconnected);
                    assert!(!app.session.session_is_busy("source"));
                })
            });
        }
    }

    #[test]
    fn duplicate_session_focus_handoff_survives_menu_dismissal() {
        let root = TestConfigDir::new("nyaterm-duplicate-focus");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "source");
        let cx = &mut session_focus_test_window(&mut cx, &app);

        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                // Exercise the real start path without launching an interactive shell.
                let mut metadata = app.session.metadata("source").unwrap().clone();
                let SessionLaunchConfig::Local(config) = &mut metadata.launch_config else {
                    panic!("expected local fixture");
                };
                config.shell_path = Some(
                    root.path()
                        .join("missing-test-shell")
                        .to_string_lossy()
                        .into_owned(),
                );
                app.session.register_session_metadata("source", metadata);
                window.focus(app.session.dialog_tab_actions_focus(), cx);

                app.duplicate_active_session(window, cx);
                assert!(app.session.start_has_active_pending());
                assert!(app.terminal.input_focus().is_focused(window));
                // Menus restore their previous focus after the action returns.
                window.focus(app.session.dialog_tab_actions_focus(), cx);
            });
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(app.read(cx).terminal.input_focus().is_focused(window));
        });
    }

    #[test]
    fn duplicate_without_a_valid_start_preserves_existing_input_focus() {
        for missing_source in [true, false] {
            let root = TestConfigDir::new("nyaterm-duplicate-invalid-start-focus");
            let mut cx = TestAppContext::single();
            let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
            let app = app_with_visible_local_session(&mut cx, root.path(), "source");
            let cx = &mut session_focus_test_window(&mut cx, &app);
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    if missing_source {
                        app.session.clear_active_session();
                    } else {
                        let mut metadata = app.session.metadata("source").unwrap().clone();
                        let SessionLaunchConfig::Local(config) = &mut metadata.launch_config else {
                            panic!("expected local fixture");
                        };
                        config.encoding = "invalid-test-encoding".into();
                        app.session.register_session_metadata("source", metadata);
                    }
                    window.focus(app.session.prompt_credential_focus(), cx);
                    app.duplicate_active_session(window, cx);
                    assert!(!app.session.start_has_active_pending());
                });
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                assert!(
                    app.read(cx)
                        .session
                        .prompt_credential_focus()
                        .is_focused(window)
                );
            });
        }
    }

    #[test]
    fn multiplex_session_focus_handoff_survives_menu_or_dialog_dismissal() {
        for with_startup_command in [false, true] {
            let root = TestConfigDir::new("nyaterm-multiplex-focus");
            let mut cx = TestAppContext::single();
            let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
            let app = app_with_visible_local_session(&mut cx, root.path(), "source");
            let cx = &mut session_focus_test_window(&mut cx, &app);
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    let mut metadata = app.session.metadata("source").unwrap().clone();
                    // Port zero fails locally; focus must not depend on SSH I/O.
                    metadata.launch_config = SessionLaunchConfig::Ssh(Box::new(SshSessionConfig {
                        host: "127.0.0.1".into(),
                        port: 0,
                        ..SshSessionConfig::default()
                    }));
                    app.session.register_session_metadata("source", metadata);
                    window.focus(app.session.dialog_tab_actions_focus(), cx);

                    if with_startup_command {
                        app.multiplex_active_ssh_session_with_startup(
                            Some(StartupCommandRequest::explicit("pwd".into(), 0)),
                            window,
                            cx,
                        );
                    } else {
                        app.multiplex_active_ssh_session(window, cx);
                    }
                    assert!(app.session.start_has_active_pending());
                    assert!(app.terminal.input_focus().is_focused(window));
                    window.focus(app.session.dialog_tab_actions_focus(), cx);
                });
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                assert!(app.read(cx).terminal.input_focus().is_focused(window));
            });
        }
    }

    #[test]
    fn multiplex_without_an_ssh_source_preserves_existing_input_focus() {
        for missing_source in [true, false] {
            let root = TestConfigDir::new("nyaterm-multiplex-invalid-focus");
            let mut cx = TestAppContext::single();
            let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
            let app = app_with_visible_local_session(&mut cx, root.path(), "source");
            let cx = &mut session_focus_test_window(&mut cx, &app);
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    if missing_source {
                        app.session.clear_active_session();
                    }
                    window.focus(app.session.prompt_credential_focus(), cx);
                    app.multiplex_active_ssh_session(window, cx);
                    assert!(!app.session.start_has_active_pending());
                });
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                assert!(
                    app.read(cx)
                        .session
                        .prompt_credential_focus()
                        .is_focused(window)
                );
            });
        }
    }

    #[test]
    fn reconnect_focus_handoff_requires_an_active_session_and_accepted_start() {
        for (active, valid_encoding) in [(true, true), (false, true), (true, false)] {
            let root = TestConfigDir::new("nyaterm-reconnect-focus");
            let mut cx = TestAppContext::single();
            let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
            let app = app_with_visible_local_session(&mut cx, root.path(), "source");
            let cx = &mut session_focus_test_window(&mut cx, &app);
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    let mut metadata = app.session.metadata("source").unwrap().clone();
                    let SessionLaunchConfig::Local(config) = &mut metadata.launch_config else {
                        panic!("expected local fixture");
                    };
                    config.shell_path = Some(
                        root.path()
                            .join("missing-test-shell")
                            .to_string_lossy()
                            .into_owned(),
                    );
                    if !valid_encoding {
                        config.encoding = "invalid-test-encoding".into();
                    }
                    app.session.register_session_metadata("source", metadata);
                    if !active {
                        let metadata = app.session.metadata("source").unwrap().clone();
                        app.session.register_session_metadata("other", metadata);
                        app.session.select_active_session("other");
                    }
                    window.focus(app.session.dialog_tab_actions_focus(), cx);
                    app.reconnect_session("source".into(), window, cx);
                    assert_eq!(
                        app.session.active_id(),
                        Some(if active { "source" } else { "other" })
                    );
                    assert_eq!(
                        app.session.start_reconnect_is_pending("source"),
                        valid_encoding
                    );
                    assert_eq!(
                        app.terminal.input_focus().is_focused(window),
                        active && valid_encoding
                    );
                    window.focus(app.session.dialog_tab_actions_focus(), cx);
                });
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                let app = app.read(cx);
                assert_eq!(
                    app.terminal.input_focus().is_focused(window),
                    active && valid_encoding
                );
                assert_eq!(
                    app.session.dialog_tab_actions_focus().is_focused(window),
                    !(active && valid_encoding)
                );
            });
        }
    }

    #[test]
    fn reconnect_banner_returns_cursor_to_first_column_before_server_output() {
        let mut screen = TerminalScreen::new(80, 24);
        screen.advance(b"previous output");
        screen.advance_decoded_text(RECONNECTING_BANNER);
        screen.advance(b"Welcome to Ubuntu\r\n");

        assert!(
            screen
                .lines()
                .iter()
                .any(|line| line.starts_with("Welcome to Ubuntu"))
        );
    }
}
