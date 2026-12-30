use crate::features::shell::status::ShellStatus;
use gpui::{Context, Window};
use nyaterm_core::{
    AiExecutionProfile, RestorableOpenTab, RestorablePaneNode, RestorableWorkspacePaneNode,
};
use nyaterm_store::{StoreDomain, store_request};
use nyaterm_transport::SessionInfo;

use crate::features::{NyaTermApp, session::SavedConnectionStartOptions};
use crate::models::{SessionLaunchConfig, WorkspacePaneNode, WorkspaceSplitDirection};

mod focus;
mod specified;

impl NyaTermApp {
    fn session_allows_restore(&self, id: &str) -> bool {
        if crate::models::is_playback_session_id(id) {
            return false;
        }
        !self.session.metadata(id).is_some_and(|metadata| matches!(
            &metadata.launch_config,
            SessionLaunchConfig::Spice(config)
                if config.session.credential_lifetime == nyaterm_remote_desktop::spice::protocol::SpiceCredentialLifetime::Temporary
        ))
    }

    fn restorable_tab_source(&self, session: &SessionInfo) -> Option<SessionInfo> {
        if self.session_allows_restore(&session.id) {
            return Some(session.clone());
        }
        self.shell
            .workspace_pane_root(&session.id)?
            .session_ids()
            .into_iter()
            .filter(|id| self.session_allows_restore(id))
            .find_map(|id| self.session.session_info(&id))
    }

    fn restorable_tab_ids(&self) -> Vec<String> {
        self.ordered_tab_sessions()
            .into_iter()
            .filter(|session| self.restorable_tab_source(session).is_some())
            .map(|session| session.id)
            .collect()
    }
    fn mark_startup_restore_complete(&mut self) {
        self.session.mark_restore_complete();
    }

    /// Mark open tabs (and multi-leaf layout) dirty for a later idle flush.
    ///
    /// Connect/register must not open the config database or rewrite settings on
    /// the UI thread — that path was a major connect-time freeze source.
    pub(in crate::features) fn persist_open_tabs(&mut self) {
        self.workspace_revision = self.workspace_revision.saturating_add(1);
        if !self.settings.summary().startup_mode.restores_last_session() {
            return;
        }
        self.shell.mark_open_tabs_persist_dirty();
        // Keep multi-leaf layout indexes aligned with the same ordered tab list.
        self.persist_terminal_window_layout();
    }

    /// Force a durable open-tabs write (window close / explicit quit paths).
    pub(in crate::features) fn flush_open_tabs_now(&mut self, cx: &mut Context<Self>) {
        if !self.settings.summary().startup_mode.restores_last_session() {
            self.shell.clear_session_persistence_dirty();
            return;
        }
        self.shell.mark_session_persistence_dirty();
        self.flush_pending_session_persistence(cx);
    }

