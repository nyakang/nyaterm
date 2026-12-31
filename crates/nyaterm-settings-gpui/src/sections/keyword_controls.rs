use gpui::{
    AnyElement, App, ClickEvent, IntoElement, SharedString, Window, div, prelude::*, px, rgb,
};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaSwitch, ThemePalette};
pub fn parse_keyword_swatch(value: &str) -> Option<u32> {
    let hex = value.trim().strip_prefix('#').unwrap_or(value.trim());
    if hex.len() != 6 {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}
pub fn keyword_highlight_static_input(
    metrics: nyaterm_ui::sizing::UiMetrics,
    palette: ThemePalette,
    value: &str,
    multi_line: bool,
    code_font: bool,
    min_width: f32,
) -> AnyElement {
    div()
        .when(min_width > 0., |this| this.min_w(px(min_width)))
        .when_else(
            multi_line,
            |this| this.h(px(88.)).py_2().items_start(),
            |this| this.h(px(metrics.form_control_height())).items_center(),
        )
        .px_2()
        .rounded_sm()
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.input_surface()))
        .flex()
        .text_xs()
        .text_color(rgb(palette.text_muted))
        .when(code_font, |this| {
            this.font_family(nyaterm_ui::presentation::gpui_code_font_family())
        })
        .child(if value.is_empty() { " " } else { value }.to_string())
        .into_any_element()
}

pub fn keyword_highlight_action_button(
    _palette: ThemePalette,
    id: impl Into<String>,
    icon_path: &'static str,
    label: impl Into<SharedString>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    nyaterm_ui::NyaButton::new(id.into(), label)
        .form_control()
        .icon(icon_path)
        .disabled(!enabled)
        .on_click(on_click)
}

pub fn keyword_highlight_icon_button(
    palette: ThemePalette,
    id: impl Into<String>,
    icon_path: &'static str,
    tooltip: impl Into<SharedString>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    nyaterm_ui::NyaIconButton::new(id.into(), icon_path)
        .form_control()
        .color(rgb(palette.danger))
        .tooltip(tooltip)
        .disabled(!enabled)
        .on_click(on_click)
}

pub fn keyword_highlight_rule_switch(
    _palette: ThemePalette,
    id: impl Into<String>,
    checked: bool,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    NyaSwitch::new(id.into())
        .checked(checked)
        .disabled(!enabled)
        .on_click(move |_, window, cx| {
            if enabled {
                on_click(&ClickEvent::default(), window, cx);
            }
        })
}

/// One column of the combined preview: a caption over the painted panel.
pub fn keyword_highlight_preview_cell(
    palette: ThemePalette,
    caption: impl Into<SharedString>,
    panel: AnyElement,
) -> impl IntoElement {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(palette.text_muted))
                .child(caption.into()),
        )
        .child(panel)
}

/// One theme of the combined preview.
///
/// Painted like the rule editor's preview: the sample text in the rule's
/// colour over the rule's background, or over that theme's terminal background
/// when the rule does not set one.
pub fn keyword_highlight_preview_panel(
    palette: ThemePalette,
    rule: &nyaterm_core::KeywordHighlightRule,
    is_dark: bool,
    terminal_background: u32,
) -> AnyElement {
    let (text_value, background_value, fallback_text) = if is_dark {
        (&rule.color_dark, &rule.bg_color_dark, 0x79c0ff)
    } else {
        (&rule.color_light, &rule.bg_color_light, 0x0969da)
    };
    let text = parse_keyword_swatch(text_value).unwrap_or(fallback_text);
    let background = parse_keyword_swatch(background_value).unwrap_or(terminal_background);
    div()
        .w_full()
        .min_w_0()
        .min_h(px(52.))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .rounded_md()
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(background))
        .text_color(rgb(text))
        .font_family(nyaterm_ui::presentation::gpui_code_font_family())
        .px_2()
        .py_1()
        .text_xs()
        .text_center()
        .child(t!("settings.keywordHighlightPreviewSample"))
        .into_any_element()
}
