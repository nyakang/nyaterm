use gpui::Context;
use nyaterm_core::models::workspace_layout::{
    BaseLayoutMode, LayoutActivityBars, LayoutBottomPanel, LayoutTitleBar,
    WorkspaceActivityBarLayout, WorkspaceLayoutOverrides, WorkspaceLayoutProfile,
    WorkspaceLayoutProfiles, WorkspacePanelLayout,
};
use nyaterm_ui::sizing::{UiDensity, UiMetrics};

use super::state::layout::SuspendedPanelPresentation;
use crate::features::NyaTermApp;
use crate::features::runtime_jobs::ActivitySide;
use crate::features::settings::UiLayoutSettingsUpdate;
use crate::models::{
    ActivityBarLayoutState, BottomPanelMode, NavItem, PanelOpenMode, PanelSide, RightFocus,
};

impl NyaTermApp {
    pub(in crate::features) fn apply_imported_workspace_layout(
        &mut self,
        ui: &nyaterm_core::WorkspaceUiState,
        settings: &nyaterm_core::AppSettingsSummary,
        cx: &mut Context<Self>,
    ) {
        let was_visible = self.transfer_browser_is_visible();
        self.remote_ops
            .set_stats_view_mode(ui.stats_view_mode.clone());
        self.start_workspace
            .set_view_mode(nyaterm_core::parse_asset_view_mode(
                ui.asset_view_mode.as_str(),
            ));
        let profiles = ui
            .layout_profiles
            .clone()
            .unwrap_or_else(|| WorkspaceLayoutProfiles::from_legacy(ui, settings));
        let profile = if profiles.is_supported() {
            profiles.profile(&profiles.effective_mode()).clone()
        } else {
            // Render the legacy projection while retaining the opaque future document.
            WorkspaceLayoutProfile::from_ui_and_settings(ui, settings)
        };
        self.restore_workspace_layout_profiles(Some(profiles));
        self.shell.layout.focus_pinned = [false; 2];
        self.apply_layout_profile(&profile);
        self.finish_workspace_layout_change(was_visible, cx);
    }

    pub(in crate::features) fn workspace_layout_mode(&self) -> BaseLayoutMode {
        self.shell
            .layout
            .profiles
            .as_ref()
            .map(WorkspaceLayoutProfiles::effective_mode)
            .unwrap_or_default()
    }

    pub(in crate::features) fn workspace_focus_active(&self) -> bool {
        self.shell.layout.focus_base.is_some()
    }

    /// Shell visual framing style, decoupled from `UiMetrics` density so framed
    /// chrome can evolve independently of compact/standard control sizing.
    pub(in crate::features) fn workspace_modern_chrome(&self) -> bool {
        !self.workspace_focus_active() && self.workspace_layout_mode() == BaseLayoutMode::Modern
    }

    pub(in crate::features) fn effective_ui_metrics(&self) -> UiMetrics {
        UiMetrics::new(
            if self.workspace_focus_active()
                || self.workspace_layout_mode() == BaseLayoutMode::Compact
            {
                UiDensity::Compact
            } else {
                UiDensity::Standard
            },
        )
        .with_ui_font_size(self.settings.summary().ui_font_size.clamp(12, 24))
    }

    pub(in crate::features) fn restore_workspace_layout_profiles(
        &mut self,
        profiles: Option<WorkspaceLayoutProfiles>,
    ) {
        self.shell.layout.profiles = profiles;
        self.shell.layout.focus_base = None;
        self.shell.layout.suspended_panels = None;
    }

