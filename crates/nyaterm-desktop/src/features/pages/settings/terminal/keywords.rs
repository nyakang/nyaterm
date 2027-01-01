use crate::features::pages::settings::global_search::item as settings_search_item;
use crate::features::settings::KeywordHighlightPresentationState;
use nyaterm_i18n::t;

use gpui::{
    AnyElement, App, Context, IntoElement, KeyDownEvent, SharedString, Window, div, prelude::*, px,
};

use crate::features::pages::settings::panel::SettingsPanel;
use crate::features::view_widgets::keyword_match_option_toggles;
use crate::models::KeywordHighlightEditorField;
use crate::models::KeywordMatchOption;

use nyaterm_core::regex_engine::RegexEnginePolicy;
use nyaterm_ui::{ColorSelect, NyaSelectOption};

use super::super::{
    settings_preference_section, settings_preference_toggle_row, settings_switch,
    settings_switch_with_enabled,
};
use nyaterm_core::KeywordHighlightRule;
use nyaterm_settings_gpui::sections::keyword_controls::{
    keyword_highlight_icon_button, keyword_highlight_static_input,
};
use nyaterm_settings_gpui::sections::keyword_rules::{KeywordRules, RuleAction, RuleFields};
use std::rc::Rc;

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
        let keyword_highlighting_enabled = self.settings.keyword_config().enabled;
        let line_role_highlights = self.settings.summary().ui_highlight_line_roles;
        let engine = self.keyword_regex_engine_choice(cx);
        let rules = KeywordRules {
            palette,
            content_width: self.content_width,
            config: self.settings.keyword_config(),
            expanded: self
                .settings
                .keyword_highlight_presentation
                .expanded_id
                .as_deref(),
            terminal: self.settings.keyword_terminal_colors(),
            line_roles: line_role_highlights,
        };
        let panel = cx.entity().downgrade();
        let list = rules.render(
            Rc::new(move |action, window, cx| {
                let _ = panel.update(cx, |panel, cx| match action {
                    RuleAction::Add => panel.add_keyword_highlight_rule(window, cx),
                    RuleAction::Import => panel.prompt_keyword_highlight_import(cx),
                    RuleAction::Builtin(id) => {
                        panel.toggle_keyword_highlight_builtin(id.to_owned(), cx)
                    }
                    RuleAction::Expand(id) => panel.expand_keyword_highlight_rule(id, cx),
                    RuleAction::Toggle(id) => panel.toggle_keyword_highlight_rule(id, cx),
                    RuleAction::Remove(id) => panel.remove_keyword_highlight_rule(id, cx),
                });
            }),
            |rule| {
                rules.detail(
                    rule,
                    self.keyword_rule_fields(rule, cx),
                    self.settings.keyword_highlight_focus(),
                    cx.listener(|panel, event: &KeyDownEvent, window, cx| {
                        if panel.handle_keyword_highlight_key_down(event, window, cx) {
                            cx.stop_propagation();
                        }
                    }),
                )
            },
        );
        settings_preference_section(
            palette,
            Some(t!("settings.keywordHighlighting")),
            None,
            div()
                .flex()
                .flex_col()
                .gap_0()
                .child(settings_search_item(
                    "settings.keywordHighlighting",
                    settings_preference_toggle_row(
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
                    )
                    .into_any_element(),
                    cx,
                ))
                .child(settings_search_item(
                    "settings.lineRoleHighlighting",
                    settings_preference_toggle_row(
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
                    )
                    .into_any_element(),
                    cx,
                ))
                .child(settings_search_item(
                    "settings.keywordHighlightRegexEngine",
                    settings_preference_toggle_row(
                        palette,
                        self.content_width,
                        t!("settings.keywordHighlightRegexEngine"),
                        Some(SharedString::from(
                            t!("settings.keywordHighlightRegexEngineHint").to_string(),
                        )),
                        engine,
                    )
                    .into_any_element(),
                    cx,
                ))
                .child(list),
        )
    }

    fn keyword_rule_fields(
        &self,
        rule: &KeywordHighlightRule,
        cx: &mut Context<Self>,
    ) -> RuleFields {
        let keyword_highlighting_enabled = self.settings.keyword_config().enabled;
        let palette = self.theme_palette();
        let is_dark = self.terminal_theme_is_dark();
        let name_control = if keyword_highlighting_enabled {
            let input = self.existing_text_input_box(
                KeywordHighlightPresentationState::input_id(
                    &rule.id,
                    KeywordHighlightEditorField::Name,
                ),
                false,
            );
            div()
                .id(SharedString::from(format!(
                    "settings-keyword-rule-name-{}",
                    rule.id
                )))
                .min_w(px(160.))
                .on_click(cx.listener({
                    let rule_id = rule.id.clone();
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
            keyword_highlight_static_input(
                self.ui_metrics(),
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
                    let rule_id = rule.id.clone();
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
            keyword_highlight_static_input(
                self.ui_metrics(),
                palette,
                &rule.patterns.join("\n"),
                true,
                true,
                0.,
            )
        };

        let mut color = |field| {
            self.keyword_color_select(
                &rule.id,
                field,
                KeywordColorPickerControls::color_of(rule, field),
                keyword_highlighting_enabled,
                is_dark,
                cx,
            )
        };
        RuleFields {
            name: name_control,
            patterns: patterns_control,
            dark_text: color(KeywordHighlightEditorField::ColorDark),
            dark_background: color(KeywordHighlightEditorField::BgDark),
            light_text: color(KeywordHighlightEditorField::ColorLight),
            light_background: color(KeywordHighlightEditorField::BgLight),
        }
    }
}
