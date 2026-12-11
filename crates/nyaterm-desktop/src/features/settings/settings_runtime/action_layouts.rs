use crate::features::NyaTermApp;
use crate::models::SettingsTab;
use gpui::Context;
use nyaterm_core::models::settings::action_layout::{ActionSurface, LayoutEdit};

impl NyaTermApp {
    pub(in crate::features) fn edit_action_layout(
        &mut self,
        surface: ActionSurface,
        edit: LayoutEdit,
        cx: &mut Context<Self>,
    ) {
        if self.settings.edit_action_layout(surface, edit) {
            self.save_general_settings(cx);
            self.defer_connection_panel_snapshot_flush(cx);
            self.defer_transfer_panel_snapshot_flush(cx);
            cx.notify();
        }
    }

    pub(in crate::features) fn open_action_layout_settings(
        &mut self,
        surface: ActionSurface,
        cx: &mut Context<Self>,
    ) {
        self.open_settings_page(Some(SettingsTab::Interaction), cx);
        if let Some(controller) = self
            .desktop_controller
            .as_ref()
            .and_then(|controller| controller.upgrade())
        {
            controller.update(cx, |controller, cx| {
                controller.reveal_action_layout_settings(surface, cx)
            });
        } else {
            self.reveal_action_layout_in_settings(surface, cx);
        }
    }

    pub(crate) fn reveal_action_layout_in_settings(
        &mut self,
        surface: ActionSurface,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.has_settings_draft() {
            return;
        }
        let panel = self.settings_panel.clone();
        cx.defer(move |cx| panel.update(cx, |panel, cx| panel.reveal_action_layout(surface, cx)));
    }
}
