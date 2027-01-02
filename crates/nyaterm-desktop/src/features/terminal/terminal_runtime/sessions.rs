use nyaterm_i18n::t;

use std::time::Duration;

use gpui::{Context, Window};

use crate::features::formatting::{normalize_startup_command, short_id};
use crate::features::shell::ReferencedTabHide;
use crate::features::shell::session_tabs::SessionStripTabId;
use crate::features::shell::tray::minimize_window_if_supported;
use crate::features::{AppLifecycleEvent, NyaTermApp};
use crate::models::StartupCommandRequest;
use crate::models::session::StartupCommandOrigin;
use crate::terminal::INITIAL_TERMINAL_BANNER;
use crate::terminal::initial_terminal_screen;

/// What the close primitives actually did for one target (#1622 P2).
/// `close_session`/`close_tab_pane` used to return `()`, so batch callers had
/// no way to tell a finished close from a tmux submission or a refused/failed
/// attempt and over-accounted failures as closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::features) enum PaneCloseOutcome {
    /// The local session/pane state was removed (or its tab was taken down).
    Closed,
    /// A tmux pane close was submitted to the remote; the local projection
    /// stays until the confirmed layout event removes it.
    Submitted,
    /// The close was blocked by a locked tab tree.
    Blocked,
    /// A close attempt reported an error without removing the target.
    Failed,
    /// The tab was hidden because the session is still referenced by an open
    /// editor / file manager / transfer (#1622 P2). The tab is gone from the
    /// strip but the session intentionally stays alive until the reference is
    /// released, so batch callers must not read this as a failure.
    Hidden,
}

/// What actually happened to the targets of one interrupted-batch close
/// (#1622 P2). The batch never assumes success: each target is classified by
/// the close primitive's reported `PaneCloseOutcome` plus a post-attempt
/// existence re-check, so pending, failed and locked targets stay visible.
#[derive(Default)]
pub(in crate::features) struct InterruptedCloseReport {
    /// Targets verified gone after the close attempt.
    closed: usize,
    /// tmux panes whose close was submitted but whose local projection is
    /// still waiting for the confirmed layout event.
    submitted: usize,
    /// Targets still present after a close attempt that reported an error or
    /// otherwise did not remove them.
    failed: usize,
    /// Tab roots skipped because their tree is locked (deduped per tab).
    locked_tab_roots: Vec<String>,
    /// A primitive reported a `close failed: …` status for a target that was
    /// nevertheless gone afterwards; the individual error must stay visible
    /// instead of being replaced by a batch all-clear.
    reported_error: bool,
}

impl InterruptedCloseReport {
    /// Targets that are not closed yet (pending submissions, failures and
    /// locked tabs) — anything that forbids an all-clear status.
    pub(in crate::features) fn outstanding(&self) -> usize {
        self.submitted + self.failed + self.locked_tab_roots.len()
    }

    /// Status text for the batch, always reflecting what actually happened:
    /// an all-clear only when every target closed, otherwise a
    /// semicolon-joined breakdown (closed / pending / failed / locked). When
    /// nothing closed and the primitives already surfaced a `close failed:`
    /// error, that error stays visible instead of being overwritten
    /// (#1622 P2).
    pub(in crate::features) fn status_text(&self) -> Option<String> {
        if self.closed == 0
            && self.submitted == 0
            && self.failed > 0
            && self.locked_tab_roots.is_empty()
        {
            return None;
        }
        // Every target is gone but one close reported an error on the way:
        // keep the primitive's `close failed: …` status visible instead of
        // promising a clean sweep (#1622 P2).
        if self.reported_error && self.outstanding() == 0 {
            return None;
        }
        if self.outstanding() == 0 {
            return Some("closed all interrupted sessions".to_string());
        }
        let mut parts = Vec::new();
        if self.closed > 0 {
            parts.push(format!("closed {} interrupted session(s)", self.closed));
        }
        if self.submitted > 0 {
            parts.push(format!("{} close(s) pending", self.submitted));
        }
        if self.failed > 0 {
            parts.push(format!("{} failed to close", self.failed));
        }
        if !self.locked_tab_roots.is_empty() {
            parts.push(format!(
                "{} locked tab(s) left open",
                self.locked_tab_roots.len()
            ));
        }
        Some(parts.join("; "))
    }
}

