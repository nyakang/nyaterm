use crate::features::pages::settings::global_search::item as settings_search_item;
use crate::features::pages::settings::settings_preference_rows;
use gpui::{Context, IntoElement, div, prelude::*, px, rgb};
use nyaterm_core::themes::appearance::{AppIconColor, SystemAppearance, ThemeMode};
use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;
use nyaterm_ui::{NyaSelectOption, ThemePalette};

use crate::features::pages::settings::panel::SettingsPanel;
use crate::features::pages::settings::settings_preference_row;

impl SettingsPanel {
    pub(super) fn appearance_theme_settings(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let palette = self.theme_palette();
        let system = self.settings.summary().theme_mode == ThemeMode::System;
        let mode_tabs = div()
            .w(px(260.))
            .max_w_full()
            .debug_selector(|| "appearance-theme-mode".into())
            .child(self.settings_choice_control(
                "appearance-theme-mode",
                vec![
                    NyaSelectOption::new("manual", t!("settings.themeModeManual")),
                    NyaSelectOption::new("system", t!("settings.themeModeSystem")),
                ],
                if system { "system" } else { "manual" },
                |panel, value, cx| {
                    let mode = match value {
                        "manual" => ThemeMode::Manual,
                        "system" => ThemeMode::System,
                        _ => return,
                    };
                    panel.with_app(cx, |app, cx| app.update_theme_mode(mode, cx));
                },
                cx,
            ));
        let mut content = settings_preference_rows(palette).child(settings_search_item(
            "settings.themeMode",
            settings_preference_row(
                palette,
                self.content_width,
                t!("settings.themeMode"),
                None,
                mode_tabs,
            )
            .into_any_element(),
            cx,
        ));
        if system {
            let light = self.system_theme_card(SystemAppearance::Light, cx);
            let dark = self.system_theme_card(SystemAppearance::Dark, cx);
            content = content.child(div().flex().flex_wrap().gap_3().child(light).child(dark));
        } else {
            content = content.child(settings_search_item(
                "settings.theme",
                settings_preference_row(
                    palette,
                    self.content_width,
                    t!("settings.theme"),
                    None,
                    div()
                        .w_full()
                        .child(self.appearance_theme_select(false, cx)),
                )
                .into_any_element(),
                cx,
            ));
        }
        content.child(settings_search_item(
            "settings.appIconColor",
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap_2()
                .py_2()
                .text_size(nyaterm_ui::typography::UI_BODY_REMS)
                .text_color(rgb(palette.text))
                .child(t!("settings.appIconColor"))
                .child(self.icon_color_cards(palette, cx))
                .into_any_element(),
            cx,
        ))
    }

    fn icon_color_cards(
        &self,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let current = &self.settings.summary().app_icon_color;
        let columns = if self.content_width >= 660. {
            9
        } else if self.content_width >= 220. {
            3
        } else {
            2
        };
        let mut cards = div().grid().grid_cols(columns).gap_2().w_full();
        for color in AppIconColor::CHOICES {
            let selected = color == *current
                || (matches!(current, AppIconColor::Unknown(_)) && color == AppIconColor::Theme);
            let key = format!("settings.iconColor.{}", color.as_str());
            let label = t!(&key).into_owned();
            let id = format!("app-icon-{}", color.as_str());
            let selector = id.clone();
            let preview = nyaterm_ui::icons::nyaterm_app_icon(palette, &color, 40.);
            cards = cards.child(
                div()
                    .debug_selector(move || selector.clone())
                    .relative()
                    .min_w_0()
                    .child(
                        nyaterm_ui::NyaButton::new(id, label.clone())
                            .tooltip(label)
                            .compact()
                            .full_width()
                            .height(px(64.))
                            .selected(selected)
                            .selected_colors(
                                rgb(palette.surface_elevated)
                                    .blend(rgb(palette.primary).opacity(0.12)),
                                rgb(palette.primary),
                            )
                            .rich_label(preview)
                            .on_click(cx.listener(move |panel, _, _, cx| {
                                panel.with_app(cx, |app, cx| {
                                    app.update_app_icon_color(color.clone(), cx)
                                });
                            })),
                    )
                    .when(selected, |el| {
                        el.child(
                            gpui::svg()
                                .absolute()
                                .top_1()
                                .right_1()
                                .size(px(14.))
                                .path("icons/check.svg")
                                .text_color(rgb(palette.primary)),
                        )
                    }),
            );
        }
        cards
    }

