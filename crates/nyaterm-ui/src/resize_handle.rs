//! Shared visual affordances for pane resizing.

use crate::theme::ThemePalette;
use gpui::{div, prelude::*, px, rgb, rgba};

pub fn vertical_resize_handle_visual(
    palette: ThemePalette,
    dragging: bool,
    highlighted: bool,
) -> gpui::Div {
    div()
        .relative()
        .w(px(5.))
        .ml(px(-2.))
        .mr(px(-2.))
        .h_full()
        .flex_none()
        .child(
            div()
                .absolute()
                .left(px(2.))
                .top_0()
                .bottom_0()
                .w(px(1.))
                .bg(rgb(palette.border)),
        )
        .child(
            div()
                .absolute()
                .left(px(1.))
                .top_0()
                .bottom_0()
                .w(px(3.))
                .bg(if dragging || highlighted {
                    rgb(palette.primary)
                } else {
                    rgba(0x00000000)
                }),
        )
}

pub fn horizontal_resize_handle_visual(
    palette: ThemePalette,
    dragging: bool,
    highlighted: bool,
) -> gpui::Div {
    horizontal_resize_handle_visual_impl(palette, dragging, highlighted, Some(rgb(palette.border)))
}

/// Same hit strip with a low-noise resting divider line for Modern nested panels.
pub fn horizontal_resize_handle_subtle(
    palette: ThemePalette,
    dragging: bool,
    highlighted: bool,
) -> gpui::Div {
    horizontal_resize_handle_visual_impl(
        palette,
        dragging,
        highlighted,
        Some(rgba(palette.divider_border_rgba())),
    )
}

/// Same hit strip without the resting divider line. Use it where the dragged
/// edge already borders a framed control — an idle seam there reads as noise,
/// so only the hover/drag highlight shows.
pub fn horizontal_resize_handle_borderless(
    palette: ThemePalette,
    dragging: bool,
    highlighted: bool,
) -> gpui::Div {
    horizontal_resize_handle_visual_impl(palette, dragging, highlighted, None)
}

fn horizontal_resize_handle_visual_impl(
    palette: ThemePalette,
    dragging: bool,
    highlighted: bool,
    idle_color: Option<gpui::Rgba>,
) -> gpui::Div {
    div()
        .relative()
        .h(px(5.))
        .mt(px(-2.))
        .mb(px(-2.))
        .w_full()
        .flex_none()
        .when_some(idle_color, |this, color| {
            this.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(2.))
                    .h(px(1.))
                    .bg(color),
            )
        })
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(1.))
                .h(px(3.))
                .bg(if dragging || highlighted {
                    rgb(palette.primary)
                } else {
                    rgba(0x00000000)
                }),
        )
}

/// Quiet vertical resize gutter between framed Modern island surfaces.
/// Transparent at rest; displays a centered rounded pill indicator on hover/drag.
pub fn vertical_island_resize_handle_visual(
    palette: ThemePalette,
    gap_px: f32,
    dragging: bool,
    highlighted: bool,
) -> gpui::Div {
    let pill_inset = if dragging { 4. } else { 12. };
    let pill_color = if dragging {
        rgba((palette.primary << 8) | 0xff)
    } else if highlighted {
        rgba((palette.primary << 8) | 0x99)
    } else {
        rgba(0x00000000)
    };
    div()
        .relative()
        .w(px(gap_px))
        .h_full()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .absolute()
                .top(px(pill_inset))
                .bottom(px(pill_inset))
                .w(px(3.))
                .rounded_full()
                .bg(pill_color),
        )
}

/// Quiet horizontal resize gutter between framed Modern island surfaces.
/// Transparent at rest; displays a centered rounded pill indicator on hover/drag.
pub fn horizontal_island_resize_handle_visual(
    palette: ThemePalette,
    gap_px: f32,
    dragging: bool,
    highlighted: bool,
) -> gpui::Div {
    let pill_inset = if dragging { 4. } else { 12. };
    let pill_color = if dragging {
        rgba((palette.primary << 8) | 0xff)
    } else if highlighted {
        rgba((palette.primary << 8) | 0x99)
    } else {
        rgba(0x00000000)
    };
    div()
        .relative()
        .h(px(gap_px))
        .w_full()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .absolute()
                .left(px(pill_inset))
                .right(px(pill_inset))
                .h(px(3.))
                .rounded_full()
                .bg(pill_color),
        )
}