    fn capture_live_layout_profile(&self) -> WorkspaceLayoutProfile {
        let mode = self.workspace_layout_mode();
        let mut profile = self
            .shell
            .layout
            .profiles
            .as_ref()
            .map(|profiles| profiles.profile(&mode).clone())
            .unwrap_or_default();
        let previous = std::mem::replace(
            &mut profile.panels,
            WorkspacePanelLayout::from_ui(&self.capture_live_workspace_ui_state()),
        );
        profile.panels.extra = previous.extra;
        // Keep unsupported saved choices while this reader is showing their
        // fallback. An explicit supported choice replaces them normally.
        for (saved, live) in [
            (
                previous.active_left_panel,
                &mut profile.panels.active_left_panel,
            ),
            (
                previous.active_right_panel,
                &mut profile.panels.active_right_panel,
            ),
        ] {
            if live.is_none()
                && saved
                    .as_deref()
                    .is_some_and(|id| NavItem::from_persistence_id(id).is_none())
            {
                *live = saved;
            }
        }
        if profile.panels.bottom_panel_mode == "hidden"
            && !matches!(
                previous.bottom_panel_mode.as_str(),
                "hidden" | "quick_commands" | "command_send"
            )
        {
            profile.panels.bottom_panel_mode = previous.bottom_panel_mode;
        }
        let previous_open_mode = previous.panel_open_mode.trim();
        if profile.panels.panel_open_mode == "docked"
            && !previous_open_mode.eq_ignore_ascii_case("docked")
            && !previous_open_mode.eq_ignore_ascii_case("floating")
        {
            profile.panels.panel_open_mode = previous.panel_open_mode;
        }
        let layout = self.shell.activity_bar_layout();
        profile.activity_bar = WorkspaceActivityBarLayout {
            left_top: layout.left_top.clone(),
            left_bottom: layout.left_bottom.clone(),
            right_top: layout.right_top.clone(),
            right_bottom: layout.right_bottom.clone(),
            hidden_items: layout.hidden_items.clone(),
            show_labels: layout.show_labels,
            extra: profile.activity_bar.extra,
        };
        profile
    }

    pub(in crate::features) fn capture_workspace_layout_profiles(
        &self,
    ) -> Option<WorkspaceLayoutProfiles> {
        let mut profiles = self.shell.layout.profiles.clone().unwrap_or_else(|| {
            let mut profiles = WorkspaceLayoutProfiles::from_legacy(
                &self.capture_live_workspace_ui_state(),
                self.settings.summary(),
            );
            // The settings summary can contain a shared save's projection; the
            // shell owns this window's live arrangement when profiles are born.
            let activity_bar = self.capture_live_layout_profile().activity_bar;
            profiles.standard.activity_bar = activity_bar.clone();
            profiles.compact.activity_bar = activity_bar.clone();
            profiles.modern.activity_bar = activity_bar;
            profiles
        });
        if profiles.is_supported() && !matches!(profiles.active_mode, BaseLayoutMode::Unknown(_)) {
            let mode = profiles.effective_mode();
            *profiles.profile_mut(&mode) = self
                .shell
                .layout
                .focus_base
                .clone()
                .unwrap_or_else(|| self.capture_live_layout_profile());
        }
        Some(profiles)
    }

    pub(in crate::features) fn workspace_layout_profile(
        &self,
        mode: BaseLayoutMode,
    ) -> WorkspaceLayoutProfile {
        self.capture_workspace_layout_profiles()
            .unwrap_or_default()
            .profile(&mode)
            .clone()
    }

