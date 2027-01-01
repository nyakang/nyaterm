use crate::features::pages::settings::global_search::item_with_panel;
use crate::features::pages::settings::panel::SettingsPanel;
use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px};
use nyaterm_settings_gpui::sections::startup::{StartupAction, render};
use nyaterm_ui::NyaSelect;
use std::rc::Rc;

impl SettingsPanel {
    pub(in crate::features::pages::settings) fn startup_settings_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let summary = self.settings.summary.clone();
        let catalog = self.settings.startup_options.clone();
        let parent = cx.weak_entity();
        let owner = parent.clone();
        render(
            self.theme_palette(),
            &summary,
            |index, target| {
                let Some(catalog) = &catalog else {
                    return div().into_any_element();
                };
                let (options, selected) = catalog.choices(index, target);
                let select = self.startup_select(index, options, selected, cx);
                div()
                    .w_full()
                    .h(px(self.ui_metrics().form_control_height()))
                    .child(NyaSelect::new(&select).metrics(self.ui_metrics()))
                    .into_any_element()
            },
            |key, content| item_with_panel(key, content, parent.clone()).into_any_element(),
            Rc::new(move |action, cx| {
                let _ = owner.update(cx, |panel, cx| {
                    panel.with_app(cx, |app, cx| match action {
                        StartupAction::SetMode(mode) => app.set_startup_mode(mode, cx),
                        StartupAction::ToggleLayout => app.toggle_startup_restore_window_layout(cx),
                        StartupAction::Move(from, to) => app.move_startup_target(from, to, cx),
                        StartupAction::Remove(index) => app.remove_startup_target(index, cx),
                    });
                });
            }),
        )
    }
}
