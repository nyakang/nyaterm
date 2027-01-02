use crate::components::{quick_command_color, quick_command_icon_mark};
use gpui::{
    AnyElement, App, ClickEvent, FontWeight, KeyDownEvent, Rgba, SharedString, Window, div,
    prelude::*, px, rgb, rgba, svg,
};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaScrollable, NyaSwitch, ThemePalette};

pub fn quick_command_category_choice_fill(
    palette: nyaterm_ui::ThemePalette,
    selected: bool,
    hovered: bool,
) -> Rgba {
    if selected {
        rgba(if hovered {
            palette.selection_hover_rgba()
        } else {
            palette.selection_bg_rgba()
        })
    } else if hovered {
        rgb(palette.hover)
    } else {
        rgb(palette.surface)
    }
}

pub fn quick_command_category_choice(
    palette: nyaterm_ui::ThemePalette,
    id: String,
    label: String,
    selected: bool,
    highlighted: bool,
    create: bool,
) -> gpui::Stateful<gpui::Div> {
    let selector = id.clone();
    div()
        .id(SharedString::from(id))
        .debug_selector(move || selector.clone())
        .min_h(gpui::rems(2.25))
        .flex_none()
        .w_full()
        .px_3()
        .bg(quick_command_category_choice_fill(
            palette,
            selected,
            highlighted,
        ))
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
        .text_color(if selected || create {
            rgb(palette.link)
        } else {
            rgb(palette.text)
        })
        .hover(move |style| style.bg(quick_command_category_choice_fill(palette, selected, true)))
        .child(div().min_w_0().text_ellipsis().child(label))
        .when(highlighted, |this| {
            this.child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child("Enter ↵"),
            )
        })
        .when(selected, |this| {
            this.child(
                svg()
                    .size(px(14.))
                    .text_color(rgb(palette.link))
                    .path("icons/check.svg"),
            )
        })
}

pub fn quick_command_color_swatch(
    palette: nyaterm_ui::ThemePalette,
    color_tag: Option<&'static str>,
    selected: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let id = format!(
        "quick-command-color-swatch-{}",
        color_tag.unwrap_or("default")
    );
    div()
        .id(SharedString::from(id))
        .size(px(24.))
        .flex_none()
        .rounded_full()
        .border_2()
        .border_color(if selected {
            rgba((palette.text << 8) | 0xff)
        } else {
            rgba(0x00000000)
        })
        .bg(quick_command_color(palette, color_tag))
        .cursor_pointer()
        .on_click(on_click)
        .hover(|style| style.border_color(rgb(palette.link)))
}

pub fn quick_command_icon_option(
    palette: nyaterm_ui::ThemePalette,
    icon_tag: &'static str,
    color_tag: Option<&str>,
    selected: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(SharedString::from(format!(
            "quick-command-icon-option-{icon_tag}"
        )))
        .size(px(24.))
        .rounded_sm()
        .border_1()
        .border_color(if selected {
            rgb(palette.text)
        } else {
            rgb(palette.border)
        })
        .bg(if selected {
            rgb(palette.hover)
        } else {
            rgb(palette.input)
        })
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .on_click(on_click)
        .hover(|style| style.border_color(rgb(palette.link)))
        .child(quick_command_icon_mark(
            palette,
            Some(icon_tag),
            color_tag,
            16.,
        ))
}

pub struct QuickCommandEditorProps {
    pub focus: gpui::FocusHandle,
    pub icon_tag: Option<String>,
    pub color_tag: Option<String>,
    pub pinned: bool,
    pub execution_mode: String,
    pub palette: ThemePalette,
    pub native_window: bool,
    pub title: std::borrow::Cow<'static, str>,
    pub general_error: Option<String>,
    pub segmented_interval_error: Option<String>,
    pub wide_fields: bool,
    pub dialog_bg: Rgba,
    pub can_save: bool,
    pub label_input: AnyElement,
    pub category_picker: AnyElement,
    pub description_input: AnyElement,
    pub shortcut_input: AnyElement,
    pub color_swatches: AnyElement,
    pub icon_picker: AnyElement,
    pub execution_mode_select: AnyElement,
    pub segmented_mode_select: AnyElement,
    pub segmented_interval_input: AnyElement,
    pub command_input: AnyElement,
}

