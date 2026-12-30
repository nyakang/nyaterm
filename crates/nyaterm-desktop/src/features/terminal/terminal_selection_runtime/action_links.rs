use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, ClickEvent, ClipboardItem, Context, MouseMoveEvent, Pixels, Point, Window,
};

use crate::action_links::{
    ActionLinkAction, ActionLinkKind, ActionLinkMatch, ActionLinkNetworkTool, ActionLinkPlatform,
    ActionLinkTarget, actions_for_match_on, match_at_offset,
};
use crate::features::NyaTermApp;
use crate::features::networktools::host_scan::open_target::matching_connection_for_text_endpoint;
use crate::features::session::SavedConnectionStartOptions;
use crate::features::terminal::terminal_runtime::{
    TERMINAL_INPUT_LATENCY_WINDOW, TERMINAL_USER_SCROLL_ACTIVE_WINDOW,
};
use crate::models::{
    ActionLinkMenuAction, ActionLinkMenuState, ActionLinkTooltipState, SessionLaunchConfig,
    TerminalPerformanceMode, terminal_action_link_matcher_key,
    terminal_expensive_interactions_enabled,
};
use crate::terminal::terminal_byte_index_for_cell_col;
use nyaterm_connections_gpui::models::ConnectionKindTab;
use nyaterm_core::action_links::connection_kind_for_port;
use nyaterm_core::models::connection_batch::ConnectionBatchKind;
use nyaterm_core::terminal::input_tracker::known_terminal_prompt_prefix;
use nyaterm_core::terminal::shell_prompt::classify_shell_prompt;
use nyaterm_remote_ops::host::HostOs;
use nyaterm_transport::local_shell::LocalShellPathStyle;

fn action_link_hover_should_yield_to_terminal_latency(
    last_input_at: Option<Instant>,
    last_user_scroll_at: Option<Instant>,
    visual_scroll_active: bool,
    now: Instant,
) -> bool {
    last_input_at
        .is_some_and(|last| now.saturating_duration_since(last) < TERMINAL_INPUT_LATENCY_WINDOW)
        || (visual_scroll_active
            && last_user_scroll_at.is_some_and(|last| {
                now.saturating_duration_since(last) < TERMINAL_USER_SCROLL_ACTIVE_WINDOW
            }))
}

/// Hover dwell before an action-link tooltip appears (Tauri ActionLinkTooltip).
const ACTION_LINK_TOOLTIP_DELAY: Duration = Duration::from_millis(250);

impl NyaTermApp {
    pub(in crate::features) fn clear_action_link_tooltip(&mut self, cx: &mut Context<Self>) {
        let visible_changed = self.clear_action_link_tooltip_state();
        if visible_changed {
            cx.notify();
        }
    }

    fn clear_action_link_tooltip_state(&mut self) -> bool {
        clear_action_link_tooltip_state(
            &mut self.terminal.menus.action_link_tooltip,
            &mut self.terminal.menus.action_link_hover_pending,
        )
    }

    /// Promote the hover this timer was armed for. Returns whether anything visible
    /// changed.
    ///
    /// `generation` is the arming timer's own; a hover that has since moved on has
    /// bumped it, so the stale timer returns without touching anything and the newer
    /// hover's timer does the work. This is the `hover.begin` / `hover.activate`
    /// shape used by the resize handles, and it means the timer is the deadline
    /// rather than something that re-reads the clock to see whether it should have
    /// fired.
    fn apply_action_link_tooltip_delay(&mut self, generation: u64) -> bool {
        let pending = self.terminal.menus.action_link_hover_pending.clone();
        if !action_link_tooltip_timer_is_current(
            pending.as_ref().map(|(_, generation, _)| *generation),
            generation,
        ) {
            return false;
        }
        let Some((key, _, tip)) = pending else {
            return false;
        };
        self.terminal.menus.action_link_hover_pending = None;
        if !self.action_link_tooltip_has_visible_source(&tip) {
            return self.clear_action_link_tooltip_state();
        }
        // Only show if still matching the pending key (not superseded).
        if self
            .terminal
            .menus
            .action_link_tooltip
            .as_ref()
            .is_some_and(|current| current.match_key == key)
        {
            return true;
        }
        self.terminal.menus.action_link_tooltip = Some(tip);
        true
    }

    pub(in crate::features) fn action_link_tooltip_has_visible_source(
        &self,
        tip: &ActionLinkTooltipState,
    ) -> bool {
        self.terminal_session_at_point(Point::new(tip.x, tip.y))
            .flatten()
            .as_deref()
            == Some(tip.session_id.as_str())
    }

