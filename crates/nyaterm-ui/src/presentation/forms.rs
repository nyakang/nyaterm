//! Layout primitives for editor fields, validation messages and preferences.
use crate::typography::{UI_BODY_REMS, UI_CAPTION_REMS, UI_COMPACT_REMS, UI_WEIGHT_HEADING};
use crate::{NyaTooltip, ThemePalette};
use gpui::{FontWeight, Role, SharedString, div, prelude::*, px, rgb, rgba, svg};
use std::borrow::Cow;

use crate::visual::{StatusTone, radius, space};

pub fn field(palette: ThemePalette, label: SharedString, control: impl IntoElement) -> gpui::Div {
    div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(space::LABEL))
        .child(
            div()
                .text_size(UI_CAPTION_REMS)
                .font_weight(crate::typography::UI_WEIGHT_ACTIVE)
                .text_color(rgb(palette.text))
                .child(label),
        )
        .child(control)
}

pub fn section(palette: ThemePalette) -> gpui::Div {
    div()
        .w_full()
        .min_w_0()
        .rounded(radius::CARD)
        .border_1()
        .border_color(rgba(palette.card_border_rgba()))
        .bg(rgb(palette.surface))
        .p(px(space::GROUP))
        .flex()
        .flex_col()
        .gap(px(space::ACTION))
}

pub fn validation_message(palette: ThemePalette, error: impl Into<SharedString>) -> gpui::Div {
    let (background, _, _) =
        palette.tinted_surface(palette.danger, if palette.is_dark() { 0.14 } else { 0.08 });
    let foreground = palette.status_on(StatusTone::Danger, background);
    div()
        .min_w_0()
        .flex_none()
        .rounded(radius::CONTROL)
        .bg(rgb(background))
        .px(px(space::GROUP))
        .py(px(space::ACTION))
        .text_size(UI_CAPTION_REMS)
        .line_height(crate::typography::UI_CAPTION_LINE)
        .text_color(rgb(foreground))
        .child(error.into())
}

pub const SETTINGS_LABEL_WIDTH_PX: f32 = 280.;
pub const SETTINGS_CONTROL_WIDTH_PX: f32 = 260.;
pub const SETTINGS_COLUMN_GAP_PX: f32 = 16.;
pub const SETTINGS_GROUP_GAP_PX: f32 = 24.;
/// Preference surface padding plus its one-pixel border, on each side.
pub const SETTINGS_PREFERENCE_GROUP_INSET_PX: f32 = 17.;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum SettingsSectionStyle {
    #[default]
    Plain,
    Contained,
    Grouped,
}

/// Keep reference material available to screen readers as well as on hover.
pub fn caption_with_help(
    palette: ThemePalette,
    id: &'static str,
    caption: impl Into<SharedString>,
    help: impl Into<SharedString>,
) -> gpui::Stateful<gpui::Div> {
    let caption = caption.into();
    let help = help.into();
    div()
        .id(id)
        .role(Role::Label)
        .aria_label(caption.clone())
        .aria_description(help.clone())
        .min_w_0()
        .flex()
        .items_center()
        .gap_1()
        .child(div().min_w_0().child(caption))
        .child(
            svg()
                .flex_none()
                .size(px(13.))
                .path("icons/menu/info.svg")
                .text_color(rgb(palette.text_dimmed)),
        )
        .tooltip(move |window, cx| NyaTooltip::new(help.clone()).build(window, cx))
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
        .w_full()
        .min_h(px(if desc.is_some() { 56. } else { 44. }))
        .py_1p5()
        .items_center()
        .gap_x(px(SETTINGS_COLUMN_GAP_PX))
        .gap_y_2()
        .child(
            div()
                .min_w_0()
                .w(px(SETTINGS_LABEL_WIDTH_PX))
                .flex_grow(1.)
                .max_w_full()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .debug_selector(|| "settings-form-label".into())
                        .line_height(gpui::relative(1.5))
                        .text_size(UI_BODY_REMS)
                        .font_weight(FontWeight::NORMAL)
                        .text_color(rgb(palette.text))
                        .child(label),
                )
                .when_some(desc, |this, desc| {
                    this.child(
                        div()
                            .text_size(UI_CAPTION_REMS)
                            .line_height(crate::typography::UI_CAPTION_LINE)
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
                .justify_end()
                .gap_2()
                .child(control),
        )
}

/// A preference row uses the measured inner width of its group, so wrapping
/// does not depend on the application window when settings occupy a split pane.
#[inline(never)]
pub fn settings_preference_row_body(
    palette: ThemePalette,
    available_width: f32,
    label: SharedString,
    desc: Option<SharedString>,
    control: gpui::AnyElement,
    control_width: f32,
) -> gpui::Div {
    let stacked = available_width
        < 180.
            + 24.
            + if control_width > 0. {
                control_width
            } else {
                32.
            };
    div()
        .min_w_0()
        .w_full()
        .min_h(px(if desc.is_some() { 60. } else { 48. }))
        .py(px(8.))
        .flex()
        .gap_x(px(24.))
        .gap_y(px(8.))
        .when(stacked, |row| row.flex_col().items_start())
        .when(!stacked, |row| row.items_center())
        .child(
            div()
                .min_w_0()
                .when(stacked, |words| words.w_full())
                .when(!stacked, |words| words.flex_1())
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(UI_BODY_REMS)
                        .text_color(rgb(palette.text))
                        .child(label),
                )
                .when_some(desc, |words, desc| {
                    words.child(
                        div()
                            .text_size(UI_CAPTION_REMS)
                            .line_height(crate::typography::UI_CAPTION_LINE)
                            .text_color(rgb(palette.text_muted))
                            .child(desc),
                    )
                }),
        )
        .child(
            div()
                .when(control_width > 0., |slot| slot.w(px(control_width)))
                .max_w_full()
                .min_w_0()
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .when(!stacked, |slot| slot.justify_end())
                .child(control),
        )
}

/// Rows own their content; the collection owns separators, including conditional
/// rows. Keeping this outside individual rows avoids doubled first/last borders.
#[derive(gpui::IntoElement)]
pub struct SettingsPreferenceRows {
    palette: ThemePalette,
    children: Vec<gpui::AnyElement>,
}

pub fn settings_preference_rows(palette: ThemePalette) -> SettingsPreferenceRows {
    SettingsPreferenceRows {
        palette,
        children: Vec::new(),
    }
}

impl gpui::ParentElement for SettingsPreferenceRows {
    fn extend(&mut self, elements: impl IntoIterator<Item = gpui::AnyElement>) {
        self.children.extend(elements);
    }
}

impl gpui::RenderOnce for SettingsPreferenceRows {
    fn render(self, _: &mut gpui::Window, _: &mut gpui::App) -> impl IntoElement {
        div()
            .min_w_0()
            .flex()
            .flex_col()
            .children(self.children.into_iter().enumerate().map(|(index, child)| {
                div()
                    .min_w_0()
                    .when(index > 0, |row| {
                        row.border_t_1()
                            .border_color(rgba(self.palette.divider_border_rgba()))
                    })
                    .child(child)
            }))
    }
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
        SettingsSectionStyle::Grouped,
    )
}

