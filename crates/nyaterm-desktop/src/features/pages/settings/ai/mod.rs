mod agents;
mod general;
mod mcp_activity;
mod mcp_setup;
mod mcp_tasks;
mod models;
pub(super) mod rules;
mod section;

use crate::theme::ThemePalette;
use gpui::{IntoElement, SharedString, div, prelude::*, px, rgb};

fn ai_card(
    palette: ThemePalette,
    title: impl IntoElement,
    action: impl IntoElement,
    content: impl IntoElement,
) -> gpui::Div {
    nyaterm_ui::presentation::forms::ai_card_body(
        palette,
        title.into_any_element(),
        action.into_any_element(),
        content.into_any_element(),
    )
}

fn ai_section(
    palette: ThemePalette,
    title: impl IntoElement,
    action: impl IntoElement,
    content: impl IntoElement,
) -> gpui::Div {
    nyaterm_ui::presentation::forms::settings_section_body(
        palette,
        Some(title.into_any_element()),
        None,
        Some(action.into_any_element()),
        content.into_any_element(),
        nyaterm_ui::presentation::forms::SettingsSectionStyle::Plain,
    )
}

fn ai_provider_row(
    palette: ThemePalette,
    label: impl Into<SharedString>,
    control: impl IntoElement,
) -> gpui::Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_3()
        .py_2()
        .border_b_1()
        .border_color(rgb(palette.border))
        .child(
            div()
                .w(px(145.))
                .max_w_full()
                .min_w_0()
                .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                .text_color(rgb(palette.text))
                .child(label.into()),
        )
        .child(div().min_w(px(170.)).max_w_full().flex_1().child(control))
}

fn ai_field(
    palette: ThemePalette,
    label: impl Into<SharedString>,
    desc: Option<SharedString>,
    control: impl IntoElement,
) -> gpui::Div {
    nyaterm_ui::presentation::forms::ai_field_body(
        palette,
        label.into(),
        desc,
        control.into_any_element(),
    )
}