    pub(in crate::features) fn update_action_link_hover(
        &mut self,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.summary().terminal_action_links_enabled
            || self.runtime_output_pressure_active()
        {
            self.clear_action_link_tooltip(cx);
            return;
        }
        // Hide while menus are open or while selecting text.
        if self.terminal.menus.action_link_menu.is_some()
            || self.terminal.selection.dragging
            || self.translation.dialog_is_open()
        {
            self.clear_action_link_tooltip(cx);
            return;
        }
        let now = Instant::now();
        let hover_session = self.terminal_session_at_point(event.position);
        let hover_session_id = hover_session
            .as_ref()
            .and_then(|session| session.as_deref());
        let visual_scroll_active = hover_session_id
            .filter(|session_id| !session_id.is_empty())
            .is_some_and(|session_id| {
                self.terminal_visual_scroll_active_for_session(Some(session_id))
            });
        if action_link_hover_should_yield_to_terminal_latency(
            self.shell.last_terminal_input_at(),
            self.shell.last_terminal_user_scroll_at(),
            visual_scroll_active,
            now,
        ) {
            self.clear_action_link_tooltip(cx);
            return;
        }
        let Some((item, actions)) = self.action_link_at_point(event.position, cx) else {
            self.clear_action_link_tooltip(cx);
            return;
        };
        if actions.is_empty() {
            self.clear_action_link_tooltip(cx);
            return;
        }
        let default = actions
            .iter()
            .find(|action| action.is_default)
            .cloned()
            .or_else(|| actions.first().cloned());
        let Some(default) = default else {
            self.clear_action_link_tooltip(cx);
            return;
        };
        let Some(session_id) = hover_session.flatten() else {
            self.clear_action_link_tooltip(cx);
            return;
        };
        let match_key = format!(
            "{}|{}|{}|{}|{}",
            session_id,
            item.kind.label(),
            item.value,
            item.start,
            item.end
        );
        let next = ActionLinkTooltipState {
            session_id,
            x: event.position.x,
            y: event.position.y,
            default_action: default,
            has_more_actions: actions.len() > 1,
            match_key: match_key.clone(),
        };
        // Already visible for this link: track position.
        if let Some(current) = self.terminal.menus.action_link_tooltip.as_ref()
            && current.match_key == match_key
        {
            return;
        }
        // Pending same link: update the tooltip its timer will show, keeping that
        // timer's generation so the delay is not restarted by mouse movement.
        if let Some((key, generation, _)) = self.terminal.menus.action_link_hover_pending.clone()
            && key == match_key
        {
            self.terminal.menus.action_link_hover_pending = Some((match_key, generation, next));
            return;
        }
        // New link under cursor: start the delay (Tauri ActionLinkTooltip). The idle
        // plane used to poll for this, which also meant a hovered link had to be named
        // in `runtime_quiet_tick_allowed` to be noticed at all.
        let visible_changed = self.terminal.menus.action_link_tooltip.take().is_some();
        self.terminal.menus.action_link_hover_generation = self
            .terminal
            .menus
            .action_link_hover_generation
            .wrapping_add(1);
        let generation = self.terminal.menus.action_link_hover_generation;
        self.terminal.menus.action_link_hover_pending = Some((match_key, generation, next));
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(ACTION_LINK_TOOLTIP_DELAY)
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.apply_action_link_tooltip_delay(generation) {
                    cx.notify();
                }
            });
        })
        .detach();
        if visible_changed {
            cx.notify();
        }
    }

    /// Platform whose command spelling applies to an action link.
    ///
    /// This is about where the command executes, not where NyaTerm runs: a
    /// Current prompt evidence precedes launch hints: local WSL and nested SSH
    /// commands can execute on a different platform than the application.
    fn action_link_platform_for_session(&self, session_id: Option<&str>) -> ActionLinkPlatform {
        let Some(session_id) = session_id.filter(|id| !id.is_empty()) else {
            return ActionLinkPlatform::default();
        };
        let snapshot = self.terminal_snapshot_for_session(Some(session_id), 0);
        let prompt_row = self
            .terminal
            .editing
            .sessions
            .get(session_id)
            .and_then(|state| state.mapping.as_ref())
            .and_then(|mapping| mapping.cells.first())
            .map_or(snapshot.cursor.row, |cell| cell.row);
        if let Some(platform) = snapshot
            .row(prompt_row)
            .and_then(|row| known_terminal_prompt_prefix(&row.text))
            .and_then(classify_shell_prompt)
            .and_then(|prompt| prompt.platform)
        {
            return platform;
        }
        if let Some(platform) = self
            .commands
            .command_context(session_id)
            .and_then(|context| context.dialect.action_link_platform())
        {
            return platform;
        }
        if self.session.metadata(session_id).is_some_and(|metadata| {
            matches!(&metadata.launch_config, SessionLaunchConfig::Local(config)
                if config.shell_path.as_deref().is_some_and(|program|
                    LocalShellPathStyle::from_program(program) == LocalShellPathStyle::Wsl))
        }) {
            return ActionLinkPlatform::Posix;
        }
        let local_session = self.session.metadata(session_id).is_some_and(|metadata| {
            matches!(metadata.launch_config, SessionLaunchConfig::Local(_))
        });
        if local_session {
            return if HostOs::local() == HostOs::Windows {
                ActionLinkPlatform::Windows
            } else {
                ActionLinkPlatform::Posix
            };
        }
        ActionLinkPlatform::default()
    }

    pub(in crate::features) fn action_link_at_point(
        &self,
        position: Point<Pixels>,
        cx: &App,
    ) -> Option<(ActionLinkMatch, Vec<ActionLinkAction>)> {
        if !self.settings.summary().terminal_action_links_enabled {
            return None;
        }
        let session_id = self.terminal_session_at_point(position)?;
        let session_id = session_id.as_deref();
        if !self.terminal_expensive_interactions_enabled_for_session(session_id) {
            return None;
        }
        // Only hit-test when the pointer is over the painted terminal content area.
        let bounds = self.terminal_surface_bounds_for_session(session_id)?;
        let (cell_w, cell_h) = self.terminal_cell_size();
        let insets = self.terminal_content_insets_for_bounds(session_id, bounds);
        let gutter = self.terminal_gutter_width_px_for_session(session_id);
        let local_x = f32::from(position.x - bounds.origin.x) - insets.left - gutter;
        let local_y = f32::from(position.y - bounds.origin.y) - insets.top;
        if local_x < 0. || local_y < 0. {
            return None;
        }
        let (rows, cols) = self.terminal_grid_size_for_session(session_id);
        if local_y >= cell_h * rows as f32 || local_x >= cell_w * cols as f32 {
            return None;
        }
        let cell = self.point_to_terminal_cell_for_session(session_id, position, cx)?;
        let action_link_matcher_key = terminal_action_link_matcher_key(
            self.settings.summary().terminal_action_links_enabled,
            &self.settings.summary().terminal_action_links_matchers,
        );
        let offset = self.terminal_display_offset_for_session(session_id);
        let painted = self.terminal_hit_test_geometry_for_session(session_id, cx)?;
        let snapshot = painted.snapshot.clone();
        let frame_action_links = if let Some(session_id) = session_id.filter(|id| !id.is_empty()) {
            let view = self.terminal.view.views.get(session_id)?;
            crate::features::terminal::terminal_surface::terminal_action_links_for_paint_snapshot(
                Some(view),
                offset,
                snapshot.as_ref(),
                action_link_matcher_key,
            )
        } else {
            Vec::new()
        };
        let snapshot_row =
            super::metrics::terminal_snapshot_row_for_visual_geometry(position, &painted);
        let line = snapshot.line(snapshot_row)?;
        if line.is_empty() {
            return None;
        }
        let byte_offset = terminal_byte_index_for_cell_col(line, cell.col);
        let item = frame_action_links
            .iter()
            .find_map(|links| {
                let source_index =
                    links.source_index_for_snapshot_row(snapshot.as_ref(), snapshot_row)?;
                links
                    .matches_by_line
                    .get(source_index)?
                    .iter()
                    .find(|item| byte_offset >= item.start && byte_offset < item.end)
                    .cloned()
            })
            .or_else(|| {
                let matchers = &self.settings.summary().terminal_action_links_matchers;
                match_at_offset(line, byte_offset, matchers)
            })?;
        let actions = self.action_link_actions_for_match(
            &item,
            self.action_link_platform_for_session(session_id),
        );
        Some((item, actions))
    }

    /// Actions for a match, including the connection actions its shape offers.
    ///
    /// A `host:port` link names one endpoint, so it gets at most one connection
    /// action; a bare address names none, so it gets one action per dialable
    /// protocol at that protocol's default port. Neither ever becomes the
    /// default, so Ctrl/Cmd-click keeps running the command it always ran.
    fn action_link_actions_for_match(
        &self,
        item: &ActionLinkMatch,
        platform: ActionLinkPlatform,
    ) -> Vec<ActionLinkAction> {
        let mut actions = actions_for_match_on(item, platform);
        match item.kind {
            ActionLinkKind::HostPort => {
                if let Some(action) = self.host_port_connection_action(item) {
                    actions.insert(0, action);
                }
            }
            ActionLinkKind::Ip => {
                let connections = self.ip_address_connection_actions(item);
                if !connections.is_empty() {
                    // The menu groups the network tools first and the protocol
                    // actions right after them, before the command one-liners.
                    let at = actions
                        .iter()
                        .position(|action| !action.id.starts_with("net-"))
                        .unwrap_or(actions.len());
                    for (offset, action) in connections.into_iter().enumerate() {
                        actions.insert(at + offset, action);
                    }
                }
            }
            _ => {}
        }
        actions
    }

    /// The connection action for one `host:port` link, if the endpoint stands
    /// for something this application can open.
    ///
    /// A saved connection wins over the port's own reading: the catalog already
    /// knows the protocol a user chose for a non-standard port, so a `2222`
    /// link whose connection is saved still offers "open" instead of nothing.
    fn host_port_connection_action(&self, item: &ActionLinkMatch) -> Option<ActionLinkAction> {
        let host = item
            .host
            .clone()
            .or_else(|| item.value.split(':').next().map(str::to_string))?;
        let port = item
            .port
            .as_deref()
            .and_then(|port| port.parse::<u16>().ok())?;
        let port_kind = connection_kind_for_port(port);
        let existing = matching_connection_for_text_endpoint(
            self.connection_state.connections(),
            &host,
            port,
            port_kind,
        );
        // Without a saved connection only the port itself can name a protocol.
        if existing.is_none() && port_kind.is_none() {
            return None;
        }
        let id = if existing.is_some() {
            "conn-open"
        } else {
            "conn-new"
        };
        Some(self.connection_action(id.to_string(), host, port, port_kind, existing))
    }

    /// One connection action per dialable protocol for a bare address.
    ///
    /// A bare address carries no port, so every protocol is offered at its own
    /// default port. The catalog decides per protocol whether the action opens
    /// a saved connection or a fresh editor.
    fn ip_address_connection_actions(&self, item: &ActionLinkMatch) -> Vec<ActionLinkAction> {
        const KINDS: [ConnectionBatchKind; 7] = [
            ConnectionBatchKind::Ssh,
            ConnectionBatchKind::Telnet,
            ConnectionBatchKind::Ftp,
            ConnectionBatchKind::Rdp,
            ConnectionBatchKind::Vnc,
            ConnectionBatchKind::Spice,
            ConnectionBatchKind::Browser,
        ];
        KINDS
            .into_iter()
            .map(|kind| {
                let port = kind.default_port();
                let existing = matching_connection_for_text_endpoint(
                    self.connection_state.connections(),
                    &item.value,
                    port,
                    Some(kind),
                );
                self.connection_action(
                    connection_action_id(kind, existing.is_some()),
                    item.value.clone(),
                    port,
                    Some(kind),
                    existing,
                )
            })
            .collect()
    }

    /// Build one connection action. `kind` is only a fallback: a saved
    /// connection always contributes its own type so the action opens what the
    /// catalog actually holds.
    fn connection_action(
        &self,
        id: String,
        host: String,
        port: u16,
        kind: Option<ConnectionBatchKind>,
        existing: Option<nyaterm_core::SavedConnection>,
    ) -> ActionLinkAction {
        let (kind, existing_name) = match existing {
            Some(connection) => (
                ConnectionBatchKind::from_config(&connection.config),
                Some(connection.name),
            ),
            None => (kind.expect("a connection action always has a kind"), None),
        };
        let label = match existing_name.as_deref() {
            Some(name) => nyaterm_i18n::t!(
                "terminal.actionLinkOpenExistingConnection",
                name = nyaterm_core::truncate_preview(name, 16)
            )
            .to_string(),
            None => nyaterm_i18n::t!(
                "terminal.actionLinkNewConnection",
                kind = ConnectionKindTab::from_batch_kind(kind).label()
            )
            .to_string(),
        };
        ActionLinkAction {
            id,
            label,
            target: ActionLinkTarget::OpenConnection {
                kind,
                host,
                port,
                existing: existing_name,
            },
            mac_format: None,
            mac_case: None,
            is_default: false,
        }
    }

    pub(in crate::features) fn terminal_session_at_point(
        &self,
        position: Point<Pixels>,
    ) -> Option<Option<String>> {
        // Root-level hover and mouse reporting use coordinates rather than GPUI
        // hitboxes, so they must respect the floating panels' input boundary.
        if self.position_inside_floating_panel(position) {
            return None;
        }
        // Bounds survive tab/page switches. Only the authoritative visible set
        // may participate in root-level hover and mouse-report hit-testing.
        let visible_session_ids = self.visible_terminal_session_ids();
        for session_id in &visible_session_ids {
            let bounds = self
                .terminal
                .layout
                .session_surface_bounds
                .get(*session_id)
                .copied()
                .or_else(|| {
                    (visible_session_ids.len() == 1
                        && self.shell.terminal_window_tree_ref().is_none()
                        && self.shell.workspace_split().is_none()
                        && self.session.active_id() == Some(*session_id))
                    .then_some(self.terminal.layout.surface_bounds)
                    .flatten()
                });
            if let Some(bounds) = bounds
                && terminal_bounds_contains(bounds, position)
            {
                return Some(Some((*session_id).to_string()));
            }
        }
        None
    }

    pub(in crate::features) fn dismiss_action_link_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(menu) = self.terminal.menus.action_link_menu.as_ref() else {
            return false;
        };
        let restore_focus = self.action_link_source_is_active(&menu.session_id);
        self.close_action_link_menu(cx);
        if restore_focus {
            window.focus(&self.terminal.input.focus, cx);
        }
        true
    }

    pub(in crate::features) fn close_action_link_menu(&mut self, cx: &mut Context<Self>) {
        let mut changed = self.terminal.menus.action_link_submenu.take().is_some();
        if self.terminal.menus.action_link_menu.take().is_some() {
            self.shell.set_status("action link menu closed".to_string());
            changed = true;
        }
        changed |= self.clear_action_link_tooltip_state();
        if changed {
            cx.notify();
        }
    }

    /// Show or hide one group's second level. Only one group is open at a time,
    /// so opening the other one is a switch rather than a second expansion.
    pub(in crate::features) fn toggle_action_link_submenu(
        &mut self,
        group: &str,
        cx: &mut Context<Self>,
    ) {
        let next = (self.terminal.menus.action_link_submenu.as_deref() != Some(group))
            .then(|| group.to_string());
        if self.terminal.menus.action_link_submenu != next {
            self.terminal.menus.action_link_submenu = next;
            cx.notify();
        }
    }

    pub(in crate::features) fn try_open_action_link_menu_at_click(
        &mut self,
        event: &ClickEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((item, actions)) = self.action_link_at_click(event, cx) else {
            return false;
        };
        if actions.is_empty() {
            return false;
        }
        // Settle the source before touching any menu state: a click that cannot
        // own an action-link menu must leave the tooltip and the assist popups
        // alone instead of leaving a menu that the overlay will refuse to paint.
        let Some(session_id) = self.terminal_session_at_point(event.position()).flatten() else {
            return false;
        };
        if !self.action_link_source_is_active(&session_id) {
            return false;
        }
        let menu_actions = actions
            .into_iter()
            .map(|action| ActionLinkMenuAction {
                id: action.id,
                label: action.label,
                target: action.target,
                mac_format: action.mac_format,
                mac_case: action.mac_case,
                is_default: action.is_default,
            })
            .collect::<Vec<_>>();
        self.terminal.menus.action_link_tooltip = None;
        self.terminal.menus.action_link_submenu = None;
        self.terminal.assist.commands.popup = None;
        self.terminal.assist.credential_suggestions = None;
        self.terminal.menus.action_link_menu_generation = self
            .terminal
            .menus
            .action_link_menu_generation
            .wrapping_add(1);
        self.terminal.menus.action_link_menu = Some(ActionLinkMenuState {
            generation: self.terminal.menus.action_link_menu_generation,
            session_id,
            x: event.position().x,
            y: event.position().y,
            kind_label: item.kind.label().to_string(),
            value: item.value,
            actions: menu_actions,
        });
        self.shell
            .set_status(format!("action link menu: {}", item.kind.label()));
        cx.notify();
        true
    }

    pub(in crate::features) fn action_link_at_click(
        &self,
        event: &ClickEvent,
        cx: &App,
    ) -> Option<(ActionLinkMatch, Vec<ActionLinkAction>)> {
        self.action_link_at_point(event.position(), cx)
    }

    /// Ctrl/Cmd-click OSC 8 hyperlinks (uri from the terminal screen model).
    pub(in crate::features) fn try_activate_osc8_hyperlink_at_click(
        &mut self,
        event: &ClickEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.session.active_id().is_some_and(|session_id| {
            self.terminal_expensive_interactions_enabled_for_session(Some(session_id))
        }) {
            return false;
        }
        let Some(pos) = self.point_to_terminal_cell(event.position(), cx) else {
            return false;
        };
        let session_id = self.session.active_id_owned().unwrap_or_default();
        let Some(geometry) = self.terminal_hit_test_geometry_for_session(Some(&session_id), cx)
        else {
            return false;
        };
        let snapshot = geometry.snapshot.clone();
        let snapshot_row =
            super::metrics::terminal_snapshot_row_for_visual_geometry(event.position(), &geometry);
        let Some(spans) = snapshot.row(snapshot_row).map(|row| &row.hyperlinks) else {
            return false;
        };
        let col = pos.col;
        let Some(span) = spans
            .iter()
            .find(|span| col >= span.start_col && col <= span.end_col)
        else {
            return false;
        };
        let url = span.uri.clone();
        // Only open common URL schemes for safety (Tauri oscLinkHandler parity).
        let lower = url.to_ascii_lowercase();
        if !(lower.starts_with("http://")
            || lower.starts_with("https://")
            || lower.starts_with("mailto:"))
        {
            self.shell
                .set_status(format!("blocked OSC 8 scheme: {url}"));
            cx.notify();
            return true;
        }
        self.open_external_url_for_ui(&url, cx);
        true
    }

    pub(in crate::features) fn try_activate_action_link_at_click(
        &mut self,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.try_activate_osc8_hyperlink_at_click(event, cx) {
            return true;
        }
        let Some((_item, actions)) = self.action_link_at_click(event, cx) else {
            return false;
        };
        self.terminal.menus.action_link_tooltip = None;
        let Some(default) = actions
            .iter()
            .find(|action| action.is_default)
            .cloned()
            .or_else(|| actions.first().cloned())
        else {
            return false;
        };
        let Some(session_id) = self.terminal_session_at_point(event.position()).flatten() else {
            return false;
        };
        if !self.action_link_source_is_active(&session_id) {
            return false;
        }
        self.execute_action_link_target(default.target, &session_id, window, cx);
        true
    }

    pub(in crate::features) fn execute_action_link_menu_action(
        &mut self,
        menu: &ActionLinkMenuState,
        target: ActionLinkTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.terminal.menus.action_link_menu.as_ref() != Some(menu) {
            return;
        }
        self.close_action_link_menu(cx);
        self.execute_action_link_target(target, &menu.session_id, window, cx);
    }

    /// Whether an action-link menu or target may act on `session_id` right now.
    ///
    /// This asks whether that pane is the frontmost content, not which activity
    /// entry is highlighted. Docked and floating side panels keep the terminal
    /// in `main_surface` (see `main_surface`) while setting `selected_nav` to
    /// their own entry, so keying on the nav selection made every shortcut
    /// action link dead once a panel was opened -- and it stayed dead after the
    /// panel closed, because toggling re-selects the entry on the way out.
    /// Settings, file managers and editors are workspace tabs, so the active-tab
    /// and visibility checks already cover the content that really hides a pane.
    pub(in crate::features) fn action_link_source_is_active(&self, session_id: &str) -> bool {
        !self.security.screen_locked()
            && self.session.active_id() == Some(session_id)
            && self.active_workspace_tab().is_some_and(|key| {
                crate::models::WorkspaceTabId::from_layout_key(&key).is_session()
            })
            && self.visible_terminal_session_ids().contains(&session_id)
    }

    /// The menu and modifier click share this dispatch. Pasting never becomes a
    /// shell command, and stale menu callbacks cannot send to another session.
    pub(in crate::features) fn execute_action_link_target(
        &mut self,
        target: ActionLinkTarget,
        session_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.action_link_source_is_active(session_id) {
            return;
        }
        match target {
            ActionLinkTarget::ExecuteCommand(command) => {
                if self
                    .settings
                    .summary()
                    .terminal_action_links_insert_commands
                {
                    self.insert_action_link_command(command, cx)
                } else {
                    self.execute_action_link_command(command, cx)
                }
            }
            ActionLinkTarget::OpenUrl(url) => self.open_external_url_for_ui(&url, cx),
            // The editor or the started session owns the focus now, so the
            // terminal handoff at the end of this function must not run.
            ActionLinkTarget::OpenConnection {
                kind,
                host,
                port,
                existing: _,
            } => {
                self.open_action_link_connection(kind, &host, port, cx);
                return;
            }
            // The tool window owns the focus now, so the terminal handoff at
            // the end of this function must not run.
            ActionLinkTarget::OpenNetworkTool { tool, target } => {
                self.open_action_link_network_tool(tool, &target, cx);
                return;
            }
            ActionLinkTarget::CopyText(text) => {
                cx.write_clipboard(
                    gpui::ClipboardKind::Standard,
                    ClipboardItem::new_string(text),
                );
                self.shell
                    .set_status(nyaterm_i18n::t!("terminal.macCopied").to_string());
                cx.notify();
            }
            ActionLinkTarget::PasteText(text) => self.paste_terminal_text(text, window, cx),
        }
        window.focus(&self.terminal.input.focus, cx);
    }

    /// Open the saved connection dialing this endpoint, or the prefilled
    /// connection editor when none is saved yet.
    ///
    /// This is the host scan's open cell for a terminal link: the catalog is
    /// read again here, so a menu built before an edit cannot open a stale
    /// connection, and the editor follows the same seed rules (kind, host, and
    /// the URL a browser connection stores instead).
    fn open_action_link_connection(
        &mut self,
        kind: ConnectionBatchKind,
        host: &str,
        port: u16,
        cx: &mut Context<Self>,
    ) {
        if let Some(connection) = matching_connection_for_text_endpoint(
            self.connection_state.connections(),
            host,
            port,
            Some(kind),
        ) {
            let name = connection.name.clone();
            self.continue_saved_connection_start(
                connection,
                SavedConnectionStartOptions::default(),
                cx,
            );
            self.shell.set_status(
                nyaterm_i18n::t!("networktools.hostScan.openedExisting", name = name.as_str())
                    .to_string(),
            );
            cx.notify();
            return;
        }
        self.open_connection_editor_prefilled(action_link_connection_seed(kind, host, port), cx);
    }

    /// Open one of the built-in network tools on a link's address or network.
    ///
    /// The ping sweep and the host scan start on the target right away, so the
    /// link is enough to begin the work; the port scan only fills its host
    /// because its port group is still the user's choice.
    fn open_action_link_network_tool(
        &mut self,
        tool: ActionLinkNetworkTool,
        target: &str,
        cx: &mut Context<Self>,
    ) {
        match tool {
            ActionLinkNetworkTool::Ping => self.open_ping_for(target, cx),
            ActionLinkNetworkTool::HostScan => self.open_host_scan_for_network(target, cx),
            ActionLinkNetworkTool::PortScan => self.open_port_scan_for(target, cx),
        }
    }

    fn terminal_expensive_interactions_enabled_for_session(
        &self,
        session_id: Option<&str>,
    ) -> bool {
        let Some(session_id) = session_id.filter(|id| !id.is_empty()) else {
            return false;
        };
        let is_active = self.session.active_id() == Some(session_id);
        let Some(view) = self.terminal.view.views.get(session_id) else {
            return false;
        };
        let runtime_output_pressure = self.runtime_output_pressure_active();
        let render_degraded = view.render_degraded
            || runtime_output_pressure
            || view.output_burst_bytes > 0
            || view.performance_mode == TerminalPerformanceMode::Overloaded;
        terminal_expensive_interactions_enabled(
            self.settings.summary().terminal_action_links_enabled,
            is_active,
            render_degraded,
            runtime_output_pressure,
            view.output_burst_bytes,
            view.performance_mode,
        )
    }
}

