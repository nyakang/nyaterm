use nyaterm_i18n::t;

use gpui::{AppContext as _, Context, Focusable as _, Window};
use nyaterm_ui::NyaCommandState;

use crate::entities::{OverlayStore, QuickSwitchState};
use crate::features::{NyaTermApp, formatting::session_kind_label, formatting::short_id};
use crate::models::{QuickSwitchItem, SessionLaunchConfig};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WorkspaceSurfaceFocusTarget {
    Terminal,
    RemoteDesktop,
}

fn workspace_surface_focus_target(
    active_session_id: Option<&str>,
    is_remote_desktop: impl FnOnce(&str) -> bool,
) -> WorkspaceSurfaceFocusTarget {
    if active_session_id.is_some_and(is_remote_desktop) {
        WorkspaceSurfaceFocusTarget::RemoteDesktop
    } else {
        WorkspaceSurfaceFocusTarget::Terminal
    }
}

impl NyaTermApp {
    pub(in crate::features) fn quick_switch_state(
        &self,
        cx: &mut Context<Self>,
    ) -> QuickSwitchState {
        self.stores
            .overlays
            .read_with(cx, |store, _| store.quick_switch().clone())
    }

    pub(in crate::features) fn quick_switch_open(&self, cx: &mut Context<Self>) -> bool {
        self.quick_switch_state(cx).is_open()
    }

    pub(in crate::features) fn update_quick_switch_state(
        &mut self,
        cx: &mut Context<Self>,
        update: impl FnOnce(&mut OverlayStore) -> bool,
    ) -> bool {
        let changed = self.stores.overlays.update(cx, |store, cx| {
            let changed = update(store);
            if changed {
                cx.notify();
            }
            changed
        });
        if changed {
            cx.notify();
        }
        changed
    }

    pub(in crate::features) fn open_quick_switch(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let command_state = cx.new(|cx| NyaCommandState::new(window, cx));
        let view = self.new_quick_switch_view(command_state.clone(), cx);
        self.update_quick_switch_state(cx, |store| {
            store.open_quick_switch(command_state.clone());
            store.set_quick_switch_view(view);
            true
        });
        command_state.update(cx, |state, cx| state.focus(window, cx));
        self.shell.set_status("quick switch opened".to_string());
        cx.notify();
    }

    pub(in crate::features) fn close_quick_switch(&mut self, cx: &mut Context<Self>) {
        self.update_quick_switch_state(cx, |store| store.close_quick_switch());
        self.shell.set_status("quick switch closed".to_string());
        cx.notify();
    }

    pub(in crate::features) fn dismiss_quick_switch(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_quick_switch(cx);
        self.focus_active_workspace_surface(window, cx);
    }

    pub(in crate::features) fn focus_active_workspace_surface(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(key) = self.active_workspace_tab() {
            match crate::models::WorkspaceTabId::from_layout_key(&key) {
                // The page owns the keyboard inside its own child window, so
                // returning to it means asking the host to take the platform
                // focus back; a terminal needs nothing beyond the GPUI focus the
                // caller installs. A tab without a live helper keeps the old
                // fallthrough, so its own chrome can still be typed into.
                crate::models::WorkspaceTabId::Browser(id) => {
                    if self.request_browser_focus(&id) {
                        self.request_browser_surface_sync(window, true, cx);
                        return;
                    }
                }
                crate::models::WorkspaceTabId::Editor(id) => {
                    if let Some(view) = self.transfer.workspace_editor_view(&id) {
                        view.update(cx, |view, cx| view.focus(window, cx));
                        return;
                    }
                }
                crate::models::WorkspaceTabId::FileManager(id) => {
                    if let Some(view) = self.file_manager.workspace(&id) {
                        window.focus(&view.read(cx).focus_handle(cx), cx);
                        return;
                    }
                }
                crate::models::WorkspaceTabId::Plugin(key) => {
                    if let Some(detail) = self.plugins.details.get(&key) {
                        let focus = detail.read(cx).focus.clone();
                        window.focus(&focus, cx);
                    }
                    return;
                }
                crate::models::WorkspaceTabId::Settings => {
                    let focus = self.settings_panel.read(cx).focus_handle(cx);
                    if !focus.contains_focused(window, cx) {
                        window.focus(&focus, cx);
                    }
                    return;
                }
                crate::models::WorkspaceTabId::Assets
                | crate::models::WorkspaceTabId::Monitoring => return,
                crate::models::WorkspaceTabId::Note(id) => {
                    self.focus_note_editor(&id, window, cx);
                    return;
                }
                crate::models::WorkspaceTabId::Session(_) => {}
            }
        }
        match workspace_surface_focus_target(self.session.active_id(), |session_id| {
            self.remote_desktop.is_session(session_id)
        }) {
            WorkspaceSurfaceFocusTarget::RemoteDesktop => {
                window.focus(self.remote_desktop.focus(), cx)
            }
            WorkspaceSurfaceFocusTarget::Terminal => window.focus(self.terminal.input_focus(), cx),
        }
    }

