use crate::features::pages::settings::global_search::item as settings_search_item;
use crate::features::settings::KeywordHighlightPresentationState;
use nyaterm_i18n::t;

use gpui::{
    AnyElement, App, Context, FontWeight, IntoElement, KeyDownEvent, SharedString, Window, div,
    prelude::*, px, rgb, rgba, svg,
};

use crate::features::pages::settings::panel::SettingsPanel;
use crate::features::view_widgets::keyword_match_option_toggles;
use crate::models::KeywordHighlightEditorField;
use crate::models::KeywordMatchOption;

use nyaterm_core::keyword_highlight_presets::{
    builtin_keyword_rule_ids, builtin_keyword_rule_is_specialized, builtin_keyword_rule_label,
};
use nyaterm_core::regex_engine::RegexEnginePolicy;
use nyaterm_ui::{ColorSelect, NyaSelectOption};

use super::super::{
    settings_form_row, settings_preference_section, settings_preference_toggle_row,
    settings_switch, settings_switch_with_enabled,
};
use super::helpers::parse_keyword_swatch;

pub(in crate::features::pages::settings) use nyaterm_ui::keyword_editor::KeywordColorPickerControls;
impl SettingsPanel {
    /// Render a `ColorSelect` for a rule colour field, or a static swatch when
    /// the rule is collapsed or highlighting is disabled.
    fn keyword_color_select(
        &self,
        rule_id: &str,
        field: KeywordHighlightEditorField,
        value: &str,
        interactive: bool,
        is_dark: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        if interactive && let Some(picker) = self.keyword_color_pickers.get(rule_id, field) {
            let is_background = matches!(
                field,
                KeywordHighlightEditorField::BgDark | KeywordHighlightEditorField::BgLight
            );
            let label: SharedString = if is_background {
                t!("settings.keywordHighlightBackgroundColor").into()
            } else {
                t!("settings.keywordHighlightTextColor").into()
            };
            let placeholder: SharedString = if is_background {
                t!("settings.keywordHighlightNoBackground").into()
            } else {
                "#rrggbb".into()
            };
            // Both text and background rows use the same fixed width so the
            // two selects line up. The background row spends 28px (clear
            // button) + 8px (gap) of the 260px control slot on the button.
            let color_select = ColorSelect::new(picker)
                .w(px(224.))
                .featured_colors(KeywordColorPickerControls::featured_colors(is_dark))
                .placeholder(placeholder)
                .accessibility_label(label);
            if !is_background {
                return color_select.into_any_element();
            }
            // Background rows get a leading clear button so the user can return
            // to "no background" (inherit terminal). `clear_value()` does not
            // emit a change event, so there is no write-back loop.
            let mut control = div().flex().items_center().gap_2();
            if !value.trim().is_empty() {
                let clear_rule_id = rule_id.to_string();
                control = control.child(keyword_highlight_icon_button(
                    palette,
                    format!("settings-keyword-bg-clear-{}", field.input_key()),
                    "icons/close.svg",
                    t!("settings.keywordHighlightClearBackground"),
                    true,
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.with_app(cx, |app, cx| {
                            app.set_keyword_highlight_rule_color_field(
                                clear_rule_id.clone(),
                                field,
                                "",
                                cx,
                            );
                        });
                        if let Some(picker) = this.keyword_color_pickers.get(&clear_rule_id, field)
                        {
                            picker.update(cx, |picker, cx| picker.clear_value(window, cx));
                        }
                    }),
                ));
            }
            return control.child(color_select).into_any_element();
        }
        keyword_highlight_static_input(self.ui_metrics(), palette, value, false, true, 96.)
            .into_any_element()
    }

    /// The selector that picks the regex engine of the user patterns.
    ///
    /// The automatic mode compiles a pattern with the linear engine and falls
    /// back to the enhanced engine for the syntax the linear one rejects. The
    /// linear only mode keeps the paint path on the linear engine.
    fn keyword_regex_engine_choice(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let current = match self.settings.keyword_config().engine_policy {
            RegexEnginePolicy::Auto => "auto",
            RegexEnginePolicy::LinearOnly => "linear_only",
        };
        let options = vec![
            NyaSelectOption::new("auto", t!("settings.keywordHighlightRegexEngineAuto")),
            NyaSelectOption::new(
                "linear_only",
                t!("settings.keywordHighlightRegexEngineLinearOnly"),
            ),
        ];
        self.settings_choice_control(
            "settings-keyword-regex-engine",
            options,
            current,
            |panel, value, cx| {
                let policy = match value {
                    "linear_only" => RegexEnginePolicy::LinearOnly,
                    _ => RegexEnginePolicy::Auto,
                };
                panel.with_app(cx, |app, cx| app.set_keyword_engine_policy(policy, cx));
            },
            cx,
        )
    }

    pub(in crate::features) fn keyword_highlights_settings_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let is_dark = self.terminal_theme_is_dark();
        // The preview paints the sample text over each theme's terminal
        // background, exactly like the rule editor. A theme the app is not
        // showing has no live background, so the stock light or dark terminal
        // stands in for it.
        let live_terminal_bg = self.terminal_background(cx);
        let stock_terminal_bg = |dark: bool| {
            crate::theme::theme_palette(if dark { "github-dark" } else { "github-light" })
                .terminal_bg
        };
        let (preview_bg_light, preview_bg_dark) = if is_dark {
            (
                stock_terminal_bg(false),
                live_terminal_bg.unwrap_or_else(|| stock_terminal_bg(true)),
            )
        } else {
            (
                live_terminal_bg.unwrap_or_else(|| stock_terminal_bg(false)),
                stock_terminal_bg(true),
            )
        };
        let config = self.settings.keyword_config.clone();
        let rules = &config.rules;
        let keyword_highlighting_enabled = self.settings.keyword_config().enabled;
        let line_role_highlights = self.settings.summary().ui_highlight_line_roles;
        let expanded = self
            .settings
            .keyword_highlight_presentation
            .expanded_id
            .clone();
        let untitled_rule_label = t!("settings.keywordHighlightNewRule");

        settings_preference_section(
            palette,
            Some(t!("settings.keywordHighlighting")),
            None,
            div()
                .flex()
                .flex_col()
                .gap_0()
                .child(settings_search_item("settings.keywordHighlighting", settings_preference_toggle_row(
                    palette,
                    self.content_width,
                    t!("settings.keywordHighlighting"),
                    Some(t!("settings.keywordHighlightMasterHint").into()),
                    settings_switch(
                        palette,
                        "settings-keyword-highlights-enabled",
                        keyword_highlighting_enabled,
                        cx.listener(|this, _, _, cx| {
                            this.toggle_keyword_highlights(cx);
                        }),
                    ),
                ).into_any_element(), cx))
                .child(settings_search_item("settings.lineRoleHighlighting", settings_preference_toggle_row(
                    palette,
                    self.content_width,
                    t!("settings.lineRoleHighlighting"),
                    Some(SharedString::from(
                        t!("settings.lineRoleHighlightingHint").to_string(),
                    )),
                    div()
                        .debug_selector(|| "settings-line-role-highlights-control".into())
                        .child(settings_switch_with_enabled(
                            palette,
                            "settings-line-role-highlights",
                            line_role_highlights,
                            keyword_highlighting_enabled,
                            cx.listener(|this, _, _, cx| {
                                this.toggle_line_role_highlights(cx);
                            }),
                        )),
                ).into_any_element(), cx))
                .child(settings_search_item("settings.keywordHighlightRegexEngine", settings_preference_toggle_row(
                    palette,
                    self.content_width,
                    t!("settings.keywordHighlightRegexEngine"),
                    Some(SharedString::from(
                        t!("settings.keywordHighlightRegexEngineHint").to_string(),
                    )),
                    self.keyword_regex_engine_choice(cx),
                ).into_any_element(), cx))
                .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                            .font_weight(FontWeight(600.))
                                            .text_color(rgb(palette.text))
                                            .child(t!(
                                                "settings.keywordHighlightBuiltinRules",
                                            )),
                                    )
                                    .child(
                                        div()
                                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                            .text_color(rgb(palette.text_muted))
                                            .child(t!(
                                                "settings.keywordHighlightBuiltinNote",
                                            )),
                                    )
                                    .child(self.keyword_highlight_builtin_group(false, cx))
                                    .child(self.keyword_highlight_builtin_group(true, cx)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    .opacity(if keyword_highlighting_enabled {
                                        1.0
                                    } else {
                                        0.5
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                                    .font_weight(FontWeight(600.))
                                                    .text_color(rgb(palette.text))
                                                    .child(t!(
                                                        "settings.keywordHighlightRules",
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_1()
                                                    .child(keyword_highlight_action_button(
                                                        palette,
                                                        "settings-keyword-highlights-import",
                                                        "icons/fe/upload.svg",
                                                        t!(
                                                            "settings.keywordHighlightImport",
                                                        ),
                                                        keyword_highlighting_enabled,
                                                        cx.listener(|this, _, _, cx| {
                                                            this.prompt_keyword_highlight_import(cx);
                                                        }),
                                                    ))
                                                    .child(keyword_highlight_action_button(
                                                        palette,
                                                        "settings-keyword-highlights-add",
                                                        "icons/conn/add.svg",
                                                        t!("common.add"),
                                                        keyword_highlighting_enabled,
                                                        cx.listener(|this, _, window, cx| {
                                                            this.add_keyword_highlight_rule(
                                                                window, cx,
                                                            );
                                                        }),
                                                    )),
                                            ),
                                    ),
                            )
                            .when(rules.is_empty(), |this| {
                                this.child(
                                    div()
                                        .px_4()
                                        .py_6()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            div()
                                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                                .text_color(rgb(palette.text_muted))
                                                .child(t!(
                                                    "settings.keywordHighlightNoRules",
                                                )),
                                        ),
                                )
                            })
                            .children(rules.iter().map(|rule| {
                                let is_open = expanded.as_deref() == Some(rule.id.as_str());
                                let pattern_count =
                                    rule.patterns.iter().filter(|p| !p.trim().is_empty()).count();
                                let swatch = if is_dark {
                                    rule.color_dark.as_str()
                                } else {
                                    rule.color_light.as_str()
                                };
                                let color = parse_keyword_swatch(swatch).unwrap_or(0x79c0ff);
                                let rule_id = rule.id.clone();
                                let rule_id_toggle = rule.id.clone();
                                let rule_id_delete = rule.id.clone();
                                div()
                                    .id(SharedString::from(format!(
                                        "settings-keyword-rule-{}",
                                        rule.id
                                    )))
                                    .border_t_1()
                                    .border_color(rgb(palette.border))
                                    .overflow_hidden()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "settings-keyword-rule-header-{}",
                                                rule.id
                                            )))
                                            .px_3()
                                            .py_2()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .when(keyword_highlighting_enabled, |this| {
                                                this.cursor_pointer()
                                                    .hover(|this| this.bg(rgb(palette.hover)))
                                                    .on_click(cx.listener({
                                                        let rule_id = rule_id.clone();
                                                        move |this, _, _, cx| {
                                                            this.expand_keyword_highlight_rule(
                                                                rule_id.clone(),
                                                                cx,
                                                            );
                                                        }
                                                    }))
                                            })
                                            .child(
                                                div()
                                                    .size(px(10.))
                                                    .rounded_full()
                                                    .bg(rgb(color))
                                                    .border_1()
                                                    .border_color(rgb(palette.border))
                                                    .flex_none(),
                                            )
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .flex_1()
                                                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                                    .font_weight(FontWeight(600.))
                                                    .text_color(rgb(palette.text))
                                                    .overflow_hidden()
                                                    .child(if rule.name.trim().is_empty() {
                                                        untitled_rule_label.to_string()
                                                    } else {
                                                        rule.name.clone()
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                                    .text_color(rgb(palette.text_muted))
                                                    .child(
                                                        t!(
                                                            "settings.keywordHighlightPatternCount",
                                                            count = pattern_count
                                                        ),
                                                    ),
                                            )
                                            .child(keyword_highlight_rule_switch(
                                                palette,
                                                format!("settings-keyword-rule-enabled-{}", rule.id),
                                                rule.enabled,
                                                keyword_highlighting_enabled,
                                                cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.toggle_keyword_highlight_rule(
                                                        rule_id_toggle.clone(),
                                                        cx,
                                                    );
                                                }),
                                            ))
                                            .child(keyword_highlight_icon_button(
                                                palette,
                                                format!("settings-keyword-rule-delete-{}", rule.id),
                                                "icons/fe/delete.svg",
                                                t!("common.delete"),
                                                keyword_highlighting_enabled,
                                                cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.remove_keyword_highlight_rule(
                                                        rule_id_delete.clone(),
                                                        cx,
                                                    );
                                                }),
                                            ))
                                            .child(
                                                div()
                                                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                                    .text_color(rgb(palette.text_dimmed))
                                                    .child(
                                                        svg()
                                                            .size(px(14.))
                                                            .flex_none()
                                                            .path(if is_open {
                                                                "icons/chevron-down.svg"
                                                            } else {
                                                                "icons/fe/forward.svg"
                                                            })
                                                            .text_color(rgb(palette.text_dimmed)),
                                                    ),
                                            ),
                                    )
                                    .when(is_open, |this| {
                                        let name_control = if keyword_highlighting_enabled {
                                            let input = self.existing_text_input_box(KeywordHighlightPresentationState::input_id(
                                                    &rule.id,
                                                    KeywordHighlightEditorField::Name,
                                                ), false);
                                            div()
                                                .id(SharedString::from(format!(
                                                    "settings-keyword-rule-name-{}",
                                                    rule.id
                                                )))
                                                .min_w(px(160.))
                                                .on_click(cx.listener({
                                                    let rule_id = rule_id.clone();
                                                    move |this, _, window, cx| {
                                                        this.focus_keyword_highlight_field(
                                                            rule_id.clone(),
                                                            KeywordHighlightEditorField::Name,
                                                            window,
                                                            cx,
                                                        );
                                                    }
                                                }))
                                                .child(input)
                                                .into_any_element()
                                        } else {
                                            keyword_highlight_static_input(self.ui_metrics(),
                                                palette,
                                                &rule.name,
                                                false,
                                                false,
                                                160.,
                                            )
                                        };
                                        let patterns_control = if keyword_highlighting_enabled {
                                            let toggle_rule_id = rule.id.clone();
                                            let panel = cx.entity().downgrade();
                                            let input = self.existing_text_input_box_with(
                                                KeywordHighlightPresentationState::input_id(
                                                    &rule.id,
                                                    KeywordHighlightEditorField::Patterns,
                                                ),
                                                true,
                                                |shell| {
                                                    shell.bottom_right(keyword_match_option_toggles(
                                                        palette,
                                                        rule.case_sensitive,
                                                        rule.whole_word,
                                                        rule.use_regex,
                                                        std::rc::Rc::new(
                                                            move |option: KeywordMatchOption,
                                                                  _window: &mut Window,
                                                                  cx: &mut App| {
                                                                let toggle_rule_id = toggle_rule_id.clone();
                                                                panel
                                                                    .update(cx, |panel, cx| {
                                                                        panel.toggle_keyword_highlight_rule_match_option(
                                                                            toggle_rule_id,
                                                                            option,
                                                                            cx,
                                                                        );
                                                                    })
                                                                    .ok();
                                                            },
                                                        ),
                                                    ))
                                                },
                                            );
                                            div()
                                                .id(SharedString::from(format!(
                                                    "settings-keyword-rule-patterns-{}",
                                                    rule.id
                                                )))
                                                .font_family(crate::features::shell::gpui_code_font_family())
                                                .on_click(cx.listener({
                                                    let rule_id = rule_id.clone();
                                                    move |this, _, window, cx| {
                                                        this.focus_keyword_highlight_field(
                                                            rule_id.clone(),
                                                            KeywordHighlightEditorField::Patterns,
                                                            window,
                                                            cx,
                                                        );
                                                    }
                                                }))
                                                .child(input)
                                                .into_any_element()
                                        } else {
                                            keyword_highlight_static_input(self.ui_metrics(),
                                                palette,
                                                &rule.patterns.join("\n"),
                                                true,
                                                true,
                                                0.,
                                            )
                                        };
                                        let dark_text_control = self.keyword_color_select(
                                            &rule.id,
                                            KeywordHighlightEditorField::ColorDark,
                                            &rule.color_dark,
                                            keyword_highlighting_enabled,
                                            is_dark,
                                            cx,
                                        );
                                        let dark_bg_control = self.keyword_color_select(
                                            &rule.id,
                                            KeywordHighlightEditorField::BgDark,
                                            &rule.bg_color_dark,
                                            keyword_highlighting_enabled,
                                            is_dark,
                                            cx,
                                        );
                                        let light_text_control = self.keyword_color_select(
                                            &rule.id,
                                            KeywordHighlightEditorField::ColorLight,
                                            &rule.color_light,
                                            keyword_highlighting_enabled,
                                            is_dark,
                                            cx,
                                        );
                                        let light_bg_control = self.keyword_color_select(
                                            &rule.id,
                                            KeywordHighlightEditorField::BgLight,
                                            &rule.bg_color_light,
                                            keyword_highlighting_enabled,
                                            is_dark,
                                            cx,
                                        );

                                        this.child(
                                            div()
                                                .border_t_1()
                                                .border_color(rgb(palette.border))
                                                .px_3()
                                                .py_3()
                                                .flex()
                                                .flex_col()
                                                .gap_3()
                                                .when(keyword_highlighting_enabled, |this| {
                                                    this.track_focus(
                                                        self.settings.keyword_highlight_focus(),
                                                    )
                                                    .on_key_down(cx.listener(
                                                        |this,
                                                         event: &KeyDownEvent,
                                                         window,
                                                         cx| {
                                                            if this
                                                                .handle_keyword_highlight_key_down(
                                                                    event, window, cx,
                                                                )
                                                            {
                                                                cx.stop_propagation();
                                                            }
                                                        },
                                                    ))
                                                })
                                                .child(settings_form_row(
                                                    palette,
                                                    t!(
                                                        "settings.keywordHighlightRuleName",
                                                    ),
                                                    None,
                                                    name_control,
                                                ))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .gap_2()
                                                        .child(
                                                            div()
                                                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                                                .text_color(rgb(
                                                                    palette.text_muted,
                                                                ))
                                                                .child(t!(
                                                                    "settings.keywordHighlightRulePatterns",
                                                                )),
                                                        )
                                                        .child(patterns_control),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .gap_2()
                                                        .child(
                                                            div()
                                                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                                                .font_weight(FontWeight(600.))
                                                                .text_color(rgb(palette.text_muted))
                                                                .child(t!(
                                                                    "settings.keywordHighlightDarkPalette",
                                                                )),
                                                        )
                                                        .child(settings_form_row(
                                                            palette,
                                                            t!("settings.keywordHighlightTextColor"),
                                                            None,
                                                            dark_text_control,
                                                        ))
                                                        .child(settings_form_row(
                                                            palette,
                                                            t!("settings.keywordHighlightBackgroundColor"),
                                                            None,
                                                            dark_bg_control,
                                                        ))
                                                        .child(
                                                            div()
                                                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                                                .font_weight(FontWeight(600.))
                                                                .text_color(rgb(palette.text_muted))
                                                                .mt_2()
                                                                .child(t!(
                                                                    "settings.keywordHighlightLightPalette",
                                                                )),
                                                        )
                                                        .child(settings_form_row(
                                                            palette,
                                                            t!("settings.keywordHighlightTextColor"),
                                                            None,
                                                            light_text_control,
                                                        ))
                                                        .child(settings_form_row(
                                                            palette,
                                                            t!("settings.keywordHighlightBackgroundColor"),
                                                            None,
                                                            light_bg_control,
                                                        ))
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .flex_col()
                                                                .gap_1()
                                                                .mt_2()
                                                                .child(
                                                                    div()
                                                                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                                                        .text_color(rgb(palette.text_muted))
                                                                        .child(t!("settings.keywordHighlightPreview")),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .flex()
                                                                        .items_stretch()
                                                                        .gap_2()
                                                                        .child(keyword_highlight_preview_cell(
                                                                            palette,
                                                                            t!("settings.keywordHighlightPreviewLight"),
                                                                            keyword_highlight_preview_panel(
                                                                                palette,
                                                                                rule,
                                                                                false,
                                                                                preview_bg_light,
                                                                            ),
                                                                        ))
                                                                        .child(keyword_highlight_preview_cell(
                                                                            palette,
                                                                            t!("settings.keywordHighlightPreviewDark"),
                                                                            keyword_highlight_preview_panel(
                                                                                palette,
                                                                                rule,
                                                                                true,
                                                                                preview_bg_dark,
                                                                            ),
                                                                        )),
                                                                ),
                                                        ),
                                                ),
                                        )
                                    })
                            })),
                ),
        )
    }

    fn keyword_highlight_builtin_group(
        &self,
        specialized: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let enabled = self.settings.keyword_config().enabled
            && (!specialized || self.settings.summary().ui_highlight_line_roles);
        let title = if specialized {
            t!("settings.keywordHighlightSpecializedRules")
        } else {
            t!("settings.keywordHighlightGeneralRules")
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .font_weight(FontWeight(600.))
                    .text_color(rgb(palette.text))
                    .child(title),
            )
            .when(specialized, |group| {
                group.child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(t!("settings.keywordHighlightSpecializedHint")),
                )
            })
            .child(
                div()
                    .grid()
                    .grid_cols(if self.content_width >= 520. { 2 } else { 1 })
                    .gap_x_4()
                    .children(
                        builtin_keyword_rule_ids()
                            .iter()
                            .copied()
                            .filter(|id| builtin_keyword_rule_is_specialized(id) == specialized)
                            .map(|id| {
                                let swatch = self.settings.builtin_keyword_swatch(id);
                                let checked = self
                                    .settings
                                    .keyword_config()
                                    .builtin_rules
                                    .get(id)
                                    .copied()
                                    .unwrap_or(true);
                                let color = parse_keyword_swatch(&swatch).unwrap_or(0x79c0ff);
                                div()
                                    .debug_selector(move || {
                                        format!("settings-keyword-builtin-row-{id}")
                                    })
                                    .min_w_0()
                                    .border_b_1()
                                    .border_color(rgba((palette.border << 8) | 0x66))
                                    .min_h(px(40.))
                                    .px_2()
                                    .py_2()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .min_w_0()
                                            .opacity(if enabled { 1.0 } else { 0.5 })
                                            .child(
                                                div()
                                                    .size(px(10.))
                                                    .flex_none()
                                                    .rounded_full()
                                                    .bg(rgb(color))
                                                    .border_1()
                                                    .border_color(rgb(palette.border)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(
                                                        nyaterm_ui::typography::UI_CAPTION_REMS,
                                                    )
                                                    .text_color(rgb(palette.text_muted))
                                                    .overflow_hidden()
                                                    .child(builtin_keyword_rule_label(id)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .debug_selector(move || {
                                                format!("settings-keyword-builtin-control-{id}")
                                            })
                                            .child(settings_switch_with_enabled(
                                                palette,
                                                format!("settings-keyword-builtin-{id}"),
                                                checked,
                                                enabled,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.toggle_keyword_highlight_builtin(
                                                        id.to_string(),
                                                        cx,
                                                    );
                                                }),
                                            )),
                                    )
                            }),
                    ),
            )
    }
}

use nyaterm_settings_gpui::sections::keyword_controls::{
    keyword_highlight_action_button, keyword_highlight_icon_button, keyword_highlight_preview_cell,
    keyword_highlight_preview_panel, keyword_highlight_rule_switch, keyword_highlight_static_input,
};