    /// Idle plane: snapshot dirty state and write config on a background thread.
    ///
    /// Serialization stays on the UI thread (local maps only). Opening redb and
    /// rewriting settings is never done on the UI tick — that freezes connect
    /// and the first idle frame after connect.
    pub(in crate::features) fn flush_pending_session_persistence(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if self
            .cloud_sync
            .operations
            .replacement_gate()
            .backup_layout_pending()
        {
            return;
        }
        if !self.settings.summary().startup_mode.restores_last_session() {
            self.shell.clear_session_persistence_dirty();
            return;
        }
        if !self.session.restore_is_complete()
            || !self.shell.terminal_windows_restore_is_complete()
            || !self.shell.workspace_layout_restore_is_settled()
        {
            return;
        }
        if !self.shell.terminal_layout_persistence_is_supported()
            || !self.normalize_legacy_terminal_groups()
        {
            return;
        }
        let dirty = self
            .shell
            .pending_session_persistence(self.settings.summary().startup_restore_window_layout);
        if dirty.is_empty() {
            return;
        }

        let tabs = dirty.open_tabs().then(|| self.serialize_open_tabs());
        let layout = if dirty.window_layout() {
            // Keep the live root id for index mapping even when a temporary
            // root pane is pruned and its saved sibling supplies the tab data.
            let ordered = self.restorable_tab_ids();
            Some(self.shell.serialize_terminal_window_layout(&ordered))
        } else {
            None
        };

        let workspace_layout = if dirty.window_layout() {
            self.sync_workspace_split_from_active_tab();
            let ordered = self
                .session
                .ordered_sessions()
                .into_iter()
                .filter(|session| self.session_allows_restore(&session.id))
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
        let Some(generation) = self.shell.begin_session_persistence(dirty) else {
            return;
        };
        let workspace_id = self.workspace_id;
        let request = store_request(StoreDomain::Sessions, move |store| {
            let mut manifest = store.load_workspace_restore_manifest()?;
            let workspace = if let Some(index) = manifest
                .workspaces
                .iter()
                .position(|workspace| workspace.id == workspace_id)
            {
                &mut manifest.workspaces[index]
            } else {
                manifest
                    .workspaces
                    .push(nyaterm_core::WorkspaceRestoreState::empty(workspace_id));
                manifest
                    .workspaces
                    .last_mut()
                    .expect("workspace was inserted")
            };
            workspace.revision = workspace.revision.saturating_add(1);
            if let Some(tabs) = tabs {
                workspace.sessions.open_tabs = tabs;
            }
            if let Some(layout) = layout {
                workspace.sessions.terminal_window_layout = layout;
            }
            if dirty.window_layout() {
                workspace.sessions.workspace_pane_layout = workspace_layout;
            }
            store.save_workspace_restore_manifest(&manifest)
        });
        let task = match self.store_ui.try_submit(generation, request) {
            Ok(task) => task,
            Err(error) => {
                self.shell
                    .finish_session_persistence(generation, dirty, false);
                let message = format!("session layout save was not queued: {error}");
                self.shell.set_status(message.clone());
                self.settings.update_store_status(message, false);
                return;
            }
        };
        cx.spawn(async move |this, cx| {
            let event = task.await;
            let _ = this.update(cx, move |this, cx| {
                let succeeded = event.outcome.is_ok();
                if this
                    .shell
                    .finish_session_persistence(event.generation, dirty, succeeded)
                    && let Err(error) = event.outcome
                {
                    let message = format!("failed to save session layout: {error}");
                    this.shell.set_status(message.clone());
                    this.settings.update_store_status(message, false);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::features) fn serialize_open_tabs(&self) -> Vec<RestorableOpenTab> {
        // Prefer a single Tauri-style open_tabs entry when one pane tree covers every session.
        if let Some(tabs) = self.serialize_open_tabs_as_single_pane_tab() {
            return tabs
                .into_iter()
                .chain(self.session.unsupported_restore_tabs.clone())
                .collect();
        }

        // One strip tab per tab-root; attach RestorablePaneNode when that tab is split.
        self.ordered_tab_sessions()
            .into_iter()
            .filter_map(|session| {
                let source = self.restorable_tab_source(&session)?;
                let mut tab = self.serialize_open_tab_for_session(&source);
                if let Some(root) = self.shell.workspace_pane_root(&session.id)
                    && root.is_split()
                    && let Some(pane_root) = self.workspace_pane_to_restorable_pane(root)
                {
                    let active = self.active_pane_for_tab_root(&session.id);
                    tab.active_pane_id = Some(
                        if pane_root
                            .collect_leaves()
                            .iter()
                            .any(|leaf| leaf.id == active)
                        {
                            active
                        } else {
                            source.id.clone()
                        },
                    );
                    tab.root = Some(pane_root);
                }
                Some(tab)
            })
            .chain(self.session.unsupported_restore_tabs.clone())
            .collect()
    }

    fn serialize_open_tab_for_session(&self, session: &SessionInfo) -> RestorableOpenTab {
        let metadata = self.session.metadata(&session.id);
        let connection_id = metadata.and_then(|meta| meta.source_connection_id.clone());
        let session_type = match metadata.map(|meta| &meta.launch_config) {
            Some(SessionLaunchConfig::Ssh(_)) => "SSH",
            // The saved connection is an SFTP type; its runtime mode carries
            // the file-only shape across restart like an SSH session does.
            Some(SessionLaunchConfig::Sftp(_)) => "SSH",
            Some(SessionLaunchConfig::Et(_)) => "Et",
            Some(SessionLaunchConfig::Mosh(_)) => "Mosh",
            Some(SessionLaunchConfig::Telnet(_)) => "Telnet",
            Some(SessionLaunchConfig::Serial(_)) => "Serial",
            Some(SessionLaunchConfig::Rdp(_)) => "RDP",
            Some(SessionLaunchConfig::Vnc(_)) => "VNC",
            Some(SessionLaunchConfig::Spice(_)) => "SPICE",
            Some(SessionLaunchConfig::AdbShell(_)) => "adb_shell",
            Some(SessionLaunchConfig::AdbFiles(_)) => "adb_files",
            Some(SessionLaunchConfig::AdbScreen(_)) => "adb_screen",
            Some(SessionLaunchConfig::Ftp(_)) => "ftp",
            Some(SessionLaunchConfig::Local(_)) | None => "Local",
        }
        .to_string();
        let custom_name = self.session.custom_name(&session.id).map(ToOwned::to_owned);
        let tab_color = self
            .session
            .tab_color(&session.id)
            .map(|color| format!("#{color:06x}"));
        let title = self.session.display_name_by_info(session);
        let mut tab = RestorableOpenTab::with_leaf_root(
            title,
            session_type,
            connection_id,
            custom_name,
            tab_color,
        );
        tab.ssh_runtime_mode = metadata
            .and_then(|meta| meta.ssh_runtime_mode())
            .map(|mode| mode.as_str().to_string());
        if let Some(RestorablePaneNode::Leaf {
            ssh_runtime_mode, ..
        }) = tab.root.as_mut()
        {
            *ssh_runtime_mode = tab.ssh_runtime_mode.clone();
        }
        tab.locked = self.tab_tree_is_locked(&session.id);
        tab
    }

    /// When every session is present in a global workspace split, emit one open_tabs
    /// entry whose `root` is a Tauri RestorablePaneNode tree (for interop).
    fn serialize_open_tabs_as_single_pane_tab(&self) -> Option<Vec<RestorableOpenTab>> {
        // Only collapse to one open_tabs entry when exactly one split tree covers every session.
        if self.shell.workspace_pane_roots().len() > 1 {
            return None;
        }
        let root = self
            .shell
            .workspace_pane_roots()
            .values()
            .find(|root| root.is_split())
            .or(self.shell.workspace_split())?;
        if !root.is_split() {
            return None;
        }
        let ordered = self
            .session
            .ordered_sessions()
            .into_iter()
            .filter(|session| self.session_allows_restore(&session.id))
            .collect::<Vec<_>>();
        if ordered.len() < 2 {
            return None;
        }
        let split_ids = root
            .session_ids()
            .into_iter()
            .filter(|id| self.session_allows_restore(id))
            .collect::<Vec<_>>();
        if split_ids.len() != ordered.len() {
            return None;
        }
        // Require the pane tree to cover exactly the ordered session set.
        let ordered_set = ordered
            .iter()
            .map(|session| session.id.as_str())
            .collect::<std::collections::HashSet<_>>();
        if split_ids
            .iter()
            .any(|id| !ordered_set.contains(id.as_str()))
        {
            return None;
        }

        let pane_root = self.workspace_pane_to_restorable_pane(root)?;
        let first = ordered.first()?;
        let mut tab = self.serialize_open_tab_for_session(first);
        // Title/type from first leaf; root carries the full tree.
        let leaves = pane_root.collect_leaves();
        tab.active_pane_id = self
            .session
            .active_id_owned()
            .filter(|id| leaves.iter().any(|leaf| &leaf.id == id))
            .or_else(|| leaves.first().map(|leaf| leaf.id.clone()));
        tab.root = Some(pane_root);
        Some(vec![tab])
    }

    fn workspace_pane_to_restorable_pane(
        &self,
        node: &WorkspacePaneNode,
    ) -> Option<RestorablePaneNode> {
        match node {
            WorkspacePaneNode::Leaf { session_id } => {
                if !self.session_allows_restore(session_id) {
                    return None;
                }
                let session = self
                    .session
                    .ordered_sessions()
                    .into_iter()
                    .find(|session| &session.id == session_id)?;
                let tab = self.serialize_open_tab_for_session(&session);
                // Use runtime session id as RestorablePane leaf id so active_pane_id roundtrips.
                Some(RestorablePaneNode::Leaf {
                    ssh_runtime_mode: tab.ssh_runtime_mode,
                    id: session_id.clone(),
                    title: tab.title,
                    session_type: tab.session_type,
                    connection_id: tab.connection_id,
                })
            }
            WorkspacePaneNode::Split {
                id,
                direction,
                ratio_percent,
                first,
                second,
            } => {
                let first = self.workspace_pane_to_restorable_pane(first);
                let second = self.workspace_pane_to_restorable_pane(second);
                match (first, second) {
                    (None, None) => None,
                    (Some(only), None) | (None, Some(only)) => Some(only),
                    (Some(first), Some(second)) => {
                        let ratio = (WorkspacePaneNode::clamped_ratio_percent(*ratio_percent)
                            as f64)
                            / 100.0;
                        Some(RestorablePaneNode::Split {
                            id: id.clone(),
                            direction: match direction {
                                WorkspaceSplitDirection::Horizontal => "horizontal".to_string(),
                                WorkspaceSplitDirection::Vertical => "vertical".to_string(),
                            },
                            ratio: ratio.clamp(0.2, 0.8),
                            first: Box::new(first),
                            second: Box::new(second),
                        })
                    }
                }
            }
        }
    }

    pub(in crate::features) fn resume_startup_restore_if_unlocked(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.security.screen_locked() {
            return;
        }
        self.try_restore_open_tabs(window, cx);
        self.pump_startup_restore_queue_if_ready(window, cx);
    }

    pub(in crate::features) fn try_restore_open_tabs(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let should_restore = self
            .stores
            .startup_restore
            .update(cx, |store, _| store.mark_open_tabs_restored());
        if !should_restore {
            return;
        }
        if self.settings.summary().startup_mode
            == nyaterm_core::models::startup::StartupMode::Specified
            && self.stores.startup_restore.read(cx).specified_allowed()
            && self.session.ordered_sessions().is_empty()
        {
            self.start_specified_sessions(window, cx);
            return;
        }
        if !self.settings.summary().startup_mode.restores_last_session() {
            self.mark_startup_restore_complete();
            return;
        }
        if !self.session.ordered_sessions().is_empty() {
            self.mark_startup_restore_complete();
            return;
        }
        let Some(tabs) = self
            .stores
            .startup_restore
            .update(cx, |store, _| store.take_loaded_open_tabs())
        else {
            self.mark_startup_restore_complete();
            return;
        };
        if tabs.is_empty() {
            self.mark_startup_restore_complete();
            return;
        }
        // Expand Tauri per-tab pane trees into a flat restore queue of sessions.
        // Remember every multi-pane root so we can reinstall per-tab trees after connect.
        let mut pending_pane_layouts = Vec::new();
        let mut pending_active_pane_indexes = Vec::new();
        let mut expanded = Vec::new();
        let mut base_index = 0usize;
        for tab in &tabs {
            if !tab.ssh_runtime_modes_supported() {
                // Global layout indexes still refer to the skipped tab. Keep the
                // original manifest intact rather than remapping it incorrectly.
                self.shell.preserve_unread_terminal_layout();
                self.session.unsupported_restore_tabs.push(tab.clone());
                continue;
            }
            if let Some(layout) = tab.workspace_pane_layout_from_root(base_index) {
                pending_pane_layouts.push(layout);
            }
            if let (Some(root), Some(active_pane_id)) =
                (tab.root.as_ref(), tab.active_pane_id.as_ref())
                && let Some(leaf_offset) = root
                    .collect_leaves()
                    .iter()
                    .position(|leaf| &leaf.id == active_pane_id)
            {
                pending_active_pane_indexes.push(base_index + leaf_offset);
            }
            let sessions = tab.expanded_sessions();
            base_index += sessions.len();
            for session in sessions {
                expanded.push(RestorableOpenTab {
                    ssh_runtime_mode: session.ssh_runtime_mode,
                    title: session.title,
                    session_type: session.session_type,
                    connection_id: session.connection_id,
                    custom_name: session.custom_name,
                    tab_color: session.tab_color,
                    locked: session.locked,
                    active_pane_id: None,
                    root: None,
                });
            }
        }
        if expanded.is_empty() {
            self.mark_startup_restore_complete();
            return;
        }
        let queue_len = expanded.len();
        self.stores.startup_restore.update(cx, |store, _| {
            store.clear_pending_layouts();
            for layout in pending_pane_layouts {
                store.push_pending_pane_layout(layout);
            }
            for index in pending_active_pane_indexes {
                store.push_pending_active_pane_index(index);
            }
            store.set_queue(expanded);
            store.request_focus_handoff();
        });
        self.shell
            .set_operation(ShellStatus::RestoringTabs(queue_len));
        self.pump_startup_restore_queue(window, cx);
    }

    /// Pump the next queued restore if one may go now.
    ///
    /// The idle plane used to poll this pair of conditions; both change only when a
    /// session start settles, so the session-start drain drives it instead.
    pub(in crate::features) fn pump_startup_restore_queue_if_ready(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let pending_session_start = self.session.start_has_pending()
            || !self.android.pending.is_empty()
            || self.remote_desktop.restore_pending.is_some();
        let session_start_busy =
            self.session.start_is_busy() || self.remote_desktop.restore_pending.is_some();
        let should_pump = !self.session.restore_is_complete()
            && self.stores.startup_restore.update(cx, |store, _| {
                store.can_pump_queue(pending_session_start)
                    || store.can_finish_restore(session_start_busy)
            });
        if !should_pump {
            return false;
        }
        self.pump_startup_restore_queue(window, cx);
        true
    }

    pub(in crate::features) fn pump_startup_restore_queue(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session.restore_is_complete() {
            return;
        }
        if self.session.start_has_pending()
            || !self.android.pending.is_empty()
            || self.remote_desktop.restore_pending.is_some()
        {
            return;
        }
        if self.security.screen_locked() {
            return;
        }
        loop {
            let tab = self
                .stores
                .startup_restore
                .update(cx, |store, _| store.pop_next_tab());
            let Some(tab) = tab else {
                if !self.session.start_is_busy() {
                    self.finish_startup_restore(cx);
                }
                return;
            };
            if self.start_restorable_open_tab(&tab, window, cx) {
                return;
            }
            self.stores.startup_restore.update(cx, |store, _| {
                if store.specified_started() {
                    store.note_specified_skip();
                }
            });
        }
    }

    fn finish_startup_restore(&mut self, cx: &mut Context<Self>) {
        if self.session.restore_is_complete() {
            return;
        }
        self.mark_startup_restore_complete();
        if self.stores.startup_restore.read(cx).specified_started() {
            self.shell.complete_terminal_windows_restore();
            self.shell.set_workspace_pane_layout_restored(true);
            let skipped = self.stores.startup_restore.read(cx).specified_skipped();
            self.shell.set_status(if skipped == 0 {
                nyaterm_i18n::t!("settings.startupOpened").to_string()
            } else {
                nyaterm_i18n::t!("settings.startupSkipped", count = skipped).to_string()
            });
            cx.notify();
            return;
        }
        // After all tabs reconnect, attempt multi-leaf then global pane layout restore.
        self.shell.mark_terminal_windows_restore_pending();
        self.shell.set_workspace_pane_layout_restored(false);
        // Prefer stored ui.workspace_pane_layout only when no open_tabs per-tab roots exist.
        // open_tabs[].root maps to per-tab session_pane_roots (Tauri Tab.root).
        let pending_layouts = self
            .stores
            .startup_restore
            .update(cx, |store, _| store.take_pending_pane_layouts());
        let pending_active = self
            .stores
            .startup_restore
            .update(cx, |store, _| store.take_pending_active_pane_indexes());
        if pending_layouts.is_empty() {
            self.try_restore_workspace_pane_layout(cx);
        } else {
            self.shell.set_workspace_pane_layout_restored(true);
            for layout in pending_layouts {
                self.apply_restorable_workspace_pane_layout(layout);
            }
            // Focus last requested active pane leaf if still present.
            if let Some(index) = pending_active.last().copied() {
                let ordered = self
                    .session
                    .ordered_sessions()
                    .into_iter()
                    .map(|session| session.id)
                    .collect::<Vec<_>>();
                if let Some(session_id) = ordered.get(index) {
                    self.activate_session_id(session_id, cx);
                    self.sync_workspace_split_from_active_tab();
                }
            }
        }
        self.try_restore_terminal_window_layout(cx);
        self.normalize_legacy_terminal_groups();
        if self.terminal_windows_is_multi_leaf() {
            self.shell.set_operation(ShellStatus::RestoredWindows);
        } else if !self.shell.workspace_pane_roots().is_empty()
            || self
                .shell
                .workspace_split()
                .is_some_and(|root| root.is_split())
        {
            self.shell.set_operation(ShellStatus::RestoredPanes);
        } else if !self.session.ordered_sessions().is_empty() {
            self.shell.set_operation(ShellStatus::RestoredTabs);
        }
        if !self.session.ordered_sessions().is_empty() {
            self.persist_open_tabs();
        }
        self.restore_file_manager_after_sessions(cx);
        cx.notify();
    }

    fn start_restorable_open_tab(
        &mut self,
        tab: &RestorableOpenTab,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let custom_name = tab
            .custom_name
            .clone()
            .filter(|value| !value.trim().is_empty());
        let tab_color = parse_restorable_tab_color(tab.tab_color.as_deref());
        let session_type = tab.session_type.to_ascii_lowercase();

        if let Some(connection_id) = tab.connection_id.as_ref().filter(|id| !id.is_empty()) {
            let connection = self
                .connection_state
                .connections()
                .iter()
                .find(|connection| &connection.id == connection_id)
                .cloned();
            let Some(connection) = connection else {
                self.shell
                    .set_operation(ShellStatus::MissingConnection(connection_id.to_string()));
                return false;
            };
            // A saved tab may predate a switch to an independent system client.
            if matches!(&connection.config, nyaterm_core::ConnectionType::Rdp { backend, .. } if backend == "mstsc")
            {
                return false;
            }
            if matches!(&connection.config, nyaterm_core::ConnectionType::Rdp { .. }) {
                // Build the restored RDP launch config through the same helper the
                // new-connection path uses. The old inline copy skipped the
                // "no authentication" NLA suppression and never inlined the saved
                // password, so a restored session could negotiate NLA against a
                // standard-security-only host and then demand a password (#1451).
                let session_id = nyaterm_core::uuid();
                let Ok(SessionLaunchConfig::Rdp(mut config)) =
                    self.saved_remote_desktop_launch_config(&connection, None)
                else {
                    return false;
                };
                config.session.normalize_backend_settings();
                self.remote_desktop.insert_disconnected(session_id.clone());
                self.register_session(
                    &session_id,
                    crate::models::SessionRuntimeMetadata {
                        temporary_encoding: None,
                        confirmed_ssh_runtime_mode: None,
                        pending_ssh_startup_command: None,
                        ssh_config: None,
                        ssh_multiplex_key: None,
                        source_connection_id: Some(connection.id.clone()),
                        ai_execution_profile: AiExecutionProfile::Disabled,
                        launch_config: SessionLaunchConfig::Rdp(config),
                        disconnected: true,
                    },
                );
                if let Some(name) = custom_name {
                    self.session.set_custom_name(session_id.clone(), name);
                }
                if let Some(color) = tab_color {
                    self.session.set_tab_color(&session_id, Some(color));
                }
                if tab.locked {
                    self.session.set_tab_locked(&session_id, true);
                }
                if self.session.active_id().is_none() {
                    self.activate_session_id(&session_id, cx);
                }
                self.remote_desktop.restore_pending = Some(session_id.clone());
                self.retry_rdp_runtime(&session_id, cx);
                self.settle_remote_desktop_restore(cx);
                return true;
            }
            if matches!(&connection.config, nyaterm_core::ConnectionType::Vnc { .. }) {
                let session_id = nyaterm_core::uuid();
                let Ok(SessionLaunchConfig::Vnc(config)) =
                    self.saved_remote_desktop_launch_config(&connection, None)
                else {
                    return false;
                };
                self.remote_desktop.insert_disconnected(session_id.clone());
                self.register_session(
                    &session_id,
                    crate::models::SessionRuntimeMetadata {
                        temporary_encoding: None,
                        confirmed_ssh_runtime_mode: None,
                        pending_ssh_startup_command: None,
                        ssh_config: None,
                        ssh_multiplex_key: None,
                        source_connection_id: Some(connection.id.clone()),
                        ai_execution_profile: AiExecutionProfile::Disabled,
                        launch_config: SessionLaunchConfig::Vnc(config),
                        disconnected: true,
                    },
                );
                if let Some(name) = custom_name {
                    self.session.set_custom_name(session_id.clone(), name);
                }
                if let Some(color) = tab_color {
                    self.session.set_tab_color(&session_id, Some(color));
                }
                if tab.locked {
                    self.session.set_tab_locked(&session_id, true);
                }
                if self.session.active_id().is_none() {
                    self.activate_session_id(&session_id, cx);
                }
                self.remote_desktop.restore_pending = Some(session_id.clone());
                self.retry_rdp_runtime(&session_id, cx);
                self.settle_remote_desktop_restore(cx);
                return true;
            }
            if matches!(
                connection.config,
                nyaterm_core::ConnectionType::Spice { .. }
            ) {
                let Ok(SessionLaunchConfig::Spice(config)) =
                    self.saved_remote_desktop_launch_config(&connection, None)
                else {
                    return false;
                };
                let session_id = config.session.session_id.clone();
                self.remote_desktop.insert_disconnected(session_id.clone());
                self.register_session(
                    &session_id,
                    crate::models::SessionRuntimeMetadata {
                        temporary_encoding: None,
                        confirmed_ssh_runtime_mode: None,
                        pending_ssh_startup_command: None,
                        ssh_config: None,
                        ssh_multiplex_key: None,
                        source_connection_id: Some(connection.id.clone()),
                        ai_execution_profile: AiExecutionProfile::Disabled,
                        launch_config: SessionLaunchConfig::Spice(config),
                        disconnected: true,
                    },
                );
                if let Some(name) = custom_name {
                    self.session.set_custom_name(session_id.clone(), name);
                }
                if let Some(color) = tab_color {
                    self.session.set_tab_color(&session_id, Some(color));
                }
                if tab.locked {
                    self.session.set_tab_locked(&session_id, true);
                }
                if self.session.active_id().is_none() {
                    self.activate_session_id(&session_id, cx);
                }
                self.remote_desktop.restore_pending = Some(session_id.clone());
                self.retry_rdp_runtime(&session_id, cx);
                self.settle_remote_desktop_restore(cx);
                return true;
            }
            return self.continue_saved_connection_start(
                connection,
                SavedConnectionStartOptions {
                    ssh_runtime_mode: tab
                        .ssh_runtime_mode
                        .as_deref()
                        .and_then(nyaterm_core::models::ssh_runtime::SshRuntimeMode::parse),
                    custom_name,
                    tab_color,
                    locked: tab.locked,
                    android_view: nyaterm_core::models::android::AndroidViewKind::from_restore_type(
                        &session_type,
                    ),
                    // Restoring must not stop on a modal or treat saved serial
                    // hints as authorization to open a deferred device.
                    suppress_serial_prompt: true,
                    ..Default::default()
                },
                cx,
            );
        }

        if session_type == "local" || session_type.is_empty() {
            return self.start_temporary_local_session(
                None,
                None,
                SavedConnectionStartOptions {
                    custom_name,
                    tab_color,
                    locked: tab.locked,
                    android_view: nyaterm_core::models::android::AndroidViewKind::from_restore_type(
                        &session_type,
                    ),
                    ..Default::default()
                },
                cx,
            );
        }

        self.shell.set_operation(ShellStatus::UnsupportedTab {
            title: tab.title.clone(),
            kind: tab.session_type.clone(),
        });
        self.shell.preserve_unread_terminal_layout();
        false
    }

    fn apply_restorable_workspace_pane_layout(&mut self, layout: RestorableWorkspacePaneNode) {
        let ordered = self
            .session
            .ordered_sessions()
            .into_iter()
            .map(|session| session.id)
            .collect::<Vec<_>>();
        if ordered.len() < 2 {
            return;
        }
        let Some(restored) = WorkspacePaneNode::restore_layout(&layout, &ordered) else {
            self.shell.preserve_unread_terminal_layout();
            return;
        };
        if !restored.is_split() {
            return;
        }
        // Key the tree by its first leaf so secondary leaves leave the strip.
        let Some(first) = restored.session_ids().into_iter().next() else {
            return;
        };
        // Avoid clobbering an existing distinct per-tab tree for the same root.
        if let Some(existing) = self.shell.workspace_pane_root(&first)
            && existing != &restored
        {
            // Prefer the newly restored tree from open_tabs for this root.
        }
        self.shell
            .insert_workspace_pane_root(first.clone(), restored);
        self.session.select_active_session_if_none(first);
        self.sync_workspace_split_from_active_tab();
        self.shell.set_workspace_pane_layout_restored(true);
        self.shell.show_workspace();
        self.shell.set_operation(ShellStatus::RestoredOpenTabs);
    }
}

fn parse_restorable_tab_color(value: Option<&str>) -> Option<u32> {
    let raw = value?.trim().trim_start_matches('#');
    if raw.len() != 6 {
        return None;
    }
    u32::from_str_radix(raw, 16).ok()
}

#[cfg(test)]
mod tests {
    use crate::features::NyaTermApp;
    use crate::features::test_support::{
        app_with_visible_local_session, app_with_visible_ssh_session, session_focus_test_window,
    };
    use crate::models::{SessionLaunchConfig, SessionRuntimeMetadata, TabDockEdge, TabDockZone};
    use crate::test_support::{TestAppCleanup, TestConfigDir};
    use gpui::TestAppContext;
    use nyaterm_core::{
        AiExecutionProfile, RestorableOpenTab, RestorableTerminalWindowNode, SavedConnection,
        WorkspaceRestoreManifest, WorkspaceRestoreState,
    };
    use nyaterm_store::ConnectionStore;
    use nyaterm_transport::SshSessionConfig;

    #[test]
    fn temporary_spice_ticket_and_tab_metadata_never_enter_restore_documents() {
        use nyaterm_core::spice::settings::{SpiceEndpoint, SpiceSettings};
        use nyaterm_remote_desktop::spice::protocol::{
            SpiceCredentialLifetime, SpiceSessionConfig,
        };
        let root = TestConfigDir::new("nyaterm-spice-restore-isolation");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "local");
        app.update(&mut cx, |app, _| {
            app.register_session(
                "temporary-spice",
                SessionRuntimeMetadata {
                    temporary_encoding: None,
                    confirmed_ssh_runtime_mode: None,
                    pending_ssh_startup_command: None,
                    ssh_config: None,
                    ssh_multiplex_key: None,
                    source_connection_id: None,
                    ai_execution_profile: AiExecutionProfile::Disabled,
                    disconnected: true,
                    launch_config: SessionLaunchConfig::Spice(
                        crate::models::session::SpiceLaunchConfig {
                            name: "private-provider-title".into(),
                            session: SpiceSessionConfig {
                                session_id: "temporary-spice".into(),
                                endpoint: SpiceEndpoint {
                                    extra: Default::default(),
                                    host: "private-ticket-host".into(),
                                    port: None,
                                    tls_port: Some(5901),
                                    proxy: None,
                                }
                                .into(),
                                username: "private-user".into(),
                                password: "private-password".into(),
                                settings: SpiceSettings::default().into(),
                                credential_lifetime: SpiceCredentialLifetime::Temporary,
                                tcp_relay: None,
                                tls_relay: None,
                            },
                        },
                    ),
                },
            );
            app.session
                .set_custom_name("temporary-spice".into(), "private-custom-name".into());
            let serialized = serde_json::to_string(&app.serialize_open_tabs()).unwrap();
            assert!(!serialized.contains("private-"));
            assert!(!serialized.contains("SPICE"));
            assert_eq!(app.serialize_open_tabs().len(), 1);
            // A temporary pane can own a tab containing persistent siblings.
            // Its tab index must survive, while focus and metadata point only
            // at a leaf that will actually be restored.
            app.shell.insert_workspace_pane_root(
                "temporary-spice".into(),
                crate::models::WorkspacePaneNode::Split {
                    id: "mixed-split".into(),
                    direction: crate::models::WorkspaceSplitDirection::Horizontal,
                    ratio_percent: 50,
                    first: Box::new(crate::models::WorkspacePaneNode::Leaf {
                        session_id: "temporary-spice".into(),
                    }),
                    second: Box::new(crate::models::WorkspacePaneNode::Leaf {
                        session_id: "local".into(),
                    }),
                },
            );
            let tabs = app.serialize_open_tabs();
            assert_eq!(tabs.len(), 1);
            assert_eq!(app.restorable_tab_ids(), vec!["temporary-spice"]);
            assert_eq!(tabs[0].active_pane_id.as_deref(), Some("local"));
            let leaves = tabs[0].root.as_ref().unwrap().collect_leaves();
            assert_eq!(leaves.len(), 1);
            assert_eq!(leaves[0].id, "local");
            assert!(!serde_json::to_string(&tabs).unwrap().contains("private-"));
            app.shell.take_workspace_pane_root("temporary-spice");
            if let SessionLaunchConfig::Spice(config) = &mut app
                .session
                .metadata_mut("temporary-spice")
                .unwrap()
                .launch_config
            {
                config.session.credential_lifetime = SpiceCredentialLifetime::Saved;
            }
            app.session
                .metadata_mut("temporary-spice")
                .unwrap()
                .source_connection_id = Some("saved-spice".into());
            assert_eq!(app.serialize_open_tabs().len(), 2);
            assert_eq!(
                app.serialize_open_tabs()[1].connection_id.as_deref(),
                Some("saved-spice")
            );
        });
    }

    fn register_restored_ssh(app: &mut NyaTermApp, id: &str, connection_id: &str) {
        let config = SshSessionConfig {
            name: id.to_string(),
            host: "example.test".to_string(),
            username: "tester".to_string(),
            ..SshSessionConfig::default()
        };
        app.register_session(
            id,
            SessionRuntimeMetadata {
                temporary_encoding: None,
                confirmed_ssh_runtime_mode: None,
                pending_ssh_startup_command: None,
                ssh_config: Some(config.clone()),
                ssh_multiplex_key: None,
                source_connection_id: Some(connection_id.to_string()),
                ai_execution_profile: AiExecutionProfile::Posix,
                launch_config: SessionLaunchConfig::Ssh(Box::new(config)),
                disconnected: true,
            },
        );
    }

    #[test]
    fn confirmed_ssh_mode_drives_view_and_restore_despite_auxiliary_errors() {
        use nyaterm_core::models::ssh_runtime::SshRuntimeMode;
        use nyaterm_transport::SessionEvent;
        for mode in [
            SshRuntimeMode::Standard,
            SshRuntimeMode::Terminal,
            SshRuntimeMode::Sftp,
        ] {
            let root = TestConfigDir::new("nyaterm-confirmed-ssh-mode");
            let mut cx = TestAppContext::single();
            let _cleanup = TestAppCleanup::new(&cx);
            let app = app_with_visible_ssh_session(&mut cx, root.path(), "ssh-mode");
            app.update(&mut cx, |app, cx| {
                let metadata = app.session.metadata_mut("ssh-mode").unwrap();
                metadata.disconnected = false;
                metadata.ai_execution_profile = AiExecutionProfile::Posix;
                metadata.pending_ssh_startup_command = Some(
                    crate::models::StartupCommandRequest::explicit("echo test".into(), 60_000),
                );
                app.session.extend_pending_events([
                    SessionEvent::SshRuntimeModeConfirmed {
                        session_id: "ssh-mode".into(),
                        mode,
                    },
                    SessionEvent::Error {
                        session_id: "ssh-mode".into(),
                        message: "exec request rejected".into(),
                    },
                    SessionEvent::Error {
                        session_id: "ssh-mode".into(),
                        message: "resource probe timed out".into(),
                    },
                    // A stale/duplicate confirmation cannot flip an established mode.
                    SessionEvent::SshRuntimeModeConfirmed {
                        session_id: "ssh-mode".into(),
                        mode: SshRuntimeMode::Sftp,
                    },
                ]);
                app.drain_session_events(cx);
                assert_eq!(
                    app.session_is_sftp_only("ssh-mode"),
                    mode == SshRuntimeMode::Sftp
                );
                let metadata = app.session.metadata("ssh-mode").unwrap();
                assert_eq!(metadata.confirmed_ssh_runtime_mode, Some(mode));
                assert!(metadata.pending_ssh_startup_command.is_none());
                assert_eq!(
                    metadata.ai_execution_profile,
                    if mode == SshRuntimeMode::Sftp {
                        AiExecutionProfile::Disabled
                    } else {
                        AiExecutionProfile::Posix
                    }
                );
                let SessionLaunchConfig::Ssh(restart) = metadata.launch_config_for_restart() else {
                    panic!("SSH launch expected")
                };
                assert_eq!(restart.runtime_mode, mode);
                let info = app.session.session_info("ssh-mode").unwrap();
                let tab = app.serialize_open_tab_for_session(&info);
                assert_eq!(
                    tab.ssh_runtime_mode
                        .as_deref()
                        .and_then(SshRuntimeMode::parse),
                    Some(mode)
                );
                let encoded = serde_json::to_string(&tab).unwrap();
                let decoded: RestorableOpenTab = serde_json::from_str(&encoded).unwrap();
                assert_eq!(decoded.ssh_runtime_mode, tab.ssh_runtime_mode);
            });
        }
    }

    #[test]
    fn last_ssh_restore_completion_restores_persisted_split_after_restart() {
        let source_root = TestConfigDir::new("nyaterm-ssh-split-before-close");
        let restore_root = TestConfigDir::new("nyaterm-ssh-split-after-restart");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let source = app_with_visible_ssh_session(&mut cx, source_root.path(), "before-left");
        let workspace = source.update(&mut cx, |app, cx| {
            let mut settings = app.settings.summary().clone();
            settings.startup_mode = nyaterm_core::models::startup::StartupMode::LastSession;
            settings.startup_restore_window_layout = true;
            app.settings.replace_summary(settings);
            app.session.mark_restore_complete();
            app.shell.set_workspace_pane_layout_restored(true);
            app.shell.complete_terminal_windows_restore();
            app.session
                .metadata_mut("before-left")
                .unwrap()
                .source_connection_id = Some("saved-left".to_string());
            register_restored_ssh(app, "before-right", "saved-right");
            let group = app.shell.terminal_group_for_tab("before-left").unwrap();
            app.dock_tab_on_terminal_window_leaf(
                "before-right".to_string(),
                group,
                TabDockZone::Edge(TabDockEdge::Right),
                cx,
            );
            assert!(app.shell.terminal_windows_is_multi_leaf());
            let mut workspace = WorkspaceRestoreState::empty(app.workspace_id);
            app.capture_workspace_close_snapshot()
                .apply_to(&mut workspace);
            assert_eq!(workspace.sessions.open_tabs.len(), 2);
            assert!(matches!(
                workspace.sessions.terminal_window_layout,
                Some(RestorableTerminalWindowNode::Split { .. })
            ));
            workspace
        });

        let config_dir = restore_root.path().join("config");
        {
            let store = ConnectionStore::open(&config_dir).unwrap();
            let mut settings = store.load_app_settings_summary().unwrap();
            settings.startup_mode = nyaterm_core::models::startup::StartupMode::LastSession;
            settings.startup_restore_window_layout = true;
            store.save_general_settings(&settings).unwrap();
            store
                .save_workspace_restore_manifest(&WorkspaceRestoreManifest::single(workspace))
                .unwrap();
        }
        let saved = {
            let store = ConnectionStore::open(&config_dir).unwrap();
            let manifest = store.load_workspace_restore_manifest().unwrap();
            manifest.most_recent().unwrap().sessions.clone()
        };
        assert!(matches!(
            saved.terminal_window_layout,
            Some(RestorableTerminalWindowNode::Split { .. })
        ));

        let restored = app_with_visible_ssh_session(&mut cx, restore_root.path(), "after-left");
        restored.update(&mut cx, |app, cx| {
            app.session
                .metadata_mut("after-left")
                .unwrap()
                .source_connection_id = Some("saved-left".to_string());
            app.stores.startup_restore.update(cx, |store, _| {
                store.mark_open_tabs_restored();
                store.set_loaded_window_layouts(
                    saved.terminal_window_layout,
                    saved.workspace_pane_layout,
                );
                store.set_queue(saved.open_tabs);
                store.request_focus_handoff();
                assert_eq!(
                    store.pop_next_tab().unwrap().connection_id.as_deref(),
                    Some("saved-left")
                );
                assert_eq!(
                    store.pop_next_tab().unwrap().connection_id.as_deref(),
                    Some("saved-right")
                );
            });
            // Inject the final reconnect completion at the session-registration boundary.
            // SSH wire/authentication is independent of the persisted window layout.
            register_restored_ssh(app, "after-right", "saved-right");
            assert!(!app.session.restore_is_complete());
            assert!(app.stores.startup_restore.read(cx).queue_empty());
            assert!(!app.shell.terminal_windows_is_multi_leaf());
        });
        let cx = &mut session_focus_test_window(&mut cx, &restored);
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        cx.update(|window, cx| {
            restored.update(cx, |app, cx| {
                let placement = app.session.start.allocate_tab_placement(2);
                let preparing_id = app
                    .session
                    .simulate_saved_preparation("preparing", placement);
                assert!(app.session.start_is_busy());
                assert!(app.session.start_has_pending());
                app.resume_startup_restore_if_unlocked(window, cx);
                app.pump_startup_restore_queue(window, cx);
                assert!(!app.pump_startup_restore_queue_if_ready(window, cx));
                assert!(!app.session.restore_is_complete());
                app.session.start.close_pending(&preparing_id);
                app.remote_desktop.restore_pending = Some("pending-remote-desktop".to_string());
                assert!(!app.pump_startup_restore_queue_if_ready(window, cx));
                assert!(!app.session.restore_is_complete());
                app.remote_desktop.restore_pending = None;
                assert!(app.pump_startup_restore_queue_if_ready(window, cx));
                assert!(app.session.restore_is_complete());
                assert!(app.shell.terminal_windows_restore_is_complete());
                app.reconcile_terminal_windows();
                assert!(app.shell.terminal_windows_is_multi_leaf());
                assert_ne!(
                    app.shell.terminal_group_for_tab("after-left"),
                    app.shell.terminal_group_for_tab("after-right")
                );
                assert!(!app.pump_startup_restore_queue_if_ready(window, cx));
                app.ensure_startup_restore_focus_handoff(window, cx);
            });
            let _ = window.draw(cx);
            window.run_next_frame_callbacks(cx);
            assert!(restored.read(cx).terminal.input_focus().is_focused(window));
        });
    }

    #[test]
    fn startup_restore_skips_deferred_serial_devices_and_finishes_the_queue() {
        let root = TestConfigDir::new("nyaterm-serial-skip-restore");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "existing");
        let connections = [
            serde_json::json!({"port": true}),
            serde_json::json!({"baud_rate": true}),
            serde_json::json!({"port": true, "baud_rate": true}),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, prompt)| {
            serde_json::from_value::<SavedConnection>(serde_json::json!({
                "id": format!("board-{index}"), "name": "Board", "type": "serial",
                "port_name": "COM7", "baud_rate": 115200, "connect_prompt": prompt
            }))
            .unwrap()
        })
        .collect::<Vec<_>>();
        let tabs = connections
            .iter()
            .map(|connection| {
                serde_json::from_value::<RestorableOpenTab>(serde_json::json!({
                    "connection_id": connection.id, "session_type": "Serial"
                }))
                .unwrap()
            })
            .collect();
        let cx = &mut session_focus_test_window(&mut cx, &app);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.connection_state.replace_loaded(connections, Vec::new());
                app.stores
                    .startup_restore
                    .update(cx, |store, _| store.set_queue(tabs));
                assert!(!app.session.restore_is_complete());
                let submitted = app.blocking_jobs.metrics().submitted;
                app.pump_startup_restore_queue(window, cx);
                assert!(app.stores.startup_restore.read(cx).queue_empty());
                assert!(app.session.restore_is_complete());
                assert_eq!(app.blocking_jobs.metrics().submitted, submitted);
                assert_eq!(app.session.session_order(), &["existing"]);
                assert!(!app.session.start_has_pending());
                assert!(app.session.dialogs.serial_connect_prompt().is_none());
            });
        });
    }

    #[test]
    fn local_shell_restore_and_new_tabs_share_defaults_but_saved_connections_keep_their_own() {
        let root = TestConfigDir::new("nyaterm-local-shell-restore");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "existing");
        let saved: SavedConnection = serde_json::from_value(serde_json::json!({
            "id":"saved", "name":"Saved", "type":"local_terminal",
            "shell_path":"nyaterm-saved-fixture", "shell_args":"--saved"
        }))
        .unwrap();
        let cx = &mut session_focus_test_window(&mut cx, &app);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let mut settings = app.settings.summary().clone();
                settings.default_local_shell = "nyaterm-default-fixture".into();
                settings.default_local_shell_args = "--default".into();
                app.settings.replace_summary(settings);
                app.connection_state.replace_loaded(vec![saved], Vec::new());
                for (connection_id, expected, arg) in [
                    (None, "nyaterm-default-fixture", "--default"),
                    (Some(""), "nyaterm-default-fixture", "--default"),
                    (Some("saved"), "nyaterm-saved-fixture", "--saved"),
                ] {
                    if let Some(id) = connection_id {
                        let tab: RestorableOpenTab = serde_json::from_value(serde_json::json!({
                            "connection_id":id, "session_type":"Local"
                        }))
                        .unwrap();
                        assert!(app.start_restorable_open_tab(&tab, window, cx));
                    } else {
                        app.start_local_session(window, cx);
                    }
                    let (id, pending) = app.session.start_pending_entries().next().unwrap();
                    let Some(SessionLaunchConfig::Local(config)) = pending.launch_config.as_ref()
                    else {
                        panic!("expected local session");
                    };
                    assert_eq!(config.shell_path.as_deref(), Some(expected));
                    assert_eq!(config.shell_args, [arg]);
                    app.close_pending_session_start(id.clone(), cx);
                }
            });
        });
    }

    #[test]
    fn startup_restore_skips_a_connection_changed_to_mstsc_without_creating_a_tab() {
        let root = TestConfigDir::new("nyaterm-mstsc-skip-restore");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "existing");
        let saved: SavedConnection = serde_json::from_value(serde_json::json!({
            "id":"mstsc", "name":"External RDP", "type":"rdp", "host":"example.test", "backend":"mstsc"
        })).unwrap();
        let tab: RestorableOpenTab = serde_json::from_value(serde_json::json!({
            "connection_id":"mstsc", "session_type":"RDP"
        }))
        .unwrap();
        let cx = &mut session_focus_test_window(&mut cx, &app);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.connection_state.replace_loaded(vec![saved], Vec::new());
                let submitted = app.blocking_jobs.metrics().submitted;
                assert!(!app.start_restorable_open_tab(&tab, window, cx));
                assert_eq!(app.blocking_jobs.metrics().submitted, submitted);
                assert_eq!(app.session.session_order(), &["existing"]);
                assert!(!app.remote_desktop.has_sessions());
                assert!(!app.session.start_has_pending());
            });
        });
    }
    #[test]
    fn startup_restore_rejects_account_source_without_an_account_id_for_remote_desktops() {
        for (protocol, session_type, mut fixture) in [
            ("rdp", "RDP", serde_json::json!({})),
            ("vnc", "VNC", serde_json::json!({})),
            (
                "spice",
                "SPICE",
                serde_json::json!({"endpoint":{"host":"127.0.0.1","port":5930}}),
            ),
        ] {
            let root = TestConfigDir::new("nyaterm-remote-missing-account-restore");
            let mut cx = TestAppContext::single();
            let _cleanup = TestAppCleanup::new(&cx);
            let app = app_with_visible_local_session(&mut cx, root.path(), "existing");
            fixture["id"] = serde_json::json!("saved");
            fixture["name"] = serde_json::json!("Saved");
            fixture["type"] = serde_json::json!(protocol);
            fixture["username"] = serde_json::json!("user");
            if protocol != "spice" {
                fixture["host"] = serde_json::json!("127.0.0.1");
                fixture["port"] = serde_json::json!(protocol_port(protocol));
            }
            fixture["auth"] = serde_json::json!({
                "mode": "password",
                "password_source": "account",
                "password": "stale-fixture"
            });
            let saved: SavedConnection = serde_json::from_value(fixture).unwrap();
            let tab: RestorableOpenTab = serde_json::from_value(serde_json::json!({
                "connection_id": "saved",
                "session_type": session_type,
            }))
            .unwrap();
            let cx = &mut session_focus_test_window(&mut cx, &app);
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.connection_state.replace_loaded(vec![saved], Vec::new());
                    assert!(!app.start_restorable_open_tab(&tab, window, cx));
                    assert_eq!(app.session.session_order(), &["existing"]);
                    assert!(!app.remote_desktop.has_sessions());
                    assert!(app.remote_desktop.restore_pending.is_none());
                    assert!(!app.session.start_has_pending());
                });
            });
        }
    }

    fn protocol_port(protocol: &str) -> u16 {
        match protocol {
            "rdp" => 3389,
            "vnc" => 5900,
            _ => 5930,
        }
    }

    #[test]
    fn specified_startup_waits_for_unlock_skips_unavailable_targets_and_never_replays() {
        use nyaterm_core::models::startup::{StartupMode, StartupTarget};
        let root = TestConfigDir::new("nyaterm-specified-startup");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "existing");
        app.update(&mut cx, |app, cx| {
            app.session.remove_session_catalog("existing");
            let mut settings = app.settings.summary().clone();
            settings.startup_mode = StartupMode::Specified;
            settings.startup_targets = vec![
                StartupTarget::connection("missing"),
                StartupTarget::connection("board"),
            ];
            app.settings.replace_summary(settings);
            let serial: SavedConnection = serde_json::from_value(serde_json::json!({
                "id":"board", "name":"Board", "type":"serial", "connect_prompt":{"port":true}
            }))
            .unwrap();
            app.connection_state
                .replace_loaded(vec![serial], Vec::new());
            app.security.activate_screen_lock(String::new());
            app.stores.startup_restore.update(cx, |store, _| {
                store.configure_specified_startup(true);
                store.set_loaded_open_tabs(vec![RestorableOpenTab::with_leaf_root(
                    "old shell",
                    "Local",
                    None,
                    None,
                    None,
                )]);
            });
        });
        let cx = &mut session_focus_test_window(&mut cx, &app);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let submitted = app.blocking_jobs.metrics().submitted;
                app.resume_startup_restore_if_unlocked(window, cx);
                assert!(!app.stores.startup_restore.read(cx).open_tabs_restored());
                app.security.deactivate_screen_lock();
                app.resume_startup_restore_if_unlocked(window, cx);
                assert!(app.session.restore_is_complete());
                assert!(app.session.ordered_sessions().is_empty());
                assert!(app.shell.terminal_windows_restore_is_complete());
                assert!(app.shell.workspace_layout_restore_is_settled());
                app.stores.startup_restore.update(cx, |store, _| {
                    assert!(store.specified_started());
                    assert_eq!(store.specified_skipped(), 2);
                    assert!(store.take_loaded_open_tabs().is_none());
                    assert_eq!(store.take_loaded_terminal_window_layout(), Some(None));
                });
                app.resume_startup_restore_if_unlocked(window, cx);
                assert!(!app.pump_startup_restore_queue_if_ready(window, cx));
                assert_eq!(app.blocking_jobs.metrics().submitted, submitted);
                assert!(app.session.dialogs.serial_connect_prompt().is_none());
            })
        });
    }

    #[test]
    fn startup_queue_drains_many_missing_connections_without_recursive_calls() {
        let root = TestConfigDir::new("nyaterm-startup-missing-batch");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "existing");
        let cx = &mut session_focus_test_window(&mut cx, &app);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.stores.startup_restore.update(cx, |store, _| {
                    store.begin_specified(0);
                    store.set_queue(
                        (0..2048)
                            .map(|index| {
                                RestorableOpenTab::with_leaf_root(
                                    "missing",
                                    "SSH",
                                    Some(format!("missing-{index}")),
                                    None,
                                    None,
                                )
                            })
                            .collect(),
                    );
                });
                app.pump_startup_restore_queue(window, cx);
                assert!(app.session.restore_is_complete());
                assert!(app.stores.startup_restore.read(cx).queue_empty());
                assert_eq!(
                    app.stores.startup_restore.read(cx).specified_skipped(),
                    2048
                );
            })
        });
    }
}
