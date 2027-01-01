//! Presentation of built-in groups, custom rules and the expanded rule preview.
use super::keyword_controls::{
    keyword_highlight_action_button, keyword_highlight_icon_button, keyword_highlight_preview_cell,
    keyword_highlight_preview_panel, parse_keyword_swatch,
};
use crate::forms::{settings_form_row, settings_switch_with_enabled};
use gpui::{
    AnyElement, App, FocusHandle, FontWeight, IntoElement, KeyDownEvent, SharedString, Window, div,
    prelude::*, px, rgb, rgba, svg,
};
use nyaterm_core::keyword_highlight_presets::{
    builtin_keyword_rule_ids, builtin_keyword_rule_is_specialized, builtin_keyword_rule_label,
    builtin_keyword_rule_swatch_ansi,
};
use nyaterm_core::{KeywordHighlightConfig, KeywordHighlightRule};
use nyaterm_i18n::t;
use nyaterm_ui::ThemePalette;
use std::rc::Rc;

pub enum RuleAction {
    Add,
    Import,
    Builtin(&'static str),
    Expand(String),
    Toggle(String),
    Remove(String),
}

type Handler = Rc<dyn Fn(RuleAction, &mut Window, &mut App)>;

#[derive(Clone, Copy, PartialEq)]
pub struct TerminalColors {
    pub ansi: [u32; 16],
    pub dark: bool,
    pub background: u32,
}

impl TerminalColors {
    pub fn builtin_swatch(self, id: &str) -> String {
        builtin_keyword_rule_swatch_ansi(id, self.ansi, self.dark)
    }

    fn preview_backgrounds(self) -> (u32, u32) {
        if self.dark {
            (
                nyaterm_ui::theme_palette("github-light").terminal_bg,
                self.background,
            )
        } else {
            (
                self.background,
                nyaterm_ui::theme_palette("github-dark").terminal_bg,
            )
        }
    }
}

pub struct KeywordRules<'a> {
    pub palette: ThemePalette,
    pub content_width: f32,
    pub config: &'a KeywordHighlightConfig,
    pub expanded: Option<&'a str>,
    pub terminal: TerminalColors,
    pub line_roles: bool,
}

pub struct RuleFields {
    pub name: AnyElement,
    pub patterns: AnyElement,
    pub dark_text: AnyElement,
    pub dark_background: AnyElement,
    pub light_text: AnyElement,
    pub light_background: AnyElement,
}

