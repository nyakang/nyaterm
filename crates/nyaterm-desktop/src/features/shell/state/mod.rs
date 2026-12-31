//! Authoritative transient state for the application shell.
//!
//! Domain modules own shell interaction lifecycles. Rendering stays in views,
//! with a single mutable owner for each state and no presentation mirrors.

mod bottom;
mod chrome;
mod diagnostics;
mod hover;
pub(super) mod layout;
mod navigation;
mod panels;
mod viewport;
mod workspace;

pub(in crate::features) use chrome::NewSessionMenuAnchor;
pub(in crate::features) use hover::{RESIZE_HANDLE_HOVER_DELAY, ResizeHandleHoverState};
pub(super) use panels::{FloatingPressSource, PANEL_STACK_MIN_HEIGHT};

use crate::features::shell::runtime_state::ShellRuntimeState;
use crate::features::shell::status::ShellStatus;
use crate::models::{
    ActivityBarLayoutState, BottomPanelMode, HeaderStatusState, NavItem, PanelOpenMode, RightFocus,
    SettingsTab,
};
use bottom::ShellBottomPanelState;
use chrome::ShellChromeState;
use diagnostics::ShellDiagnosticState;
use gpui::{AnyView, ScrollHandle};
use navigation::{ShellNavigationState, ShellSettingsNavigationState};
use nyaterm_ui::NyaWindowHandle;
use panels::ShellPanelState;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use viewport::{ShellViewportState, WallpaperCache};
use workspace::ShellWorkspaceState;

pub(in crate::features) struct ShellFeatureState {
    /// Application-wide transient status shown by shell chrome and terminal overlays.
    status: ShellStatus,
    /// GPUI event-pump, repaint, and shell-persistence scheduling bookkeeping.
    pub(super) runtime: ShellRuntimeState,
    pub(super) bottom_panel: ShellBottomPanelState,
    pub(super) viewport: ShellViewportState,
    pub(in crate::features) navigation: ShellNavigationState,
    pub(in crate::features) panels: ShellPanelState,
    pub(super) chrome: ShellChromeState,
    pub(in crate::features) workspace: ShellWorkspaceState,
    pub(in crate::features) layout: layout::ShellLayoutState,
    pub(super) diagnostics: ShellDiagnosticState,
    resize_handle_hover: ResizeHandleHoverState,
    /// The window `NyaTermApp` itself renders in.
    ///
    /// GPUI discards the handle `cx.open_window` returns at startup, and
    /// `cx.active_window()` is whatever the platform focused, which is the wrong
    /// answer when a child window opens from a background event. Child windows
    /// need this one to pick the display and the placement to open on.
    main_window: Option<NyaWindowHandle>,
    tab_strip_motion: HashMap<Option<String>, Rc<RefCell<super::tab_reorder::TabReorderMotion>>>,
    tab_strip_views: HashMap<Option<String>, AnyView>,
}

