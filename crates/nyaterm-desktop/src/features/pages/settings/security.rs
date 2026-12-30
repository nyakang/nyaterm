use std::rc::Rc;

use gpui::{Context, IntoElement};
use nyaterm_settings_gpui::sections::security::{
    SecuritySectionAction, render_security_settings_section,
};

use crate::features::pages::settings::panel::{DesktopSettingsHost, SettingsPanel};

impl SettingsPanel {
    pub(in crate::features) fn security_settings_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let content_width = self.content_width;
        let summary = self.settings.summary.clone();
        let master_password = self.settings.master_password().clone();
        let cloud_sync_enabled = self.cloud_sync.settings().enabled;
        let panel = cx.entity().downgrade();
        let on_action = Rc::new(
            move |action: SecuritySectionAction, _: &mut gpui::Window, cx: &mut gpui::App| {
                let _ = panel.update(cx, |panel, cx| match action {
                    SecuritySectionAction::ToggleMasterPassword => {
                        panel.toggle_settings_master_password(cx);
                    }
                    SecuritySectionAction::ToggleStartupLock => {
                        panel.toggle_startup_lock_enabled(cx);
                    }
                    SecuritySectionAction::ToggleIdleLock => {
                        panel.toggle_idle_lock_enabled(cx);
                    }
                });
            },
        );
        let mut host = DesktopSettingsHost::new(self, cx);
        render_security_settings_section(
            palette,
            content_width,
            &summary,
            &master_password,
            cloud_sync_enabled,
            &mut host,
            on_action,
        )
    }
}
