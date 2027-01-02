use gpui::{
    Context, IntoElement, MouseDownEvent, ParentElement as _, Render, Styled as _, Window, div, px,
    rgb,
};
use nyaterm_core::truncate_preview;
use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;

use crate::features::{NyaTermApp, runtime_jobs::ActivitySide, view_widgets::mono_icon};
use crate::models::{
    ActivityBarContextMenuState, ActivityBarContextTarget, ActivityBarEntry,
    ActivityBarLayoutState, ActivityBarZone, BottomPanelMode, NavItem, PanelSide,
};

#[derive(Clone, Debug)]
pub(in crate::features) struct ActivityBarDragPayload {
    pub entry_id: String,
    pub label: String,
    /// The dragged entry's own icon, so the preview reads as the thing being moved.
    pub icon_path: &'static str,
}

/// A pending activity-bar drag-sort drop target recorded while a drag hovers
/// an icon: the dragged entry will be inserted before (`after: false`) or
/// after (`after: true`) the visible slot `(zone, index)`. Transient view
/// state; never persisted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::features) struct ActivityBarDropTarget {
    pub zone: ActivityBarZone,
    pub index: usize,
    pub after: bool,
    /// The hovered icon's bounds, used to drop the record once the pointer
    /// leaves it.
    pub bounds: gpui::Bounds<gpui::Pixels>,
}

pub(in crate::features) struct ActivityBarDragPreview {
    payload: ActivityBarDragPayload,
    position: gpui::Point<gpui::Pixels>,
}

impl ActivityBarDragPreview {
    pub(in crate::features) fn new(
        payload: ActivityBarDragPayload,
        position: gpui::Point<gpui::Pixels>,
    ) -> Self {
        Self { payload, position }
    }
}

impl Render for ActivityBarDragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = nyaterm_ui::visual::FloatingColors::current(cx);
        div()
            .pl(self.position.x - px(72.))
            .pt(self.position.y - px(18.))
            .child(
                div()
                    .w(px(144.))
                    .h(px(36.))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(radius::CARD)
                    .border_1()
                    .border_color(rgb(colors.border))
                    .bg(rgb(colors.surface.background))
                    .shadow_lg()
                    .child(mono_icon(
                        self.payload.icon_path,
                        rgb(colors.accent).into(),
                        14.,
                    ))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(colors.surface.text))
                            .child(truncate_preview(&self.payload.label, 16)),
                    ),
            )
    }
}

impl NyaTermApp {
    pub(in crate::features) fn activity_side_has_items(&self, side: ActivitySide) -> bool {
        let zones = match side {
            ActivitySide::Left => [ActivityBarZone::LeftTop, ActivityBarZone::LeftBottom],
            ActivitySide::Right => [ActivityBarZone::RightTop, ActivityBarZone::RightBottom],
        };
        zones
            .into_iter()
            .any(|zone| !self.activity_entries_for_zone(zone).is_empty())
    }

    pub(in crate::features) fn activity_entries_for_zone(
        &self,
        zone: ActivityBarZone,
    ) -> Vec<ActivityBarEntry> {
        self.workspace_activity_zones(zone)
            .iter()
            .flat_map(|zone| self.raw_activity_entries_for_zone(*zone))
            .collect()
    }

    fn raw_activity_entries_for_zone(&self, zone: ActivityBarZone) -> Vec<ActivityBarEntry> {
        self.shell
            .chrome
            .activity_bar_layout
            .zone(zone)
            .iter()
            .filter(|id| !self.shell.chrome.activity_bar_layout.is_hidden(id))
            .filter_map(|id| ActivityBarEntry::from_persistence_id(id))
            .collect()
    }