pub(in crate::features) struct ShellFeatureInit {
    pub status: String,
    pub selected_nav: NavItem,
    pub bottom_panel_mode: BottomPanelMode,
    pub command_bar_visible: bool,
    pub quick_commands_height: f32,
    pub command_send_height: f32,
    pub active_left_panel: Option<NavItem>,
    pub active_right_panel: Option<NavItem>,
    pub left_open_panels: Vec<String>,
    pub right_open_panels: Vec<String>,
    pub panel_stack_sizes: HashMap<String, f32>,
    pub panel_open_mode: PanelOpenMode,
    pub panel_multi_open: bool,
    pub left_sidebar_collapsed: bool,
    pub right_inspector_collapsed: bool,
    pub left_panel_width: f32,
    pub right_panel_width: f32,
    pub activity_bar_layout: ActivityBarLayoutState,
}
impl ShellFeatureState {
    pub(in crate::features) fn new(init: ShellFeatureInit) -> Self {
        Self {
            layout: Default::default(),
            tab_strip_motion: HashMap::new(),
            tab_strip_views: HashMap::new(),
            status: ShellStatus::Text(init.status),
            runtime: ShellRuntimeState::default(),
            bottom_panel: ShellBottomPanelState {
                mode: init.bottom_panel_mode,
                command_bar_visible: init.command_bar_visible,
                quick_commands_height: init.quick_commands_height,
                command_send_height: ShellBottomPanelState::clamp_command_send_height(
                    init.command_send_height,
                ),
                resize: None,
            },
            viewport: ShellViewportState {
                size: (1280., 800.),
                wallpaper: WallpaperCache::default(),
                last_change_at: None,
                title_drag_active_until: None,
            },
            navigation: ShellNavigationState {
                selected_nav: init.selected_nav,
                settings: ShellSettingsNavigationState {
                    active_tab: SettingsTab::General,
                    expanded_groups: HashSet::from(["workspace".to_string()]),
                },
            },
            panels: ShellPanelState {
                active_left: init.active_left_panel,
                active_right: init.active_right_panel,
                left_open: init.left_open_panels,
                right_open: init.right_open_panels,
                stack_sizes: init.panel_stack_sizes,
                open_mode: init.panel_open_mode,
                multi_open: init.panel_multi_open,
                floating_left: None,
                floating_right: None,
                last_floating_side: None,
                floating_press: None,
                floating_press_serial: 0,
                right_focus: RightFocus::Default,
                left_collapsed: init.left_sidebar_collapsed,
                right_collapsed: init.right_inspector_collapsed,
                mobile_left_open: false,
                mobile_right_open: false,
                left_width: init.left_panel_width,
                right_width: init.right_panel_width,
                resize: None,
                stack_resize: None,
            },
            chrome: ShellChromeState {
                title_menu_bar: None,
                activity_bar_layout: init.activity_bar_layout,
                activity_bar_context_menu: None,
                activity_bar_drop_target: None,
                header_status: HeaderStatusState::default(),
                header_status_menu_open: false,
                workspace_layout_menu_open: false,
                open_tabs_menu_open: false,
                new_session_menu_anchor: None,
                new_session_all_sessions_open: false,
                new_session_group_menu_path: Vec::new(),
                session_tab_strip_scroll: ScrollHandle::new(),
                session_tab_scroll_into_view_pending: false,
                session_tab_strip_has_overflow: false,
                session_tab_strip_viewport_width: None,
                last_connect_failure_name: None,
                last_connect_failure_error: None,
            },
            workspace: ShellWorkspaceState {
                windows: Default::default(),
                focused_group: None,
                hidden_sessions: HashSet::new(),
                editor_close: None,
                editor_exit_approvals: Default::default(),
                pane_focus_mode: false,
                split: None,
                split_resize: None,
                pane_roots: HashMap::new(),
                tab_owner: HashMap::new(),
                pane_layout_restored: false,
                pane_layout_loading: false,
            },
            diagnostics: ShellDiagnosticState::default(),
            resize_handle_hover: ResizeHandleHoverState::default(),
            main_window: None,
        }
    }

    pub(in crate::features) fn status(&self) -> std::borrow::Cow<'_, str> {
        self.status.message(&nyaterm_i18n::active_locale())
    }

    pub(in crate::features) fn status_label(&self) -> String {
        self.status.kind().label()
    }

    pub(in crate::features) fn set_operation(&mut self, status: ShellStatus) {
        self.status = status;
    }

    pub(in crate::features) fn set_status(&mut self, status: impl Into<String>) {
        self.status = ShellStatus::Text(status.into());
    }

    /// The window `NyaTermApp` renders in, once the first frame has run.
    pub(in crate::features) fn main_window(&self) -> Option<NyaWindowHandle> {
        self.main_window
    }

    /// Record the main window on the first frame that can see it.
    ///
    /// Only ever set once: `NyaTermApp` renders in exactly one window, and a
    /// child window's root is a different view type so it cannot land here.
    pub(in crate::features) fn remember_main_window(&mut self, handle: NyaWindowHandle) {
        if self.main_window.is_none() {
            self.main_window = Some(handle);
        }
    }
}

#[cfg(test)]
mod tests;