/// Headers remain outside preference groups; complex editors may contain both.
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
    let grouped = style == SettingsSectionStyle::Grouped;
    div()
        .min_w_0()
        .flex_none()
        .flex()
        .flex_col()
        .gap_3()
        .when(contained, |this| {
            this.rounded(radius::CARD)
                .border_1()
                .border_color(rgba(palette.card_border_rgba()))
                .p_3()
        })
        .when(has_header, |this| {
            this.child(
                div()
                    .min_w_0()
                    .when(contained, |header| {
                        header
                            .pb_3()
                            .border_b_1()
                            .border_color(rgba(palette.divider_border_rgba()))
                    })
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
                                        .text_size(UI_BODY_REMS)
                                        .font_weight(UI_WEIGHT_HEADING)
                                        .text_color(rgb(palette.text))
                                        .child(title),
                                )
                            })
                            .when_some(desc, |this, desc| {
                                this.child(
                                    div()
                                        .text_size(UI_CAPTION_REMS)
                                        .line_height(crate::typography::UI_CAPTION_LINE)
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
        .child(
            div()
                .min_w_0()
                .when(grouped, |body| {
                    body.rounded(radius::CARD)
                        .border_1()
                        .border_color(rgba(palette.card_border_rgba()))
                        .bg(rgb(palette.surface))
                        .px(px(SETTINGS_PREFERENCE_GROUP_INSET_PX - 1.))
                        .py(px(8.))
                })
                .child(content),
        )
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
        SettingsSectionStyle::Grouped,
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
                        .text_size(UI_BODY_REMS)
                        .font_weight(FontWeight::NORMAL)
                        .child(label),
                )
                .when_some(desc, |body, desc| {
                    body.child(
                        div()
                            .text_size(UI_CAPTION_REMS)
                            .line_height(crate::typography::UI_CAPTION_LINE)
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
        .border_t_1()
        .border_color(rgba(palette.divider_border_rgba()))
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
                                .text_size(UI_COMPACT_REMS)
                                .font_weight(FontWeight::NORMAL)
                                .text_color(rgb(palette.text))
                                .child(label),
                        )
                        .child(
                            div()
                                .px_2()
                                .py(px(1.))
                                .rounded(radius::SMALL)
                                .bg(rgb(palette.surface_elevated))
                                .font_family(crate::presentation::gpui_code_font_family())
                                .text_size(UI_CAPTION_REMS)
                                .text_color(rgb(palette.text_muted))
                                .child(example),
                        ),
                )
                .child(
                    div()
                        .mt_1()
                        .text_size(UI_CAPTION_REMS)
                        .line_height(crate::typography::UI_CAPTION_LINE)
                        .text_color(rgb(palette.text_muted))
                        .child(description),
                ),
        )
        .child(control)
}

#[cfg(test)]
mod tests;
