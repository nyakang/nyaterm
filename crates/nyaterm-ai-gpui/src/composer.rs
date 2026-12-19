//! Stateless surfaces for the prompt, actions and session configuration.

use gpui::{AnyElement, Div, div, prelude::*, px, rgb};
use nyaterm_ui::ThemePalette;

use crate::layout::ComposerToolbar;

pub fn controls(
    attachment: AnyElement,
    execution: Option<AnyElement>,
    model: AnyElement,
    reasoning: Option<AnyElement>,
    send: AnyElement,
    on_layout: impl Fn(ComposerToolbar, &mut gpui::App) + 'static,
) -> Div {
    let model_index = 1 + usize::from(execution.is_some());
    let reasoning_index = model_index + usize::from(reasoning.is_some());
    div()
        .debug_selector(|| "ai-composer-controls".to_string())
        .w_full()
        .min_w_0()
        .flex_none()
        .flex()
        .items_center()
        .gap_1()
        .child(attachment)
        .children(execution)
        .child(model)
        .children(reasoning)
        .child(send)
        .on_children_prepainted(move |bounds, _, cx| {
            let first = bounds[0];
            let last = bounds[reasoning_index + 1];
            on_layout(
                ComposerToolbar {
                    bounds: first.union(&last),
                    execution_left: bounds[1].left() - first.left(),
                    model_right: bounds[model_index].right() - first.left(),
                    reasoning_right: bounds[reasoning_index].right() - first.left(),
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
        .p(px(8.))
        .gap(px(8.))
        .rounded(px(16.))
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

pub fn session_controls(controls: AnyElement) -> Div {
    div()
        .debug_selector(|| "ai-composer-session-controls".to_string())
        .w_full()
        .min_w_0()
        .h(px(28.))
        .flex_none()
        .flex()
        .items_center()
        .child(controls)
}

pub fn reasoning_content(
    palette: ThemePalette,
    current: String,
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
