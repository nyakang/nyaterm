use gpui::{Context, IntoElement};

use super::super::NyaTermApp;

mod ai;
mod flush;
mod global_search;
mod inputs;
pub(in crate::features) mod panel;
mod security;
pub(in crate::features) mod sync_backup;
mod tab_strip;
mod terminal;
mod transfer;
mod translation;
mod workspace;

pub(in crate::features::pages) use nyaterm_settings_gpui::forms::settings_switch;
pub(super) use nyaterm_settings_gpui::forms::{
    settings_button, settings_form_row, settings_form_section, settings_input_action_control,
    settings_input_control, settings_preference_disclosure_row, settings_preference_row,
    settings_preference_rows, settings_preference_section, settings_preference_section_with_action,
    settings_preference_toggle_row, settings_switch_with_enabled,
};

impl NyaTermApp {
    pub(in crate::features) fn settings_view(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        self.request_settings_panel_refresh(cx);
        self.settings_panel
            .clone()
            .cached(crate::features::layout::cached_panel_style())
    }
}
