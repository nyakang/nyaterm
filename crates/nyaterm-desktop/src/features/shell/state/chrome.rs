use super::ShellFeatureState;
use crate::features::shell::ActivityBarDropTarget;
use crate::models::{
    ActivityBarContextMenuState, ActivityBarLayoutState, HeaderStatusMode, HeaderStatusState,
};
use gpui::{Entity, Pixels, ScrollHandle};
use nyaterm_ui::NyaAppMenuBar;

/// The tab-strip trigger that owns the currently open new-session menu.
///
/// This is transient chrome state. Keeping the anchor here guarantees that a
/// multi-leaf workspace never opens the same controlled popover in every leaf.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::features) enum NewSessionMenuAnchor {
    MainTabStrip,
    TerminalLeaf(String),
}
/// Activity bar, title menus, tab-strip menus and connection-failure chrome.
pub(in crate::features::shell) struct ShellChromeState {
    pub(in crate::features::shell) title_menu_bar: Option<Entity<NyaAppMenuBar>>,
    pub(in crate::features::shell) activity_bar_layout: ActivityBarLayoutState,
    pub(in crate::features::shell) activity_bar_context_menu: Option<ActivityBarContextMenuState>,
    pub(in crate::features::shell) activity_bar_drop_target: Option<ActivityBarDropTarget>,
    pub(in crate::features::shell) header_status: HeaderStatusState,
    pub(in crate::features::shell) header_status_menu_open: bool,
    pub(in crate::features::shell) workspace_layout_menu_open: bool,
    pub(in crate::features::shell) open_tabs_menu_open: bool,
    pub(in crate::features::shell) new_session_menu_anchor: Option<NewSessionMenuAnchor>,
    pub(in crate::features::shell) new_session_all_sessions_open: bool,
    pub(in crate::features::shell) new_session_group_menu_path: Vec<String>,
    pub(in crate::features::shell) session_tab_strip_scroll: ScrollHandle,
    pub(in crate::features::shell) session_tab_scroll_into_view_pending: bool,
    pub(in crate::features::shell) session_tab_strip_has_overflow: bool,
    pub(in crate::features::shell) session_tab_strip_viewport_width: Option<Pixels>,
    pub(in crate::features::shell) last_connect_failure_name: Option<String>,
    pub(in crate::features::shell) last_connect_failure_error: Option<String>,
}
impl ShellChromeState {
    pub(in crate::features) fn prepare_session_switch(&mut self) {
        self.open_tabs_menu_open = false;
        self.close_new_session_menu();
        self.session_tab_scroll_into_view_pending = true;
    }

    pub(in crate::features) fn toggle_open_tabs_menu(&mut self) {
        self.open_tabs_menu_open = !self.open_tabs_menu_open;
        if self.open_tabs_menu_open {
            self.close_new_session_menu();
        }
    }

    pub(in crate::features) fn close_open_tabs_menu(&mut self) -> bool {
        std::mem::take(&mut self.open_tabs_menu_open)
    }

    pub(in crate::features) fn open_new_session_menu(
        &mut self,
        anchor: NewSessionMenuAnchor,
    ) -> bool {
        if self.new_session_menu_anchor.as_ref() == Some(&anchor) {
            return false;
        }
        self.new_session_menu_anchor = Some(anchor);
        self.open_tabs_menu_open = false;
        self.new_session_all_sessions_open = false;
        self.new_session_group_menu_path.clear();
        true
    }

    pub(in crate::features) fn close_new_session_menu(&mut self) -> bool {
        let changed = self.new_session_menu_anchor.is_some()
            || self.new_session_all_sessions_open
            || !self.new_session_group_menu_path.is_empty();
        self.new_session_menu_anchor = None;
        self.new_session_all_sessions_open = false;
        self.new_session_group_menu_path.clear();
        changed
    }
}
impl ShellFeatureState {
    pub(in crate::features) fn set_title_menu_bar(&mut self, menu_bar: Entity<NyaAppMenuBar>) {
        self.chrome.title_menu_bar = Some(menu_bar);
    }

    pub(in crate::features) fn title_menu_bar(&self) -> Option<Entity<NyaAppMenuBar>> {
        self.chrome.title_menu_bar.clone()
    }

