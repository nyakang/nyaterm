use gpui::Context;
use nyaterm_core::models::workspace_layout::{
    BaseLayoutMode, LayoutActivityBars, LayoutBottomPanel, LayoutTitleBar,
};
use rust_i18n::t;

use crate::features::NyaTermApp;
use crate::features::settings::{SettingsWorkspaceLayoutDraft, WorkspaceLayoutPreferenceDraft};

impl NyaTermApp {
    pub(in crate::features) fn live_workspace_layout_preferences(
        &self,
    ) -> SettingsWorkspaceLayoutDraft {
        SettingsWorkspaceLayoutDraft {
            selected_mode: self.workspace_layout_mode(),
            standard: WorkspaceLayoutPreferenceDraft::from_profile(
                self.workspace_layout_profile(BaseLayoutMode::Standard),
            ),
            compact: WorkspaceLayoutPreferenceDraft::from_profile(
                self.workspace_layout_profile(BaseLayoutMode::Compact),
            ),
        }
    }

    pub(in crate::features) fn stage_workspace_layout_mode(
        &mut self,
        mode: BaseLayoutMode,
        cx: &mut Context<Self>,
    ) {
        if self.settings.edit_workspace_layout_draft(|draft| {
            draft.selected_mode = mode.effective();
        }) {
            self.workspace_layout_draft_changed(cx);
        }
    }

    pub(in crate::features) fn stage_workspace_layout_option(
        &mut self,
        id: &str,
        value: &str,
        cx: &mut Context<Self>,
    ) {
        if self.settings.edit_workspace_layout_draft(|draft| {
            let preference = draft.selected_mut();
            match id {
                "workspace-layout-titlebar" => {
                    preference.overrides.title_bar = match value {
                        "auto" => LayoutTitleBar::Auto,
                        "separate" => LayoutTitleBar::Separate,
                        "integrated" => LayoutTitleBar::Integrated,
                        _ => return,
                    }
                }
                "workspace-layout-activity" => {
                    preference.overrides.activity_bars = match value {
                        "auto" => LayoutActivityBars::Auto,
                        "both" => LayoutActivityBars::Both,
                        "left" => LayoutActivityBars::Left,
                        "right" => LayoutActivityBars::Right,
                        _ => return,
                    }
                }
                "workspace-layout-bottom" => {
                    preference.overrides.bottom_panel = match value {
                        "auto" => LayoutBottomPanel::Auto,
                        "visible" => LayoutBottomPanel::Visible,
                        "hidden" => LayoutBottomPanel::Hidden,
                        _ => return,
                    }
                }
                "workspace-layout-panels" if matches!(value, "docked" | "floating") => {
                    preference.panel_open_mode = value.to_owned();
                }
                _ => {}
            }
        }) {
            self.workspace_layout_draft_changed(cx);
        }
    }

    pub(in crate::features) fn reset_workspace_layout_draft(&mut self, cx: &mut Context<Self>) {
        if self.settings.edit_workspace_layout_draft(|draft| {
            let preference = draft.selected_mut();
            preference.overrides.title_bar = LayoutTitleBar::Auto;
            preference.overrides.activity_bars = LayoutActivityBars::Auto;
            preference.overrides.bottom_panel = LayoutBottomPanel::Auto;
            preference.panel_open_mode = "docked".to_owned();
        }) {
            self.workspace_layout_draft_changed(cx);
        }
    }

    fn workspace_layout_draft_changed(&mut self, cx: &mut Context<Self>) {
        self.settings
            .update_store_status(t!("settings.draftChanged").to_string(), true);
        self.request_settings_panel_refresh(cx);
        cx.notify();
    }

    pub(in crate::features::settings) fn commit_workspace_layout_draft(
        &mut self,
        base: &SettingsWorkspaceLayoutDraft,
        edited: &SettingsWorkspaceLayoutDraft,
        cx: &mut Context<Self>,
    ) -> bool {
        let live = self.live_workspace_layout_preferences();
        let Some(merged) = edited.reconcile(base, &live) else {
            return false;
        };
        for (mode, before, next) in [
            (BaseLayoutMode::Standard, &live.standard, &merged.standard),
            (BaseLayoutMode::Compact, &live.compact, &merged.compact),
        ] {
            if before != next {
                self.update_workspace_layout_profile_preferences(
                    mode,
                    next.overrides.clone(),
                    next.panel_open_mode.clone(),
                    cx,
                );
            }
        }
        if live.selected_mode != merged.selected_mode {
            self.set_workspace_layout_mode(merged.selected_mode, cx);
        }
        true
    }
}