/// Whether the timer arming this call still owns the pending hover.
fn action_link_tooltip_timer_is_current(pending_generation: Option<u64>, armed: u64) -> bool {
    pending_generation == Some(armed)
}

fn clear_action_link_tooltip_state(
    tooltip: &mut Option<ActionLinkTooltipState>,
    pending: &mut Option<(String, u64, ActionLinkTooltipState)>,
) -> bool {
    let visible_changed = tooltip.take().is_some();
    *pending = None;
    visible_changed
}

/// Stable menu id for one protocol's connection action.
///
/// The id also carries the menu group: everything starting with `conn-` is
/// collected under the "Connections" submenu, opening or creating.
fn connection_action_id(kind: ConnectionBatchKind, opens_saved: bool) -> String {
    let state = if opens_saved { "open" } else { "new" };
    format!("conn-{}-{state}", connection_kind_slug(kind))
}

/// Stable id fragment for one protocol, so two protocols on one address never
/// share a menu id.
fn connection_kind_slug(kind: ConnectionBatchKind) -> &'static str {
    match kind {
        ConnectionBatchKind::Ssh => "ssh",
        ConnectionBatchKind::Telnet => "telnet",
        ConnectionBatchKind::Ftp | ConnectionBatchKind::Sftp => "ftp",
        ConnectionBatchKind::Rdp => "rdp",
        ConnectionBatchKind::Vnc => "vnc",
        ConnectionBatchKind::Spice => "spice",
        ConnectionBatchKind::Browser => "browser",
        _ => "conn",
    }
}

