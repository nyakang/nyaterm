use gpui::{AppContext as _, Context, Task};
use nyaterm_core::{
    AiSettings, AppSettingsSummary, KeywordHighlightConfig, TranslationSettings,
    WorkspaceRestoreState, WorkspaceSessionState, WorkspaceUiState,
};
use nyaterm_store::{
    StoreDomain, StoreEvent, StoreRequest, StoreSubmitError, StoreTask, store_request,
};

use super::NyaTermApp;
use crate::features::settings::SettingsPersistenceDomain;

struct ShutdownPersistenceSnapshot {
    settings: AppSettingsSummary,
    settings_domains: Vec<SettingsPersistenceDomain>,
    keyword_highlights: Option<KeywordHighlightConfig>,
    ai_settings: Option<AiSettings>,
    translation_settings: Option<TranslationSettings>,
    workspace: Option<WorkspaceCloseSnapshot>,
}

pub(crate) struct WorkspaceCloseSnapshot {
    pub(crate) workspace_id: nyaterm_core::WorkspaceId,
    sessions: Option<WorkspaceSessionState>,
    ui: WorkspaceUiState,
}

impl WorkspaceCloseSnapshot {
    pub(crate) fn apply_to(self, workspace: &mut WorkspaceRestoreState) {
        workspace.revision = workspace.revision.saturating_add(1);
        if let Some(mut sessions) = self.sessions {
            sessions.extra = std::mem::take(&mut workspace.sessions.extra);
            workspace.sessions = sessions;
        }
        let mut ui = self.ui;
        ui.preserve_unknown_from(&workspace.ui);
        workspace.ui = ui;
    }
}

impl NyaTermApp {
    pub(crate) fn capture_workspace_ui_state(&self) -> WorkspaceUiState {
        let mut ui = self.capture_live_workspace_ui_state();
        ui.layout_profiles = self.capture_workspace_layout_profiles();
        let saved_panels = self
            .shell
            .layout
            .focus_base
            .as_ref()
            .map(|profile| profile.panels.clone())
            .or_else(|| {
                ui.layout_profiles
                    .as_ref()
                    .filter(|profiles| profiles.is_supported())
                    .map(|profiles| profiles.profile(&profiles.effective_mode()).panels.clone())
            });
        if let Some(panels) = saved_panels {
            panels.apply_to_ui(&mut ui);
        }
        ui
    }

    /// Raw panel state for the layout owner to capture before changing a preset.
    pub(in crate::features) fn capture_live_workspace_ui_state(&self) -> WorkspaceUiState {
        let bottom_panel_mode = match self.shell.bottom_panel_mode() {
            crate::models::BottomPanelMode::QuickCommands => "quick_commands",
            crate::models::BottomPanelMode::CommandSend => "command_send",
            crate::models::BottomPanelMode::Hidden => "hidden",
        };
        WorkspaceUiState {
            left_panel_width: self.shell.left_panel_width().round().clamp(160., 720.) as u32,
            right_panel_width: self.shell.right_panel_width().round().clamp(200., 720.) as u32,
            bottom_panel_height: self.shell.quick_commands_height().round().clamp(36., 520.) as u32,
            transfer_panel_height: self.transfer.panel_height().round().clamp(60., 600.) as u32,
            serial_send_panel_height: self.shell.command_send_height().round() as u32,
            bottom_panel_mode: bottom_panel_mode.to_string(),
            quick_commands_visible: Some(self.quick_commands_is_visible()),
            active_left_panel: self
                .shell
                .active_left_panel()
                .map(|item| item.persistence_id().to_string()),
            active_right_panel: self
                .shell
                .active_right_panel()
                .map(|item| item.persistence_id().to_string()),
            left_panel_collapsed: self.shell.left_panel_collapsed(),
            right_panel_collapsed: self.shell.right_panel_collapsed(),
            panel_multi_open: self.shell.panel_multi_open(),
            panel_open_mode: self.shell.panel_open_mode().as_setting().to_string(),
            left_open_panels: self.shell.left_open_panels().to_vec(),
            right_open_panels: self.shell.right_open_panels().to_vec(),
            panel_stack_sizes: self
                .shell
                .panel_stack_sizes()
                .iter()
                .filter_map(|(key, value)| {
                    let scaled = (*value * 1000.).round();
                    (scaled.is_finite() && scaled > 0.).then(|| (key.clone(), scaled as u32))
                })
                .collect(),
            current_page: self.shell.selected_nav().persistence_id().to_string(),
            stats_view_mode: self.remote_ops.stats_view_mode().clone(),
            asset_view_mode: match self.start_workspace.view_mode() {
                nyaterm_core::AssetViewMode::List => {
                    nyaterm_core::models::workspace_layout::AssetWorkspaceViewMode::List
                }
                nyaterm_core::AssetViewMode::Cards => {
                    nyaterm_core::models::workspace_layout::AssetWorkspaceViewMode::Cards
                }
            },
            layout_profiles: None,
            extra: Default::default(),
        }
    }