    pub(in crate::features) fn quick_switch_session_items(&self) -> Vec<QuickSwitchItem> {
        let sessions = self.ordered_tab_ids();
        let active_tab = self
            .selected_session_strip_tab(&self.current_terminal_group())
            .map(|id| id.layout_key());
        let mut session_items = Vec::new();
        for session in sessions
            .iter()
            .filter_map(|id| self.session.session_info(id))
        {
            let title = self.session.display_name_by_info(&session);
            let active = active_tab.as_deref() == Some(session.id.as_str());
            let mut subtitle = format!(
                "{} - {}",
                session_kind_label(session.kind),
                short_id(&session.id)
            );
            if let Some(path) = session.working_dir.as_ref() {
                subtitle.push_str(" - ");
                subtitle.push_str(&path.display().to_string());
            }
            session_items.push(QuickSwitchItem::Session {
                title,
                subtitle,
                active,
                endpoint: self.session.metadata(&session.id).and_then(|metadata| {
                    match &metadata.launch_config {
                        SessionLaunchConfig::Et(config) => {
                            Some((config.ssh.host.as_str(), config.ssh.port))
                        }
                        SessionLaunchConfig::Mosh(config) => {
                            Some((config.ssh.host.as_str(), config.ssh.port))
                        }
                        SessionLaunchConfig::Ssh(config) => {
                            Some((config.host.as_str(), config.port))
                        }
                        SessionLaunchConfig::Sftp(config) => {
                            Some((config.ssh.host.as_str(), config.ssh.port))
                        }
                        SessionLaunchConfig::Telnet(config) => {
                            Some((config.host.as_str(), config.port))
                        }
                        SessionLaunchConfig::Rdp(config) => {
                            Some((config.session.host.as_str(), config.session.port))
                        }
                        SessionLaunchConfig::Spice(config) => config.public_endpoint(),
                        SessionLaunchConfig::Vnc(config) => {
                            Some((config.host.as_str(), config.port))
                        }
                        SessionLaunchConfig::Ftp(config) => {
                            Some((config.host.as_str(), config.port))
                        }
                        SessionLaunchConfig::AdbShell(_)
                        | SessionLaunchConfig::AdbFiles(_)
                        | SessionLaunchConfig::AdbScreen(_)
                        | SessionLaunchConfig::Local(_)
                        | SessionLaunchConfig::Serial(_) => None,
                    }
                    .map(|(host, port)| (host.to_owned(), port))
                }),
                id: session.id,
            });
        }

        let order = self.workspace_tab_ids();
        let mut positions = std::collections::HashMap::with_capacity(order.len());
        for (index, key) in order.iter().enumerate() {
            positions.entry(key.as_str()).or_insert(index);
            match crate::models::WorkspaceTabId::from_layout_key(key) {
                crate::models::WorkspaceTabId::Editor(id) => {
                    if let Some(document) = self.transfer.editor_tab_snapshot(&id) {
                        session_items.push(QuickSwitchItem::Session {
                            active: active_tab.as_deref() == Some(key.as_str()),
                            id: key.clone(),
                            title: document.name,
                            subtitle: document.remote_path,
                            endpoint: None,
                        });
                    }
                }
                crate::models::WorkspaceTabId::FileManager(id) => {
                    session_items.push(QuickSwitchItem::Session {
                        active: active_tab.as_deref() == Some(key.as_str()),
                        id: key.clone(),
                        title: t!("fileManager.tabTitle").to_string(),
                        subtitle: id,
                        endpoint: None,
                    });
                }
                crate::models::WorkspaceTabId::Plugin(id) => {
                    session_items.push(QuickSwitchItem::Session {
                        active: active_tab.as_deref() == Some(key.as_str()),
                        id: key.clone(),
                        title: id.id(),
                        subtitle: t!("plugins.title").to_string(),
                        endpoint: None,
                    });
                }
                crate::models::WorkspaceTabId::Settings => {
                    session_items.push(QuickSwitchItem::Session {
                        active: active_tab.as_deref() == Some(key.as_str()),
                        id: key.clone(),
                        title: t!("settings.title").to_string(),
                        subtitle: t!("settings.title").to_string(),
                        endpoint: None,
                    });
                }
                crate::models::WorkspaceTabId::Assets => {
                    session_items.push(QuickSwitchItem::Session {
                        active: active_tab.as_deref() == Some(key.as_str()),
                        id: key.clone(),
                        title: t!("assets.title").to_string(),
                        subtitle: t!("assets.title").to_string(),
                        endpoint: None,
                    });
                }
                crate::models::WorkspaceTabId::Monitoring => {
                    session_items.push(QuickSwitchItem::Session {
                        active: active_tab.as_deref() == Some(key.as_str()),
                        id: key.clone(),
                        title: t!("monitoring.title").to_string(),
                        subtitle: t!("monitoring.title").to_string(),
                        endpoint: None,
                    });
                }
                crate::models::WorkspaceTabId::Note(id) => {
                    session_items.push(QuickSwitchItem::Session {
                        active: active_tab.as_deref() == Some(key.as_str()),
                        id: key.clone(),
                        title: self
                            .notes
                            .node(&id)
                            .map(|(_, _, title)| title)
                            .unwrap_or_else(|| t!("panel.notes").to_string()),
                        subtitle: t!("panel.notes").to_string(),
                        endpoint: None,
                    });
                }
                crate::models::WorkspaceTabId::Browser(id) => {
                    session_items.push(QuickSwitchItem::Session {
                        active: active_tab.as_deref() == Some(key.as_str()),
                        id: key.clone(),
                        title: self.browser_tab_title(&id),
                        subtitle: t!("browser.openExternal").to_string(),
                        endpoint: None,
                    });
                }
                crate::models::WorkspaceTabId::Session(_) => {}
            }
        }
        session_items.sort_by_cached_key(|item| {
            positions
                .get(item.id().as_str())
                .copied()
                .unwrap_or(usize::MAX)
        });
        let mut transient_items = self
            .session
            .start_pending_entries()
            .filter(|(_, pending)| pending.reconnect_session_id.is_none())
            .map(|(request_id, pending)| {
                let insert_index = quick_switch_transient_insert_index(
                    sessions.len(),
                    pending.insert_index,
                    pending
                        .after_session_id
                        .as_deref()
                        .and_then(|after_id| sessions.iter().position(|id| *id == after_id)),
                );
                let title = pending
                    .custom_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .unwrap_or(&pending.connection_name)
                    .to_string();
                (
                    insert_index,
                    pending.requested_at,
                    pending.connection_name.clone(),
                    QuickSwitchItem::Pending {
                        request_id: request_id.clone(),
                        title,
                        subtitle: format!(
                            "{} - {}",
                            t!("sessionQuickSwitcher.connecting"),
                            session_kind_label(pending.kind)
                        ),
                        active: self.session.start_request_is_active(request_id),
                        failed: false,
                        search_detail: None,
                    },
                )
            })
            .chain(
                self.session
                    .start_failed_entries()
                    .map(|(request_id, failed)| {
                        let pending = &failed.pending;
                        let insert_index = quick_switch_transient_insert_index(
                            sessions.len(),
                            pending.insert_index,
                            pending.after_session_id.as_deref().and_then(|after_id| {
                                sessions.iter().position(|id| *id == after_id)
                            }),
                        );
                        let title = pending
                            .custom_name
                            .as_deref()
                            .map(str::trim)
                            .filter(|name| !name.is_empty())
                            .unwrap_or(&pending.connection_name)
                            .to_string();
                        (
                            insert_index,
                            pending.requested_at,
                            pending.connection_name.clone(),
                            QuickSwitchItem::Pending {
                                request_id: request_id.clone(),
                                title,
                                subtitle: format!(
                                    "{} - {}",
                                    if self.session.start_request_cancelled(request_id) {
                                        t!("terminal.connectionCancelled")
                                    } else {
                                        t!("terminal.connectionFailed")
                                    },
                                    session_kind_label(pending.kind)
                                ),
                                active: self.session.start_request_is_active(request_id),
                                failed: true,
                                search_detail: Some(failed.error.clone()),
                            },
                        )
                    }),
            )
            .collect::<Vec<_>>();
        transient_items.sort_by(|left, right| {
            left.0
                .cmp(&right.0)
                .then(left.1.cmp(&right.1))
                .then(left.2.cmp(&right.2))
        });
        for (offset, (insert_index, _, _, item)) in transient_items.into_iter().enumerate() {
            session_items.insert((insert_index + offset).min(session_items.len()), item);
        }

        session_items
    }

