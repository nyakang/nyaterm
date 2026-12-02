//! Concrete layout boundaries shared by settings pages.
use crate::ThemePalette;
use gpui::{FontWeight, SharedString, div, prelude::*, px, rgb, rgba};
use std::borrow::Cow;

pub const SETTINGS_LABEL_WIDTH_PX: f32 = 280.;
pub const SETTINGS_CONTROL_WIDTH_PX: f32 = 260.;
pub const SETTINGS_COLUMN_GAP_PX: f32 = 16.;
pub const SETTINGS_GROUP_GAP_PX: f32 = 24.;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum SettingsSectionStyle {
    #[default]
    Plain,
    Contained,
}

#[inline(never)]
pub fn settings_form_row_body(
    palette: ThemePalette,
    label: SharedString,
    desc: Option<SharedString>,
    control: gpui::AnyElement,
    control_width: f32,
) -> gpui::Div {
    div()
        .flex()
        .flex_wrap()
        .min_w_0()
        .min_h(px(if desc.is_some() { 56. } else { 44. }))
        .py_1p5()
        .items_center()
        .gap_x(px(SETTINGS_COLUMN_GAP_PX))
        .gap_y_2()
        .child(
            div()
                .min_w_0()
                .w(px(SETTINGS_LABEL_WIDTH_PX))
                .max_w_full()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(rgb(palette.text))
                        .child(label),
                )
                .when_some(desc, |this, desc| {
                    this.child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(palette.text_muted))
                            .child(desc),
                    )
                }),
        )
        .child(
            div()
                .w(px(control_width))
                .flex_shrink_0()
                .min_w_0()
                .max_w_full()
                .flex()
                .items_center()
                .justify_start()
                .gap_2()
                .child(control),
        )
}

#[inline(never)]
pub fn settings_form_section_with_action_body(
    palette: ThemePalette,
    title: Option<Cow<'static, str>>,
    desc: Option<Cow<'static, str>>,
    header_action: Option<gpui::AnyElement>,
    content: gpui::AnyElement,
) -> gpui::Div {
    settings_section_body(
        palette,
        title.map(|title| div().child(title).into_any_element()),
        desc.map(SharedString::from),
        header_action,
        content,
        SettingsSectionStyle::Plain,
    )
}

/// A section owns the heading and spacing; only complex editors need a surface.
#[inline(never)]
pub fn settings_section_body(
    palette: ThemePalette,
    title: Option<gpui::AnyElement>,
    desc: Option<SharedString>,
    header_action: Option<gpui::AnyElement>,
    content: gpui::AnyElement,
    style: SettingsSectionStyle,
) -> gpui::Div {
    let has_header = title.is_some() || desc.is_some() || header_action.is_some();
    let contained = style == SettingsSectionStyle::Contained;
    div()
        .min_w_0()
        .flex_none()
        .flex()
        .flex_col()
        .gap_3()
        .when(contained, |this| {
            this.rounded(px(6.))
                .border_1()
                .border_color(rgba((palette.border << 8) | 0x80))
                .p_3()
        })
        .when(has_header, |this| {
            this.child(
                div()
                    .min_w_0()
                    .pb_3()
                    .border_b_1()
                    .border_color(rgba((palette.border << 8) | 0x66))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .min_w(px(200.))
                            .max_w_full()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .when_some(title, |this, title| {
                                this.child(
                                    div()
                                        .text_size(px(14.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(palette.text))
                                        .child(title),
                                )
                            })
                            .when_some(desc, |this, desc| {
                                this.child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(rgb(palette.text_muted))
                                        .child(desc),
                                )
                            }),
                    )
                    .when_some(header_action, |this, action| {
                        this.child(div().max_w_full().flex().items_center().child(action))
                    }),
            )
        })
        .child(div().min_w_0().child(content))
}

#[inline(never)]
pub fn ai_card_body(
    palette: ThemePalette,
    title: gpui::AnyElement,
    action: gpui::AnyElement,
    content: gpui::AnyElement,
) -> gpui::Div {
    settings_section_body(
        palette,
        Some(title),
        None,
        Some(action),
        content,
        SettingsSectionStyle::Contained,
    )
}

#[inline(never)]
pub fn ai_field_body(
    palette: ThemePalette,
    label: SharedString,
    desc: Option<SharedString>,
    control: gpui::AnyElement,
) -> gpui::Div {
    div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::NORMAL)
                        .child(label),
                )
                .when_some(desc, |body, desc| {
                    body.child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(palette.text_muted))
                            .child(desc),
                    )
                }),
        )
        .child(div().w_full().min_w_0().child(control))
}

#[inline(never)]
pub fn appearance_form_section_with_action_body(
    palette: ThemePalette,
    title: SharedString,
    desc: Option<SharedString>,
    action: gpui::AnyElement,
    content: gpui::AnyElement,
) -> gpui::Div {
    settings_section_body(
        palette,
        Some(div().child(title).into_any_element()),
        desc,
        Some(action),
        content,
        SettingsSectionStyle::Plain,
    )
}

#[inline(never)]
pub fn appearance_settings_field_body(
    palette: ThemePalette,
    label: SharedString,
    desc: Option<SharedString>,
    control: gpui::AnyElement,
) -> gpui::Div {
    settings_form_row_body(palette, label, desc, control, SETTINGS_CONTROL_WIDTH_PX)
}

#[inline(never)]
pub fn terminal_action_matcher_row_body(
    palette: ThemePalette,
    label: SharedString,
    example: SharedString,
    description: SharedString,
    control: gpui::AnyElement,
) -> gpui::Div {
    div()
        .rounded_md()
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.input))
        .px_3()
        .py_2()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .min_w_0()
                .flex_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(rgb(palette.text))
                                .child(label),
                        )
                        .child(
                            div()
                                .px_2()
                                .py(px(1.))
                                .rounded_sm()
                                .bg(rgb(palette.surface_elevated))
                                .font_family(crate::presentation::gpui_code_font_family())
                                .text_size(px(10.))
                                .text_color(rgb(palette.text_muted))
                                .child(example),
                        ),
                )
                .child(
                    div()
                        .mt_1()
                        .text_size(px(11.))
                        .text_color(rgb(palette.text_muted))
                        .child(description),
                ),
        )
        .child(control)
}

#[cfg(test)]
mod tests;