    pub(crate) fn capture_workspace_close_snapshot(&mut self) -> WorkspaceCloseSnapshot {
        let settings = self.settings.summary().clone();
        let sessions = if settings.startup_mode.restores_last_session() {
            let open_tabs = self.serialize_open_tabs();
            let ordered = self.owned_tab_session_ids();
            let terminal_window_layout = settings
                .startup_restore_window_layout
                .then(|| self.shell.serialize_terminal_window_layout(&ordered))
                .flatten();
            let workspace_pane_layout = if settings.startup_restore_window_layout {
                self.sync_workspace_split_from_active_tab();
                let ordered = self
                    .session
                    .ordered_sessions()
                    .into_iter()
                    .map(|session| session.id)
                    .collect::<Vec<_>>();
                self.shell
                    .workspace_split()
                    .as_ref()
                    .filter(|root| root.is_split())
                    .and_then(|root| root.serialize_layout(&ordered))
                    .or_else(|| {
                        self.shell
                            .workspace_pane_roots()
                            .values()
                            .find(|root| root.is_split())
                            .and_then(|root| root.serialize_layout(&ordered))
                    })
            } else {
                None
            };
            Some(WorkspaceSessionState {
                open_tabs,
                terminal_window_layout,
                workspace_pane_layout,
                extra: Default::default(),
            })
        } else {
            None
        };
        WorkspaceCloseSnapshot {
            workspace_id: self.workspace_id,
            sessions,
            ui: self.capture_workspace_ui_state(),
        }
    }

    pub(crate) fn report_close_save_failed(&mut self, error: String, cx: &mut Context<Self>) {
        let message = format!("Could not save before closing: {error}");
        self.settings.update_store_status(message.clone(), false);
        self.shell.set_status(message);
        cx.notify();
    }

    pub(crate) fn shutdown_workspace_sessions(&mut self) {
        for session in self.session.ordered_sessions() {
            let _ = self.session.manager().close(&session.id);
        }
    }