    pub(in crate::features) fn activity_bar_layout(&self) -> &ActivityBarLayoutState {
        &self.chrome.activity_bar_layout
    }

    pub(in crate::features) fn activity_bar_context_menu(
        &self,
    ) -> Option<&ActivityBarContextMenuState> {
        self.chrome.activity_bar_context_menu.as_ref()
    }

    pub(in crate::features) fn activity_bar_drop_target(&self) -> Option<ActivityBarDropTarget> {
        self.chrome.activity_bar_drop_target
    }

    /// Records the hovered drop half; returns whether the visual state changed.
    pub(in crate::features) fn set_activity_bar_drop_target(
        &mut self,
        target: Option<ActivityBarDropTarget>,
    ) -> bool {
        if self.chrome.activity_bar_drop_target == target {
            return false;
        }
        self.chrome.activity_bar_drop_target = target;
        true
    }

    pub(in crate::features) fn workspace_layout_menu_open(&self) -> bool {
        self.chrome.workspace_layout_menu_open
    }

    pub(in crate::features) fn set_workspace_layout_menu_open(&mut self, open: bool) {
        self.chrome.workspace_layout_menu_open = open;
    }

    pub(in crate::features) fn close_root_menus(&mut self) -> bool {
        let layout_open = std::mem::take(&mut self.chrome.workspace_layout_menu_open);
        let mut changed = self.chrome.close_open_tabs_menu();
        changed |= self.chrome.close_new_session_menu();
        changed || layout_open
    }

    pub(in crate::features) fn header_status_rendered_minute(&self) -> i64 {
        self.chrome.header_status.rendered_minute
    }

    pub(in crate::features) fn set_header_status_rendered_minute(&mut self, minute: i64) {
        self.chrome.header_status.rendered_minute = minute;
    }

    pub(in crate::features) fn header_status_hardware_page(&self, mode: HeaderStatusMode) -> usize {
        match mode {
            HeaderStatusMode::Gpu => self.chrome.header_status.gpu_page,
            HeaderStatusMode::Npu => self.chrome.header_status.npu_page,
            _ => 0,
        }
    }

    pub(in crate::features) fn set_header_status_hardware_page(
        &mut self,
        mode: HeaderStatusMode,
        page: usize,
    ) {
        match mode {
            HeaderStatusMode::Gpu => self.chrome.header_status.gpu_page = page,
            HeaderStatusMode::Npu => self.chrome.header_status.npu_page = page,
            _ => {}
        }
    }

    pub(in crate::features) fn open_tabs_menu_is_open(&self) -> bool {
        self.chrome.open_tabs_menu_open
    }

    pub(in crate::features) fn header_status_menu_is_open(&self) -> bool {
        self.chrome.header_status_menu_open
    }

    pub(in crate::features) fn set_header_status_menu_open(&mut self, open: bool) {
        self.chrome.header_status_menu_open = open;
    }

    pub(in crate::features) fn prepare_session_switch(&mut self) {
        self.chrome.prepare_session_switch();
    }

    pub(in crate::features) fn toggle_open_tabs_menu(&mut self) {
        self.chrome.toggle_open_tabs_menu();
    }

    pub(in crate::features) fn close_open_tabs_menu(&mut self) -> bool {
        self.chrome.close_open_tabs_menu()
    }

    pub(in crate::features) fn new_session_menu_is_open(&self) -> bool {
        self.chrome.new_session_menu_anchor.is_some()
    }

    pub(in crate::features) fn new_session_menu_is_open_at(
        &self,
        anchor: &NewSessionMenuAnchor,
    ) -> bool {
        self.chrome.new_session_menu_anchor.as_ref() == Some(anchor)
    }

    pub(in crate::features) fn open_new_session_menu(
        &mut self,
        anchor: NewSessionMenuAnchor,
    ) -> bool {
        self.chrome.open_new_session_menu(anchor)
    }

    pub(in crate::features) fn close_new_session_menu(&mut self) -> bool {
        self.chrome.close_new_session_menu()
    }

    pub(in crate::features) fn new_session_all_sessions_is_open(&self) -> bool {
        self.chrome.new_session_all_sessions_open
    }