/// The editor seed a `host:port` action uses when no connection is saved yet.
///
/// A browser connection stores a URL instead of a host, and that URL keeps the
/// port only when the port is not the one its scheme implies.
fn action_link_connection_seed(
    kind: ConnectionBatchKind,
    host: &str,
    port: u16,
) -> crate::models::ConnectionEditorSeed {
    let tab = ConnectionKindTab::from_batch_kind(kind);
    let browser = tab == ConnectionKindTab::Browser;
    crate::models::ConnectionEditorSeed {
        kind: tab,
        host: (!browser).then(|| host.to_string()),
        url: browser.then(|| {
            let (scheme, default_port) = if port == 443 {
                ("https", 443)
            } else {
                ("http", 80)
            };
            let authority = if port == default_port {
                host.to_string()
            } else {
                format!("{host}:{port}")
            };
            format!("{scheme}://{authority}")
        }),
        port: Some(port),
        name: Some(format!("{host} ({})", tab.label())),
    }
}

fn terminal_bounds_contains(bounds: Bounds<Pixels>, position: Point<Pixels>) -> bool {
    let min_x = f32::from(bounds.origin.x);
    let min_y = f32::from(bounds.origin.y);
    let max_x = min_x + f32::from(bounds.size.width);
    let max_y = min_y + f32::from(bounds.size.height);
    let x = f32::from(position.x);
    let y = f32::from(position.y);
    x >= min_x && x <= max_x && y >= min_y && y <= max_y
}