impl KeywordRules<'_> {
    pub fn render(
        &self,
        action: Handler,
        mut detail: impl FnMut(&KeywordHighlightRule) -> AnyElement,
    ) -> AnyElement {
        let palette = self.palette;
        let keyword_highlighting_enabled = self.config.enabled;
        let rules = &self.config.rules;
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
                            .child(t!("settings.keywordHighlightBuiltinRules")),
                    )
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(t!("settings.keywordHighlightBuiltinNote")),
                    )
                    .child(self.builtin_group(false, &action))
                    .child(self.builtin_group(true, &action)),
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
                                    .child(t!("settings.keywordHighlightRules")),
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
                                        t!("settings.keywordHighlightImport"),
                                        keyword_highlighting_enabled,
                                        {
                                            let action = action.clone();
                                            move |_, window, cx| {
                                                action(RuleAction::Import, window, cx)
                                            }
                                        },
                                    ))
                                    .child(keyword_highlight_action_button(
                                        palette,
                                        "settings-keyword-highlights-add",
                                        "icons/conn/add.svg",
                                        t!("common.add"),
                                        keyword_highlighting_enabled,
                                        {
                                            let action = action.clone();
                                            move |_, window, cx| action(RuleAction::Add, window, cx)
                                        },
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
                                .child(t!("settings.keywordHighlightNoRules")),
                        ),
                )
            })
            .children(
                rules
                    .iter()
                    .map(|rule| self.row(rule, &action, &mut detail)),
            )
            .into_any_element()
    }

    fn row(
        &self,
        rule: &KeywordHighlightRule,
        action: &Handler,
        detail: &mut dyn FnMut(&KeywordHighlightRule) -> AnyElement,
    ) -> AnyElement {
        let palette = self.palette;
        let keyword_highlighting_enabled = self.config.enabled;
        let is_open = self.expanded == Some(rule.id.as_str());
        let pattern_count = rule
            .patterns
            .iter()
            .filter(|p| !p.trim().is_empty())
            .count();
        let swatch = if self.terminal.dark {
            rule.color_dark.as_str()
        } else {
            rule.color_light.as_str()
        };
        let color = parse_keyword_swatch(swatch).unwrap_or(0x79c0ff);
        let rule_id = SharedString::from(rule.id.clone());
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
                            .on_click({
                                let rule_id = rule_id.clone();
                                let action = action.clone();
                                move |_, window, cx| {
                                    action(RuleAction::Expand(rule_id.to_string()), window, cx)
                                }
                            })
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
                                t!("settings.keywordHighlightNewRule").to_string()
                            } else {
                                rule.name.clone()
                            }),
                    )
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(t!(
                                "settings.keywordHighlightPatternCount",
                                count = pattern_count
                            )),
                    )
                    .child(settings_switch_with_enabled(
                        palette,
                        format!("settings-keyword-rule-enabled-{}", rule.id),
                        rule.enabled,
                        keyword_highlighting_enabled,
                        {
                            let rule_id = rule_id.clone();
                            let action = action.clone();
                            move |_, window, cx| {
                                cx.stop_propagation();
                                action(RuleAction::Toggle(rule_id.to_string()), window, cx);
                            }
                        },
                    ))
                    .child(keyword_highlight_icon_button(
                        palette,
                        format!("settings-keyword-rule-delete-{}", rule.id),
                        "icons/fe/delete.svg",
                        t!("common.delete"),
                        keyword_highlighting_enabled,
                        {
                            let rule_id = rule_id.clone();
                            let action = action.clone();
                            move |_, window, cx| {
                                cx.stop_propagation();
                                action(RuleAction::Remove(rule_id.to_string()), window, cx);
                            }
                        },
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
            .when(is_open, |this| this.child(detail(rule)))
            .into_any_element()
    }

    pub fn detail(
        &self,
        rule: &KeywordHighlightRule,
        fields: RuleFields,
        focus: &FocusHandle,
        key_down: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let palette = self.palette;
        let (preview_bg_light, preview_bg_dark) = self.terminal.preview_backgrounds();
        div()
            .border_t_1()
            .border_color(rgb(palette.border))
            .px_3()
            .py_3()
            .flex()
            .flex_col()
            .gap_3()
            .when(self.config.enabled, |this| {
                this.track_focus(focus).on_key_down(key_down)
            })
            .child(settings_form_row(
                palette,
                t!("settings.keywordHighlightRuleName"),
                None,
                fields.name,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(t!("settings.keywordHighlightRulePatterns")),
                    )
                    .child(fields.patterns),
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
                            .child(t!("settings.keywordHighlightDarkPalette")),
                    )
                    .child(settings_form_row(
                        palette,
                        t!("settings.keywordHighlightTextColor"),
                        None,
                        fields.dark_text,
                    ))
                    .child(settings_form_row(
                        palette,
                        t!("settings.keywordHighlightBackgroundColor"),
                        None,
                        fields.dark_background,
                    ))
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .font_weight(FontWeight(600.))
                            .text_color(rgb(palette.text_muted))
                            .mt_2()
                            .child(t!("settings.keywordHighlightLightPalette")),
                    )
                    .child(settings_form_row(
                        palette,
                        t!("settings.keywordHighlightTextColor"),
                        None,
                        fields.light_text,
                    ))
                    .child(settings_form_row(
                        palette,
                        t!("settings.keywordHighlightBackgroundColor"),
                        None,
                        fields.light_background,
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
            )
            .into_any_element()
    }

    fn builtin_group(&self, specialized: bool, action: &Handler) -> impl IntoElement {
        let palette = self.palette;
        let enabled = self.config.enabled && (!specialized || self.line_roles);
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
                                let swatch = self.terminal.builtin_swatch(id);
                                let checked =
                                    self.config.builtin_rules.get(id).copied().unwrap_or(true);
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
                                                {
                                                    let action = action.clone();
                                                    move |_, window, cx| {
                                                        action(RuleAction::Builtin(id), window, cx)
                                                    }
                                                },
                                            )),
                                    )
                            }),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{KeywordRules, TerminalColors};
    use gpui::{IntoElement, div};
    use nyaterm_core::{KeywordHighlightConfig, KeywordHighlightRule};
    use std::rc::Rc;

    #[test]
    fn keyword_preview_uses_the_active_terminal_background_for_only_its_own_theme() {
        for dark in [true, false] {
            let colors = TerminalColors {
                ansi: [0; 16],
                dark,
                background: 0x123456,
            };
            let (light_bg, dark_bg) = colors.preview_backgrounds();
            if dark {
                assert_eq!(dark_bg, colors.background);
                assert_eq!(
                    light_bg,
                    nyaterm_ui::theme_palette("github-light").terminal_bg
                );
            } else {
                assert_eq!(light_bg, colors.background);
                assert_eq!(
                    dark_bg,
                    nyaterm_ui::theme_palette("github-dark").terminal_bg
                );
            }
        }
    }

    #[test]
    fn keyword_rows_build_fields_only_for_the_expanded_rule() {
        let palette = nyaterm_ui::theme_palette("github-dark");
        let config = KeywordHighlightConfig {
            enabled: true,
            rules: ["a", "a.b", "b"]
                .map(|id| KeywordHighlightRule {
                    id: id.into(),
                    ..Default::default()
                })
                .into(),
            ..Default::default()
        };
        for expanded in [None, Some("a.b"), Some("removed")] {
            let rules = KeywordRules {
                palette,
                content_width: 520.,
                config: &config,
                expanded,
                terminal: TerminalColors {
                    ansi: palette.terminal_ansi,
                    dark: true,
                    background: palette.terminal_bg,
                },
                line_roles: true,
            };
            let mut built = Vec::new();
            let _ = rules.render(Rc::new(|_, _, _| {}), |rule| {
                built.push(rule.id.clone());
                div().into_any_element()
            });
            if expanded == Some("a.b") {
                assert_eq!(built, ["a.b"]);
            } else {
                assert!(built.is_empty());
            }
        }
    }
}