    fn apply_layout_profile(&mut self, profile: &WorkspaceLayoutProfile) {
        let panels = &profile.panels;
        self.shell.panels.clear_floating();
        self.shell.panels.left_width = panels.left_panel_width.clamp(160, 720) as f32;
        self.shell.panels.right_width = panels.right_panel_width.clamp(200, 720) as f32;
        self.shell.panels.active_left = panels
            .active_left_panel
            .as_deref()
            .and_then(NavItem::from_persistence_id);
        self.shell.panels.active_right = panels
            .active_right_panel
            .as_deref()
            .and_then(NavItem::from_persistence_id);
        self.shell.panels.left_collapsed = panels.left_panel_collapsed;
        self.shell.panels.right_collapsed = panels.right_panel_collapsed;
        self.shell.panels.left_open = panels.left_open_panels.clone();
        self.shell.panels.right_open = panels.right_open_panels.clone();
        self.shell.panels.stack_sizes = panels
            .panel_stack_sizes
            .iter()
            .map(|(id, weight)| (id.clone(), *weight as f32 / 1000.))
            .collect();
        self.shell.panels.multi_open = panels.panel_multi_open;
        self.shell.panels.open_mode = PanelOpenMode::from_setting(&panels.panel_open_mode);
        self.shell.panels.right_focus = RightFocus::Default;
        self.shell.panels.mobile_left_open = false;
        self.shell.panels.mobile_right_open = false;
        self.shell.panels.resize = None;
        self.shell.panels.stack_resize = None;
        self.shell.bottom_panel.quick_commands_height =
            panels.bottom_panel_height.clamp(36, 520) as f32;
        self.shell.bottom_panel.command_send_height =
            panels.serial_send_panel_height.clamp(120, 520) as f32;
        self.shell.bottom_panel.mode = match panels.bottom_panel_mode.as_str() {
            "quick_commands" => BottomPanelMode::QuickCommands,
            "command_send" => BottomPanelMode::CommandSend,
            _ => BottomPanelMode::Hidden,
        };
        self.shell.bottom_panel.command_bar_visible =
            panels.quick_commands_visible.unwrap_or(false)
                && self.commands.quick_view_mode().is_command_bar();
        self.shell.bottom_panel.resize = None;
        self.transfer
            .restore_layout_panel_height(panels.transfer_panel_height as f32);
        let bar = &profile.activity_bar;
        self.shell.chrome.activity_bar_layout = ActivityBarLayoutState {
            left_top: bar.left_top.clone(),
            left_bottom: bar.left_bottom.clone(),
            right_top: bar.right_top.clone(),
            right_bottom: bar.right_bottom.clone(),
            hidden_items: bar.hidden_items.clone(),
            show_labels: bar.show_labels,
        };
        self.normalize_activity_bar_layout();
    }

    pub(in crate::features) fn set_workspace_layout_mode(
        &mut self,
        mode: BaseLayoutMode,
        cx: &mut Context<Self>,
    ) {
        let has_unknown_mode = self
            .shell
            .layout
            .profiles
            .as_ref()
            .is_some_and(|profiles| matches!(profiles.active_mode, BaseLayoutMode::Unknown(_)));
        if mode.effective() == self.workspace_layout_mode() && !has_unknown_mode {
            if self.workspace_focus_active() {
                self.toggle_workspace_focus(cx);
            }
            return;
        }
        let was_visible = self.transfer_browser_is_visible();
        let mut profiles = self.capture_workspace_layout_profiles().unwrap_or_default();
        if !profiles.is_supported() {
            return;
        }
        let mode = mode.effective();
        let target = profiles.profile(&mode).clone();
        profiles.active_mode = mode;
        self.shell.layout.focus_base = None;
        self.shell.layout.focus_pinned = [false; 2];
        self.shell.layout.suspended_panels = None;
        self.shell.layout.profiles = Some(profiles);
        self.apply_layout_profile(&target);
        self.finish_workspace_layout_change(was_visible, cx);
    }

    /// Selecting Focus is idempotent; the shortcut toggles it back to the prior layout.
    pub(in crate::features) fn enter_workspace_focus(&mut self, cx: &mut Context<Self>) {
        if !self.workspace_focus_active() {
            self.toggle_workspace_focus(cx);
        }
    }