    pub(in crate::features) fn quick_switch_connection_items(&self) -> Vec<QuickSwitchItem> {
        let mut connections = self
            .connection_state
            .connections()
            .iter()
            .collect::<Vec<_>>();
        connections.sort_by_cached_key(|connection| {
            (connection.name.to_ascii_lowercase(), connection.id.clone())
        });
        connections
            .into_iter()
            .map(|connection| QuickSwitchItem::Connection {
                title: connection.name.clone(),
                subtitle: format!("{} - {}", connection.kind_label(), connection.endpoint()),
                connection: std::sync::Arc::new(connection.clone()),
            })
            .collect()
    }

    #[cfg(test)]
    pub(in crate::features) fn quick_switch_items(&self) -> Vec<QuickSwitchItem> {
        let mut items = self.quick_switch_session_items();
        items.extend(self.quick_switch_connection_items());
        items
    }

    pub(in crate::features) fn select_quick_switch_item(
        &mut self,
        item: QuickSwitchItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let command_focus = window.focused(cx);
        self.close_quick_switch(cx);

        match item {
            QuickSwitchItem::Extension { contribution, .. } => {
                let current = self
                    .plugins
                    .panel
                    .read(cx)
                    .catalog(cx)
                    .contributions
                    .into_iter()
                    .find(|current| {
                        current.id == contribution.id
                            && current.plugin_id == contribution.plugin_id
                            && current.revision == contribution.revision
                    });
                if let Some(current) = current {
                    self.open_panel(crate::models::NavItem::Plugins, cx);
                    self.plugins
                        .panel
                        .update(cx, |panel, cx| panel.run_contribution(current, None, cx));
                }
            }
            QuickSwitchItem::Session { id, .. } => {
                self.select_session(id, cx);
            }
            QuickSwitchItem::Connection { connection, .. } => {
                if let Some(current) = self
                    .connection_state
                    .connections()
                    .iter()
                    .find(|current| current.id == connection.id)
                    .cloned()
                {
                    self.start_saved_connection(current, window, cx);
                }
            }
            QuickSwitchItem::Pending {
                request_id, failed, ..
            } => {
                if failed {
                    self.select_failed_session_start(request_id, cx);
                } else {
                    self.select_pending_session_start(request_id, cx);
                }
                cx.notify();
            }
        }
        if window.focused(cx) == command_focus {
            self.focus_active_workspace_surface(window, cx);
        }
    }
}

