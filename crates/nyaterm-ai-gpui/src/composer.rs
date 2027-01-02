//! Stateless surfaces for the prompt, actions and session configuration.

use gpui::{AnyElement, Div, div, prelude::*, px, rgb, rgba};
use nyaterm_ui::ThemePalette;
use nyaterm_ui::visual::radius;

use crate::layout::{
    ACTION_GAP, COMPOSER_GAP, COMPOSER_PADDING, ComposerToolbar, SESSION_GAP,
    SESSION_TRAY_PADDING_Y,
};

/// Subtle recessed fill for the bottom session tray inside the composer card.
pub fn session_tray_surface(palette: ThemePalette) -> u32 {
    ThemePalette::blend_color(
        palette.input_surface(),
        palette.surface,
        if palette.is_dark() { 0.55 } else { 0.65 },
    )
}

/// Recessed track surface for the Ask / Agent micro-segmented pill.
pub fn mode_pill_track_surface(palette: ThemePalette) -> u32 {
    let tray = session_tray_surface(palette);
    ThemePalette::blend_color(
        tray,
        if palette.is_dark() {
            palette.bg
        } else {
            palette.border
        },
        if palette.is_dark() { 0.55 } else { 0.30 },
    )
}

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
    let tray_bg = session_tray_surface(palette);
    div()
        .w_full()
        .min_w_0()
        .flex_none()
        .flex()
        .flex_col()
        .child(
            div()
                .w_full()
                .min_w_0()
                .px(COMPOSER_PADDING)
                .pb(COMPOSER_PADDING)
                .child(actions),
        )
        .child(
            div()
                .w_full()
                .min_w_0()
                .px(COMPOSER_PADDING)
                .py(SESSION_TRAY_PADDING_Y)
                .rounded_b(px(11.))
                .border_t_1()
                .border_color(rgba(palette.divider_border_rgba()))
                .bg(rgb(tray_bg))
                .child(modes),
        )
        .on_children_prepainted(move |bounds, _, cx| {
            let upper = bounds[0];
            let lower = bounds[1];
            let container = upper.union(&lower);
            let actions = gpui::Bounds::new(
                gpui::point(upper.origin.x + COMPOSER_PADDING, upper.origin.y),
                gpui::size(
                    (upper.size.width - COMPOSER_PADDING * 2.).max(px(0.)),
                    (upper.size.height - COMPOSER_PADDING).max(px(0.)),
                ),
            );
            let modes = gpui::Bounds::new(
                gpui::point(
                    lower.origin.x + COMPOSER_PADDING,
                    lower.origin.y + SESSION_TRAY_PADDING_Y + px(1.),
                ),
                gpui::size(
                    (lower.size.width - COMPOSER_PADDING * 2.).max(px(0.)),
                    (lower.size.height - SESSION_TRAY_PADDING_Y * 2. - px(1.)).max(px(0.)),
                ),
            );
            on_layout(
                ComposerToolbar {
                    container,
                    actions,
                    modes,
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
        .rounded(radius::DIALOG)
        .border_1()
        .border_color(rgb(if focused {
            palette.focus_ring
        } else {
            palette.control_border_rgb()
        }))
        .bg(rgb(palette.input_surface()))
        .child(
            div()
                .w_full()
                .min_w_0()
                .min_h_0()
                .flex()
                .flex_col()
                .px(COMPOSER_PADDING)
                .pt(COMPOSER_PADDING)
                .pb(COMPOSER_GAP)
                .child(body),
        )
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
        .gap(SESSION_GAP)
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

pub fn editable_viewport(
    editable: AnyElement,
    limit: Option<gpui::Pixels>,
    scroll_context: bool,
) -> AnyElement {
    use nyaterm_ui::NyaScrollable;
    let editable_viewport = div()
        .min_h_0()
        .min_w_0()
        .w_full()
        .when_some(limit, |this, limit| this.max_h(limit))
        .child(editable);
    let editable_viewport = if scroll_context {
        editable_viewport.overflow_y_scrollbar().into_any_element()
    } else {
        editable_viewport.into_any_element()
    };
    // Keep the viewport's layout outside the wrapper's scroll-translated
    // content node; the footer and menus remain siblings of this shell.
    let editable_viewport = div()
        .debug_selector(|| "ai-composer-editable-viewport".to_string())
        .w_full()
        .min_w_0()
        .min_h_0()
        .flex()
        .flex_col()
        .when_some(limit, |this, limit| this.max_h(limit))
        .child(editable_viewport);

    editable_viewport.into_any_element()
}