#[cfg(test)]
mod mac_tests;

#[cfg(test)]
mod command_tests;

#[cfg(test)]
mod connection_seed_tests;

#[cfg(test)]
mod connection_action_tests;

#[cfg(test)]
mod ip_address_action_tests;

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::action_link_tooltip_timer_is_current;

    use gpui::{AppContext as _, Bounds, TestAppContext, point, px, size};
    use nyaterm_core::{InternalEditorDisplay, test_support::TestTempDir};

    use crate::features::file_manager::{FileManagerSeed, FileManagerWorkspace, PaneEndpoint};
    use crate::features::terminal::terminal_runtime::{
        TERMINAL_INPUT_LATENCY_WINDOW, TERMINAL_USER_SCROLL_ACTIVE_WINDOW,
    };
    use crate::features::test_support::{app_with_visible_local_session, editor_document};
    use crate::models::{NavItem, SmartSplitMode, TerminalWindowNode, WorkspaceTabId};
    use crate::test_support::TestAppCleanup;

    #[test]
    fn action_links_use_current_windows_remote_and_posix_powershell_prompts() {
        use crate::models::SessionLaunchConfig;
        use nyaterm_core::action_links::ActionLinkPlatform;
        use nyaterm_core::completion::types::{CompletionScope, ShellCommandContext, ShellDialect};

        let dir = TestTempDir::new("nyaterm-action-link-platform");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
        cx.update_entity(&app, |app, _| {
            let mut wsl_launch = app.session.metadata("s1").unwrap().launch_config.clone();
            for local in [false, true] {
                let launch = app.session.metadata("s1").unwrap().launch_config.clone();
                if !local {
                    app.session.metadata_mut("s1").unwrap().launch_config =
                        SessionLaunchConfig::Ssh(Box::default());
                }
                app.commands.set_command_context(
                    "s1".into(),
                    ShellCommandContext {
                        scope: CompletionScope::legacy(),
                        dialect: ShellDialect::Unknown,
                        command_events: false,
                    },
                );
                for (prompt, expected) in [
                    ("PS C:\\Users> ", ActionLinkPlatform::Windows),
                    ("C:\\Users>", ActionLinkPlatform::Windows),
                    ("PS /home/user> ", ActionLinkPlatform::Posix),
                    ("user@host:~$ ", ActionLinkPlatform::Posix),
                ] {
                    app.terminal
                        .seed_session_view("s1".into(), prompt.into(), "UTF-8");
                    assert_eq!(app.action_link_platform_for_session(Some("s1")), expected);
                }
                app.session.metadata_mut("s1").unwrap().launch_config = launch;
            }
            app.session.metadata_mut("s1").unwrap().launch_config =
                SessionLaunchConfig::Ssh(Box::default());
            app.terminal
                .seed_session_view("s1".into(), "custom> ".into(), "UTF-8");
            assert_eq!(
                app.action_link_platform_for_session(Some("s1")),
                ActionLinkPlatform::Posix
            );
            if let SessionLaunchConfig::Local(config) = &mut wsl_launch {
                config.shell_path = Some("C:\\Windows\\System32\\wsl.exe".into());
            }
            app.session.metadata_mut("s1").unwrap().launch_config = wsl_launch;
            app.terminal
                .seed_session_view("s1".into(), String::new(), "UTF-8");
            assert_eq!(
                app.action_link_platform_for_session(Some("s1")),
                ActionLinkPlatform::Posix
            );
        });
    }

    use super::{
        ActionLinkTooltipState, action_link_hover_should_yield_to_terminal_latency,
        clear_action_link_tooltip_state,
    };

    #[test]
    fn action_link_hover_yields_to_recent_input() {
        let now = Instant::now();

        assert!(action_link_hover_should_yield_to_terminal_latency(
            Some(now),
            None,
            false,
            now,
        ));
        assert!(!action_link_hover_should_yield_to_terminal_latency(
            Some(now - TERMINAL_INPUT_LATENCY_WINDOW - Duration::from_millis(1)),
            None,
            false,
            now,
        ));
    }

    #[test]
    fn action_link_hover_yields_to_recent_visual_scroll_only_for_scrolled_surface() {
        let now = Instant::now();

        assert!(action_link_hover_should_yield_to_terminal_latency(
            None,
            Some(now),
            true,
            now,
        ));
        assert!(!action_link_hover_should_yield_to_terminal_latency(
            None,
            Some(now),
            false,
            now,
        ));
        assert!(!action_link_hover_should_yield_to_terminal_latency(
            None,
            Some(now - TERMINAL_USER_SCROLL_ACTIVE_WINDOW - Duration::from_millis(1)),
            true,
            now,
        ));
    }

    fn tooltip(match_key: &str) -> ActionLinkTooltipState {
        ActionLinkTooltipState {
            session_id: "local".to_string(),
            x: px(10.0),
            y: px(20.0),
            default_action: crate::action_links::ActionLinkAction {
                id: "open".into(),
                label: "Open Link".into(),
                target: crate::action_links::ActionLinkTarget::OpenUrl(
                    "https://example.com".into(),
                ),
                mac_format: None,
                mac_case: None,
                is_default: true,
            },
            has_more_actions: false,
            match_key: match_key.to_string(),
        }
    }

    /// Two hover timers are briefly in flight whenever the cursor crosses from one
    /// link to another, so the older one has to recognise itself as stale. It does
    /// that by generation, because the timer *is* the delay -- there is no clock left
    /// to re-read.
    #[test]
    fn only_the_newest_hover_timer_may_show_a_tooltip() {
        assert!(action_link_tooltip_timer_is_current(Some(2), 2));
        assert!(
            !action_link_tooltip_timer_is_current(Some(2), 1),
            "the cursor moved to a new link; the old timer must do nothing"
        );
        assert!(
            !action_link_tooltip_timer_is_current(None, 1),
            "the cursor left every link; the timer must not resurrect a tooltip"
        );
    }

    #[test]
    fn action_link_clear_pending_only_is_not_visible_change() {
        let mut visible = None;
        let mut pending = Some(("pending".to_string(), 1, tooltip("pending")));

        assert!(!clear_action_link_tooltip_state(&mut visible, &mut pending));
        assert!(pending.is_none());
    }

    #[test]
    fn action_link_clear_visible_tooltip_is_visible_change() {
        let mut visible = Some(tooltip("visible"));
        let mut pending = Some(("pending".to_string(), 1, tooltip("pending")));

        assert!(clear_action_link_tooltip_state(&mut visible, &mut pending));
        assert!(visible.is_none());
        assert!(pending.is_none());
    }

    #[test]
    fn dragging_terminal_selection_cancels_visible_and_pending_action_link_tooltips() {
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let root = TestTempDir::new("nyaterm-selection-hides-action-link-tooltip");
        let app = app_with_visible_local_session(&mut cx, root.path(), "local");
        app.update(&mut cx, |app, cx| {
            let mut settings = app.settings.summary().clone();
            settings.terminal_action_links_enabled = true;
            app.settings.replace_summary(settings);
            app.terminal.layout.surface_bounds =
                Some(Bounds::new(point(px(0.), px(0.)), size(px(500.), px(300.))));
            app.terminal.menus.action_link_tooltip = Some(tooltip("visible"));
            app.terminal.menus.action_link_hover_pending =
                Some(("pending".into(), 1, tooltip("pending")));
            app.terminal.selection.dragging = true;
            app.update_action_link_hover(
                &gpui::MouseMoveEvent {
                    position: point(px(10.), px(20.)),
                    pressed_button: Some(gpui::MouseButton::Left),
                    modifiers: gpui::Modifiers::default(),
                },
                cx,
            );
            assert!(app.terminal.menus.action_link_tooltip.is_none());
            assert!(app.terminal.menus.action_link_hover_pending.is_none());
            assert!(!app.apply_action_link_tooltip_delay(1));
        });
    }

    #[test]
    fn cached_terminal_bounds_do_not_hit_file_manager_editor_or_page() {
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let root = TestTempDir::new("nyaterm-hidden-terminal-hit-test");
        let app = app_with_visible_local_session(&mut cx, root.path(), "local");
        app.update(&mut cx, |app, cx| {
            let bounds = Bounds::new(point(px(0.), px(0.)), size(px(500.), px(300.)));
            let position = bounds.center();
            app.terminal.layout.surface_bounds = Some(bounds);
            assert_eq!(
                app.terminal_session_at_point(position),
                Some(Some("local".to_string()))
            );
            assert!(
                app.suggestion_overlay_position_for_session(Some("local"), 0, 0, 340., 100.)
                    .is_some()
            );
            app.terminal
                .layout
                .session_surface_bounds
                .insert("local".into(), bounds);
            for tab in [
                WorkspaceTabId::FileManager("files".into()),
                WorkspaceTabId::Editor("document".into()),
            ] {
                let key = tab.layout_key();
                app.shell
                    .restore_terminal_window_tree(Some(TerminalWindowNode::leaf(
                        vec!["local".into(), key.clone()],
                        Some(key),
                    )));
                assert_eq!(app.session.active_id(), Some("local"));
                assert!(app.terminal_session_at_point(position).is_none());
                assert!(app.action_link_at_point(position, cx).is_none());
                assert!(
                    app.suggestion_overlay_position_for_session(Some("local"), 0, 0, 340., 100.)
                        .is_none()
                );
            }
            app.shell
                .restore_terminal_window_tree(Some(TerminalWindowNode::leaf(
                    vec!["local".into(), WorkspaceTabId::Settings.layout_key()],
                    Some(WorkspaceTabId::Settings.layout_key()),
                )));
            assert!(app.terminal_session_at_point(position).is_none());
            assert!(
                app.suggestion_overlay_position_for_session(Some("local"), 0, 0, 340., 100.)
                    .is_none()
            );
        });
    }

    #[test]
    fn split_hit_testing_never_falls_back_to_hidden_active_session_bounds() {
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let root = TestTempDir::new("nyaterm-split-terminal-hit-test");
        let app = app_with_visible_local_session(&mut cx, root.path(), "local");
        app.update(&mut cx, |app, _| {
            let left = Bounds::new(point(px(0.), px(0.)), size(px(500.), px(300.)));
            let right = Bounds::new(point(px(500.), px(0.)), size(px(500.), px(300.)));
            let key = WorkspaceTabId::FileManager("files".into()).layout_key();
            app.shell
                .restore_terminal_window_tree(TerminalWindowNode::build_smart_split_layout(
                    &[key, "peer".into()],
                    SmartSplitMode::Vertical,
                ));
            app.terminal.layout.surface_bounds = Some(left);
            app.terminal
                .layout
                .session_surface_bounds
                .insert("local".into(), left);
            app.terminal
                .layout
                .session_surface_bounds
                .insert("peer".into(), right);
            assert!(app.terminal_session_at_point(left.center()).is_none());
            assert_eq!(
                app.terminal_session_at_point(right.center()),
                Some(Some("peer".into()))
            );
            assert!(
                app.suggestion_overlay_position_for_session(Some("local"), 0, 0, 340., 100.)
                    .is_none()
            );
            assert!(
                app.suggestion_overlay_position_for_session(Some("peer"), 0, 0, 340., 100.)
                    .is_some()
            );
            // Even the visible terminal's old aggregate bounds cannot enlarge
            // its per-session hit area over the file manager.
            app.session.select_active_session("peer");
            assert!(app.terminal_session_at_point(left.center()).is_none());
            app.shell.set_pane_focus_mode(true);
            app.session.select_active_session("local");
            assert!(app.terminal_session_at_point(right.center()).is_none());
        });
    }

    #[test]
    fn delayed_action_link_tooltip_requires_its_original_visible_surface() {
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let root = TestTempDir::new("nyaterm-hidden-tooltip-delay");
        let app = app_with_visible_local_session(&mut cx, root.path(), "local");
        app.update(&mut cx, |app, _| {
            let bounds = Bounds::new(point(px(0.), px(0.)), size(px(500.), px(300.)));
            app.terminal.layout.surface_bounds = Some(bounds);
            let tip = tooltip("pending");
            app.terminal.menus.action_link_hover_pending = Some(("pending".into(), 1, tip.clone()));
            assert!(app.apply_action_link_tooltip_delay(1));
            assert!(app.action_link_tooltip_has_visible_source(&tip));

            for tab in [
                WorkspaceTabId::FileManager("files".into()).layout_key(),
                WorkspaceTabId::Editor("document".into()).layout_key(),
                "peer".to_string(),
            ] {
                app.terminal
                    .layout
                    .session_surface_bounds
                    .insert(tab.clone(), bounds);
                app.shell
                    .restore_terminal_window_tree(Some(TerminalWindowNode::leaf(
                        vec!["local".into(), tab.clone()],
                        Some(tab),
                    )));
                assert!(!app.action_link_tooltip_has_visible_source(&tip));
                app.terminal.menus.action_link_tooltip = Some(tip.clone());
                app.terminal.menus.action_link_hover_pending =
                    Some(("pending".into(), 2, tip.clone()));
                assert!(app.apply_action_link_tooltip_delay(2));
                assert!(app.terminal.menus.action_link_tooltip.is_none());
                assert!(app.terminal.menus.action_link_hover_pending.is_none());
            }
        });
    }

    #[test]
    fn activating_non_terminal_tabs_cancels_visible_and_pending_action_links() {
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let root = TestTempDir::new("nyaterm-action-link-tab-switch");
        let app = app_with_visible_local_session(&mut cx, root.path(), "local");
        let workspace = cx.new(|cx| {
            FileManagerWorkspace::new(
                app.clone(),
                "files".into(),
                FileManagerSeed {
                    left: PaneEndpoint::Local,
                    left_path: None,
                    right: PaneEndpoint::Local,
                    right_path: None,
                },
                cx,
            )
        });
        app.update(&mut cx, |app, cx| {
            app.reconcile_terminal_windows();
            app.file_manager.insert("files".into(), workspace);
            let document =
                editor_document("local", "/example.txt", InternalEditorDisplay::Workspace);
            let editor_id = document.id.clone();
            app.transfer.open_editor_tab(document);
            for tab in [
                WorkspaceTabId::FileManager("files".into()),
                WorkspaceTabId::Editor(editor_id),
            ] {
                let key = tab.layout_key();
                let mut tree = app.shell.terminal_window_tree().unwrap();
                tree.ensure_tab(&key, None);
                app.shell.restore_terminal_window_tree(Some(tree));
                let tip = tooltip("pending");
                app.terminal.menus.action_link_tooltip = Some(tip.clone());
                app.terminal.menus.action_link_hover_pending = Some(("pending".into(), 1, tip));
                app.activate_workspace_tab(&key, cx);
                assert!(app.terminal.menus.action_link_tooltip.is_none());
                assert!(app.terminal.menus.action_link_hover_pending.is_none());
                assert!(!app.apply_action_link_tooltip_delay(1));
            }
        });
    }

    /// Opening a side panel selects its activity entry while the terminal keeps
    /// the main surface, and closing it re-selects the same entry on the way
    /// out. Neither may withdraw the pane's action links: keying on the nav
    /// selection left Alt+click dead until the user switched workspace tabs.
    #[test]
    fn side_panel_toggles_keep_terminal_action_links_available() {
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let root = TestTempDir::new("nyaterm-action-link-side-panel");
        let app = app_with_visible_local_session(&mut cx, root.path(), "local");
        app.update(&mut cx, |app, cx| {
            assert!(app.action_link_source_is_active("local"));
            assert_eq!(app.shell.selected_nav(), NavItem::Workspace);

            app.open_panel(NavItem::Transfers, cx);
            assert_eq!(app.shell.selected_nav(), NavItem::Transfers);
            assert_eq!(app.current_left_panel(), Some(NavItem::Transfers));
            assert!(app.action_link_source_is_active("local"));

            // Folding the panel away is the same call, so the entry stays
            // selected after the panel is gone.
            app.open_panel(NavItem::Transfers, cx);
            assert_eq!(app.shell.selected_nav(), NavItem::Transfers);
            assert!(app.current_left_panel().is_none());
            assert!(app.action_link_source_is_active("local"));

            app.open_panel(NavItem::Connections, cx);
            assert_eq!(app.current_right_panel(), Some(NavItem::Connections));
            assert!(app.action_link_source_is_active("local"));

            // A non-session workspace tab still displaces the pane.
            let key = WorkspaceTabId::Settings.layout_key();
            app.shell
                .restore_terminal_window_tree(Some(TerminalWindowNode::leaf(
                    vec!["local".into(), key.clone()],
                    Some(key),
                )));
            assert!(!app.action_link_source_is_active("local"));
        });
    }
}
