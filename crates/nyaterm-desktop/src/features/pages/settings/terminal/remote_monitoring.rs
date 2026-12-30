use std::rc::Rc;

use gpui::{Context, IntoElement};
use nyaterm_settings_gpui::sections::remote_monitoring::{
    RemoteMonitoringAction, render_remote_monitoring_settings_section,
};

use crate::features::pages::settings::panel::{DesktopSettingsHost, SettingsPanel};

impl SettingsPanel {
    pub(in crate::features) fn remote_monitoring_settings_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let content_width = self.content_width;
        let summary = self.settings.summary.clone();
        let panel = cx.entity().downgrade();
        let on_action = Rc::new(
            move |action: RemoteMonitoringAction, _: &mut gpui::Window, cx: &mut gpui::App| {
                let _ = panel.update(cx, |panel, cx| match action {
                    RemoteMonitoringAction::ResetDefaults => panel.reset_remote_monitoring(cx),
                    RemoteMonitoringAction::ToggleShowUsers => {
                        panel.toggle_remote_stats_show_users(cx)
                    }
                });
            },
        );
        let mut host = DesktopSettingsHost::new(self, cx);
        render_remote_monitoring_settings_section(
            palette,
            content_width,
            &summary,
            &mut host,
            on_action,
        )
    }
}
