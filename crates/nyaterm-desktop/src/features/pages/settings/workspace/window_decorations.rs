use crate::features::pages::settings::global_search::item as settings_search_item;
use gpui::{Context, IntoElement, SharedString, div, prelude::*, px};
use nyaterm_core::models::window_decoration::WindowDecoration;
use nyaterm_i18n::t;
use nyaterm_ui::{NyaSelect, NyaSelectOption};

use crate::features::pages::settings::panel::SettingsPanel;
use crate::features::pages::settings::{settings_preference_row, settings_preference_section};

impl SettingsPanel {
    pub(super) fn window_decorations_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let requested = &self.settings.summary().window_decorations;
        let selected = match requested {
            WindowDecoration::Unknown(_) => None,
            _ => Some(requested.as_str().to_owned()),
        };
        let select = self.select_entity(
            "appearance-window-decorations".into(),
            vec![
                NyaSelectOption::new("client", t!("settings.windowDecorationsClient")),
                NyaSelectOption::new("server", t!("settings.windowDecorationsServer")),
            ],
            selected,
            false,
            cx,
        );
        select.update(cx, |state, cx| {
            state.set_placeholder(t!("settings.windowDecorationsUnknown"), cx);
        });
        let palette = self.theme_palette();
        gpui::div().min_w_0().child(
            settings_preference_section(
                palette,
                Some(t!("settings.windowDecorations")),
                None,
                settings_search_item(
                    "settings.windowDecorations",
                    settings_preference_row(
                        palette,
                        self.content_width,
                        t!("settings.windowDecorations"),
                        Some(SharedString::from(t!("settings.windowDecorationsDesc"))),
                        div()
                            .id("appearance-window-decorations-control")
                            .w_full()
                            .h(px(self.ui_metrics().form_control_height()))
                            .child(NyaSelect::new(&select).metrics(self.ui_metrics())),
                    )
                    .into_any_element(),
                    cx,
                ),
            )
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;
    use nyaterm_core::models::window_decoration::WindowDecoration;
    use nyaterm_core::test_support::TestTempDir;

    #[test]
    fn building_decoration_controls_preserves_future_preferences() {
        let root = TestTempDir::new("nyaterm-window-decoration-controls");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = crate::features::test_support::app_with_visible_local_session(
            &mut cx,
            root.path(),
            "local",
        );
        for preference in [
            WindowDecoration::Client,
            WindowDecoration::Server,
            WindowDecoration::Unknown("future".into()),
        ] {
            let panel = app.update(&mut cx, |app, cx| {
                app.settings.set_window_decorations(preference.clone());
                app.flush_settings_panel_snapshots(cx);
                app.settings_panel.clone()
            });
            panel.update(&mut cx, |panel, cx| {
                let _ = panel.window_decorations_section(cx);
            });
            cx.run_until_parked();
            app.update(&mut cx, |app, _| {
                assert_eq!(app.settings.summary().window_decorations, preference);
            });
        }
    }
}