    pub(in crate::features) fn toggle_workspace_focus(&mut self, cx: &mut Context<Self>) {
        let was_visible = self.transfer_browser_is_visible();
        self.shell.layout.focus_pinned = [false; 2];
        if let Some(base) = self.shell.layout.focus_base.take() {
            self.apply_layout_profile(&base);
            if let Some(panels) = self.shell.layout.suspended_panels.take() {
                self.shell
                    .panels
                    .set_floating_panel(PanelSide::Left, panels.floating[0]);
                self.shell
                    .panels
                    .set_floating_panel(PanelSide::Right, panels.floating[1]);
                self.shell.panels.last_floating_side = panels.last_floating_side;
                self.shell.panels.mobile_left_open = panels.mobile_open[0];
                self.shell.panels.mobile_right_open = panels.mobile_open[1];
                self.shell.panels.right_focus = panels.right_focus;
            }
        } else {
            self.shell.layout.profiles = self.capture_workspace_layout_profiles();
            self.shell.layout.focus_base = Some(self.capture_live_layout_profile());
            self.shell.layout.suspended_panels = Some(SuspendedPanelPresentation {
                floating: [
                    self.shell.floating_panel(PanelSide::Left),
                    self.shell.floating_panel(PanelSide::Right),
                ],
                last_floating_side: self.shell.panels.last_floating_side,
                mobile_open: [
                    self.shell.mobile_left_panel_open(),
                    self.shell.mobile_right_panel_open(),
                ],
                right_focus: self.shell.panels.right_focus,
            });
            self.shell.panels.clear_floating();
            self.shell.panels.active_left = None;
            self.shell.panels.active_right = None;
            self.shell.panels.left_open.clear();
            self.shell.panels.right_open.clear();
            self.shell.panels.left_collapsed = true;
            self.shell.panels.right_collapsed = true;
            self.shell.panels.right_focus = RightFocus::Default;
            self.shell.panels.open_mode = PanelOpenMode::Floating;
            self.shell.panels.mobile_left_open = false;
            self.shell.panels.mobile_right_open = false;
            self.shell.bottom_panel.mode = BottomPanelMode::Hidden;
            self.shell.bottom_panel.command_bar_visible = false;
        }
        self.finish_workspace_layout_change(was_visible, cx);
    }

    pub(in crate::features) fn workspace_focus_panel_pinned(&self, side: PanelSide) -> bool {
        self.workspace_focus_active()
            && self.shell.layout.focus_pinned[match side {
                PanelSide::Left => 0,
                PanelSide::Right => 1,
            }]
    }

    pub(in crate::features) fn toggle_workspace_focus_panel_pin(
        &mut self,
        side: PanelSide,
        cx: &mut Context<Self>,
    ) {
        if !self.workspace_focus_active() {
            return;
        }
        let index = match side {
            PanelSide::Left => 0,
            PanelSide::Right => 1,
        };
        self.shell.layout.focus_pinned[index] = !self.shell.layout.focus_pinned[index];
        self.shell.panels.clear_floating_outside_press();
        cx.notify();
    }

    pub(in crate::features) fn update_workspace_layout_profile_preferences(
        &mut self,
        mode: BaseLayoutMode,
        overrides: WorkspaceLayoutOverrides,
        panel_open_mode: String,
        cx: &mut Context<Self>,
    ) {
        let was_visible = self.transfer_browser_is_visible();
        let mut profiles = self.capture_workspace_layout_profiles().unwrap_or_default();
        if !profiles.is_supported() {
            return;
        }
        let profile = profiles.profile_mut(&mode);
        let previous_bars = profile.overrides.activity_bars.clone();
        let previous_bottom = profile.overrides.bottom_panel.clone();
        profile.overrides = overrides;
        profile.panels.panel_open_mode = panel_open_mode;
        if previous_bars != profile.overrides.activity_bars {
            relocate_profile_panels(profile);
        }
        match profile.overrides.bottom_panel {
            LayoutBottomPanel::Auto
                if mode == BaseLayoutMode::Compact
                    && previous_bottom != LayoutBottomPanel::Auto =>
            {
                // Returning to the Compact preset removes an explicit visibility
                // override; unrelated edits must preserve an already-Auto panel.
                profile.panels.bottom_panel_mode = "hidden".into();
                profile.panels.quick_commands_visible = Some(false);
            }
            LayoutBottomPanel::Hidden => {
                profile.panels.bottom_panel_mode = "hidden".into();
                profile.panels.quick_commands_visible = Some(false);
            }
            LayoutBottomPanel::Visible => {
                if profile.panels.bottom_panel_mode == "hidden" {
                    profile.panels.bottom_panel_mode = "quick_commands".into();
                }
                profile.panels.quick_commands_visible =
                    Some(profile.panels.bottom_panel_mode == "quick_commands");
            }
            _ => {}
        }
        let profile = profile.clone();
        let active = profiles.effective_mode() == mode;
        self.shell.layout.profiles = Some(profiles);
        if active {
            if self.workspace_focus_active() {
                self.shell.layout.focus_base = Some(profile);
            } else {
                self.apply_layout_profile(&profile);
            }
        }
        self.finish_workspace_layout_change(was_visible, cx);
    }