    fn system_theme_card(
        &mut self,
        appearance: SystemAppearance,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let palette = self.theme_palette();
        let summary = self.settings.summary();
        let (control_id, selected, label) = match appearance {
            SystemAppearance::Light => (
                "appearance-light-theme",
                summary.light_theme.clone(),
                t!("settings.systemLightTheme"),
            ),
            SystemAppearance::Dark => (
                "appearance-dark-theme",
                summary.dark_theme.clone(),
                t!("settings.systemDarkTheme"),
            ),
        };
        let fallback = match appearance {
            SystemAppearance::Light => nyaterm_core::themes::appearance::DEFAULT_LIGHT_THEME_ID,
            SystemAppearance::Dark => nyaterm_core::themes::DEFAULT_THEME_ID,
        };
        let preview_id = if nyaterm_core::themes::is_builtin(&selected)
            || summary.custom_themes.resolve(&selected).is_some()
        {
            selected.as_str()
        } else {
            fallback
        };
        let preview = nyaterm_ui::resolve_theme_palette(preview_id, &summary.custom_themes);
        let active = self.settings.system_appearance == appearance;
        let mut options = self
            .settings
            .theme_options
            .iter()
            .filter(|(id, _)| {
                *id == selected
                    || nyaterm_ui::resolve_theme_palette(id, &summary.custom_themes).is_dark()
                        == (appearance == SystemAppearance::Dark)
            })
            .map(|(id, name)| NyaSelectOption::new(id.clone(), name.clone()))
            .collect::<Vec<_>>();
        // Preserve missing or unsupported references until the user replaces them.
        if !self
            .settings
            .theme_options
            .iter()
            .any(|(id, _)| *id == selected)
        {
            options.push(NyaSelectOption::new(selected.clone(), selected.clone()));
        }
        let select = self.select_control(control_id, options, Some(selected), false, cx);
        div()
            .flex_1()
            .min_w(px(200.))
            .flex()
            .flex_col()
            .gap_3()
            .p_3()
            .rounded(radius::CONTROL)
            .border_1()
            .border_color(rgb(if active {
                palette.accent
            } else {
                palette.border
            }))
            .bg(rgb(palette.surface))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text))
                            .child(label),
                    )
                    .when(active, |row| {
                        row.child(
                            div()
                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                .text_color(rgb(palette.accent))
                                .child(t!("settings.themeInUse")),
                        )
                    }),
            )
            .child(theme_swatch_preview(preview))
            .child(select)
    }
}

fn theme_swatch_preview(palette: ThemePalette) -> impl IntoElement {
    div()
        .h(px(70.))
        .w_full()
        .flex()
        .rounded(radius::SMALL)
        .overflow_hidden()
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.bg))
        .child(
            div()
                .w(px(42.))
                .h_full()
                .bg(rgb(palette.surface))
                .p_2()
                .flex()
                .flex_col()
                .gap_2()
                .children((0..3).map(|_| {
                    div()
                        .h(px(3.))
                        .w_full()
                        .bg(rgb(palette.border))
                        .rounded(radius::SMALL)
                })),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .w(px(56.))
                        .h(px(4.))
                        .rounded(radius::SMALL)
                        .bg(rgb(palette.text)),
                )
                .child(
                    div()
                        .w(px(80.))
                        .h(px(3.))
                        .rounded(radius::SMALL)
                        .bg(rgb(palette.accent)),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(3.))
                        .rounded(radius::SMALL)
                        .bg(rgb(palette.border)),
                ),
        )
}