pub(in crate::features) mod quick_switch_search;
#[cfg(test)]
use quick_switch_search::filter_quick_switch_items;

fn quick_switch_transient_insert_index(
    session_count: usize,
    insert_index: Option<usize>,
    after_position: Option<usize>,
) -> usize {
    insert_index
        .or_else(|| after_position.map(|position| position + 1))
        .unwrap_or(session_count)
        .min(session_count)
}

#[cfg(test)]
mod tests {
    use super::{
        WorkspaceSurfaceFocusTarget, filter_quick_switch_items,
        quick_switch_transient_insert_index, workspace_surface_focus_target,
    };
    use crate::models::QuickSwitchItem;

    fn session_item(
        index: usize,
        title: impl Into<String>,
        subtitle: impl Into<String>,
    ) -> QuickSwitchItem {
        let subtitle = subtitle.into();
        let endpoint = subtitle
            .parse::<std::net::Ipv4Addr>()
            .ok()
            .map(|_| (subtitle.clone(), 22));
        QuickSwitchItem::Session {
            id: format!("session-{index}"),
            title: title.into(),
            subtitle,
            active: false,
            endpoint,
        }
    }

    #[test]
    fn empty_query_keeps_catalog_order_and_limits_results_to_fifty() {
        let items = (0..60)
            .map(|index| session_item(index, format!("Session {index}"), "Local"))
            .collect();

        let filtered = filter_quick_switch_items(items, "   ");

        assert_eq!(filtered.len(), 50);
        assert_eq!(
            filtered.first().map(QuickSwitchItem::title),
            Some("Session 0")
        );
        assert_eq!(
            filtered.last().map(QuickSwitchItem::title),
            Some("Session 49")
        );
    }