    fn finish_workspace_layout_change(
        &mut self,
        browser_was_visible: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(owner) = self.shell.main_window() {
            nyaterm_ui::sizing::publish_window_metrics_for_handle(
                owner.into(),
                self.effective_ui_metrics(),
                cx,
            );
        }
        self.persist_ui_layout();
        self.transfer_browser_layout_visibility_changed(browser_was_visible, cx);
        self.sync_remote_panel_demand(cx);
        self.defer_remote_panel_snapshot_flush(cx);
        self.defer_connection_panel_snapshot_flush(cx);
        self.defer_ai_panel_snapshot_flush(cx);
        self.defer_transfer_panel_snapshot_flush(cx);
        self.request_settings_panel_refresh(cx);
        self.resize_all_known_terminal_surfaces();
        self.sync_terminal_frame_snapshot_priority();
        cx.notify();
    }

    pub(in crate::features) fn workspace_layout_overrides(&self) -> WorkspaceLayoutOverrides {
        self.shell
            .layout
            .profiles
            .as_ref()
            .map(|profiles| {
                profiles
                    .profile(&profiles.effective_mode())
                    .overrides
                    .clone()
            })
            .unwrap_or_default()
    }

    pub(in crate::features) fn workspace_title_tabs_integrated(&self) -> bool {
        if self.shell.pane_focus_mode()
            || self
                .shell
                .terminal_window_tree()
                .is_some_and(|tree| tree.leaf_ids().len() > 1)
        {
            return false;
        }
        let requested = if self.workspace_focus_active() {
            true
        } else {
            match self.workspace_layout_overrides().title_bar {
                LayoutTitleBar::Separate => false,
                LayoutTitleBar::Integrated => true,
                _ => self.workspace_layout_mode() == BaseLayoutMode::Compact,
            }
        };
        requested
            && (!self.workspace_tab_ids().is_empty()
                || self.session.start_has_pending()
                || self.session.start_has_failed()
                || self.shell.last_connect_failure_name().is_some())
    }

    pub(in crate::features) fn workspace_title_bar_height(&self) -> f32 {
        let metrics = self.effective_ui_metrics();
        let base_height = if cfg!(target_os = "macos") {
            // Keep room for the native traffic-light controls.
            40.
        } else {
            metrics.choose(40., 32.)
        };
        base_height.max(metrics.form_control_height() + 1.).max(
            if self.workspace_title_tabs_integrated() {
                metrics.tab_height() + 1.
            } else {
                0.
            },
        )
    }

    pub(in crate::features) fn integrated_workspace_tab_strip(
        &mut self,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let group = self
            .shell
            .terminal_window_tree()
            .and_then(|tree| tree.leaf_ids().into_iter().next());
        self.session_tab_strip_for_group(group, cx)
    }