pub fn editor_surface(
    props: QuickCommandEditorProps,
    on_key: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static,
    toggle_quick_command_editor_pinned: impl Fn(&bool, &mut Window, &mut App) + 'static,
    close_quick_command_editor: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    save_quick_command_editor: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let QuickCommandEditorProps {
        focus,
        palette,
        native_window,
        title,
        general_error,
        segmented_interval_error,
        wide_fields,
        dialog_bg,
        can_save,
        label_input,
        category_picker,
        description_input,
        shortcut_input,
        color_swatches,
        icon_picker,
        execution_mode_select,
        segmented_mode_select,
        segmented_interval_input,
        command_input,
        ..
    } = props;
    let category_label_text = t!("quickCommands.category");
    let color_tag_label = t!("quickCommands.colorTag");
    let pin_label = t!("quickCommands.pin");
    let execution_mode_label = t!("quickCommands.executionMode");
    let execute_hint = t!("quickCommands.executeHint");
    let append_hint = t!("quickCommands.appendHint");
    let cancel_label = t!("common.cancel");
    let save_label = t!("common.save");
    div()
            .id(SharedString::from("quick-command-editor-overlay"))
            .when(!native_window, |this| {
                this.absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .bg(rgba(0x00000080))
                    .p_4()
            })
            .when(native_window, |this| this.size_full().bg(rgb(palette.bg)))
            .flex()
            .flex_col()
            .items_center()
            .when(!native_window, |this| this.justify_center())
            .when(native_window, |this| this.justify_start())
            .overflow_hidden()
            .track_focus(&focus)
            // No blanket focus grab: it kept the surface "focused" for the old
            // label-div fields, and would now steal focus back from whichever
            // box the pointer just landed on, since click follows mouse-down.
            .on_key_down(on_key)
            .child(
                div()
                    .id(SharedString::from("quick-command-editor-dialog"))
                    .w_full()
                    .when(native_window, |this| this.size_full())
                    .when(!native_window, |this| this.max_w(px(560.)).max_h(px(640.)))
                    .when(!native_window, |this| {
                        this.rounded_md()
                            .border_1()
                            .border_color(rgb(palette.border))
                            .shadow_lg()
                    })
                    .bg(dialog_bg)
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .when(!native_window, |this| {
                        this.child(
                            div().flex().items_center().gap_3().px_4().pt_4().child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(palette.text))
                                    .child(title),
                            ),
                        )
                    })
                    .child(
                        div()
                            .id("quick-command-editor-body")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .when_some(general_error, |this, error| {
                                this.child(
                                    div()
                                        .rounded_sm()
                                        .border_1()
                                        .border_color(rgb(palette.danger))
                                        .bg(rgb(0x1f0b0b))
                                        .p_2()
                                        .text_xs()
                                        .text_color(rgb(palette.danger))
                                        .child(error),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .when(wide_fields, |this| this.flex_row())
                                    .when(!wide_fields, |this| this.flex_col())
                                    .gap_3()
                                    .child(div().min_w_0().flex_1().child(label_input))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .child(
                                                div()
                                                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                                    .text_color(rgb(palette.text_muted))
                                                    .child(category_label_text),
                                            )
                                            .child(div().mt_1().child(category_picker)),
                                    ),
                            )
                            .child(description_input)
                            .child(shortcut_input)
                            .child(
                                div()
                                    .rounded_sm()
                                    .border_1()
                                    .border_color(rgb(palette.border))
                                    .bg(rgb(palette.input))
                                    .p_2()
                                    .flex()
                                    .items_start()
                                    .gap_4()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .child(
                                                div().flex().items_center().gap_2().child(
                                                    div()
                                                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                                        .text_color(rgb(palette.text_muted))
                                                        .child(color_tag_label),
                                                ),
                                            )
                                            .child(
                                                div()
                                                    .mt_2()
                                                    .flex()
                                                    .items_center()
                                                    .gap_2()
                                                    .child(color_swatches)
                                                    .when(props.icon_tag.is_some(), |this| {
                                                        this.child(
                                                            div()
                                                                .size(px(24.))
                                                                .rounded_full()
                                                                .border_2()
                                                                .border_color(rgb(palette.text))
                                                                .bg(rgb(palette.input))
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .child(quick_command_icon_mark(
                                                                    palette,
                                                                    props.icon_tag.as_deref(),
                                                                    props.color_tag.as_deref(),
                                                                    16.,
                                                                )),
                                                        )
                                                    })
                                                    .child(icon_picker),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .pl_4()
                                            .border_l_1()
                                            .border_color(rgb(palette.border))
                                            .flex()
                                            .flex_col()
                                            .items_end()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                                    .text_color(rgb(palette.text_muted))
                                                    .child(pin_label),
                                            )
                                            .child(
                                                NyaSwitch::new("quick-command-editor-pinned")
                                                    .checked(props.pinned)
                                                    .on_click(toggle_quick_command_editor_pinned),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .child(
                                        div()
                                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                            .text_color(rgb(palette.text_muted))
                                            .child(execution_mode_label),
                                    )
                                    .child(div().mt_2().child(execution_mode_select))
                                    .when(props.execution_mode == "segmented", |this| {
                                        this.child(
                                            div()
                                                .mt_3()
                                                .flex()
                                                .items_start()
                                                .gap_3()
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .flex_1()
                                                        .child(
                                                            div()
                                                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                                                .text_color(rgb(palette.text_muted))
                                                                .child(t!("serialSend.sendMode")),
                                                        )
                                                        .child(
                                                            div()
                                                                .mt_1()
                                                                .debug_selector(|| {
                                                                    "quick-command-editor-segmented-mode".into()
                                                                })
                                                                .child(segmented_mode_select),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .flex_1()
                                                        .child(
                                                            div()
                                                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                                                .text_color(rgb(palette.text_muted))
                                                                .child(t!("serialSend.interval")),
                                                        )
                                                        .child(
                                                            div()
                                                                .mt_1()
                                                                .debug_selector(|| {
                                                                    "quick-command.props.segmented-interval".into()
                                                                })
                                                                .child(segmented_interval_input),
                                                        )
                                                        .when_some(
                                                            segmented_interval_error,
                                                            |this, error| {
                                                                this.child(
                                                                    div()
                                                                        .mt_1()
                                                                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                                                        .text_color(rgb(
                                                                            palette.danger,
                                                                        ))
                                                                        .child(error),
                                                                )
                                                            },
                                                        ),
                                                ),
                                        )
                                    })
                                    .child(
                                        div()
                                            .mt_1()
                                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                            .text_color(rgb(palette.text_muted))
                                            .child(if props.execution_mode == "segmented" {
                                                t!("quickCommands.segmentedSendHint")
                                            } else if props.execution_mode == "append" {
                                                append_hint
                                            } else {
                                                execute_hint
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .min_h(px(196.))
                                    .flex()
                                    .flex_col()
                                    .child(command_input),
                            ),
                    )
                    .child(
                        div()
                            .h(px(64.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap_3()
                            .px_4()
                            .py_3()
                            .border_t_1()
                            .border_color(rgb(palette.border))
                            .bg(rgb(palette.section_header))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .child(
                                        div().w(px(70.)).child(
                                            NyaButton::new(
                                                "quick-command-editor-cancel",
                                                cancel_label,
                                            )
                                            .variant(NyaButtonVariant::Secondary)
                                            .full_width()
                                            .on_click(close_quick_command_editor),
                                        ),
                                    )
                                    .child(
                                        div().w(px(70.)).child(
                                            NyaButton::new(
                                                "quick-command-editor-save",
                                                save_label,
                                            )
                                            .variant(NyaButtonVariant::Primary)
                                            .full_width()
                                            .disabled(!can_save)
                                            .on_click(save_quick_command_editor),
                                        ),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
}

pub fn category_name_dialog(
    palette: ThemePalette,
    input: AnyElement,
    hint: Option<String>,
    error: Option<String>,
) -> AnyElement {
    div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_2()
        .child(input)
        .when_some(hint, |this, hint| {
            this.child(
                div()
                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                    .text_color(rgb(palette.text_dimmed))
                    .child(hint),
            )
        })
        .when_some(error, |this, error| {
            this.child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.danger))
                    .child(error),
            )
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use gpui::{rgb, rgba};

    use super::quick_command_category_choice_fill;
    use nyaterm_ui::theme_palette;

    #[test]
    fn category_choice_fill_uses_theme_tokens_for_each_state() {
        for id in ["github-dark", "github-light"] {
            let palette = theme_palette(id);
            assert_eq!(
                quick_command_category_choice_fill(palette, true, false),
                rgba(palette.selection_bg_rgba()),
                "{id}: selected fill should be the theme primary wash",
            );
            assert_eq!(
                quick_command_category_choice_fill(palette, true, true),
                rgba(palette.selection_hover_rgba()),
                "{id}: selected hover should deepen the primary wash",
            );
            assert_eq!(
                quick_command_category_choice_fill(palette, false, false),
                rgb(palette.surface),
                "{id}: idle fill should be the theme surface",
            );
            assert_eq!(
                quick_command_category_choice_fill(palette, false, true),
                rgb(palette.hover),
                "{id}: hover fill should be the theme hover token",
            );
        }
        // Light and dark appearances must resolve different selected fills.
        assert_ne!(
            quick_command_category_choice_fill(theme_palette("github-dark"), true, false),
            quick_command_category_choice_fill(theme_palette("github-light"), true, false),
        );
    }
}