    fn workspace_activity_zones(&self, zone: ActivityBarZone) -> &'static [ActivityBarZone] {
        use nyaterm_core::models::workspace_layout::LayoutActivityBars;
        match (self.workspace_layout_overrides().activity_bars, zone) {
            (LayoutActivityBars::Left, ActivityBarZone::LeftTop)
            | (LayoutActivityBars::Right, ActivityBarZone::RightTop) => {
                &[ActivityBarZone::LeftTop, ActivityBarZone::RightTop]
            }
            (LayoutActivityBars::Left, ActivityBarZone::LeftBottom)
            | (LayoutActivityBars::Right, ActivityBarZone::RightBottom) => {
                &[ActivityBarZone::LeftBottom, ActivityBarZone::RightBottom]
            }
            (
                LayoutActivityBars::Left,
                ActivityBarZone::RightTop | ActivityBarZone::RightBottom,
            )
            | (LayoutActivityBars::Right, ActivityBarZone::LeftTop | ActivityBarZone::LeftBottom) => {
                &[]
            }
            (_, ActivityBarZone::LeftTop) => &[ActivityBarZone::LeftTop],
            (_, ActivityBarZone::LeftBottom) => &[ActivityBarZone::LeftBottom],
            (_, ActivityBarZone::RightTop) => &[ActivityBarZone::RightTop],
            (_, ActivityBarZone::RightBottom) => &[ActivityBarZone::RightBottom],
        }
    }

    /// Every valid hidden entry across both rails, in rail-zone order. The
    /// bar context menu lists both sides so an entry hidden on one rail can
    /// be recovered from the other (`Hidden Items` cross-side recovery).
    /// Unknown ids are ignored and duplicates across zone lists are removed.
    pub(in crate::features) fn all_hidden_activity_entry_ids(&self) -> Vec<String> {
        let mut seen = std::collections::HashSet::new();
        let mut ordered = Vec::new();
        for zone in ActivityBarZone::all() {
            for id in self.shell.chrome.activity_bar_layout.zone(zone) {
                if self.shell.chrome.activity_bar_layout.is_hidden(id)
                    && ActivityBarEntry::from_persistence_id(id).is_some()
                    && seen.insert(id)
                {
                    ordered.push(id.clone());
                }
            }
        }
        ordered
    }

    /// The zone on `side` that shares the row (top/bottom) with `zone`.
    fn matching_activity_zone_for_side(zone: ActivityBarZone, side: PanelSide) -> ActivityBarZone {
        match (side, zone) {
            (PanelSide::Left, ActivityBarZone::LeftTop | ActivityBarZone::RightTop) => {
                ActivityBarZone::LeftTop
            }
            (PanelSide::Left, ActivityBarZone::LeftBottom | ActivityBarZone::RightBottom) => {
                ActivityBarZone::LeftBottom
            }
            (PanelSide::Right, ActivityBarZone::LeftTop | ActivityBarZone::RightTop) => {
                ActivityBarZone::RightTop
            }
            (PanelSide::Right, ActivityBarZone::LeftBottom | ActivityBarZone::RightBottom) => {
                ActivityBarZone::RightBottom
            }
        }
    }

    /// Recover a hidden entry chosen from a bar menu opened on `menu_side`.
    /// Same effective side (including single-rail overrides, where both raw
    /// sides share the visible rail): plain unhide in the original zone.
    /// Opposite side: move to the matching top/bottom zone of the menu side
    /// first so the icon lands on the rail the user is looking at, then
    /// unhide. Neither branch auto-opens the panel, matching the existing
    /// Hidden Items restore semantics.
    pub(in crate::features) fn restore_hidden_activity_entry(
        &mut self,
        entry_id: String,
        menu_side: PanelSide,
        cx: &mut Context<Self>,
    ) {
        let entry_zone = self
            .shell
            .chrome
            .activity_bar_layout
            .find_entry(&entry_id)
            .map(|(zone, _)| zone);
        let crosses_sides = entry_zone.is_some_and(|zone| {
            self.workspace_panel_side(Self::activity_zone_side(zone))
                != self.workspace_panel_side(menu_side)
        });
        if let Some(zone) = entry_zone
            && crosses_sides
        {
            // Opposite effective rail: move to the same row on the menu side
            // first (the entry stays hidden through the move), so its icon
            // reappears on the rail the user is looking at.
            let target_zone = Self::matching_activity_zone_for_side(zone, menu_side);
            self.move_activity_entry(entry_id.clone(), target_zone, None, cx);
        }
        self.show_activity_entry(entry_id, cx);
    }

    pub(in crate::features) fn normalize_activity_bar_layout(&mut self) {
        self.shell
            .chrome
            .activity_bar_layout
            .ensure_host_tool_entries();
        let mut seen = std::collections::HashSet::new();
        for zone in ActivityBarZone::all() {
            let mut next = Vec::new();
            for raw_id in self
                .shell
                .chrome
                .activity_bar_layout
                .zone(zone)
                .iter()
                .cloned()
            {
                let id = if raw_id == "keyManagement" {
                    "securityAuth".to_string()
                } else {
                    raw_id
                };
                if id == "fileTransfer" {
                    continue;
                }
                if seen.insert(id.clone()) {
                    next.push(id);
                }
            }
            *self.shell.chrome.activity_bar_layout.zone_mut(zone) = next;
        }
        // Restore newly introduced schema ids beside their nearest default
        // anchor without disturbing the user's existing custom order or side.
        let defaults = ActivityBarLayoutState::default();
        for zone in ActivityBarZone::all() {
            for (default_index, id) in defaults.zone(zone).iter().enumerate() {
                if seen.contains(id) {
                    continue;
                }
                let target = self.shell.chrome.activity_bar_layout.zone(zone);
                let insert_at = defaults.zone(zone)[..default_index]
                    .iter()
                    .rev()
                    .find_map(|anchor| {
                        target
                            .iter()
                            .position(|entry| entry == anchor)
                            .map(|i| i + 1)
                    })
                    .or_else(|| {
                        defaults.zone(zone)[default_index + 1..]
                            .iter()
                            .find_map(|anchor| target.iter().position(|entry| entry == anchor))
                    })
                    .unwrap_or(target.len());
                self.shell
                    .chrome
                    .activity_bar_layout
                    .zone_mut(zone)
                    .insert(insert_at, id.clone());
                seen.insert(id.clone());
            }
        }
        // Hidden state is independent of zone placement, but retired, missing,
        // aliased and duplicate ids must not accumulate across upgrades.
        let mut hidden_seen = std::collections::HashSet::new();
        self.shell.chrome.activity_bar_layout.hidden_items = self
            .shell
            .chrome
            .activity_bar_layout
            .hidden_items
            .drain(..)
            .map(|id| {
                if id == "keyManagement" {
                    "securityAuth".to_string()
                } else {
                    id
                }
            })
            .filter(|id| seen.contains(id) && hidden_seen.insert(id.clone()))
            .collect();
    }

    pub(in crate::features) fn toggle_activity_bar_labels(&mut self, cx: &mut Context<Self>) {
        self.shell.chrome.activity_bar_layout.show_labels =
            !self.shell.chrome.activity_bar_layout.show_labels;
        self.shell
            .set_status(if self.shell.chrome.activity_bar_layout.show_labels {
                "activity labels shown".to_string()
            } else {
                "activity labels hidden".to_string()
            });
        self.persist_ui_layout();
        cx.notify();
    }

    pub(in crate::features) fn open_activity_bar_context_menu(
        &mut self,
        entry_id: String,
        zone: ActivityBarZone,
        index: usize,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        let (zone, index) = self
            .shell
            .chrome
            .activity_bar_layout
            .find_entry(&entry_id)
            .unwrap_or((zone, index));
        self.shell.chrome.activity_bar_context_menu = Some(ActivityBarContextMenuState {
            target: ActivityBarContextTarget::Entry {
                entry_id,
                zone,
                index,
            },
            x: event.position.x,
            y: event.position.y,
            move_submenu_open: false,
        });
        cx.notify();
    }

    /// Open the rail-level context menu (right-click on empty activity-bar space).
    pub(in crate::features) fn open_activity_bar_side_context_menu(
        &mut self,
        side: PanelSide,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        self.shell.chrome.activity_bar_context_menu = Some(ActivityBarContextMenuState {
            target: ActivityBarContextTarget::Bar { side },
            x: event.position.x,
            y: event.position.y,
            move_submenu_open: false,
        });
        cx.notify();
    }

    /// Hide an activity-bar entry from the rail, clearing any open panel it owns.
    pub(in crate::features) fn hide_activity_entry(
        &mut self,
        entry_id: String,
        cx: &mut Context<Self>,
    ) {
        let side = self
            .shell
            .chrome
            .activity_bar_layout
            .side_for_entry(&entry_id)
            .map(|side| self.workspace_panel_side(side));
        if !self.shell.chrome.activity_bar_layout.hide_entry(&entry_id) {
            self.shell.chrome.activity_bar_context_menu = None;
            cx.notify();
            return;
        }
        if let Some(side) = side {
            self.clear_activity_entry_from_side(&entry_id, side);
        }
        if entry_id == "quickCmdBar" {
            self.shell.set_command_bar_visible(false);
            if self.shell.bottom_panel.mode == BottomPanelMode::QuickCommands {
                self.shell.bottom_panel.mode = BottomPanelMode::Hidden;
            }
        }
        self.shell.chrome.activity_bar_context_menu = None;
        self.shell.set_status(format!("{entry_id} hidden"));
        self.sync_host_tools(cx);
        self.persist_ui_layout();
        cx.notify();
    }

    /// Unhide a previously hidden activity-bar entry.
    pub(in crate::features) fn show_activity_entry(
        &mut self,
        entry_id: String,
        cx: &mut Context<Self>,
    ) {
        if !self.shell.chrome.activity_bar_layout.show_entry(&entry_id) {
            self.shell.chrome.activity_bar_context_menu = None;
            cx.notify();
            return;
        }
        self.shell.chrome.activity_bar_context_menu = None;
        self.shell.set_status(format!("{entry_id} shown"));
        self.sync_host_tools(cx);
        self.persist_ui_layout();
        cx.notify();
    }

    /// Reset the activity bar rail to its shipped default layout.
    pub(in crate::features) fn reset_activity_bar_layout(&mut self, cx: &mut Context<Self>) {
        self.shell.chrome.activity_bar_layout.reset_to_default();
        self.normalize_activity_bar_layout();
        // Any open panel may reference an entry that just moved sides; collapse
        // both sides to a clean state and let the user reopen from the rail.
        self.shell.panels.left_open.clear();
        self.shell.panels.right_open.clear();
        self.shell.panels.active_left = None;
        self.shell.panels.active_right = None;
        self.shell.panels.clear_floating();
        self.shell.panels.left_collapsed = true;
        self.shell.panels.right_collapsed = true;
        self.shell.chrome.activity_bar_context_menu = None;
        self.shell.set_status("activity bar reset".to_string());
        self.sync_host_tools(cx);
        self.persist_ui_layout();
        cx.notify();
    }

    /// Prompt for confirmation before resetting the activity bar layout.
    pub(in crate::features) fn confirm_reset_activity_bar_layout(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = t!("activityBar.resetLayoutTitle").to_string();
        let message = t!("activityBar.resetLayoutDescription").to_string();
        let action = t!("activityBar.resetLayout").to_string();
        self.open_confirm_dialog(
            (title, message, action, true, |this, _window, cx| {
                this.reset_activity_bar_layout(cx);
                true
            }),
            window,
            cx,
        );
    }

    pub(in crate::features) fn open_activity_bar_move_submenu(&mut self, cx: &mut Context<Self>) {
        let Some(menu) = self.shell.chrome.activity_bar_context_menu.as_mut() else {
            return;
        };
        if !menu.move_submenu_open {
            menu.move_submenu_open = true;
            cx.notify();
        }
    }

    pub(in crate::features) fn close_activity_bar_context_menu(&mut self, cx: &mut Context<Self>) {
        self.shell.chrome.activity_bar_context_menu = None;
        // A menu closing mid-drag ends the gesture's visual context; never
        // let a pending before/after half survive it.
        self.shell.set_activity_bar_drop_target(None);
        cx.notify();
    }

    pub(in crate::features) fn move_activity_entry(
        &mut self,
        entry_id: String,
        target_zone: ActivityBarZone,
        target_index: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let Some((source_zone, source_index)) =
            self.shell.chrome.activity_bar_layout.find_entry(&entry_id)
        else {
            self.shell.set_status("activity item not found".to_string());
            cx.notify();
            return;
        };

        // Drag indices refer to the visible rail, which may combine both saved
        // sides. Resolve its insertion anchor before mutating either raw zone.
        // Menu moves have no index and deliberately target the named saved zone.
        let (target_zone, target_index) = if let Some(index) = target_index {
            let visible = self.activity_entries_for_zone(target_zone);
            let anchor = visible.get(index).map(|entry| entry.persistence_id());
            let zone = anchor
                .and_then(|id| self.shell.chrome.activity_bar_layout.find_entry(id))
                .map(|(zone, _)| zone)
                .or_else(|| self.workspace_activity_zones(target_zone).last().copied())
                .unwrap_or(target_zone);
            let raw_visible = self.raw_activity_entries_for_zone(zone);
            let index = anchor
                .and_then(|anchor| {
                    raw_visible
                        .iter()
                        .position(|entry| entry.persistence_id() == anchor)
                })
                .unwrap_or(raw_visible.len());
            (zone, Some(index))
        } else {
            (target_zone, None)
        };

        if source_zone == target_zone {
            let mut visible_ids = self
                .raw_activity_entries_for_zone(source_zone)
                .into_iter()
                .map(|entry| entry.persistence_id().to_string())
                .collect::<Vec<_>>();
            let Some(source_visible_index) = visible_ids.iter().position(|id| id == &entry_id)
            else {
                self.shell.chrome.activity_bar_context_menu = None;
                cx.notify();
                return;
            };
            let moved = visible_ids.remove(source_visible_index);
            let mut insert_at = target_index.unwrap_or(visible_ids.len());
            if target_index.is_some() && source_visible_index < insert_at {
                insert_at = insert_at.saturating_sub(1);
            }
            insert_at = insert_at.min(visible_ids.len());
            visible_ids.insert(insert_at, moved);
            let visible_set = visible_ids
                .iter()
                .cloned()
                .collect::<std::collections::HashSet<_>>();
            self.shell.chrome.activity_bar_layout.merge_visible_reorder(
                source_zone,
                &visible_ids,
                |id| visible_set.contains(id),
            );
        } else {
            let removed = self
                .shell
                .chrome
                .activity_bar_layout
                .zone_mut(source_zone)
                .remove(source_index);
            let visible_target_ids = self
                .raw_activity_entries_for_zone(target_zone)
                .into_iter()
                .map(|entry| entry.persistence_id().to_string())
                .collect::<Vec<_>>();
            let insert_at = target_index
                .and_then(|index| visible_target_ids.get(index))
                .and_then(|target_id| {
                    self.shell
                        .chrome
                        .activity_bar_layout
                        .zone(target_zone)
                        .iter()
                        .position(|id| id == target_id)
                })
                .unwrap_or_else(|| {
                    self.shell
                        .chrome
                        .activity_bar_layout
                        .zone(target_zone)
                        .len()
                });
            self.shell
                .chrome
                .activity_bar_layout
                .zone_mut(target_zone)
                .insert(insert_at, removed);
        }

        // Moving an open panel across sides closes its docked source. A
        // transient floating selection follows the item and replaces any panel
        // already floating on the destination side.
        let source_side = self.workspace_panel_side(Self::activity_zone_side(source_zone));
        let target_side = self.workspace_panel_side(Self::activity_zone_side(target_zone));
        if source_side != target_side {
            let moved_floating = self
                .shell
                .panels
                .floating_panel(source_side)
                .filter(|item| item.persistence_id() == entry_id);
            self.clear_activity_entry_from_side(&entry_id, source_side);
            if let Some(item) = moved_floating {
                self.shell
                    .panels
                    .set_floating_panel(target_side, Some(item));
            }
        }

        self.shell.chrome.activity_bar_context_menu = None;
        self.shell.set_status(format!(
            "moved {} to {}",
            entry_id,
            target_zone.label().to_lowercase()
        ));
        self.sync_host_tools(cx);
        self.persist_ui_layout();
        cx.notify();
    }

    fn activity_zone_side(zone: ActivityBarZone) -> PanelSide {
        match zone {
            ActivityBarZone::LeftTop | ActivityBarZone::LeftBottom => PanelSide::Left,
            ActivityBarZone::RightTop | ActivityBarZone::RightBottom => PanelSide::Right,
        }
    }

    pub(in crate::features) fn clear_activity_entry_from_side(
        &mut self,
        entry_id: &str,
        side: PanelSide,
    ) {
        if self
            .shell
            .panels
            .floating_panel(side)
            .is_some_and(|item| item.persistence_id() == entry_id)
        {
            self.shell.panels.set_floating_panel(side, None);
        }
        match side {
            PanelSide::Left => {
                self.shell.panels.left_open.retain(|id| id != entry_id);
                if self
                    .shell
                    .panels
                    .active_left
                    .is_some_and(|item| item.persistence_id() == entry_id)
                {
                    self.shell.panels.active_left = None;
                }
                if self.shell.panels.left_open.is_empty() && self.shell.panels.active_left.is_none()
                {
                    self.shell.panels.left_collapsed = true;
                }
            }
            PanelSide::Right => {
                self.shell.panels.right_open.retain(|id| id != entry_id);
                if self
                    .shell
                    .panels
                    .active_right
                    .is_some_and(|item| item.persistence_id() == entry_id)
                {
                    self.shell.panels.active_right = None;
                }
                if self.shell.panels.right_open.is_empty()
                    && self.shell.panels.active_right.is_none()
                {
                    self.shell.panels.right_collapsed = true;
                }
            }
        }
    }

    pub(in crate::features) fn activate_activity_entry(
        &mut self,
        entry: ActivityBarEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match entry {
            ActivityBarEntry::Panel(NavItem::Settings) => self.open_page(NavItem::Settings, cx),
            ActivityBarEntry::Panel(item) => {
                let side = self.panel_side_for_item(item);
                if self.shell.panel_is_floating() {
                    if let Some(side) = side {
                        self.toggle_floating_panel(item, side, cx);
                    }
                } else {
                    self.open_panel(item, cx);
                    if !cfg!(target_os = "macos") {
                        match side {
                            Some(PanelSide::Left) if self.shell.viewport.size.0 < 1024. => {
                                self.shell.panels.mobile_left_open = true;
                            }
                            Some(PanelSide::Right) if self.shell.viewport.size.0 < 768. => {
                                self.shell.panels.mobile_right_open = true;
                            }
                            _ => {}
                        }
                    }
                    self.sync_host_tools(cx);
                    cx.notify();
                }
                if item == NavItem::SecurityAuth && self.panel_entry_selected(item) {
                    window.focus(&self.security.panel_focus, cx);
                } else if matches!(item, NavItem::Plugins | NavItem::SecurityAuth)
                    && !self.panel_entry_selected(item)
                {
                    self.focus_active_workspace_surface(window, cx);
                }
            }
            ActivityBarEntry::QuickCommands => {
                self.toggle_quick_commands_panel(window, cx);
            }
            ActivityBarEntry::CommandSend => {
                let mode = if self.shell.bottom_panel.mode == BottomPanelMode::CommandSend {
                    BottomPanelMode::Hidden
                } else {
                    BottomPanelMode::CommandSend
                };
                self.set_bottom_panel_mode(mode);
                cx.notify();
            }
            ActivityBarEntry::Recording => {
                let item = NavItem::Recording;
                if let Some(side) = self.panel_side_for_item(item) {
                    if self.shell.panel_is_floating() {
                        self.toggle_floating_panel(item, side, cx);
                    } else {
                        self.open_panel(item, cx);
                        cx.notify();
                    }
                }
            }
            ActivityBarEntry::Lock => self.lock_app(window, cx),
        }
    }

    pub(in crate::features) fn activity_entry_selected(&self, entry: ActivityBarEntry) -> bool {
        match entry {
            ActivityBarEntry::Panel(NavItem::Settings) => self.settings_tab_is_open(),
            ActivityBarEntry::Panel(item) => self.panel_entry_selected(item),
            ActivityBarEntry::QuickCommands => self.quick_commands_is_visible(),
            ActivityBarEntry::CommandSend => {
                self.shell.bottom_panel.mode == BottomPanelMode::CommandSend
            }
            ActivityBarEntry::Recording => {
                self.panel_entry_selected(NavItem::Recording) || self.recording.active_count() > 0
            }
            ActivityBarEntry::Lock => self.security.screen_locked(),
        }
    }

    pub(in crate::features) fn panel_entry_selected(&self, item: NavItem) -> bool {
        let Some(side) = self.panel_side_for_item(item) else {
            return false;
        };
        if self.shell.panel_is_floating() {
            return self.shell.floating_panel(side) == Some(item);
        }
        if self.shell.panels.multi_open {
            let id = item.persistence_id();
            self.side_open_panel_ids(side).iter().any(|open| open == id)
                || self.side_overlay_panel(side) == Some(item)
                || match side {
                    PanelSide::Left => self.shell.panels.active_left == Some(item),
                    PanelSide::Right => self.shell.panels.active_right == Some(item),
                }
        } else {
            match side {
                PanelSide::Left => self.current_left_panel() == Some(item),
                PanelSide::Right => self.current_right_panel() == Some(item),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use gpui::{AppContext as _, TestAppContext};
    use nyaterm_core::models::workspace_layout::{
        BaseLayoutMode, LayoutActivityBars, WorkspaceLayoutOverrides,
    };
    use nyaterm_core::{AppRuntime, RuntimeMode};

    use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
    use crate::features::NyaTermApp;
    use crate::models::{ActivityBarZone, NavItem, PanelOpenMode, PanelSide};
    use crate::test_support::TestConfigDir;

    fn test_app(cx: &mut TestAppContext, root: &Path) -> gpui::Entity<NyaTermApp> {
        let runtime = AppRuntime::from_parts_for_test(
            RuntimeMode::Portable,
            root.to_path_buf(),
            root.join("config"),
            root.join("logs"),
            root.join("cache"),
            None,
        );
        let stores = UiStoreHandles {
            startup_restore: cx.new(|_| StartupRestoreStore::default()),
            overlays: cx.new(|_| OverlayStore::default()),
        };
        cx.new(|cx| NyaTermApp::new(runtime, stores, cx))
    }

    #[test]
    fn first_layout_profiles_inherit_the_live_window_rail_instead_of_a_shared_summary() {
        let test_dir = TestConfigDir::new("nyaterm-first-layout-rail");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = test_app(&mut cx, test_dir.path());
        cx.update_entity(&app, |app, _| {
            app.restore_workspace_layout_profiles(None);
            app.shell.chrome.activity_bar_layout.left_top =
                vec!["notes".into(), "fileExplorer".into()];
            app.shell.chrome.activity_bar_layout.hidden_items = vec!["aiAssistant".into()];
            let mut shared = app.settings.summary().clone();
            shared.ui_activity_bar_left_top = vec!["network".into()];
            shared.ui_activity_bar_hidden_items.clear();
            app.settings.replace_summary(shared);
            let profiles = app.capture_workspace_layout_profiles().unwrap();
            assert_eq!(
                profiles.standard.activity_bar.left_top,
                ["notes", "fileExplorer"]
            );
            assert_eq!(
                profiles.compact.activity_bar,
                profiles.standard.activity_bar
            );
            assert_eq!(profiles.compact.activity_bar.hidden_items, ["aiAssistant"]);
        });
    }

    #[test]
    fn single_rail_layout_routes_stacked_panels_and_hidden_recovery_to_the_visible_side() {
        let test_dir = TestConfigDir::new("nyaterm-single-rail-layout");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = test_app(&mut cx, test_dir.path());
        cx.update_entity(&app, |app, cx| {
            app.shell.viewport.size = (1440., 900.);
            app.shell.panels.multi_open = true;
            app.ensure_panel_in_stack(NavItem::Transfers, cx);
            app.ensure_panel_in_stack(NavItem::Stats, cx);
            app.ensure_panel_in_stack(NavItem::AiAssistant, cx);
            for (rail, side, other) in [
                (LayoutActivityBars::Left, PanelSide::Left, PanelSide::Right),
                (LayoutActivityBars::Right, PanelSide::Right, PanelSide::Left),
            ] {
                app.update_workspace_layout_profile_preferences(
                    BaseLayoutMode::Standard,
                    WorkspaceLayoutOverrides {
                        activity_bars: rail,
                        ..Default::default()
                    },
                    "docked".into(),
                    cx,
                );
                app.ensure_panel_in_stack(NavItem::AiAssistant, cx);
                assert_eq!(app.panel_side_for_item(NavItem::AiAssistant), Some(side));
                assert_eq!(app.side_overlay_panel(side), Some(NavItem::AiAssistant));
                assert!(
                    app.side_open_panel_ids(side)
                        .contains(&"resourceMonitor".to_string())
                );
                assert!(
                    app.side_open_panel_ids(side)
                        .contains(&"fileExplorer".to_string())
                );
                assert!(app.side_open_panel_ids(other).is_empty());
                assert!(app.panel_is_rendered(NavItem::AiAssistant));
                assert!(app.first_side_panel_on_side(other).is_none());
                app.hide_activity_entry("aiAssistant".into(), cx);
                assert!(!app.panel_entry_selected(NavItem::AiAssistant));
                assert!(app.side_overlay_panel(side).is_none());
                assert!(app.panel_is_rendered(NavItem::Transfers));
                assert!(app.panel_is_rendered(NavItem::Stats));
                // Cross-side recovery list: hidden entries are listed once
                // regardless of their raw zone, and single-rail layouts must
                // not duplicate them across the merged rails.
                let hidden = app.all_hidden_activity_entry_ids();
                assert!(hidden.contains(&"aiAssistant".to_string()));
                assert_eq!(hidden.iter().filter(|id| *id == "aiAssistant").count(), 1);
                app.show_activity_entry("aiAssistant".into(), cx);
            }
            app.ensure_panel_in_stack(NavItem::AiAssistant, cx);
            app.update_workspace_layout_profile_preferences(
                BaseLayoutMode::Standard,
                WorkspaceLayoutOverrides {
                    activity_bars: LayoutActivityBars::Both,
                    ..Default::default()
                },
                "docked".into(),
                cx,
            );
            assert!(
                app.side_open_panel_ids(PanelSide::Left)
                    .contains(&"fileExplorer".to_string())
            );
            assert!(
                app.side_open_panel_ids(PanelSide::Right)
                    .contains(&"resourceMonitor".to_string())
            );
            assert_eq!(
                app.side_overlay_panel(PanelSide::Right),
                Some(NavItem::AiAssistant)
            );
        });
    }

    #[test]
    fn single_rail_layout_drag_resolves_raw_anchors_without_duplicating_entries() {
        let test_dir = TestConfigDir::new("nyaterm-single-rail-drag");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = test_app(&mut cx, test_dir.path());
        cx.update_entity(&app, |app, cx| {
            app.update_workspace_layout_profile_preferences(
                BaseLayoutMode::Standard,
                WorkspaceLayoutOverrides {
                    activity_bars: LayoutActivityBars::Left,
                    ..Default::default()
                },
                "docked".into(),
                cx,
            );
            app.shell.chrome.activity_bar_layout.left_top =
                vec!["fileExplorer".into(), "futureEntry".into(), "notes".into()];
            app.shell.chrome.activity_bar_layout.right_top =
                vec!["aiAssistant".into(), "resourceMonitor".into()];
            app.shell.chrome.activity_bar_layout.hidden_items.clear();
            // Move a saved right-side item into the middle of the combined rail.
            app.move_activity_entry("aiAssistant".into(), ActivityBarZone::LeftTop, Some(1), cx);
            assert_eq!(
                app.shell.activity_bar_layout().left_top,
                ["fileExplorer", "futureEntry", "aiAssistant", "notes"]
            );
            assert_eq!(
                app.shell.activity_bar_layout().right_top,
                ["resourceMonitor"]
            );
            // Appending a saved left-side item resolves the end of the right zone.
            app.move_activity_entry("fileExplorer".into(), ActivityBarZone::LeftTop, Some(4), cx);
            assert_eq!(
                app.shell.activity_bar_layout().left_top,
                ["futureEntry", "aiAssistant", "notes"]
            );
            assert_eq!(
                app.shell.activity_bar_layout().right_top,
                ["resourceMonitor", "fileExplorer"]
            );
            let ids = app
                .activity_entries_for_zone(ActivityBarZone::LeftTop)
                .into_iter()
                .map(|entry| entry.persistence_id())
                .collect::<Vec<_>>();
            assert_eq!(
                ids,
                ["aiAssistant", "notes", "resourceMonitor", "fileExplorer"]
            );
            assert_eq!(
                app.panel_side_for_item(NavItem::Transfers),
                Some(PanelSide::Left)
            );
        });
    }

    #[test]
    fn hiding_an_active_panel_clears_its_side_and_removes_it_from_the_rail() {
        let test_dir = TestConfigDir::new("nyaterm-activity-bar");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = test_app(&mut cx, test_dir.path());
        cx.update_entity(&app, |app, cx| {
            // Open the left file explorer, then hide it from the rail.
            app.open_panel(NavItem::Transfers, cx);
            assert_eq!(app.current_left_panel(), Some(NavItem::Transfers));

            app.hide_activity_entry("fileExplorer".to_string(), cx);

            assert!(app.shell.activity_bar_layout().is_hidden("fileExplorer"));
            assert_eq!(app.shell.active_left_panel(), None);
            assert!(app.current_left_panel().is_none());
            // The hidden entry is no longer offered on the rail.
            assert!(
                !app.activity_side_has_items(crate::features::runtime_jobs::ActivitySide::Left)
                    || app
                        .shell
                        .activity_bar_layout()
                        .first_panel_on_side(PanelSide::Left)
                        != Some(NavItem::Transfers)
            );

            // Showing it again restores it to the rail.
            app.show_activity_entry("fileExplorer".to_string(), cx);
            assert!(!app.shell.activity_bar_layout().is_hidden("fileExplorer"));
        });
    }

    #[test]
    fn floating_panels_are_transient_per_side_and_independent_from_multi_open() {
        let test_dir = TestConfigDir::new("nyaterm-activity-bar");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = test_app(&mut cx, test_dir.path());
        cx.update_entity(&app, |app, cx| {
            app.open_panel(NavItem::Transfers, cx);
            app.set_panel_open_mode(PanelOpenMode::Floating, cx);
            assert_eq!(app.shell.active_left_panel(), None);
            assert_eq!(app.shell.floating_panel(PanelSide::Left), None);
            assert!(!app.shell.panel_multi_open());

            app.open_panel(NavItem::Transfers, cx);
            app.open_panel(NavItem::Connections, cx);
            assert_eq!(
                app.shell.floating_panel(PanelSide::Left),
                Some(NavItem::Transfers)
            );
            assert_eq!(
                app.shell.floating_panel(PanelSide::Right),
                Some(NavItem::Connections)
            );

            app.toggle_floating_panel(NavItem::Tunnels, PanelSide::Left, cx);
            assert_eq!(
                app.shell.floating_panel(PanelSide::Left),
                Some(NavItem::Tunnels)
            );
            assert_eq!(
                app.shell.floating_panel(PanelSide::Right),
                Some(NavItem::Connections)
            );

            app.toggle_panel_multi_open(cx);
            assert!(app.shell.panel_multi_open());
            assert_eq!(
                app.shell.floating_panel(PanelSide::Left),
                Some(NavItem::Tunnels)
            );

            app.hide_activity_entry("network".to_string(), cx);
            assert_eq!(app.shell.floating_panel(PanelSide::Left), None);
            app.set_panel_open_mode(PanelOpenMode::Docked, cx);
            assert_eq!(app.shell.floating_panel(PanelSide::Right), None);
            assert!(app.shell.panel_multi_open());
        });
    }

    #[test]
    fn plugin_panel_follows_placement_and_toggles_in_docked_floating_and_multi_open_modes() {
        let test_dir = TestConfigDir::new("nyaterm-plugins-panel-navigation");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = test_app(&mut cx, test_dir.path());
        cx.update_entity(&app, |app, cx| {
            let panel = app.plugins.panel.entity_id();
            app.open_panel(NavItem::Plugins, cx);
            assert_eq!(app.current_left_panel(), Some(NavItem::Plugins));
            assert!(app.panel_entry_selected(NavItem::Plugins));
            app.open_panel(NavItem::Plugins, cx);
            assert_eq!(app.current_left_panel(), None);

            app.move_activity_entry("plugins".into(), ActivityBarZone::RightBottom, None, cx);
            app.open_panel(NavItem::Plugins, cx);
            assert_eq!(app.current_right_panel(), Some(NavItem::Plugins));
            assert_eq!(app.plugins.panel.entity_id(), panel);
            app.hide_activity_entry("plugins".into(), cx);
            assert_eq!(app.current_right_panel(), None);
            assert!(app.shell.activity_bar_layout().is_hidden("plugins"));
            app.show_activity_entry("plugins".into(), cx);

            app.set_panel_open_mode(PanelOpenMode::Floating, cx);
            for (zone, side) in [
                (ActivityBarZone::RightBottom, PanelSide::Right),
                (ActivityBarZone::LeftBottom, PanelSide::Left),
            ] {
                app.move_activity_entry("plugins".into(), zone, None, cx);
                app.open_panel(NavItem::Plugins, cx);
                assert_eq!(app.shell.floating_panel(side), Some(NavItem::Plugins));
                app.close_floating_panel(side, cx);
                assert_eq!(app.shell.floating_panel(side), None);
            }

            app.set_panel_open_mode(PanelOpenMode::Docked, cx);
            app.toggle_panel_multi_open(cx);
            app.open_panel(NavItem::Notes, cx);
            app.open_panel(NavItem::Plugins, cx);
            assert!(
                app.side_open_panel_ids(PanelSide::Left)
                    .contains(&"plugins".to_string())
            );
            assert!(
                app.side_open_panel_ids(PanelSide::Left)
                    .contains(&"notes".to_string())
            );
            app.open_panel(NavItem::Plugins, cx);
            assert!(
                !app.side_open_panel_ids(PanelSide::Left)
                    .contains(&"plugins".to_string())
            );
            assert!(
                app.side_open_panel_ids(PanelSide::Left)
                    .contains(&"notes".to_string())
            );
            assert_eq!(app.plugins.panel.entity_id(), panel);
        });
    }

    #[test]
    fn optional_host_tools_preserve_saved_layout_across_application_restarts() {
        for aliases in [false, true] {
            let test_dir = TestConfigDir::new("nyaterm-host-tools-layout-restart");
            {
                let store = nyaterm_store::ConnectionStore::open(test_dir.path().join("config"))
                    .expect("store");
                let mut settings = store.load_app_settings_summary().expect("settings");
                settings
                    .ui_activity_bar_right_top
                    .retain(|id| !matches!(id.as_str(), "portsManager" | "servicesManager"));
                if aliases {
                    settings.ui_activity_bar_left_top.push("ports".into());
                    settings
                        .ui_activity_bar_right_bottom
                        .push("services".into());
                    settings
                        .ui_activity_bar_hidden_items
                        .push("services".into());
                    settings.ui_panel_multi_open = true;
                    settings.ui_left_open_panels = vec!["ports".into()];
                }
                settings
                    .ui_activity_bar_left_bottom
                    .push("futureEntry".into());
                store
                    .save_ui_layout_settings(&settings)
                    .expect("save legacy layout");
            }
            let (saved, _first_app_config_guard) = {
                let mut cx = TestAppContext::single();
                let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
                let app = test_app(&mut cx, test_dir.path());
                let (store, settings, layout, config_guard) = cx.update_entity(&app, |app, cx| {
                    let layout = app.shell.activity_bar_layout();
                    if aliases {
                        assert_eq!(layout.side_for_entry("portsManager"), Some(PanelSide::Left));
                        assert!(!layout.is_hidden("portsManager"));
                        assert!(
                            app.side_open_panel_ids(PanelSide::Left)
                                .contains(&"portsManager".into())
                        );
                    } else {
                        assert!(layout.is_hidden("portsManager"));
                        assert!(layout.is_hidden("servicesManager"));
                    }
                    assert_eq!(
                        app.settings.summary().ui_activity_bar_hidden_items,
                        layout.hidden_items
                    );
                    app.show_activity_entry("portsManager".into(), cx);
                    app.move_activity_entry(
                        "portsManager".into(),
                        ActivityBarZone::LeftBottom,
                        Some(0),
                        cx,
                    );
                    app.hide_activity_entry("servicesManager".into(), cx);
                    app.normalize_activity_bar_layout();
                    let normalized = app.shell.activity_bar_layout().clone();
                    app.normalize_activity_bar_layout();
                    assert_eq!(app.shell.activity_bar_layout(), &normalized);
                    (
                        app.store_blocking_client().clone(),
                        app.settings.summary().clone(),
                        normalized,
                        app._test_config_dir.take(),
                    )
                });
                // Use the production persistence adapter outside the GPUI update.
                store
                    .request_fn(nyaterm_store::StoreDomain::Settings, move |store| {
                        store.save_ui_layout_settings(&settings)
                    })
                    .expect("save UI choices");
                // Retain the first app's directory guard across its teardown;
                // the second app must reopen the actual saved database.
                (layout, config_guard)
            };
            // Store workers close asynchronously after the last client drops.
            // Wait for the old database lease before constructing the next app.
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                if let Ok(store) =
                    nyaterm_store::ConnectionStore::open(test_dir.path().join("config"))
                {
                    drop(store);
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "previous app retained its database lease"
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let mut cx = TestAppContext::single();
            let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
            let app = test_app(&mut cx, test_dir.path());
            cx.update_entity(&app, |app, cx| {
                assert_eq!(app.shell.activity_bar_layout(), &saved);
                assert!(!app.shell.activity_bar_layout().is_hidden("portsManager"));
                assert!(app.shell.activity_bar_layout().is_hidden("servicesManager"));
                assert!(
                    app.shell
                        .activity_bar_layout()
                        .left_bottom
                        .contains(&"futureEntry".into())
                );
                app.reset_activity_bar_layout(cx);
                for id in ["portsManager", "servicesManager"] {
                    assert!(app.shell.activity_bar_layout().is_hidden(id));
                }
            });
        }
    }

    #[test]
    fn startup_completes_legacy_plugin_layout_and_preserves_saved_right_placement() {
        for moved in [false, true] {
            let test_dir = TestConfigDir::new("nyaterm-plugin-startup-layout");
            {
                let store = nyaterm_store::ConnectionStore::open(test_dir.path().join("config"))
                    .expect("store");
                let mut settings = store.load_app_settings_summary().expect("settings");
                settings.ui_activity_bar_left_bottom =
                    vec!["futureEntry".into(), "settings".into()];
                if moved {
                    settings.ui_activity_bar_right_bottom.push("plugins".into());
                    settings.ui_activity_bar_hidden_items.push("plugins".into());
                }
                store
                    .save_ui_layout_settings(&settings)
                    .expect("save layout");
            }
            let mut cx = TestAppContext::single();
            let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
            let app = test_app(&mut cx, test_dir.path());
            cx.read(|cx| {
                let app = app.read(cx);
                let layout = app.shell.activity_bar_layout();
                if moved {
                    assert_eq!(layout.left_bottom, ["futureEntry", "settings"]);
                    assert_eq!(layout.side_for_entry("plugins"), Some(PanelSide::Right));
                    assert!(layout.is_hidden("plugins"));
                } else {
                    assert_eq!(layout.left_bottom, ["futureEntry", "plugins", "settings"]);
                    assert_eq!(layout.side_for_entry("plugins"), Some(PanelSide::Left));
                }
                assert_eq!(
                    app.settings.summary().ui_activity_bar_left_bottom,
                    layout.left_bottom
                );
            });
        }
    }

    #[test]
    fn normalization_migrates_aliases_and_inserts_notes_at_its_anchor() {
        let test_dir = TestConfigDir::new("nyaterm-activity-bar");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = test_app(&mut cx, test_dir.path());
        cx.update_entity(&app, |app, _cx| {
            app.shell.chrome.activity_bar_layout.left_top = vec![
                "fileExplorer".to_string(),
                "fileTransfer".to_string(),
                "keyManagement".to_string(),
                "network".to_string(),
            ];
            app.shell.chrome.activity_bar_layout.hidden_items = vec![
                "keyManagement".to_string(),
                "securityAuth".to_string(),
                "fileTransfer".to_string(),
            ];
            app.normalize_activity_bar_layout();

            let left = &app.shell.activity_bar_layout().left_top;
            let files = left.iter().position(|id| id == "fileExplorer").unwrap();
            assert_eq!(left.get(files + 1).map(String::as_str), Some("notes"));
            assert!(!left.iter().any(|id| id == "fileTransfer"));
            assert!(!left.iter().any(|id| id == "keyManagement"));
            assert_eq!(
                app.shell.activity_bar_layout().hidden_items,
                vec!["securityAuth".to_string(), "networktools".to_string()]
            );
            assert!(
                app.activity_entries_for_zone(crate::models::ActivityBarZone::LeftTop)
                    .iter()
                    .any(|entry| entry.persistence_id() == "notes")
            );
        });
    }

    #[test]
    fn hiding_an_entry_closes_its_floating_panel_and_can_be_reversed() {
        let test_dir = TestConfigDir::new("nyaterm-activity-bar");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = test_app(&mut cx, test_dir.path());
        cx.update_entity(&app, |app, cx| {
            app.show_activity_entry("gpuMonitor".into(), cx);
            app.set_panel_open_mode(PanelOpenMode::Floating, cx);
            app.open_panel(NavItem::GpuMonitor, cx);
            assert_eq!(
                app.shell.floating_panel(PanelSide::Right),
                Some(NavItem::GpuMonitor)
            );

            app.hide_activity_entry("gpuMonitor".into(), cx);
            assert_eq!(app.shell.floating_panel(PanelSide::Right), None);
            assert!(app.shell.activity_bar_layout().is_hidden("gpuMonitor"));
            app.show_activity_entry("gpuMonitor".into(), cx);
            assert!(!app.shell.activity_bar_layout().is_hidden("gpuMonitor"));
            assert_eq!(app.shell.floating_panel(PanelSide::Right), None);
        });
    }

    #[test]
    fn drop_indices_map_to_visible_insertion_slots_across_both_sides() {
        let test_dir = TestConfigDir::new("nyaterm-activity-bar");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = test_app(&mut cx, test_dir.path());
        cx.update_entity(&app, |app, cx| {
            app.shell.chrome.activity_bar_layout.left_top = vec![
                "fileExplorer".to_string(),
                "network".to_string(),
                "securityAuth".to_string(),
            ];
            app.shell.chrome.activity_bar_layout.right_top =
                vec!["savedConnections".to_string(), "activeSessions".to_string()];
            app.shell.chrome.activity_bar_layout.hidden_items.clear();

            app.move_activity_entry("network".to_string(), ActivityBarZone::LeftTop, Some(0), cx);
            assert_eq!(
                app.shell.activity_bar_layout().left_top,
                ["network", "fileExplorer", "securityAuth"]
            );

            app.move_activity_entry("network".to_string(), ActivityBarZone::LeftTop, Some(3), cx);
            assert_eq!(
                app.shell.activity_bar_layout().left_top,
                ["fileExplorer", "securityAuth", "network"]
            );

            app.move_activity_entry(
                "network".to_string(),
                ActivityBarZone::RightTop,
                Some(1),
                cx,
            );
            assert_eq!(
                app.shell.activity_bar_layout().left_top,
                ["fileExplorer", "securityAuth"]
            );
            assert_eq!(
                app.shell.activity_bar_layout().right_top,
                ["savedConnections", "network", "activeSessions"]
            );
        });
    }

    #[test]
    fn reset_activity_bar_layout_restores_defaults_and_collapses_sides() {
        let test_dir = TestConfigDir::new("nyaterm-activity-bar");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = test_app(&mut cx, test_dir.path());
        cx.update_entity(&app, |app, cx| {
            app.hide_activity_entry("aiAssistant".to_string(), cx);
            app.open_panel(NavItem::Transfers, cx);
            assert!(app.shell.activity_bar_layout().has_hidden_entries());

            app.reset_activity_bar_layout(cx);

            assert_eq!(
                app.shell.activity_bar_layout().hidden_items,
                crate::models::ActivityBarLayoutState::default().hidden_items
            );
            assert_eq!(app.shell.active_left_panel(), None);
            assert_eq!(app.shell.active_right_panel(), None);
        });
    }

    #[test]
    fn hidden_menu_lists_all_entries_in_rail_order_without_duplicates() {
        let test_dir = TestConfigDir::new("nyaterm-activity-hidden-order");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = test_app(&mut cx, test_dir.path());
        cx.update_entity(&app, |app, cx| {
            // Fresh installs already hide the right-rail optional tools.
            assert_eq!(
                app.all_hidden_activity_entry_ids(),
                [
                    "networktools",
                    "gpuMonitor",
                    "ascendNpuMonitor",
                    "portsManager",
                    "servicesManager"
                ]
            );
            app.hide_activity_entry("fileExplorer".to_string(), cx);
            app.hide_activity_entry("quickCmdBar".to_string(), cx);
            // Rail-zone order: left top, left bottom, right top, right bottom.
            assert_eq!(
                app.all_hidden_activity_entry_ids(),
                [
                    "fileExplorer",
                    "networktools",
                    "gpuMonitor",
                    "ascendNpuMonitor",
                    "portsManager",
                    "servicesManager",
                    "quickCmdBar"
                ]
            );
            // Unknown ids (stale hidden entries or ids without a known entry)
            // never appear, and zone-list duplicates collapse to one row.
            app.shell
                .chrome
                .activity_bar_layout
                .hidden_items
                .push("ghostPanel".into());
            app.shell
                .chrome
                .activity_bar_layout
                .left_bottom
                .push("retiredPanel".into());
            app.shell
                .chrome
                .activity_bar_layout
                .hidden_items
                .push("retiredPanel".into());
            app.hide_activity_entry("notes".to_string(), cx);
            app.shell
                .chrome
                .activity_bar_layout
                .right_bottom
                .push("notes".into());
            let listed = app.all_hidden_activity_entry_ids();
            assert!(!listed.iter().any(|id| id == "ghostPanel"));
            assert!(!listed.iter().any(|id| id == "retiredPanel"));
            assert_eq!(listed.iter().filter(|id| *id == "notes").count(), 1);
            let mut deduped = listed.clone();
            deduped.dedup();
            assert_eq!(deduped, listed);
        });
    }

    #[test]
    fn cross_side_hidden_restore_moves_entry_to_the_menu_rail() {
        let test_dir = TestConfigDir::new("nyaterm-activity-cross-side-restore");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = test_app(&mut cx, test_dir.path());
        let store = app.update(&mut cx, |app, _| app.store_blocking_client());
        cx.update_entity(&app, |app, cx| {
            app.start_shell_persistence_debounce(cx);
            app.shell.viewport.size = (1440., 900.);
            app.hide_activity_entry("aiAssistant".to_string(), cx);
            assert_eq!(
                app.shell
                    .activity_bar_layout()
                    .side_for_entry("aiAssistant"),
                Some(PanelSide::Right)
            );
            let right_collapsed_before = app.shell.panels.right_collapsed;
            // Restored from the LEFT bar menu: the icon moves to the left
            // rail's top zone, matching the existing top/bottom mapping.
            app.restore_hidden_activity_entry("aiAssistant".to_string(), PanelSide::Left, cx);
            let layout = app.shell.activity_bar_layout();
            assert_eq!(layout.side_for_entry("aiAssistant"), Some(PanelSide::Left));
            assert!(!layout.is_hidden("aiAssistant"));
            assert!(
                app.activity_entries_for_zone(ActivityBarZone::LeftTop)
                    .iter()
                    .any(|entry| entry.persistence_id() == "aiAssistant")
            );
            assert!(
                !app.activity_entries_for_zone(ActivityBarZone::RightTop)
                    .iter()
                    .any(|entry| entry.persistence_id() == "aiAssistant")
            );
            // Restore shows the icon but never auto-opens the panel.
            assert_eq!(app.shell.panels.active_right, None);
            assert_eq!(app.shell.panels.active_left, None);
            assert!(!app.panel_is_rendered(NavItem::AiAssistant));
            assert_eq!(app.shell.panels.right_collapsed, right_collapsed_before);
            assert_eq!(app.shell.status(), "aiAssistant shown");
            // The layout update reaches the settings summary immediately.
            let summary = app.settings.summary();
            assert!(
                summary
                    .ui_activity_bar_left_top
                    .iter()
                    .any(|id| id == "aiAssistant")
            );
            assert!(
                !summary
                    .ui_activity_bar_right_top
                    .iter()
                    .any(|id| id == "aiAssistant")
            );
            assert!(
                !summary
                    .ui_activity_bar_hidden_items
                    .iter()
                    .any(|id| id == "aiAssistant")
            );
        });
        // The debounced persistence path must land the moved layout.
        cx.run_until_parked();
        cx.advance_clock(std::time::Duration::from_secs(30));
        cx.run_until_parked();
        store
            .request(0, nyaterm_store::FlushBarrier)
            .expect("flush barrier")
            .outcome
            .expect("flush outcome");
        let saved = store
            .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                store.load_app_settings_summary()
            })
            .expect("load layout");
        assert!(
            saved
                .ui_activity_bar_left_top
                .iter()
                .any(|id| id == "aiAssistant")
        );
        assert!(
            !saved
                .ui_activity_bar_right_top
                .iter()
                .any(|id| id == "aiAssistant")
        );
        assert!(
            !saved
                .ui_activity_bar_hidden_items
                .iter()
                .any(|id| id == "aiAssistant")
        );
    }

    #[test]
    fn cross_side_hidden_restore_from_right_maps_bottom_zone() {
        let test_dir = TestConfigDir::new("nyaterm-activity-cross-side-right");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = test_app(&mut cx, test_dir.path());
        cx.update_entity(&app, |app, cx| {
            // syncBackupHistory lives in the left bottom zone.
            app.hide_activity_entry("syncBackupHistory".to_string(), cx);
            assert_eq!(
                app.shell
                    .activity_bar_layout()
                    .side_for_entry("syncBackupHistory"),
                Some(PanelSide::Left)
            );
            // Restored from the RIGHT bar menu: bottom maps to bottom.
            app.restore_hidden_activity_entry(
                "syncBackupHistory".to_string(),
                PanelSide::Right,
                cx,
            );
            let layout = app.shell.activity_bar_layout();
            assert_eq!(
                layout.side_for_entry("syncBackupHistory"),
                Some(PanelSide::Right)
            );
            assert!(!layout.is_hidden("syncBackupHistory"));
            assert!(
                app.activity_entries_for_zone(ActivityBarZone::RightBottom)
                    .iter()
                    .any(|entry| entry.persistence_id() == "syncBackupHistory")
            );
            assert_eq!(app.shell.panels.active_left, None);
            assert_eq!(app.shell.panels.active_right, None);
        });
    }

    #[test]
    fn same_side_hidden_restore_only_unhides_in_place() {
        let test_dir = TestConfigDir::new("nyaterm-activity-same-side-restore");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = test_app(&mut cx, test_dir.path());
        cx.update_entity(&app, |app, cx| {
            app.hide_activity_entry("notes".to_string(), cx);
            let zone_before = app.shell.chrome.activity_bar_layout.left_top.clone();
            app.restore_hidden_activity_entry("notes".to_string(), PanelSide::Left, cx);
            let layout = app.shell.activity_bar_layout();
            assert!(!layout.is_hidden("notes"));
            // No move happened: the raw zone list is untouched, so the
            // restored icon keeps its original slot.
            assert_eq!(layout.left_top, zone_before);
            assert_eq!(layout.side_for_entry("notes"), Some(PanelSide::Left));
            assert_eq!(app.shell.panels.active_left, None);
        });
    }

    #[test]
    fn single_rail_hidden_restore_shows_without_cross_rail_move() {
        let test_dir = TestConfigDir::new("nyaterm-activity-single-rail-restore");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = test_app(&mut cx, test_dir.path());
        cx.update_entity(&app, |app, cx| {
            app.shell.viewport.size = (1440., 900.);
            app.update_workspace_layout_profile_preferences(
                BaseLayoutMode::Standard,
                WorkspaceLayoutOverrides {
                    activity_bars: LayoutActivityBars::Left,
                    ..Default::default()
                },
                "docked".into(),
                cx,
            );
            app.hide_activity_entry("aiAssistant".to_string(), cx);
            // With one visible rail, right-rail entries are already
            // effectively on the left: restore unhides in place, the raw
            // zone (and its ordering) is never rewritten, and nothing
            // duplicates in the menu list.
            app.restore_hidden_activity_entry("aiAssistant".to_string(), PanelSide::Left, cx);
            let layout = app.shell.activity_bar_layout();
            assert_eq!(layout.side_for_entry("aiAssistant"), Some(PanelSide::Right));
            assert!(!layout.is_hidden("aiAssistant"));
            assert!(
                app.activity_entries_for_zone(ActivityBarZone::LeftTop)
                    .iter()
                    .filter(|entry| entry.persistence_id() == "aiAssistant")
                    .count()
                    == 1
            );
            assert_eq!(app.shell.panels.active_right, None);
        });
    }
}
