use gpui::{Context, Window};

use crate::features::NyaTermApp;
use crate::models::{NavItem, PanelSide, RightFocus, SettingsTab};
use nyaterm_i18n::t;

impl NyaTermApp {
    pub(in crate::features) fn open_page(&mut self, item: NavItem, cx: &mut Context<Self>) {
        if item == NavItem::Settings || item.opens_settings() {
            self.open_settings_page(None, cx);
            return;
        }
        self.open_panel(item, cx);
    }

    pub(in crate::features) fn open_settings_page(
        &mut self,
        target: Option<SettingsTab>,
        cx: &mut Context<Self>,
    ) {
        self.open_settings_target(target, false, cx);
    }

    pub(in crate::features) fn open_manual_sync(&mut self, cx: &mut Context<Self>) {
        self.open_settings_target(Some(SettingsTab::SyncBackup), true, cx);
    }

    fn open_settings_target(
        &mut self,
        target: Option<SettingsTab>,
        sync_now: bool,
        cx: &mut Context<Self>,
    ) {
        self.hide_secret_inputs(cx);
        if let Some(controller) = self
            .desktop_controller
            .as_ref()
            .and_then(|controller| controller.upgrade())
        {
            let workspace_id = self.workspace_id;
            let handled = controller.update(cx, |controller, cx| {
                if sync_now {
                    controller.activate_settings_target(workspace_id, target, true, cx)
                } else {
                    controller.activate_or_claim_settings(workspace_id, target, cx)
                }
            });
            if handled {
                self.shell
                    .set_status(t!("settings.alreadyOpenInAnotherWindow").to_string());
                cx.notify();
                return;
            }
        }
        self.begin_settings_draft(cx);
        self.reveal_settings_editor(target, cx);
        if sync_now {
            self.reveal_manual_sync(cx);
        }
    }

    /// Reveal an existing editor without claiming ownership or recreating a closed draft.
    pub(crate) fn reveal_settings_editor(
        &mut self,
        target: Option<SettingsTab>,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.has_settings_draft() {
            return;
        }
        let browser_was_visible = self.transfer_browser_is_visible();
        self.hide_secret_inputs(cx);
        if let Some(tab) = target {
            self.focus_settings_tab(tab, cx);
        }
        // Inputs are built where a tab is revealed, never in its render.
        let tab = self.shell.navigation.settings.active_tab;
        self.ensure_settings_tab_inputs(tab, cx);
        if let Some(group) = tab.expandable_group_id() {
            self.shell
                .navigation
                .settings
                .expanded_groups
                .insert(group.to_string());
        }
        self.shell.navigation.selected_nav = NavItem::Settings;
        self.transfer_browser_visibility_changed(browser_was_visible, cx);
        self.sync_host_tools(cx);
        self.shell.set_status("settings opened".to_string());
        self.open_settings_workspace_tab(cx);
    }

    pub(in crate::features) fn open_panel(&mut self, item: NavItem, cx: &mut Context<Self>) {
        if item == NavItem::AiAssistant {
            self.defer_ai_panel_snapshot_flush(cx);
        }
        if item == NavItem::Transfers {
            self.note_file_manager_manual_sidebar_open();
        }
        let browser_was_visible = self.transfer_browser_is_visible();
        self.hide_secret_inputs(cx);
        if item == NavItem::Settings || item.opens_settings() {
            self.open_page(NavItem::Settings, cx);
            return;
        }

        if item == NavItem::Notes {
            self.load_notes_if_needed(cx);
        }

        if self.shell.panel_is_floating()
            && let Some(side) = self.panel_side_for_item(item)
        {
            self.toggle_floating_panel(item, side, cx);
            return;
        }

        if self.shell.panels.multi_open && self.panel_side_for_item(item).is_some() {
            self.open_or_toggle_panel(item, cx);
            return;
        }

        self.shell.navigation.selected_nav = item;
        self.shell.panels.right_focus = if item == NavItem::Recording {
            RightFocus::Recording
        } else {
            RightFocus::Default
        };

        match self.panel_side_for_item(item) {
            Some(PanelSide::Left) => {
                let already_open = self.shell.panels.active_left == Some(item)
                    && !self.shell.panels.left_collapsed;
                if already_open {
                    self.shell.panels.left_collapsed = true;
                    self.shell.panels.active_left = None;
                    self.shell.set_status(format!("{} closed", item.label()));
                } else {
                    self.shell.panels.active_left = Some(item);
                    self.shell.panels.left_collapsed = false;
                    self.shell.set_status(format!("{} opened", item.label()));
                }
            }
            Some(PanelSide::Right) => {
                let already_open = self.shell.panels.active_right == Some(item)
                    && !self.shell.panels.right_collapsed;
                if already_open {
                    self.shell.panels.right_collapsed = true;
                    self.shell.panels.active_right = None;
                    self.shell.panels.right_focus = RightFocus::Default;
                    self.shell.set_status(format!("{} closed", item.label()));
                } else {
                    self.shell.panels.active_right = Some(item);
                    self.shell.panels.right_collapsed = false;
                    self.shell.set_status(format!("{} opened", item.label()));
                }
            }
            None => {
                self.shell.panels.left_collapsed = false;
                self.shell.panels.right_collapsed = false;
            }
        }

        self.persist_ui_layout();
        self.transfer_browser_visibility_changed(browser_was_visible, cx);
        self.sync_host_tools(cx);
        cx.notify();
        // Publish the new panel visibility and browser state.
        self.flush_transfer_panel_snapshot(cx);
    }

