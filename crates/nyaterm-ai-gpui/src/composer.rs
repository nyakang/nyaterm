//! Stateless surfaces for the prompt, actions and session configuration.

use gpui::{AnyElement, Div, div, prelude::*, px, rgb};
use nyaterm_ui::ThemePalette;

use crate::layout::{ACTION_GAP, COMPOSER_GAP, COMPOSER_PADDING, ComposerToolbar};

pub fn controls(
    attachment: AnyElement,
    mention: AnyElement,
    model: AnyElement,
    send: AnyElement,
) -> Div {
    div()
        .debug_selector(|| "ai-composer-controls".to_string())
        .w_full()
        .min_w_0()
        .flex_none()
        .flex()
        .items_center()
        .gap(ACTION_GAP)
        .child(attachment)
        .child(mention)
        .child(model)
        .child(send)
}

pub fn footer(
    palette: ThemePalette,
    actions: AnyElement,
    modes: AnyElement,
    on_layout: impl Fn(ComposerToolbar, &mut gpui::App) + 'static,
) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex_none()
        .flex()
        .flex_col()
        .gap(ACTION_GAP)
        .child(actions)
        .child(div().w_full().h(px(1.)).flex_none().bg(rgb(palette.border)))
        .child(modes)
        .on_children_prepainted(move |bounds, _, cx| {
            on_layout(
                ComposerToolbar {
                    actions: bounds[0],
                    modes: bounds[2],
                },
                cx,
            );
        })
}

pub fn card(palette: ThemePalette, focused: bool, body: AnyElement, controls: AnyElement) -> Div {
    div()
        .debug_selector(|| "ai-composer-card".to_string())
        .w_full()
        .min_w_0()
        .min_h_0()
        .flex()
        .flex_col()
        .p(COMPOSER_PADDING)
        .gap(COMPOSER_GAP)
        .rounded(px(12.))
        .border_1()
        .border_color(rgb(if focused {
            palette.focus_ring
        } else {
            palette.border
        }))
        .bg(rgb(palette.input_surface()))
        .child(body)
        .child(controls)
}

pub fn session_controls(
    mode: AnyElement,
    runtime: Option<AnyElement>,
    execution: Option<AnyElement>,
) -> Div {
    div()
        .debug_selector(|| "ai-composer-session-controls".to_string())
        .w_full()
        .min_w_0()
        .flex_none()
        .flex()
        .items_center()
        .gap(ACTION_GAP)
        .child(mode)
        .children(runtime)
        .children(execution)
}

pub fn reasoning_content(
    palette: ThemePalette,
    current: String,
    back: AnyElement,
    reset: AnyElement,
    slider: AnyElement,
    labels: &[String],
    max_height: gpui::Pixels,
) -> AnyElement {
    use nyaterm_ui::NyaScrollable as _;
    div()
        .min_h_0()
        .max_h(max_height)
        .p(px(12.))
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .child(back)
                .child(
                    div()
                        .flex_1()
                        .text_center()
                        .text_color(rgb(palette.link))
                        .child(current),
                )
                .child(reset),
        )
        .child(
            div()
                .debug_selector(|| "ai-reasoning-slider".to_string())
                .w_full()
                .child(slider),
        )
        .child(
            div()
                .flex()
                .justify_between()
                .children(labels.iter().enumerate().map(|(index, label)| {
                    let label = label.clone();
                    div()
                        .id(("ai-reasoning-tick", index))
                        .size(px(4.))
                        .rounded_full()
                        .bg(rgb(palette.text_muted))
                        .tooltip(move |window, cx| {
                            nyaterm_ui::NyaTooltip::new(label.clone()).build(window, cx)
                        })
                })),
        )
        .child(
            div()
                .flex()
                .justify_between()
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(palette.text_muted))
                .child(labels.first().cloned().unwrap_or_default())
                .child(labels.last().cloned().unwrap_or_default()),
        )
        .overflow_y_scrollbar()
        .into_any_element()
}