    #[test]
    fn non_empty_query_uses_search_text_and_limits_fuzzy_results() {
        let mut items = (0..60)
            .map(|index| session_item(index, format!("Server {index}"), "needle target"))
            .collect::<Vec<_>>();
        items.push(session_item(99, "Unrelated", "nothing here"));

        let filtered = filter_quick_switch_items(items, "needle");

        assert_eq!(filtered.len(), 50);
        assert!(
            filtered
                .iter()
                .all(|item| item.subtitle() == "needle target")
        );
    }

    #[test]
    fn numeric_ip_fragment_matches_contiguous_digits_only() {
        let items = vec![
            session_item(0, "Alpha", "10.26.21.28"),
            session_item(1, "Beta", "10.26.113.28"),
            session_item(2, "Gamma", "192.168.1.28"),
        ];

        let matched: Vec<String> = filter_quick_switch_items(items, "2128")
            .iter()
            .map(|item| item.subtitle().to_string())
            .collect();

        assert_eq!(matched, vec!["10.26.21.28".to_string()]);
    }

    #[test]
    fn numeric_ip_fragment_with_dots_also_matches() {
        let items = vec![
            session_item(0, "Alpha", "10.26.21.28"),
            session_item(1, "Beta", "10.26.113.28"),
        ];

        let matched: Vec<String> = filter_quick_switch_items(items, "10.26.21")
            .iter()
            .map(|item| item.subtitle().to_string())
            .collect();

        assert_eq!(matched, vec!["10.26.21.28".to_string()]);
    }

    #[test]
    fn numeric_query_matches_digits_anywhere_in_search_text() {
        let items = vec![
            session_item(0, "node2128", "Local"),
            session_item(1, "other", "10.26.113.28"),
        ];
        let matched: Vec<String> = filter_quick_switch_items(items, "2128")
            .iter()
            .map(|item| item.title().to_string())
            .collect();
        assert_eq!(matched, vec!["node2128".to_string()]);
    }

    #[test]
    fn transient_items_follow_workspace_tab_insertion_rules() {
        assert_eq!(quick_switch_transient_insert_index(3, None, None), 3);
        assert_eq!(quick_switch_transient_insert_index(3, None, Some(0)), 1);
        assert_eq!(quick_switch_transient_insert_index(3, Some(2), Some(0)), 2);
        assert_eq!(quick_switch_transient_insert_index(3, Some(99), None), 3);
    }

    #[test]
    fn workspace_focus_targets_terminal_or_remote_desktop_by_active_session() {
        assert_eq!(
            workspace_surface_focus_target(None, |_| true),
            WorkspaceSurfaceFocusTarget::Terminal
        );
        assert_eq!(
            workspace_surface_focus_target(Some("ssh"), |_| false),
            WorkspaceSurfaceFocusTarget::Terminal
        );
        assert_eq!(
            workspace_surface_focus_target(Some("rdp-or-vnc"), |_| true),
            WorkspaceSurfaceFocusTarget::RemoteDesktop
        );
    }
}