    pub(in crate::features) fn ensure_panel_open(&mut self, item: NavItem, cx: &mut Context<Self>) {
        if item == NavItem::AiAssistant {
            self.defer_ai_panel_snapshot_flush(cx);
        }
        let browser_was_visible = self.transfer_browser_is_visible();
        if self.shell.panel_is_floating()
            && let Some(side) = self.panel_side_for_item(item)
        {
            self.shell.panels.set_floating_panel(side, Some(item));
            self.transfer_browser_visibility_changed(browser_was_visible, cx);
            self.sync_host_tools(cx);
            return;
        }
        if self.shell.panels.multi_open && self.panel_side_for_item(item).is_some() {
            self.ensure_panel_in_stack(item, cx);
            return;
        }
        self.shell.navigation.selected_nav = item;
        match self.panel_side_for_item(item) {
            Some(PanelSide::Left) => {
                self.shell.panels.active_left = Some(item);
                self.shell.panels.left_collapsed = false;
            }
            Some(PanelSide::Right) => {
                self.shell.panels.active_right = Some(item);
                self.shell.panels.right_collapsed = false;
                self.shell.panels.right_focus = if item == NavItem::Recording {
                    RightFocus::Recording
                } else {
                    RightFocus::Default
                };
            }
            None => {}
        }
        self.transfer_browser_visibility_changed(browser_was_visible, cx);
        self.sync_host_tools(cx);
    }

    fn panel_side_uses_mobile_drawer(&self, side: PanelSide) -> bool {
        if cfg!(target_os = "macos") || self.shell.panel_is_floating() {
            return false;
        }
        let threshold = match side {
            PanelSide::Left => 1024.,
            PanelSide::Right => 768.,
        };
        self.shell.viewport_size().0 < threshold
    }

