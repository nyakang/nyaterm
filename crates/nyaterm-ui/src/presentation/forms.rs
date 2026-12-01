//! Concrete layout boundaries shared by settings pages.
use crate::{NYA_FORM_CONTROL_HEIGHT_PX, ThemePalette};
use gpui::{FontWeight, SharedString, div, prelude::*, px, rgb, rgba};
use std::borrow::Cow;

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
        .min_h(px(NYA_FORM_CONTROL_HEIGHT_PX))
        .items_center()
        .justify_between()
        .gap_4()
        .child(
            div()
                .min_w_0()
                .min_w(px(200.))
                .flex_1()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight(500.))
                        .text_color(rgb(palette.text))
                        .child(label),
                )
                .when_some(desc, |this, desc| {
                    this.child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(palette.text_dimmed))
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
                .justify_end()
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
    let has_header = title.is_some() || desc.is_some() || header_action.is_some();
    div()
        .flex_none()
        .rounded_lg()
        .border_1()
        .border_color(rgba((palette.border << 8) | 0xb3))
        .bg(rgba((palette.surface << 8) | 0x99))
        .overflow_hidden()
        .when(has_header, |this| {
            this.child(
                div()
                    .px_4()
                    .py_4()
                    .border_b_1()
                    .border_color(rgba((palette.surface_elevated << 8) | 0x99))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .when_some(title, |this, title| {
                                this.child(
                                    div()
                                        .text_size(px(14.))
                                        .font_weight(FontWeight(600.))
                                        .text_color(rgb(palette.text))
                                        .child(title),
                                )
                            })
                            .when_some(desc, |this, desc| {
                                this.child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(rgb(palette.text_dimmed))
                                        .child(desc),
                                )
                            }),
                    )
                    .when_some(header_action, |this, action| {
                        this.child(div().flex_none().flex().items_center().child(action))
                    }),
            )
        })
        .child(div().px_4().py_4().flex().flex_col().gap_4().child(content))
}

#[inline(never)]
pub fn ai_card_body(
    palette: ThemePalette,
    title: gpui::AnyElement,
    action: gpui::AnyElement,
    content: gpui::AnyElement,
) -> gpui::Div {
    div()
        .min_w_0()
        .rounded_xl()
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.surface))
        .overflow_hidden()
        .child(
            div()
                .px_5()
                .py_4()
                .border_b_1()
                .border_color(rgb(palette.border))
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(action),
        )
        .child(div().px_5().py_5().min_w_0().child(content))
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
                        .font_weight(FontWeight::MEDIUM)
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
    div()
        .rounded_lg()
        .border_1()
        .border_color(rgba((palette.border << 8) | 0xb3))
        .bg(rgba((palette.surface << 8) | 0x99))
        .overflow_hidden()
        .child(
            div()
                .px_4()
                .py_4()
                .border_b_1()
                .border_color(rgba((palette.surface_elevated << 8) | 0x99))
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
                                .text_size(px(14.))
                                .font_weight(FontWeight(600.))
                                .text_color(rgb(palette.text))
                                .child(title),
                        )
                        .when_some(desc, |this, desc| {
                            this.child(
                                div()
                                    .mt_1()
                                    .text_size(px(12.))
                                    .text_color(rgb(palette.text_dimmed))
                                    .child(desc),
                            )
                        }),
                )
                .child(action),
        )
        .child(div().px_4().py_4().child(content))
}

#[inline(never)]
pub fn appearance_settings_field_body(
    palette: ThemePalette,
    label: SharedString,
    desc: Option<SharedString>,
    control: gpui::AnyElement,
) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight(500.))
                .text_color(rgb(palette.text))
                .child(label),
        )
        .when_some(desc, |this, desc| {
            this.child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(palette.text_dimmed))
                    .child(desc),
            )
        })
        .child(div().w_full().max_w(px(576.)).child(control))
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
                                .font_weight(FontWeight(500.))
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
                        .text_color(rgb(palette.text_dimmed))
                        .child(description),
                ),
        )
        .child(control)
}

#[cfg(test)]
mod tests;
