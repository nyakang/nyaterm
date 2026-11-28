use std::collections::HashMap;

use gpui::{Context, FocusHandle, FontWeight, IntoElement, div, prelude::*, px, rgb, rgba};
use nyaterm_ui::{NyaButton, NyaDropdownMenu, NyaMenuItem, NyaSelectOption};
use rust_i18n::t;

use crate::features::pages::settings::panel::SettingsPanel;
use crate::features::translation::state::settings::{
    TranslationProvider, TranslationProviderView, TranslationTestStatus,
};
use crate::models::TranslateInputField;

#[derive(Default)]
pub(super) struct TranslationPanelFocus {
    disclosure: HashMap<TranslationProvider, FocusHandle>,
}

impl SettingsPanel {
    pub(in crate::features) fn translation_settings_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let view = self.translation.clone();
        let compact = self.content_width < 480.;
        let select = self.form_select_control(
            "settings.translation.target-language",
            translation_target_languages()
                .iter()
                .map(|(code, label)| NyaSelectOption::new(*code, *label))
                .collect(),
            Some(view.target_language.clone()),
            false,
            cx,
        );
        let rows: Vec<_> = view
            .providers
            .into_iter()
            .enumerate()
            .map(|(index, provider)| {
                self.translation_provider_row(provider, index > 0, compact, cx)
            })
            .collect();
        div()
            .debug_selector(|| "translation-settings".into())
            .w_full()
            .min_w_0()
            .max_w(px(820.))
            .mx_auto()
            .flex()
            .flex_col()
            .gap_6()
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(palette.text_muted))
                    .child(t!("translationPreferences.description")),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight(600.))
                            .child(t!("translationPreferences.general")),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .rounded_lg()
                            .bg(rgba((palette.surface << 8) | 0x99))
                            .p_4()
                            .flex()
                            .gap_4()
                            .when(compact, |row| row.flex_col())
                            .when(!compact, |row| row.items_center().justify_between())
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(div().text_sm().child(t!("settings.targetLanguage")))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(palette.text_muted))
                                            .child(t!("translationPreferences.targetHint")),
                                    ),
                            )
                            .child(div().w(px(200.)).max_w_full().flex_none().child(select)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight(600.))
                            .child(t!("settings.translationProviders")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette.text_muted))
                            .child(t!("translationPreferences.selectionHint")),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .rounded_lg()
                            .bg(rgba((palette.surface << 8) | 0x99))
                            .px_4()
                            .children(rows),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(t!("translationPreferences.saveHint"))
                    .child(t!("translationPreferences.privacyHint"))
                    .child(t!("translationPreferences.testHint")),
            )
    }

    fn translation_provider_row(
        &mut self,
        view: TranslationProviderView,
        divider: bool,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let palette = self.theme_palette();
        let provider = view.provider;
        let id = provider.id();
        let expanded = self.translation.expanded == Some(provider);
        let test_disabled = self.translation.test_running || !view.configured;
        let (status, color) = match view.test {
            TranslationTestStatus::Testing => {
                ("translationPreferences.testing", palette.text_muted)
            }
            TranslationTestStatus::Success => {
                ("translationPreferences.testSuccess", palette.success)
            }
            TranslationTestStatus::Failed => ("translationPreferences.testFailed", palette.warning),
            TranslationTestStatus::Untested if !provider.requires_credentials() => {
                ("translationPreferences.noSetup", palette.text_muted)
            }
            TranslationTestStatus::Untested if view.configured => {
                ("settings.configured", palette.text_muted)
            }
            TranslationTestStatus::Untested => ("settings.notConfigured", palette.text_muted),
        };
        let focus = self
            .translation_focus
            .disclosure
            .entry(provider)
            .or_insert_with(|| cx.focus_handle())
            .clone();
        let click_focus = focus.clone();
        let mut actions = div().flex_none().flex().items_center().gap_2();
        if provider.requires_credentials() {
            actions = actions.child(
                div()
                    .debug_selector(move || format!("translation-expand-{id}"))
                    .child(
                        NyaButton::new(
                            format!("translation-expand-{id}"),
                            t!(if expanded {
                                "translationPreferences.collapse"
                            } else if view.configured {
                                "common.edit"
                            } else {
                                "translationPreferences.configure"
                            }),
                        )
                        .track_focus(&focus)
                        .on_click(cx.listener(
                            move |panel, _, window, cx| {
                                window.focus(&click_focus, cx);
                                panel.with_app(cx, |app, _| {
                                    app.translation.toggle_settings_provider(provider)
                                });
                            },
                        )),
                    ),
            );
        }
        if !provider.requires_credentials() || view.has_secret {
            let test_panel = cx.entity().downgrade();
            let clear_panel = cx.entity().downgrade();
            let mut items = vec![
                NyaMenuItem::action(t!("translationPreferences.testConnection"))
                    .disabled(test_disabled)
                    .on_click(move |_, _, cx| {
                        let _ = test_panel.update(cx, |panel, cx| {
                            panel.with_app(cx, |app, cx| {
                                app.test_translation_connection(provider, cx)
                            })
                        });
                    }),
            ];
            if view.has_secret {
                items.extend([
                    NyaMenuItem::separator(),
                    NyaMenuItem::action(t!("translationPreferences.clearCredentials"))
                        .danger()
                        .on_click(move |_, _, cx| {
                            let _ = clear_panel
                                .update(cx, |panel, cx| panel.clear_translation_secret(id, cx));
                        }),
                    NyaMenuItem::label(t!("translationPreferences.clearHint")),
                ]);
            }
            actions = actions.child(
                NyaDropdownMenu::new(format!("translation-more-{id}"))
                    .icon("icons/conn/more.svg")
                    .tooltip(t!("translationPreferences.more"))
                    .min_width(px(280.))
                    .items(items),
            );
        }
        let mut row = div()
            .debug_selector(move || format!("translation-provider-{id}"))
            .min_w_0()
            .when(divider, |row| {
                row.border_t_1()
                    .border_color(rgba((palette.border << 8) | 0x80))
            })
            .child(
                div()
                    .min_h(px(64.))
                    .py_3()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .size(px(24.))
                            .flex_none()
                            .rounded_md()
                            .bg(rgb(palette.hover))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_sm()
                            .font_weight(FontWeight(600.))
                            .text_color(rgb(palette.text_muted))
                            .child(provider.mark()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .gap_2()
                            .when(compact, |row| row.flex_col())
                            .when(!compact, |row| row.items_center().justify_between())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight(500.))
                                            .child(t!(provider.label_key())),
                                    )
                                    .child(
                                        div().text_xs().text_color(rgb(palette.text_muted)).child(
                                            t!(if provider.requires_credentials() {
                                                "translationPreferences.credentialsRequired"
                                            } else {
                                                "settings.noKeyRequired"
                                            }),
                                        ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .text_xs()
                                    .child(div().text_color(rgb(color)).child(t!(status)))
                                    .when(view.dirty, |row| {
                                        row.child(
                                            div()
                                                .text_color(rgb(palette.text_muted))
                                                .child(t!("translationPreferences.pending")),
                                        )
                                    }),
                            ),
                    )
                    .child(actions),
            );
        if expanded {
            let fields = provider
                .fields()
                .iter()
                .map(|field| {
                    let label = if *field == TranslateInputField::DeeplApiKey {
                        "settings.apiKey"
                    } else if field.is_secret() {
                        "settings.appKey"
                    } else {
                        "settings.appId"
                    };
                    let key = field.input_key();
                    div()
                        .min_w_0()
                        .w_full()
                        .debug_selector(move || format!("translation-field-{key}"))
                        .child(self.existing_text_input_field(
                            format!("translation.input.{key}"),
                            t!(label),
                            false,
                        ))
                })
                .collect::<Vec<_>>();
            row = row.child(
                div()
                    .debug_selector(move || format!("translation-editor-{id}"))
                    .min_w_0()
                    .pb_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .min_w_0()
                            .grid()
                            .grid_cols(if compact || fields.len() == 1 { 1 } else { 2 })
                            .gap_3()
                            .children(fields),
                    )
                    .when(view.has_saved_secret, |row| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(rgb(palette.text_muted))
                                .child(t!("translationPreferences.keepSecret")),
                        )
                    })
                    .when(!view.configured, |row| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(rgb(palette.text_muted))
                                .child(t!("translationPreferences.completeFields")),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .debug_selector(move || format!("translation-test-{id}"))
                                    .child(
                                        NyaButton::new(
                                            format!("translation-test-{id}"),
                                            t!("translationPreferences.testConnection"),
                                        )
                                        .disabled(test_disabled)
                                        .on_click(
                                            cx.listener(move |panel, _, _, cx| {
                                                panel.with_app(cx, |app, cx| {
                                                    app.test_translation_connection(provider, cx)
                                                })
                                            }),
                                        ),
                                    ),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .text_xs()
                                    .text_color(rgb(palette.text_muted))
                                    .child(t!("translationPreferences.testHint")),
                            ),
                    )
                    .when(view.test == TranslationTestStatus::Failed, |row| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(rgb(palette.warning))
                                .child(t!("translationPreferences.failureHint")),
                        )
                    }),
            );
        }
        row
    }
}

fn translation_target_languages() -> &'static [(&'static str, &'static str)] {
    &[
        ("zh-CN", "中文 (简体)"),
        ("zh-TW", "中文 (繁體)"),
        ("en", "English"),
        ("ja", "日本語"),
        ("ko", "한국어"),
        ("fr", "Français"),
        ("de", "Deutsch"),
        ("es", "Español"),
        ("pt", "Português (Brasil)"),
        ("ru", "Русский"),
        ("it", "Italiano"),
        ("ar", "العربية"),
        ("th", "ไทย"),
        ("vi", "Tiếng Việt"),
    ]
}