    pub(in crate::features) fn focus_ai_chat_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.ai.settings_config().enabled {
            if self.existing_text_input("ai.chat.prompt").is_none() {
                self.flush_ai_panel_snapshot(cx);
            }
            if let Some(input) = self.existing_text_input("ai.chat.prompt") {
                input.update(cx, |input, cx| input.focus_with_cursor_at_end(window, cx));
                return;
            }
        }
        window.focus(self.ai.chat_focus(), cx);
    }

    fn dismiss_ai_panel_popovers(&mut self, cx: &mut Context<Self>) {
        let mut changed = false;
        if self.ai.history_is_open() {
            self.ai.close_history();
            let _ = self.ai.take_history_focus();
            self.forget_text_inputs("ai.history-search");
            changed = true;
        }
        if self.ai.transient_menus_are_open() {
            self.ai.close_transient_menus();
            changed = true;
        }
        if changed {
            self.defer_ai_panel_snapshot_flush(cx);
        }
    }

    pub(in crate::features) fn open_ai_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side = self.panel_side_for_item(NavItem::AiAssistant);
        self.hide_secret_inputs(cx);
        self.ensure_panel_open(NavItem::AiAssistant, cx);
        if !self.shell.panel_is_floating() {
            if let Some(side) = side
                && self.panel_side_uses_mobile_drawer(side)
            {
                match side {
                    PanelSide::Left => self.shell.panels.mobile_left_open = true,
                    PanelSide::Right => self.shell.panels.mobile_right_open = true,
                }
            }
            self.persist_ui_layout();
            self.flush_transfer_panel_snapshot(cx);
        }
        if self.panel_is_rendered(NavItem::AiAssistant) {
            self.focus_ai_chat_input(window, cx);
            self.shell.set_status("AI panel focused".to_string());
        }
        cx.notify();
    }

    pub(in crate::features) fn hide_ai_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(side) = self.panel_side_for_item(NavItem::AiAssistant) else {
            return;
        };
        self.dismiss_ai_panel_popovers(cx);
        if self.shell.panel_is_floating() {
            self.close_floating_panel(side, cx);
        } else {
            let browser_was_visible = self.transfer_browser_is_visible();
            let mobile_drawer = self.panel_side_uses_mobile_drawer(side);
            if self.shell.panels.multi_open {
                let fallback = self
                    .side_open_panel_ids(side)
                    .into_iter()
                    .find_map(|open_id| NavItem::from_persistence_id(&open_id));
                match side {
                    PanelSide::Left => {
                        self.shell.panels.active_left = fallback;
                        self.shell.panels.left_collapsed = fallback.is_none();
                    }
                    PanelSide::Right => {
                        self.shell.panels.active_right = fallback;
                        self.shell.panels.right_collapsed = fallback.is_none();
                        self.shell.panels.right_focus = RightFocus::Default;
                    }
                }
                self.ensure_visible_notes_loaded(cx);
            } else {
                match side {
                    PanelSide::Left => {
                        self.shell.panels.active_left = None;
                        self.shell.panels.left_collapsed = true;
                    }
                    PanelSide::Right => {
                        self.shell.panels.active_right = None;
                        self.shell.panels.right_collapsed = true;
                        self.shell.panels.right_focus = RightFocus::Default;
                    }
                }
            }
            let side_collapsed = match side {
                PanelSide::Left => self.shell.panels.left_collapsed,
                PanelSide::Right => self.shell.panels.right_collapsed,
            };
            if mobile_drawer || side_collapsed {
                self.shell.close_mobile_panel(side);
            }
            self.persist_ui_layout();
            self.transfer_browser_visibility_changed(browser_was_visible, cx);
            self.sync_host_tools(cx);
            self.flush_transfer_panel_snapshot(cx);
        }
        self.focus_active_workspace_surface(window, cx);
        self.shell.set_status("AI panel hidden".to_string());
        cx.notify();
    }

    pub(in crate::features) fn toggle_ai_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.panel_is_rendered(NavItem::AiAssistant) {
            self.hide_ai_panel(window, cx);
        } else {
            self.open_ai_panel(window, cx);
        }
    }

    pub(in crate::features) fn toggle_left_sidebar(&mut self, cx: &mut Context<Self>) {
        let browser_was_visible = self.transfer_browser_is_visible();
        if self.shell.panels.multi_open {
            if self.left_side_open() {
                self.shell.panels.left_open.clear();
                self.shell.panels.active_left = None;
                self.shell.panels.left_collapsed = true;
                self.shell.set_status("left sidebar collapsed".to_string());
            } else if let Some(panel) = self.first_side_panel_on_side(PanelSide::Left) {
                self.shell.panels.active_left = Some(panel);
                self.shell.panels.left_open.clear();
                if self.is_stackable_panel_entry(panel.persistence_id()) {
                    self.shell
                        .panels
                        .left_open
                        .push(panel.persistence_id().to_string());
                }
                self.shell.panels.left_collapsed = false;
                self.shell.set_status("left sidebar expanded".to_string());
            }
        } else if self.shell.panels.left_collapsed || self.shell.panels.active_left.is_none() {
            self.shell.panels.active_left = self.first_side_panel_on_side(PanelSide::Left);
            self.shell.panels.left_collapsed = false;
            self.shell.set_status("left sidebar expanded".to_string());
        } else {
            self.shell.panels.active_left = None;
            self.shell.panels.left_collapsed = true;
            self.shell.set_status("left sidebar collapsed".to_string());
        }
        self.persist_ui_layout();
        self.ensure_visible_notes_loaded(cx);
        if self.panel_is_rendered(NavItem::AiAssistant) {
            self.defer_ai_panel_snapshot_flush(cx);
        }
        self.transfer_browser_visibility_changed(browser_was_visible, cx);
        self.sync_host_tools(cx);
        cx.notify();
    }

    pub(in crate::features) fn toggle_right_inspector(&mut self, cx: &mut Context<Self>) {
        let browser_was_visible = self.transfer_browser_is_visible();
        if self.shell.panels.multi_open {
            if self.right_side_open() {
                self.shell.panels.right_open.clear();
                self.shell.panels.active_right = None;
                self.shell.panels.right_collapsed = true;
                self.shell.set_status("right sidebar collapsed".to_string());
            } else if let Some(panel) = self.first_side_panel_on_side(PanelSide::Right) {
                self.shell.panels.active_right = Some(panel);
                self.shell.panels.right_open.clear();
                if self.is_stackable_panel_entry(panel.persistence_id()) {
                    self.shell
                        .panels
                        .right_open
                        .push(panel.persistence_id().to_string());
                }
                self.shell.panels.right_collapsed = false;
                self.shell.set_status("right sidebar expanded".to_string());
            }
        } else if self.shell.panels.right_collapsed || self.shell.panels.active_right.is_none() {
            self.shell.panels.active_right = self.first_side_panel_on_side(PanelSide::Right);
            self.shell.panels.right_collapsed = false;
            self.shell.set_status("right sidebar expanded".to_string());
        } else {
            self.shell.panels.active_right = None;
            self.shell.panels.right_collapsed = true;
            self.shell.set_status("right sidebar collapsed".to_string());
        }
        self.persist_ui_layout();
        self.ensure_visible_notes_loaded(cx);
        if self.panel_is_rendered(NavItem::AiAssistant) {
            self.defer_ai_panel_snapshot_flush(cx);
        }
        self.transfer_browser_visibility_changed(browser_was_visible, cx);
        self.sync_host_tools(cx);
        cx.notify();
    }

    pub(in crate::features) fn toggle_mobile_left_drawer(&mut self, cx: &mut Context<Self>) {
        let browser_was_visible = self.transfer_browser_is_visible();
        if self.shell.panels.mobile_left_open {
            self.shell.panels.mobile_left_open = false;
        } else {
            if self.shell.panels.active_left.is_none() {
                self.shell.panels.active_left = self.first_side_panel_on_side(PanelSide::Left);
            }
            self.shell.panels.left_collapsed = false;
            self.shell.panels.mobile_left_open = true;
        }
        self.ensure_visible_notes_loaded(cx);
        if self.panel_is_rendered(NavItem::AiAssistant) {
            self.defer_ai_panel_snapshot_flush(cx);
        }
        self.transfer_browser_visibility_changed(browser_was_visible, cx);
        self.sync_host_tools(cx);
        cx.notify();
    }

    pub(in crate::features) fn toggle_mobile_right_drawer(&mut self, cx: &mut Context<Self>) {
        let browser_was_visible = self.transfer_browser_is_visible();
        if self.shell.panels.mobile_right_open {
            self.shell.panels.mobile_right_open = false;
        } else {
            if self.shell.panels.active_right.is_none() {
                self.shell.panels.active_right = self.first_side_panel_on_side(PanelSide::Right);
            }
            self.shell.panels.right_collapsed = false;
            self.shell.panels.mobile_right_open = true;
        }
        self.ensure_visible_notes_loaded(cx);
        if self.panel_is_rendered(NavItem::AiAssistant) {
            self.defer_ai_panel_snapshot_flush(cx);
        }
        self.transfer_browser_visibility_changed(browser_was_visible, cx);
        self.sync_host_tools(cx);
        cx.notify();
    }

    pub(in crate::features) fn current_left_panel(&self) -> Option<NavItem> {
        if self.shell.panels.left_collapsed {
            return None;
        }
        if self.shell.panels.multi_open {
            if self.side_overlay_panel(PanelSide::Left).is_some()
                || !self.side_open_panel_ids(PanelSide::Left).is_empty()
            {
                return self
                    .side_overlay_panel(PanelSide::Left)
                    .or(self.shell.panels.active_left)
                    .or_else(|| {
                        self.side_open_panel_ids(PanelSide::Left)
                            .first()
                            .and_then(|id| NavItem::from_persistence_id(id))
                    });
            }
            return None;
        }
        self.shell.panels.active_left
    }

    pub(in crate::features) fn current_right_panel(&self) -> Option<NavItem> {
        if self.shell.panels.right_collapsed {
            return None;
        }
        if self.shell.panels.multi_open {
            if self.side_overlay_panel(PanelSide::Right).is_some()
                || !self.side_open_panel_ids(PanelSide::Right).is_empty()
            {
                return self
                    .side_overlay_panel(PanelSide::Right)
                    .or(self.shell.panels.active_right)
                    .or_else(|| {
                        self.side_open_panel_ids(PanelSide::Right)
                            .first()
                            .and_then(|id| NavItem::from_persistence_id(id))
                    })
                    .or(if self.shell.panels.right_focus == RightFocus::Recording {
                        Some(NavItem::Recording)
                    } else {
                        None
                    });
            }
            return if self.shell.panels.right_focus == RightFocus::Recording {
                Some(NavItem::Recording)
            } else {
                None
            };
        }
        self.shell.panels.active_right.or(
            if self.shell.panels.right_focus == RightFocus::Recording {
                Some(NavItem::Recording)
            } else {
                None
            },
        )
    }

    pub(in crate::features) fn left_side_open(&self) -> bool {
        self.current_left_panel().is_some()
            || (self.shell.panels.multi_open
                && !self.side_open_panel_ids(PanelSide::Left).is_empty())
    }

    pub(in crate::features) fn right_side_open(&self) -> bool {
        self.current_right_panel().is_some()
            || (self.shell.panels.multi_open
                && !self.side_open_panel_ids(PanelSide::Right).is_empty())
    }
}

#[cfg(test)]
mod tests;