    pub(in crate::features) fn new_session_group_menu_path(&self) -> &[String] {
        &self.chrome.new_session_group_menu_path
    }

    pub(in crate::features) fn open_new_session_all_sessions(&mut self) -> bool {
        if self.chrome.new_session_all_sessions_open {
            return false;
        }
        self.chrome.new_session_all_sessions_open = true;
        self.chrome.new_session_group_menu_path.clear();
        true
    }

    pub(in crate::features) fn close_new_session_all_sessions(&mut self) -> bool {
        let changed = self.chrome.new_session_all_sessions_open
            || !self.chrome.new_session_group_menu_path.is_empty();
        self.chrome.new_session_all_sessions_open = false;
        self.chrome.new_session_group_menu_path.clear();
        changed
    }

    pub(in crate::features) fn open_new_session_group(
        &mut self,
        group_id: String,
        depth: usize,
    ) -> bool {
        let unchanged = self.chrome.new_session_all_sessions_open
            && self.chrome.new_session_group_menu_path.get(depth) == Some(&group_id)
            && self.chrome.new_session_group_menu_path.len() == depth + 1;
        if unchanged {
            return false;
        }
        self.chrome.new_session_all_sessions_open = true;
        self.chrome.new_session_group_menu_path.truncate(depth);
        self.chrome.new_session_group_menu_path.push(group_id);
        true
    }

    pub(in crate::features) fn truncate_new_session_group_path(&mut self, depth: usize) -> bool {
        if self.chrome.new_session_group_menu_path.len() <= depth {
            return false;
        }
        self.chrome.new_session_group_menu_path.truncate(depth);
        true
    }

    pub(in crate::features) fn session_tab_scroll_into_view_pending(&self) -> bool {
        self.chrome.session_tab_scroll_into_view_pending
    }

    pub(in crate::features) fn consume_session_tab_scroll_into_view(&mut self) -> bool {
        std::mem::take(&mut self.chrome.session_tab_scroll_into_view_pending)
    }

    pub(in crate::features) fn session_tab_strip_scroll(&self) -> &ScrollHandle {
        &self.chrome.session_tab_strip_scroll
    }

    pub(in crate::features) fn session_tab_strip_has_overflow(&self) -> bool {
        self.chrome.session_tab_strip_has_overflow
    }

    pub(in crate::features) fn session_tab_strip_layout_is_current(
        &self,
        has_overflow: bool,
        viewport_width: Pixels,
    ) -> bool {
        self.chrome.session_tab_strip_has_overflow == has_overflow
            && self.chrome.session_tab_strip_viewport_width == Some(viewport_width)
    }

    pub(in crate::features) fn update_session_tab_strip_layout(
        &mut self,
        has_overflow: bool,
        viewport_width: Pixels,
    ) -> bool {
        let width_changed = self.chrome.session_tab_strip_viewport_width != Some(viewport_width);
        let overflow_changed = self.chrome.session_tab_strip_has_overflow != has_overflow;
        self.chrome.session_tab_strip_has_overflow = has_overflow;
        self.chrome.session_tab_strip_viewport_width = Some(viewport_width);
        if width_changed {
            self.chrome.session_tab_scroll_into_view_pending = true;
        }
        width_changed || overflow_changed
    }

    pub(in crate::features) fn request_session_tab_scroll_into_view(&mut self) {
        self.chrome.session_tab_scroll_into_view_pending = true;
    }

    pub(in crate::features) fn last_connect_failure_name(&self) -> Option<&str> {
        self.chrome.last_connect_failure_name.as_deref()
    }

    pub(in crate::features) fn last_connect_failure_error(&self) -> Option<&str> {
        self.chrome.last_connect_failure_error.as_deref()
    }

    pub(in crate::features) fn set_last_connect_failure(&mut self, name: String, error: String) {
        self.chrome.last_connect_failure_name = Some(name);
        self.chrome.last_connect_failure_error = Some(error);
    }

    pub(in crate::features) fn clear_last_connect_failure(&mut self) -> bool {
        self.chrome.last_connect_failure_name.take().is_some()
            | self.chrome.last_connect_failure_error.take().is_some()
    }
}