    pub(crate) fn shutdown_blocking_jobs(&mut self, cx: &mut Context<Self>) -> Task<()> {
        self.close_note_hosts_for_shutdown(cx);
        // Webviews own processes; they must go before the window does, or a
        // browser would outlive the application it was opened from.
        self.shutdown_browser_tabs();
        let networktools_worker = self.networktools.take_shutdown();
        let diagnostic_cleanup = self.networktools.take_cleanup();
        self.stop_mcp_background_operations(cx);
        let mcp_shutdown = self
            .mcp
            .capabilities
            .terminal_executions
            .take_background_shutdown();
        self.plugins.shutdown(cx);
        self.ai.invalidate_provider_jobs();
        self.ai.cancel_all_chats_and_agents();
        let agent_worker = self.ai.shutdown_agent_management_worker();
        self.transfer.path_completion_mut().reset();
        for workspace in self.file_manager.all_workspaces() {
            workspace.update(cx, |workspace, _| {
                workspace.left.completion.reset();
                workspace.right.completion.reset();
            });
        }
        let stop_jobs = self.blocking_jobs.begin_shutdown();
        let stop_transfers = self.transfer.begin_bulk_shutdown();
        let ssh_connections = self.session.ssh_connection_pool();
        self.remote_desktop.routes.clear();
        self.shutdown_remote_desktop_workers();
        let spice_shutdown = self.remote_desktop.take_spice_shutdown();
        self.android.shutdown();
        #[cfg(windows)]
        let native_hosts = self.remote_desktop.take_native_hosts_for_shutdown();
        let session_shutdown = self.session.take_shutdown();
        let frame_worker = self.terminal.take_frame_shutdown();
        let recording_shutdown = self.recording.take_shutdown();
        let stop_editor_watchers = self.transfer.begin_external_editor_shutdown();
        cx.spawn(async move |_, cx| {
            #[cfg(windows)]
            {
                let mut hosts = native_hosts;
                for host in &mut hosts {
                    host.request_shutdown();
                }
                loop {
                    for host in &mut hosts {
                        if let Some(operation) = host.take_operation() {
                            host.commit(operation.run());
                        }
                    }
                    hosts.retain(|host| !host.is_closed());
                    let retained = nyaterm_windows_rdp::maintain_retired(std::time::Instant::now());
                    if retained != 0 {
                        tracing::warn!(
                            count = retained,
                            "retained native RDP resources at shutdown deadline"
                        );
                    }
                    if hosts.is_empty() && nyaterm_windows_rdp::retired_count() == 0 {
                        break;
                    }
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(100))
                        .await;
                }
            }
            cx.background_spawn(async move {
                stop_editor_watchers.await;
                if let Some(cleanup) = diagnostic_cleanup {
                    cleanup.drain().await;
                }
                if let Some(worker) = networktools_worker {
                    let _ = worker.join();
                }
                session_shutdown();
                if let Some(shutdown) = frame_worker {
                    shutdown();
                }
                if let Some(shutdown) = recording_shutdown {
                    for error in shutdown() {
                        tracing::warn!(%error, "recording shutdown failed");
                    }
                }
                if let Some(worker) = agent_worker {
                    let _ = worker.join();
                }
                mcp_shutdown();
                stop_jobs();
                spice_shutdown();
                stop_transfers();
                ssh_connections.finish_disconnects();
            })
            .await;
        })
    }

    pub(crate) fn report_shutdown_retry_required(&mut self, cx: &mut Context<Self>) {
        let message =
            "storage is available again; retry the failed save, then close NyaTerm".to_string();
        self.settings.update_store_status(message.clone(), false);
        self.shell.set_status(message);
        cx.notify();
    }

    pub(in crate::features) fn submit_store_request<R>(
        &mut self,
        generation: u64,
        request: R,
        apply: impl FnOnce(&mut Self, StoreEvent<R::Response>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> bool
    where
        R: StoreRequest,
    {
        match self.store_ui.try_submit(generation, request) {
            Ok(task) => {
                cx.spawn(async move |this, cx| {
                    let event = task.await;
                    let _ = this.update(cx, |this, cx| {
                        let shared_domain = event
                            .outcome
                            .is_ok()
                            .then(|| {
                                crate::app_shell::SharedStateDomain::from_store_domain(event.domain)
                            })
                            .flatten();
                        apply(this, event, cx);
                        // Every async reply lands here, after the whole handler body
                        // has run. Handlers that mutate list state *after* swapping
                        // the catalog therefore still flush fresh state, which a
                        // flush inside `apply_loaded_sessions` could not promise.
                        this.flush_connection_panel_snapshot(cx);
                        this.flush_transfer_panel_snapshot(cx);
                        // A proxy entry, a connection's network settings or a vault
                        // password may just have changed in local state. Re-resolve
                        // open browser tabs against it: the fingerprint makes this a
                        // no-op for unrelated replies, and an unchanged route is
                        // never restarted. This runs before the deferred shared
                        // refresh, so the tab does not keep a stale relay meanwhile.
                        this.refresh_browser_proxy_tabs(cx);
                        if let Some(domain) = shared_domain {
                            this.request_shared_state_refresh(domain, cx);
                        }
                    });
                })
                .detach();
                true
            }
            Err(error) => {
                let message = format!("storage request was not queued: {error}");
                self.settings.update_store_status(message.clone(), false);
                self.shell.set_status(message);
                cx.notify();
                false
            }
        }
    }

    pub(crate) fn request_shared_state_refresh(
        &self,
        domain: crate::app_shell::SharedStateDomain,
        cx: &mut Context<Self>,
    ) {
        if let Some(controller) = self.desktop_controller.clone() {
            cx.defer(move |cx| {
                let _ = controller.update(cx, |controller, cx| {
                    controller.request_shared_state_refresh(domain, cx)
                });
            });
        }
    }

    pub(crate) fn replace_shared_snapshot(
        &self,
        snapshot: nyaterm_store::BootstrapSnapshot,
        domain: crate::app_shell::SharedStateDomain,
        cx: &mut Context<Self>,
    ) {
        if let Some(controller) = self.desktop_controller.clone() {
            let registration = self
                .cloud_sync
                .operations
                .followup("cloud-sync-shared-refresh");
            cx.defer(move |cx| {
                let _ = controller.update(cx, |controller, cx| {
                    controller.replace_shared_snapshot(snapshot, domain, cx)
                });
                drop(registration);
            });
        }
    }

    pub(in crate::features) fn store_blocking_client(&self) -> nyaterm_store::StoreBlockingClient {
        self.store_blocking.clone()
    }

    pub(crate) fn submit_shutdown_persistence(
        &mut self,
        preserve_workspace: bool,
    ) -> Result<StoreTask<()>, StoreSubmitError> {
        // A UI-layout change still inside its debounce window has no dirty settings
        // domain yet, so fold it in here or quitting inside that window loses it.
        // The session half below is re-serialized unconditionally and needs no
        // equivalent.
        if self.shell.take_ui_layout_persist_pending() {
            self.settings
                .mark_persistence_dirty(SettingsPersistenceDomain::UiLayout);
        }
        // A window may close while the import worker or its refresh is pending.
        // Its pre-import layout must not overwrite the committed backup.
        let layout_restore_pending = self
            .cloud_sync
            .operations
            .replacement_gate()
            .backup_layout_pending();
        let mut settings_domains = self.settings.dirty_persistence_domains();
        if layout_restore_pending {
            settings_domains.retain(|domain| *domain != SettingsPersistenceDomain::UiLayout);
        }
        let settings = self.settings.summary().clone();
        let keyword_highlights = self
            .settings
            .keyword_persistence_dirty()
            .then(|| self.settings.keyword_config().clone());
        let ai_settings = self
            .ai
            .settings_persistence_is_dirty()
            .then(|| self.ai.pending_settings());
        let translation_settings = self
            .translation
            .settings_persistence_is_dirty()
            .then(|| self.translation.pending_settings());
        let workspace = (preserve_workspace && !layout_restore_pending)
            .then(|| self.capture_workspace_close_snapshot());
        let snapshot = ShutdownPersistenceSnapshot {
            settings,
            settings_domains,
            keyword_highlights,
            ai_settings,
            translation_settings,
            workspace,
        };
        self.store_ui.try_submit_shutdown(
            u64::MAX - 1,
            store_request(StoreDomain::Shutdown, move |store| {
                for domain in snapshot.settings_domains {
                    match domain {
                        SettingsPersistenceDomain::Diagnostics => {
                            store.save_diagnostics_settings(&snapshot.settings)?;
                        }
                        SettingsPersistenceDomain::General => {
                            store.save_general_settings(&snapshot.settings)?;
                        }
                        SettingsPersistenceDomain::Interaction => {
                            store.save_interaction_settings(&snapshot.settings)?;
                        }
                        SettingsPersistenceDomain::ScreenLock => {
                            store.save_screen_lock_settings(&snapshot.settings)?;
                        }
                        SettingsPersistenceDomain::HostKey => {
                            store.save_host_key_policy(&snapshot.settings.host_key_policy)?;
                        }
                        SettingsPersistenceDomain::Recording => {
                            store.save_recording_settings(&snapshot.settings)?;
                        }
                        SettingsPersistenceDomain::Transfer => {
                            store.save_transfer_settings(&snapshot.settings)?;
                        }
                        SettingsPersistenceDomain::Terminal => {
                            store.save_terminal_settings(&snapshot.settings)?;
                        }
                        SettingsPersistenceDomain::QuickCommands => {
                            store.save_quick_command_ui_settings(&snapshot.settings)?;
                        }
                        SettingsPersistenceDomain::Appearance => {
                            store.save_appearance_settings(&snapshot.settings)?;
                        }
                        SettingsPersistenceDomain::UiLayout => {
                            store.save_workspace_layout_settings(&snapshot.settings)?;
                        }
                        SettingsPersistenceDomain::HeaderStatus => {
                            store.save_header_status_settings(&snapshot.settings)?;
                        }
                        SettingsPersistenceDomain::Keybindings => {
                            store.save_keybindings(&snapshot.settings.keybindings)?;
                        }
                        SettingsPersistenceDomain::FileExplorer => {
                            store.save_file_explorer_favorite_dirs(&snapshot.settings)?;
                        }
                    }
                }
                if let Some(keyword_highlights) = snapshot.keyword_highlights {
                    store.save_keyword_highlights(&keyword_highlights)?;
                }
                if let Some(settings) = snapshot.ai_settings {
                    store.save_ai_settings(settings)?;
                }
                if let Some(settings) = snapshot.translation_settings {
                    store.save_translation_settings(settings)?;
                }
                if let Some(close_snapshot) = snapshot.workspace {
                    let mut manifest = store.load_workspace_restore_manifest()?;
                    let workspace_index = manifest
                        .workspaces
                        .iter()
                        .position(|workspace| workspace.id == close_snapshot.workspace_id);
                    let workspace = if let Some(index) = workspace_index {
                        &mut manifest.workspaces[index]
                    } else {
                        manifest
                            .workspaces
                            .push(WorkspaceRestoreState::empty(close_snapshot.workspace_id));
                        manifest
                            .workspaces
                            .last_mut()
                            .expect("workspace was inserted")
                    };
                    close_snapshot.apply_to(workspace);
                    store.save_workspace_restore_manifest(&manifest)?;
                }
                Ok(())
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    use gpui::{AppContext as _, TestAppContext};
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_core::{AiAgentKind, AiMode};

    use crate::features::test_support::app_with_visible_local_session;

    #[gpui::test]
    fn focus_layout_save_preserves_base_legacy_panels_with_opaque_or_unknown_profiles(
        cx: &mut TestAppContext,
    ) {
        use crate::models::{BottomPanelMode, NavItem};
        use nyaterm_core::models::workspace_layout::{
            BaseLayoutMode, WorkspaceLayoutProfiles, WorkspacePanelLayout,
        };
        use serde_json::json;

        let directory = TestTempDir::new("nyaterm-focus-layout-future-save");
        let app = app_with_visible_local_session(cx, directory.path(), "focus-future");
        let mut unknown_mode = serde_json::to_value(WorkspaceLayoutProfiles::default()).unwrap();
        unknown_mode["active_mode"] = json!("future_mode");
        for raw in [
            json!({"version": 9, "standard": ["future-shape"], "future": true}),
            unknown_mode,
        ] {
            cx.update_entity(&app, |app, cx| {
                app.restore_workspace_layout_profiles(Some(
                    serde_json::from_value(raw.clone()).unwrap(),
                ));
                app.shell.set_left_panel_width_for_test(398.);
                app.shell.set_right_panel_width_for_test(499.);
                app.shell.panels.active_left = Some(NavItem::Transfers);
                app.shell.panels.left_collapsed = false;
                app.shell
                    .set_bottom_panel_mode_silent(BottomPanelMode::QuickCommands);
                let before = WorkspacePanelLayout::from_ui(&app.capture_live_workspace_ui_state());
                app.toggle_workspace_focus(cx);
                app.shell.set_left_panel_width_for_test(220.);
                app.ensure_panel_open(NavItem::AiAssistant, cx);
                let captured = app.capture_workspace_ui_state();
                assert_eq!(WorkspacePanelLayout::from_ui(&captured), before);
                assert_eq!(
                    serde_json::to_value(captured.layout_profiles.unwrap()).unwrap(),
                    raw
                );
                app.toggle_workspace_focus(cx);
                app.set_workspace_layout_mode(BaseLayoutMode::Standard, cx);
                let profiles = app.capture_workspace_layout_profiles().unwrap();
                if raw["version"] == 1 {
                    assert_eq!(profiles.active_mode, BaseLayoutMode::Standard);
                } else {
                    assert_eq!(serde_json::to_value(profiles).unwrap(), raw);
                }
            });
        }
    }

    #[gpui::test]
    fn workspace_shutdown_cancels_agents_in_inactive_terminal_scopes(cx: &mut TestAppContext) {
        let directory = TestTempDir::new("nyaterm-workspace-agent-shutdown");
        let app = app_with_visible_local_session(cx, directory.path(), "agent-shutdown");
        let launches = cx.update_entity(&app, |app, _| {
            let mut launches = Vec::new();
            for (scope, kind) in [
                ("terminal:claude", AiAgentKind::ClaudeCode),
                ("terminal:codex", AiAgentKind::Codex),
                ("unbound:", AiAgentKind::Nyaterm),
            ] {
                app.ai.switch_visible_scope(scope);
                app.ai.set_chat_run_mode(AiMode::Agent, kind);
                launches.push(
                    app.ai
                        .begin_chat_request("inspect".into(), AiMode::Agent, None),
                );
            }
            launches
        });

        let cleanup = cx.update_entity(&app, |app, cx| app.shutdown_blocking_jobs(cx));

        for launch in &launches {
            assert!(launch.cancel.load(Ordering::Acquire));
        }
        cx.update_entity(&app, |app, _| {
            assert_eq!(app.ai.active_scope_key(), "unbound:");
            assert!(!app.ai.any_chat_or_agent_running());
            for launch in launches {
                let scope = app.ai.scope_for_ai_session(&launch.session_id).unwrap();
                app.ai.switch_scope(&scope);
                assert!(!app.ai.apply_chat_delta(launch.job_id, "late", None));
            }
        });
        cleanup.detach();
        cx.run_until_parked();
    }

    #[gpui::test]
    fn workspace_shutdown_keeps_gpui_updates_responsive_while_a_request_finishes(
        cx: &mut TestAppContext,
    ) {
        let directory = TestTempDir::new("nyaterm-workspace-worker-shutdown");
        let app = app_with_visible_local_session(cx, directory.path(), "shutdown-fixture");
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        cx.update_entity(&app, |app, _| {
            app.blocking_jobs
                .submit_detached("held-provider-request", move |_| {
                    started_tx.send(()).unwrap();
                    release_rx.recv().unwrap();
                })
                .unwrap();
        });
        started_rx.recv().unwrap();
        let timed_out = Arc::new(AtomicBool::new(false));
        let watchdog_timeout = Arc::clone(&timed_out);
        let (responsive_tx, responsive_rx) = mpsc::channel();
        let watchdog = std::thread::spawn(move || {
            if responsive_rx.recv_timeout(Duration::from_secs(2)).is_err() {
                watchdog_timeout.store(true, Ordering::Release);
            }
            release_tx.send(()).unwrap();
        });
        let cleanup = cx.update_entity(&app, |app, cx| app.shutdown_blocking_jobs(cx));
        cx.update_entity(&app, |_, _| {
            responsive_tx.send(()).unwrap();
        });
        watchdog.join().unwrap();
        cleanup.detach();
        cx.run_until_parked();
        assert!(
            !timed_out.load(Ordering::Acquire),
            "shutdown must yield the UI thread before waiting"
        );
    }
}