    pub(in crate::features) fn workspace_activity_bar_width(&self, side: ActivitySide) -> f32 {
        if self.workspace_focus_active() || !self.activity_side_has_items(side) {
            return 0.;
        }
        self.effective_ui_metrics()
            .activity_bar_width(self.shell.activity_bar_layout().show_labels)
    }

    pub(in crate::features) fn workspace_panel_side(&self, original: PanelSide) -> PanelSide {
        match self.workspace_layout_overrides().activity_bars {
            LayoutActivityBars::Left => PanelSide::Left,
            LayoutActivityBars::Right => PanelSide::Right,
            _ => original,
        }
    }

    pub(in crate::features) fn project_persistent_workspace_layout(
        &self,
        update: &mut UiLayoutSettingsUpdate,
    ) {
        let Some(profile) = &self.shell.layout.focus_base else {
            return;
        };
        let panels = &profile.panels;
        update.left_panel_width = panels.left_panel_width;
        update.right_panel_width = panels.right_panel_width;
        update.transfer_height = panels.transfer_panel_height;
        update.quick_command_height = panels.bottom_panel_height;
        update.quick_command_visible = panels.quick_commands_visible.unwrap_or(false);
        update.serial_send_height = panels.serial_send_panel_height;
        update.serial_send_visible = panels.bottom_panel_mode == "command_send";
        update.active_left_panel = panels.active_left_panel.clone();
        update.active_right_panel = panels.active_right_panel.clone();
        update.left_panel_collapsed = panels.left_panel_collapsed;
        update.right_panel_collapsed = panels.right_panel_collapsed;
        update.panel_open_mode = panels.panel_open_mode.clone();
        update.panel_multi_open = panels.panel_multi_open;
        update.left_open_panels = panels.left_open_panels.clone();
        update.right_open_panels = panels.right_open_panels.clone();
        update.panel_stack_sizes = panels.panel_stack_sizes.clone().into_iter().collect();
        let bar = &profile.activity_bar;
        update.activity_bar_left_top = bar.left_top.clone();
        update.activity_bar_left_bottom = bar.left_bottom.clone();
        update.activity_bar_right_top = bar.right_top.clone();
        update.activity_bar_right_bottom = bar.right_bottom.clone();
        update.activity_bar_hidden_items = bar.hidden_items.clone();
        update.activity_bar_show_labels = bar.show_labels;
    }
}

/// Moving the rail also moves its open tools. Original entry zones are retained
/// so selecting both sides can distribute tools back without resetting ordering.
fn relocate_profile_panels(profile: &mut WorkspaceLayoutProfile) {
    let mut open = Vec::new();
    let panels = &profile.panels;
    for (collapsed, active, stack) in [
        (
            panels.left_panel_collapsed,
            &panels.active_left_panel,
            &panels.left_open_panels,
        ),
        (
            panels.right_panel_collapsed,
            &panels.active_right_panel,
            &panels.right_open_panels,
        ),
    ] {
        if !collapsed {
            for id in active.iter().chain(stack) {
                if !open.contains(id) {
                    open.push(id.clone());
                }
            }
        }
    }
    let mut left = Vec::new();
    let mut right = Vec::new();
    for id in open {
        let goes_left = match profile.overrides.activity_bars {
            LayoutActivityBars::Left => true,
            LayoutActivityBars::Right => false,
            _ => {
                profile.activity_bar.left_top.contains(&id)
                    || profile.activity_bar.left_bottom.contains(&id)
            }
        };
        if goes_left {
            left.push(id);
        } else {
            right.push(id);
        }
    }
    profile.panels.active_left_panel = left.first().cloned();
    profile.panels.active_right_panel = right.first().cloned();
    profile.panels.left_panel_collapsed = left.is_empty();
    profile.panels.right_panel_collapsed = right.is_empty();
    profile.panels.left_open_panels = left;
    profile.panels.right_open_panels = right;
}

#[cfg(test)]
mod tests;