impl NyaTermApp {
    pub(in crate::features) fn schedule_startup_command(
        &mut self,
        session_id: String,
        mut startup_command: StartupCommandRequest,
        cx: &mut Context<Self>,
    ) {
        if let StartupCommandOrigin::InheritedDirectory { input_token } =
            &mut startup_command.origin
        {
            if !self.settings.summary().terminal_duplicate_inherit_cwd {
                self.terminal.cancel_pending_automatic_input(&session_id);
                return;
            }
            if input_token.is_none() {
                *input_token = Some(
                    self.terminal
                        .begin_directory_inheritance(session_id.clone()),
                );
            }
        }
        let waiting_for_shell_context = startup_command.is_directory_inheritance()
            && self.commands.command_context(&session_id).is_none();
        if let Some(metadata) = self.session.metadata_mut(&session_id) {
            if metadata.disconnected
                || metadata.ssh_runtime_mode()
                    == Some(nyaterm_core::models::ssh_runtime::SshRuntimeMode::Sftp)
            {
                if startup_command.is_directory_inheritance() {
                    self.terminal.cancel_pending_automatic_input(&session_id);
                }
                return;
            }
            if metadata.ssh_config.is_some()
                && (metadata.confirmed_ssh_runtime_mode.is_none() || waiting_for_shell_context)
            {
                metadata.pending_ssh_startup_command = Some(startup_command);
                return;
            }
        } else {
            if startup_command.is_directory_inheritance() {
                self.terminal.cancel_pending_automatic_input(&session_id);
            }
            return;
        }
        let command = normalize_startup_command(&startup_command.command);
        if command.trim().is_empty() {
            return;
        }
        let delay_ms = startup_command.delay_ms.min(60_000);
        self.shell.set_status(format!(
            "scheduled startup command for {}",
            short_id(&session_id)
        ));
        cx.spawn(async move |this, cx| {
            if delay_ms > 0 {
                cx.background_executor()
                    .timer(Duration::from_millis(delay_ms))
                    .await;
            }
            let _ = this.update(cx, |this, cx| {
                if let StartupCommandOrigin::InheritedDirectory { input_token } =
                    startup_command.origin
                {
                    // Consume ownership even if the new connection ended up in
                    // a different runtime mode or the setting was disabled.
                    if !input_token.is_some_and(|token| {
                        this.terminal.take_directory_inheritance(&session_id, token)
                    }) || !this.settings.summary().terminal_duplicate_inherit_cwd
                        || !this.session_supports_directory_inheritance(&session_id)
                    {
                        return;
                    }
                }
                if this
                    .session
                    .metadata(&session_id)
                    .is_none_or(|metadata| metadata.disconnected)
                    || this.session_is_sftp_only(&session_id)
                {
                    return;
                }
                if this.send_terminal_input_to_session(session_id, command.into_bytes(), cx) {
                    this.shell.set_status("startup command sent".to_string());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Opt-in wake for an idle reconnected console. Competing input invalidates
    /// the token so this Enter cannot submit a command the user has begun typing.
    pub(in crate::features) fn schedule_serial_reconnect_enter(
        &mut self,
        session_id: String,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.summary().terminal_serial_reconnect_send_enter
            || self.session.metadata(&session_id).is_none_or(|metadata| {
                metadata.disconnected
                    || !matches!(
                        metadata.launch_config,
                        crate::models::SessionLaunchConfig::Serial(_)
                    )
            })
        {
            return;
        }
        let token = self
            .terminal
            .begin_serial_reconnect_enter(session_id.clone());
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let _ = this.update(cx, |this, cx| {
                if !this
                    .terminal
                    .take_serial_reconnect_enter(&session_id, token)
                    || !this.settings.summary().terminal_serial_reconnect_send_enter
                    || this.session.metadata(&session_id).is_none_or(|metadata| {
                        metadata.disconnected
                            || !matches!(
                                metadata.launch_config,
                                crate::models::SessionLaunchConfig::Serial(_)
                            )
                    })
                {
                    return;
                }
                // Keep this wake out of command history and synchronized input.
                if this
                    .write_session_raw_input_recorded(&session_id, b"\r")
                    .is_ok()
                {
                    this.terminal.view.frame_pipeline.arm_output_event_wake();
                    this.arm_terminal_input_wake(cx);
                    this.shell
                        .set_status("enter sent to serial device".to_string());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(in crate::features) fn close_active_session(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(key) = self.active_workspace_tab() {
            match crate::models::WorkspaceTabId::from_layout_key(&key) {
                crate::models::WorkspaceTabId::Settings => {
                    self.request_settings_tab_close(window, cx);
                    return;
                }
                id if !id.is_session() => {
                    self.request_workspace_tabs_close(vec![key], None, cx);
                    return;
                }
                _ => {}
            }
        }
        let Some(session_id) = self.session.active_id_owned() else {
            self.shell.set_status("no active session".to_string());
            cx.notify();
            return;
        };
        self.close_session(self.tab_root_for_session(&session_id), cx);
    }

    pub(in crate::features) fn close_session(
        &mut self,
        session_id: String,
        cx: &mut Context<Self>,
    ) -> PaneCloseOutcome {
        self.terminal.cancel_pending_automatic_input(&session_id);
        // A session still referenced by an open editor / file manager /
        // transfer keeps its session alive; the tab is only hidden, which is
        // a distinct outcome from a real close (#1622 P2 hidden-retained).
        match self.hide_referenced_session_tab(&session_id, cx) {
            ReferencedTabHide::NotReferenced => {}
            ReferencedTabHide::Hidden => return PaneCloseOutcome::Hidden,
            ReferencedTabHide::Locked => return PaneCloseOutcome::Blocked,
        }
        if self.tab_tree_is_locked(&session_id) {
            self.notify_locked_tab_close_blocked(cx);
            return PaneCloseOutcome::Blocked;
        }
        self.extension_session_event(&session_id, false, cx);
        let preferred_next = self.shell.terminal_window_tree().and_then(|mut root| {
            let group = root.leaf_for_tab(&session_id).map(str::to_string)?;
            let groups = root.leaf_ids();
            let index = groups.iter().position(|id| id == &group).unwrap_or(0);
            let next = root.remove_tab(&session_id)?;
            let surviving = next.leaf_ids();
            let group = if next.leaf_tabs(&group).is_some() {
                group
            } else {
                surviving
                    .get(index.min(surviving.len().saturating_sub(1)))?
                    .clone()
            };
            next.leaf_tabs(&group)?.1.map(str::to_string)
        });
        // Tauri: closing a strip tab closes the whole tab tree; closing a secondary leaf
        // only removes that pane. Strip close uses the tab-root id.
        let mut close_ids = if !self.is_secondary_pane_session(&session_id) {
            if let Some(root) = self.shell.workspace_pane_root(&session_id) {
                root.session_ids()
            } else {
                vec![session_id.clone()]
            }
        } else {
            vec![session_id.clone()]
        };
        // A tmux tab projects pane leaves, but the host SSH worker still owns
        // the control client. Closing the tab releases that host as well.
        if self.tmux.has_host(&session_id) && !close_ids.contains(&session_id) {
            close_ids.insert(0, session_id.clone());
        }
        let was_active = self
            .session
            .active_id()
            .is_some_and(|active_id| close_ids.iter().any(|id| id == active_id));
        // A pane that fails to close must not abandon the rest of the tab tree half
        // torn down: the remaining panes still close and the layout is still pruned.
        let mut close_error = None;
        let mut closed_any = false;
        let mut closed_failed_remote = false;
        for close_id in &close_ids {
            // A Failed/Disconnected remote-desktop tab is display-only: its
            // backend ownership was already released when the session entered
            // that state (see `drain_remote_desktop_queues`). A manager close
            // error here can only mean a reaper hiccup or a leaked helper
            // process; stranding the tab's UI state on that error leaves a
            // blank orphan pane instead of the workspace, so close anyway.
            let failed_remote = matches!(
                self.remote_desktop.session_view_state(close_id),
                Some(
                    nyaterm_remote_desktop::RemoteDesktopViewState::Failed
                        | nyaterm_remote_desktop::RemoteDesktopViewState::Disconnected
                )
            );
            let disconnected = self.session.is_disconnected(close_id) || failed_remote;
            if failed_remote {
                closed_failed_remote = true;
            }
            let close_result = if matches!(
                self.android.kind(close_id),
                Some(
                    nyaterm_core::models::android::AndroidViewKind::Files
                        | nyaterm_core::models::android::AndroidViewKind::Screen
                )
            ) {
                Ok(())
            } else if self.remote_desktop.is_session(close_id) {
                self.close_remote_desktop_runtime(close_id, cx)
            } else if self
                .session
                .session_info(close_id)
                .is_some_and(|info| info.kind == nyaterm_transport::SessionKind::Ftp)
            {
                // FTP view sessions own no SessionManager channel.
                Ok(())
            } else if crate::models::is_playback_session_id(close_id) {
                Ok(())
            } else {
                self.session
                    .manager()
                    .close_detached(close_id)
                    .map_err(anyhow::Error::from)
            };
            match close_result {
                Ok(()) => {}
                Err(_) if disconnected => {}
                Err(error) if !disconnected && !self.session.has_session(close_id) => {
                    close_error.get_or_insert(error);
                    continue;
                }
                Err(error) => {
                    close_error.get_or_insert(error);
                    continue;
                }
            }
            self.cleanup_recording_for_session(close_id);
            self.remove_session_state(close_id, cx);
            closed_any = true;
        }
        if !closed_any && let Some(error) = close_error.take() {
            self.shell.set_status(format!("close failed: {error}"));
            cx.notify();
            return PaneCloseOutcome::Failed;
        }
        self.prune_workspace_split();
        if was_active {
            self.ai.reset_agent_runtime();
            self.sync_session_event_bridge_policy();
            if let Some(next_tab) = preferred_next
                .filter(|id| self.workspace_tab_ids().contains(id))
                .or_else(|| {
                    self.session
                        .next_session_after(&session_id)
                        .filter(|id| !self.shell.session_tab_is_hidden(id))
                })
                .or_else(|| self.workspace_tab_ids().first().cloned())
            {
                self.activate_workspace_tab(&next_tab, cx);
                self.shell.set_status("session closed".to_string());
            } else {
                self.session.clear_active_session();
                self.defer_connection_panel_snapshot_flush(cx);
                self.sync_ai_active_scope(cx);
                self.terminal.view.output = String::from(INITIAL_TERMINAL_BANNER);
                self.terminal.view.output_decoder.reset_decoder();
                self.terminal.view.screen = initial_terminal_screen();
                if let Err(error) = self
                    .terminal
                    .view
                    .screen
                    .set_encoding(&self.settings.summary().interaction_default_encoding)
                {
                    self.shell
                        .set_status(crate::features::terminal::encoding_error_text(error));
                }
                self.shell.set_status("session closed".to_string());
            }
        } else {
            self.shell
                .set_status(format!("closed {}", short_id(&session_id)));
        }
        // Failed start requests own their retry tabs independently of established
        // remote-desktop sessions. Only dismiss a residual summary when no failed
        // request remains; closing this session must never discard another request.
        if closed_failed_remote && !self.session.start_has_failed() {
            self.shell.clear_last_connect_failure();
        }
        // Closing the last tab can leave `active_id` pointing at a session that
        // no longer exists (a stale legacy split wins the next-tab selection
        // during pruning). An active dead session renders an empty terminal
        // canvas, so clear it and let the workspace show its empty state.
        let dead_active = self.session.active_id_owned().filter(|id| {
            crate::models::WorkspaceTabId::from_layout_key(id).is_terminal_session()
                && !self.session.has_session(id)
                && !self.remote_desktop.is_session(id)
                && !self.session.start_reconnect_is_pending(id)
        });
        if dead_active.is_some() {
            self.session.clear_active_session();
            self.defer_connection_panel_snapshot_flush(cx);
            self.sync_ai_active_scope(cx);
        }
        if let Some(error) = close_error {
            self.shell.set_status(format!("close failed: {error}"));
            cx.notify();
            return PaneCloseOutcome::Failed;
        }
        cx.notify();
        PaneCloseOutcome::Closed
    }

    pub(in crate::features) fn close_tab_active_pane(
        &mut self,
        tab_root_id: &str,
        cx: &mut Context<Self>,
    ) -> PaneCloseOutcome {
        let pane_id = self.active_pane_for_tab_root(tab_root_id);
        self.close_tab_pane(tab_root_id, &pane_id, cx)
    }

    /// Close one leaf of a tab's pane tree without taking connected siblings
    /// down with it (#1622 P1): when the leaf is the tab root itself, the tree
    /// is re-keyed onto a survivor pane first so the tab stays alive with its
    /// remaining panes. `close_tab_active_pane` keeps the active-pane entry
    /// point; batch paths pass the exact pane id to close.
    pub(in crate::features) fn close_tab_pane(
        &mut self,
        tab_root_id: &str,
        pane_id: &str,
        cx: &mut Context<Self>,
    ) -> PaneCloseOutcome {
        if self.tab_tree_is_locked(tab_root_id) {
            self.notify_locked_tab_close_blocked(cx);
            return PaneCloseOutcome::Blocked;
        }
        let pane_id = pane_id.to_string();
        if self.tmux.pane_for_session(&pane_id).is_some() {
            // Pane-close is destructive; tab-close, detach and teardown are not.
            // Let the confirmed remote layout remove the local terminal state.
            if let Err(error) = self.session.manager().tmux_close_pane(&pane_id) {
                self.shell.set_status(format!("close failed: {error}"));
                cx.notify();
                return PaneCloseOutcome::Failed;
            }
            cx.notify();
            return PaneCloseOutcome::Submitted;
        }
        if self.tab_tree_session_ids(tab_root_id).len() <= 1 {
            return self.close_session(tab_root_id.to_string(), cx);
        }

        if pane_id == tab_root_id
            && let Some(survivor_id) = self
                .tab_tree_session_ids(tab_root_id)
                .into_iter()
                .find(|id| id != &pane_id)
        {
            self.session
                .migrate_tab_root_presentation(tab_root_id, &survivor_id);
            self.shell
                .rekey_workspace_pane_root(tab_root_id, survivor_id);
        }

        if self.workspace_references_session(&pane_id, cx) {
            let next = self
                .tab_tree_session_ids(&pane_id)
                .into_iter()
                .find(|id| id != &pane_id)
                .or_else(|| {
                    self.tab_tree_session_ids(tab_root_id)
                        .into_iter()
                        .find(|id| id != &pane_id)
                });
            self.shell.hide_workspace_session(&pane_id);
            self.prune_workspace_split();
            self.reconcile_terminal_windows();
            if let Some(next) = next {
                self.activate_session_id(&next, cx);
            }
            self.persist_open_tabs();
            cx.notify();
            // The pane leaves the visible workspace while its session remains
            // alive for an editor, file manager, or transfer reference. Keep
            // this distinct from a fully closed pane so batch accounting does
            // not report it as a failed close after the existence re-check.
            return PaneCloseOutcome::Hidden;
        }
        let was_active = self.session.active_id() == Some(pane_id.as_str());
        let disconnected = self.session.is_disconnected(&pane_id)
            // Same display-only rule as `close_session`: a Failed/Disconnected
            // remote-desktop pane has no backend owner left to release, so a
            // manager close error must not strand its UI state.
            || matches!(
                self.remote_desktop.session_view_state(&pane_id),
                Some(
                    nyaterm_remote_desktop::RemoteDesktopViewState::Failed
                        | nyaterm_remote_desktop::RemoteDesktopViewState::Disconnected
                )
            );
        let close_result = if self.remote_desktop.is_session(&pane_id) {
            self.close_remote_desktop_runtime(&pane_id, cx)
        } else {
            self.session
                .manager()
                .close(&pane_id)
                .map_err(anyhow::Error::from)
        };
        match close_result {
            Ok(()) => {}
            Err(_) if disconnected => {}
            Err(error) if !disconnected && !self.session.has_session(&pane_id) => {
                self.shell.set_status(format!("close failed: {error}"));
                cx.notify();
                return PaneCloseOutcome::Failed;
            }
            Err(_) => {}
        }
        self.cleanup_recording_for_session(&pane_id);
        self.remove_session_state(&pane_id, cx);
        self.prune_workspace_split();
        if was_active {
            self.ai.reset_agent_runtime();
            self.sync_session_event_bridge_policy();
            let next = self
                .tab_tree_session_ids(tab_root_id)
                .into_iter()
                .find(|id| self.session.has_session(id))
                .or_else(|| self.session.next_session_after(&pane_id));
            if let Some(next_session_id) = next {
                self.activate_session_id(&next_session_id, cx);
            } else {
                self.session.clear_active_session();
                self.defer_connection_panel_snapshot_flush(cx);
                self.sync_ai_active_scope(cx);
            }
        }
        self.shell
            .set_status(format!("closed {}", short_id(&pane_id)));
        cx.notify();
        PaneCloseOutcome::Closed
    }

    pub(in crate::features) fn handle_window_minimize(
        &mut self,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        window.minimize_window();
    }

    pub(crate) fn handle_window_close_request(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace_count = self
            .desktop_controller
            .as_ref()
            .and_then(gpui::WeakEntity::upgrade)
            .map_or(1, |controller| controller.read(cx).workspace_count());
        if self.settings.summary().minimize_to_tray && workspace_count == 1 {
            if self.minimize_to_system_tray(window, cx) {
                return;
            }
            self.notify_operation(
                "tray-unavailable",
                nyaterm_ui::notification::NyaNotificationKind::Warning,
                nyaterm_i18n::t!("tray.unavailable").to_string(),
                cx,
            );
            // Only consume the close request when the platform can minimize.
            // Otherwise preserve the normal close guards and confirmations.
            if minimize_window_if_supported(window) {
                return;
            }
        }
        self.handle_window_close_request_with_count(self.session.catalog_len(), window, cx);
    }

    pub(crate) fn handle_window_close_request_with_count(
        &mut self,
        open_sessions: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.update.read(cx).system_install_busy() {
            self.notify_operation(
                "update-in-progress",
                nyaterm_ui::notification::NyaNotificationKind::Warning,
                nyaterm_i18n::t!("updater.waitForInstall").to_string(),
                cx,
            );
            return;
        }
        #[cfg(target_os = "linux")]
        self.cancel_update_password(cx);
        if self.settings.theme_designer().submitting {
            cx.emit(AppLifecycleEvent::ShutdownCancelled);
            return;
        }
        if self.settings.theme_designer().dirty() {
            self.begin_settings_draft(cx);
            self.open_settings_workspace_tab(cx);
            self.theme_designer_action(
                crate::features::settings::theme_designer::ThemeIntent::Quit(open_sessions),
                cx,
            );
            return;
        }
        if self.request_settings_quit_confirmation(open_sessions, window, cx) {
            return;
        }
        if self.settings.summary().confirm_on_close && open_sessions > 0 {
            // Reuse the close-all confirmation as the quit-with-sessions gate.
            // A title-bar close control can also produce the native window-close
            // callback, so retain the existing modal rather than stacking a
            // second confirmation for the same close request.
            if self.session.dialog_should_quit_after_close_all() {
                return;
            }
            self.session.dialog_request_quit_after_close_all();
            self.open_close_all_sessions_confirm(window, cx);
            self.shell.set_status(format!(
                "confirm close: {open_sessions} session(s) still open"
            ));
            cx.notify();
            return;
        }
        if self.has_unconfirmed_editor_changes(cx) {
            let targets = self
                .transfer
                .editor_documents()
                .iter()
                .map(|doc| crate::models::WorkspaceTabId::Editor(doc.id.clone()).layout_key())
                .chain(self.notes.all_editor_keys())
                .collect();
            self.request_workspace_tabs_close(targets, Some(open_sessions), cx);
            return;
        }
        // Persist workspace before exit when startup restore is enabled.
        if self.settings.summary().startup_mode.restores_last_session() {
            self.flush_open_tabs_now(cx);
        }
        if self.prepare_native_update_exit(cx) {
            cx.emit(AppLifecycleEvent::ShutdownRequested);
        }
    }

    pub(in crate::features) fn open_close_all_sessions_confirm(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session.catalog_len() == 0 {
            // Attempt-only state (#1622 R3): failed/pending connection tabs
            // hold no session data, so Close All clears them right away
            // without a confirmation dialog instead of doing nothing.
            let starts = self.session_start_close_targets(&None, None);
            if starts.is_empty() {
                self.shell.set_status("no sessions to close".to_string());
                cx.notify();
                return;
            }
            let count = starts.len();
            self.close_session_start_targets(starts, cx);
            self.shell
                .set_status(format!("closed {count} connection attempts"));
            cx.notify();
            return;
        }
        // Closing all sessions also closes visible connection-attempt tabs
        // through `close_all_sessions` once the user confirms (#1622).
        self.session.dialog_open_close_all_sessions_confirm();
        self.shell
            .set_status("close all sessions confirmation opened".to_string());
        let title_key = if self.session.dialog_should_quit_after_close_all() {
            "dialog.confirmClose"
        } else {
            "tabCtx.closeAll"
        };
        let description_key = if self.session.dialog_should_quit_after_close_all() {
            "dialog.confirmCloseDesc"
        } else {
            "tabCtx.closeAllConfirm"
        };
        let action_key = if self.session.dialog_should_quit_after_close_all() {
            "dialog.confirmCloseAction"
        } else {
            "tabCtx.closeAll"
        };
        self.open_confirm_dialog_with_cancel(
            (
                t!(title_key).to_string(),
                t!(description_key).to_string(),
                t!(action_key).to_string(),
                true,
                |app, window, cx| app.confirm_close_all_sessions(window, cx),
                |app, cx| app.cancel_close_all_sessions_confirm(cx),
            ),
            window,
            cx,
        );
        cx.notify();
    }

    pub(in crate::features) fn cancel_close_all_sessions_confirm(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if self.session.dialog_should_quit_after_close_all() {
            self.cancel_editor_exit_approval(cx);
            cx.emit(AppLifecycleEvent::ShutdownCancelled);
        }
        self.update
            .update(cx, |update, _| update.install_requested = false);
        self.session.dialog_cancel_close_all_sessions_confirm();
        self.shell
            .set_status("close all sessions cancelled".to_string());
        cx.notify();
    }

    pub(in crate::features) fn confirm_close_all_sessions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let quit_after = self.session.dialog_take_close_all_sessions_confirm();
        if quit_after {
            self.handle_window_close_request_with_count(0, window, cx);
            return true;
        }
        self.close_all_sessions(cx);
        cx.notify();
        true
    }

    /// Visible connection-attempt (start) strip tabs that a batch-close action
    /// should remove through the existing single-close path (#1622). Entries
    /// carry their request id and whether they are failed (`error`) rather
    /// than pending. When `after_anchor` is set, only start tabs positioned to
    /// the right of that workspace tab in the same strip are returned.
    fn session_start_close_targets(
        &self,
        group: &Option<String>,
        after_anchor: Option<&str>,
    ) -> Vec<(String, bool)> {
        let strip = self.session_strip_tabs(group);
        let start_index = match after_anchor {
            None => 0,
            Some(anchor) => match strip.iter().position(|tab| {
                matches!(&tab.id, SessionStripTabId::Workspace(id) if id.layout_key() == anchor)
            }) {
                Some(index) => index + 1,
                None => return Vec::new(),
            },
        };
        strip[start_index..]
            .iter()
            .filter_map(|tab| {
                tab.id
                    .is_start()
                    .then(|| tab.request_id.clone())
                    .flatten()
                    .map(|request_id| (request_id, tab.error.is_some()))
            })
            .collect()
    }

    fn close_session_start_targets(
        &mut self,
        targets: Vec<(String, bool)>,
        cx: &mut Context<Self>,
    ) {
        for (request_id, failed) in targets {
            if failed {
                self.close_failed_session_start(request_id, cx);
            } else {
                self.close_pending_session_start(request_id, cx);
            }
        }
    }

    pub(in crate::features) fn close_all_sessions(&mut self, cx: &mut Context<Self>) {
        let starts = self.session_start_close_targets(&None, None);
        self.close_session_start_targets(starts, cx);
        self.request_workspace_tabs_close(self.workspace_tab_ids(), None, cx);
    }

    /// Whether any "interrupted" state exists: visible failed attempt tabs or
    /// disconnected real sessions (#1622 B2 enablement). Still-connecting
    /// (pending) attempts are not interrupted and must not enable the entry.
    pub(in crate::features) fn has_interrupted_sessions(&self) -> bool {
        self.session_start_close_targets(&None, None)
            .iter()
            .any(|(_, failed)| *failed)
            || self
                .session
                .ordered_sessions()
                .iter()
                .any(|session| self.interrupted_target_visible(&session.id))
            || self
                .remote_desktop
                .interrupted_session_ids()
                .iter()
                .any(|id| self.interrupted_target_visible(id))
    }

    /// The single visibility-aware interrupted-target predicate (#1622 P2
    /// hidden target set): the session still exists (transport metadata or a
    /// remote-desktop session), its tab is not hidden — a referenced session
    /// hidden by an earlier batch close was already a successful user-visible
    /// close and must not re-enable the entry or be counted again — and it is
    /// still interrupted: metadata `disconnected` or an RDP/VNC
    /// Failed/Disconnected view state, the same OR the close paths use.
    fn interrupted_target_visible(&self, session_id: &str) -> bool {
        let reconnect_pending = self.session.start_reconnect_is_pending(session_id)
            || self.remote_desktop.start_is_pending(session_id);
        (self.session.metadata(session_id).is_some() || self.remote_desktop.is_session(session_id))
            && !self.shell.session_tab_is_hidden(session_id)
            && !reconnect_pending
            && (self.session.is_disconnected(session_id)
                || self.remote_desktop.is_interrupted_view(session_id))
    }

    /// Whether this pane session is currently an interrupted close target:
    /// it still exists (not closed or dropped while a dialog was open), its
    /// tab is not hidden by an earlier batch close, and it is still
    /// disconnected — metadata `disconnected` or an RDP/VNC
    /// Failed/Disconnected view state, the same OR the close paths use
    /// (#1622 P1 stale-confirm guard, #1622 P3 remote view states,
    /// #1622 P2 hidden target set).
    fn interrupted_pane_still_open(&self, session_id: &str) -> bool {
        self.interrupted_target_visible(session_id)
    }

    /// Close interrupted panes one leaf at a time (#1622 P1): a disconnected
    /// pane that shares a tab with connected siblings must not drag those
    /// siblings (or the tab) down with it, so multi-pane tabs go through the
    /// pane-granular `close_tab_pane` re-root path instead of the whole-tree
    /// `close_session` tab close. Locked tab trees are skipped rather than
    /// closed and reported back, so the caller can state what actually
    /// happened instead of promising a full close (#1622 P3 locked tabs).
    /// Outcomes are never assumed: both primitives report a `PaneCloseOutcome`
    /// and the tmux branch only submits the remote close, so each target is
    /// re-checked after the attempt and bucketed by what really happened
    /// (#1622 P2 close-result accounting).
    fn close_interrupted_panes(
        &mut self,
        pane_ids: Vec<String>,
        cx: &mut Context<Self>,
    ) -> InterruptedCloseReport {
        let mut report = InterruptedCloseReport::default();
        for pane_id in pane_ids {
            if !self.interrupted_pane_still_open(&pane_id) {
                continue;
            }
            let tab_root = self.tab_root_for_session(&pane_id);
            if self.tab_tree_is_locked(&tab_root) {
                // Parity with the single-tab close: locked tabs stay open; the
                // batch neither excludes them from the count nor silently
                // reports success past them. Count per tab (dedup by tab root)
                // so the "locked tab(s)" unit matches.
                if !report.locked_tab_roots.contains(&tab_root) {
                    report.locked_tab_roots.push(tab_root);
                }
                continue;
            }
            // A projected tmux pane must go through `close_tab_pane` even for
            // single-leaf tabs: that is the only primitive that submits the
            // remote pane close (`Submitted`) instead of tearing local state
            // down under a still-live remote pane (#1622 P2).
            let outcome = if self.tmux.pane_for_session(&pane_id).is_some() {
                self.close_tab_pane(&tab_root, &pane_id, cx)
            } else if self.tab_tree_session_ids(&tab_root).len() <= 1 {
                self.close_session(pane_id.clone(), cx)
            } else {
                self.close_tab_pane(&tab_root, &pane_id, cx)
            };
            let gone = self.interrupted_close_target_gone(&pane_id);
            match outcome {
                // A locked tree refuses the close outright: skip and keep it
                // visible in the status, counted per tab root.
                PaneCloseOutcome::Blocked => {
                    if !report.locked_tab_roots.contains(&tab_root) {
                        report.locked_tab_roots.push(tab_root);
                    }
                }
                // tmux pane close was submitted to the remote; the local
                // projection may still be present until the confirmed layout
                // event. Never account a pending target as closed.
                PaneCloseOutcome::Submitted if !gone => report.submitted += 1,
                PaneCloseOutcome::Submitted => report.closed += 1,
                // The primitive reported an error. If the target is somehow
                // gone anyway, count it closed but keep the error visible in
                // the batch status; otherwise it failed and stays open.
                PaneCloseOutcome::Failed if gone => {
                    report.closed += 1;
                    report.reported_error = true;
                }
                PaneCloseOutcome::Failed => report.failed += 1,
                // A referenced session is only hidden, never destroyed: the
                // interrupted tab left the strip (the user-visible close
                // succeeded) while the session survives for its editor/file
                // references. Count it closed — the existence re-check would
                // otherwise misread retention as failure (#1622 P2).
                PaneCloseOutcome::Hidden => report.closed += 1,
                // The primitive claims success; trust it only when the target
                // is actually gone, else the pane is still open: failed.
                PaneCloseOutcome::Closed if gone => report.closed += 1,
                PaneCloseOutcome::Closed => report.failed += 1,
            }
        }
        self.reconcile_terminal_windows();
        self.persist_open_tabs();
        cx.notify();
        report
    }

    /// True when a batch-close target no longer exists anywhere: neither as a
    /// transport session nor as a remote-desktop view (its pane tree is gone
    /// with it). This — not the primitives' `()` return — is the success
    /// signal for close accounting (#1622 P2).
    fn interrupted_close_target_gone(&self, session_id: &str) -> bool {
        !self.session.has_session(session_id) && !self.remote_desktop.is_session(session_id)
    }

    /// Unified entry closing every interrupted session: failed connection-attempt
    /// tabs close right away (they hold no state), while disconnected real
    /// sessions keep scrollback/unsent input and are gated behind a
    /// confirmation dialog showing their count (#1622 B2). Pending
    /// (still-connecting) attempt tabs are deliberately left untouched here;
    /// Close All / Close All Inactive / Close Right still cover them.
    pub(in crate::features) fn close_all_interrupted_sessions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Only failed attempt tabs are "interrupted"; pending (still-connecting)
        // tabs are deliberately left open by this entry (#1622 B2 refinement).
        let starts: Vec<(String, bool)> = self
            .session_start_close_targets(&None, None)
            .into_iter()
            .filter(|(_, failed)| *failed)
            .collect();
        // Disconnected real sessions and interrupted RDP/VNC views are
        // collected through the one visibility-aware target predicate, so a
        // referenced session hidden by an earlier batch close is neither
        // counted again nor keeps the dialog reachable (#1622 P2 hidden target
        // set).
        let mut disconnected: Vec<String> = self
            .session
            .ordered_sessions()
            .iter()
            .filter(|session| self.interrupted_target_visible(&session.id))
            .map(|session| session.id.clone())
            .collect();
        // RDP/VNC panes whose helper failed or dropped are interrupted even
        // when no metadata `disconnected` flag was set (#1622 P3), so they are
        // counted and closed alongside the metadata-disconnected panes.
        for id in self.remote_desktop.interrupted_session_ids() {
            if !disconnected.contains(&id) && self.interrupted_target_visible(&id) {
                disconnected.push(id);
            }
        }
        if starts.is_empty() && disconnected.is_empty() {
            self.shell
                .set_status("no interrupted sessions to close".to_string());
            cx.notify();
            return;
        }
        self.close_session_start_targets(starts, cx);
        if disconnected.is_empty() {
            self.shell
                .set_status("closed all interrupted connections".to_string());
            cx.notify();
            return;
        }
        let sessions = disconnected.clone();
        self.open_confirm_dialog_with_cancel(
            (
                t!("tabCtx.closeAllInterrupted").to_string(),
                t!(
                    "dialog.confirmCloseInterrupted",
                    sessions = disconnected.len()
                )
                .to_string(),
                t!("tabCtx.closeAllInterrupted").to_string(),
                true,
                move |app, _window, cx| {
                    // Re-check the captured targets against the current state:
                    // a session that reconnected or was closed while the
                    // dialog stayed open must not be closed blind (#1622 P1).
                    let still: Vec<String> = sessions
                        .iter()
                        .filter(|id| app.interrupted_pane_still_open(id))
                        .cloned()
                        .collect();
                    if still.is_empty() {
                        app.shell
                            .set_status("no interrupted sessions to close".to_string());
                        cx.notify();
                        return true;
                    }
                    let report = app.close_interrupted_panes(still, cx);
                    // Only ever overwrite the primitives' statuses with a
                    // breakdown of what actually happened; an all-clear is
                    // reserved for a batch where every target really closed
                    // (#1622 P2).
                    if let Some(status) = report.status_text() {
                        app.shell.set_status(status);
                    }
                    cx.notify();
                    true
                },
                |app, cx| {
                    app.shell
                        .set_status("close interrupted sessions cancelled".to_string());
                    cx.notify();
                },
            ),
            window,
            cx,
        );
        cx.notify();
    }

    pub(in crate::features) fn close_inactive_sessions(
        &mut self,
        keep_session_id: String,
        cx: &mut Context<Self>,
    ) {
        // "Close All Inactive Sessions" operates on the anchored tab's terminal
        // group: the menu enablement and the start-tab entry are both scoped to
        // that group, so the official-tab close must follow the same scope
        // instead of taking other groups' tabs and attempts down with it
        // (#1622 P2). A group-less anchor (no window tree) keeps the legacy
        // whole-workspace fallback, matching `close_sessions_to_right`.
        let group = self.shell.terminal_group_for_tab(&keep_session_id);
        let tabs = group
            .as_deref()
            .and_then(|group| self.shell.terminal_group_tabs(group))
            .map(|(tabs, _)| tabs)
            .unwrap_or_else(|| self.workspace_tab_ids());
        let starts = self.session_start_close_targets(&group, None);
        self.close_session_start_targets(starts, cx);
        let targets = tabs
            .into_iter()
            .filter(|key| key != &keep_session_id)
            .collect();
        self.activate_workspace_tab(&keep_session_id, cx);
        self.request_workspace_tabs_close(targets, None, cx);
    }

    pub(in crate::features) fn close_sessions_to_right(
        &mut self,
        anchor_session_id: String,
        cx: &mut Context<Self>,
    ) {
        let group = self.shell.terminal_group_for_tab(&anchor_session_id);
        let tabs = group
            .as_deref()
            .and_then(|group| self.shell.terminal_group_tabs(group))
            .map(|(tabs, _)| tabs)
            .unwrap_or_else(|| self.workspace_tab_ids());
        // Resolve the anchor before touching anything: a stale anchor must not
        // close connection-attempt tabs either (#1622 R2).
        let Some(index) = tabs.iter().position(|key| key == &anchor_session_id) else {
            return;
        };
        let starts = self.session_start_close_targets(&group, Some(&anchor_session_id));
        self.close_session_start_targets(starts, cx);
        self.request_workspace_tabs_close(tabs.into_iter().skip(index + 1).collect(), None, cx);
    }

    pub(in crate::features) fn navigate_terminal_command(
        &mut self,
        action: nyaterm_terminal::command_navigation::CommandNavigationAction,
        cx: &mut Context<Self>,
    ) {
        if let Some(session_id) = self.session.active_id_owned() {
            self.terminal.view.frame_pipeline.navigate_command(
                session_id.clone(),
                action,
                self.terminal_display_offset_for_session(Some(&session_id)),
                self.terminal
                    .view
                    .views
                    .get(&session_id)
                    .map_or_else(Default::default, |view| view.history_state()),
            );
            self.terminal.view.frame_pipeline.arm_event_wakes();
        }
        cx.notify();
    }

    pub(in crate::features) fn clear_terminal(&mut self, cx: &mut Context<Self>) {
        self.clear_terminal_selection(cx);
        self.terminal.menus.actions_open = false;
        if let Some(session_id) = self.session.active_id() {
            self.terminal
                .view
                .frame_pipeline
                .clear_session_except_input(session_id.to_string());
            self.terminal.view.frame_pipeline.arm_event_wakes();
            self.shell
                .set_status("terminal clear requested".to_string());
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui::{AppContext as _, EmptyView, TestAppContext, WindowOptions};
    use nyaterm_core::test_support::TestTempDir;

    use crate::features::AppLifecycleEvent;
    use crate::features::shell::tray::model::TrayAction;
    use crate::features::test_support::app_with_visible_local_session;

    #[derive(Clone, Copy)]
    enum CloseRequest {
        Window,
        ExplicitQuit,
        TrayHide,
    }

    fn close_request_outcome(
        workspace_count: usize,
        minimize_to_tray: bool,
        confirm_on_close: bool,
        minimizable: bool,
        request: CloseRequest,
    ) -> (usize, bool) {
        let root = TestTempDir::new("nyaterm-close-to-tray");
        let controller_root = TestTempDir::new("nyaterm-close-workspaces");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "session");
        app.update(&mut cx, |app, cx| {
            let mut summary = app.settings.summary().clone();
            summary.minimize_to_tray = minimize_to_tray;
            summary.confirm_on_close = confirm_on_close;
            summary.startup_mode = nyaterm_core::models::startup::StartupMode::None;
            app.settings.replace_summary(summary);
            app.sync_component_theme(cx);
        });

        let runtime = nyaterm_core::AppRuntime::from_parts_for_test(
            nyaterm_core::RuntimeMode::Portable,
            controller_root.path().into(),
            controller_root.join("config"),
            controller_root.join("logs"),
            controller_root.join("cache"),
            None,
        );
        let startup = crate::app_shell::AppShellStartup::prepare(&runtime);
        let controller =
            cx.new(|cx| crate::app_shell::DesktopController::new(runtime, startup, cx));
        controller.update(&mut cx, |controller, cx| {
            for _ in 0..workspace_count {
                controller
                    .open_workspace(nyaterm_core::OpenWorkspaceRequest::default(), cx)
                    .unwrap();
            }
        });
        if workspace_count > 0 {
            app.update(&mut cx, |app, _| {
                app.desktop_controller = Some(controller.downgrade())
            });
        }

        let shutdown_requests = Rc::new(Cell::new(0));
        let observed = Rc::clone(&shutdown_requests);
        let _subscription = cx.update(|cx| {
            cx.subscribe(&app, move |_, event, _| {
                if matches!(event, AppLifecycleEvent::ShutdownRequested) {
                    observed.set(observed.get() + 1);
                }
            })
        });

        let window = cx.update(|cx| {
            cx.open_window_sync(
                WindowOptions {
                    is_minimizable: minimizable,
                    ..Default::default()
                },
                |window, cx| {
                    let content = cx.new(|_| EmptyView);
                    cx.new(|cx| nyaterm_ui::nya_root(content, window, cx))
                },
            )
            .unwrap()
        });
        cx.update_window(window.into(), |_, window, cx| {
            app.update(cx, |app, cx| match request {
                CloseRequest::Window => app.handle_window_close_request(window, cx),
                CloseRequest::ExplicitQuit => {
                    app.handle_window_close_request_with_count(0, window, cx)
                }
                CloseRequest::TrayHide => {
                    app.handle_tray_action(TrayAction::Hide, false, window, cx)
                }
            });
        })
        .unwrap();
        cx.run_until_parked();
        let confirming = cx.read(|cx| app.read(cx).session.dialog_should_quit_after_close_all());
        (shutdown_requests.get(), confirming)
    }

    #[test]
    fn last_workspace_close_keeps_running_when_minimize_fallback_is_supported() {
        for count in [0, 1] {
            assert_eq!(
                close_request_outcome(count, true, true, true, CloseRequest::Window),
                (0, false)
            );
        }
    }

    #[test]
    fn last_workspace_close_shuts_down_when_tray_and_minimize_are_unavailable() {
        for count in [0, 1] {
            assert_eq!(
                close_request_outcome(count, true, false, false, CloseRequest::Window),
                (1, false)
            );
        }
    }

    #[test]
    fn unsupported_minimize_fallback_preserves_session_close_confirmation() {
        for count in [0, 1] {
            assert_eq!(
                close_request_outcome(count, true, true, false, CloseRequest::Window),
                (0, true)
            );
        }
    }

    #[test]
    fn unavailable_tray_hide_does_not_request_shutdown_or_close_confirmation() {
        assert_eq!(
            close_request_outcome(1, true, true, false, CloseRequest::TrayHide),
            (0, false)
        );
    }

    #[test]
    fn close_request_shuts_down_when_minimize_to_tray_is_disabled() {
        assert_eq!(
            close_request_outcome(1, false, false, true, CloseRequest::Window),
            (1, false)
        );
    }

    #[test]
    fn close_request_preserves_session_confirmation_when_minimize_to_tray_is_disabled() {
        assert_eq!(
            close_request_outcome(1, false, true, true, CloseRequest::Window),
            (0, true)
        );
    }

    #[test]
    fn multiple_workspaces_close_normally_even_when_minimize_to_tray_is_enabled() {
        for count in [2, 3] {
            assert_eq!(
                close_request_outcome(count, true, false, true, CloseRequest::Window),
                (1, false)
            );
            assert_eq!(
                close_request_outcome(count, true, true, true, CloseRequest::Window),
                (0, true)
            );
        }
    }

    #[test]
    fn explicit_quit_bypasses_minimize_to_tray() {
        for count in [1, 2] {
            assert_eq!(
                close_request_outcome(count, true, true, true, CloseRequest::ExplicitQuit),
                (1, false)
            );
        }
    }

    #[test]
    fn interrupted_close_report_status_text_reflects_actual_results() {
        use super::InterruptedCloseReport;

        // All-clear only when every target verified closed (#1622 P2).
        let all_closed = InterruptedCloseReport {
            closed: 2,
            ..Default::default()
        };
        assert_eq!(
            all_closed.status_text().as_deref(),
            Some("closed all interrupted sessions")
        );

        // A tmux submission whose layout event has not landed is pending,
        // never counted as closed.
        let pending = InterruptedCloseReport {
            closed: 1,
            submitted: 1,
            ..Default::default()
        };
        assert_eq!(
            pending.status_text().as_deref(),
            Some("closed 1 interrupted session(s); 1 close(s) pending")
        );
        let only_pending = InterruptedCloseReport {
            submitted: 1,
            ..Default::default()
        };
        assert_eq!(
            only_pending.status_text().as_deref(),
            Some("1 close(s) pending")
        );

        // Failures and locked tabs keep their own counts in the message.
        let failed = InterruptedCloseReport {
            closed: 1,
            failed: 1,
            ..Default::default()
        };
        assert_eq!(
            failed.status_text().as_deref(),
            Some("closed 1 interrupted session(s); 1 failed to close")
        );
        let locked = InterruptedCloseReport {
            closed: 1,
            locked_tab_roots: vec!["tab".to_string()],
            ..Default::default()
        };
        assert_eq!(
            locked.status_text().as_deref(),
            Some("closed 1 interrupted session(s); 1 locked tab(s) left open")
        );

        // Nothing closed while the primitive surfaced `close failed: …`:
        // no batch status is emitted so the error stays visible. Same when a
        // target ended up gone but was reported as an error on the way out.
        let all_failed = InterruptedCloseReport {
            failed: 1,
            ..Default::default()
        };
        assert_eq!(all_failed.status_text(), None);
        let gone_with_error = InterruptedCloseReport {
            closed: 1,
            reported_error: true,
            ..Default::default()
        };
        assert_eq!(gone_with_error.status_text(), None);
    }
}
