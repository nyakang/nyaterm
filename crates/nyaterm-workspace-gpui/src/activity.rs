use gpui::{SharedString, div, prelude::*, px, rgba};
use nyaterm_ui::{NyaScrollable, ThemePalette};
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActivityBarMenuRow {
    Floating,
    Submenu,
    Hide,
    Labels,
    Reset,
    Separator,
}

const ENTRY_MENU_ROWS: &[ActivityBarMenuRow] = &[
    ActivityBarMenuRow::Submenu,
    ActivityBarMenuRow::Separator,
    ActivityBarMenuRow::Hide,
    ActivityBarMenuRow::Separator,
    ActivityBarMenuRow::Labels,
];

const BAR_MENU_ROWS: &[ActivityBarMenuRow] = &[
    ActivityBarMenuRow::Floating,
    ActivityBarMenuRow::Separator,
    ActivityBarMenuRow::Submenu,
    ActivityBarMenuRow::Separator,
    ActivityBarMenuRow::Labels,
    ActivityBarMenuRow::Separator,
    ActivityBarMenuRow::Reset,
];

pub fn activity_bar_menu_rows(is_entry: bool) -> &'static [ActivityBarMenuRow] {
    if is_entry {
        ENTRY_MENU_ROWS
    } else {
        BAR_MENU_ROWS
    }
}

pub fn activity_bar_menu_height(is_entry: bool, row_height: f32) -> f32 {
    activity_bar_menu_rows(is_entry)
        .iter()
        .map(|row| match row {
            ActivityBarMenuRow::Separator => 7.,
            _ => row_height,
        })
        .sum::<f32>()
        + 10.
}

pub fn activity_bar_submenu_height(row_count: usize, row_height: f32) -> f32 {
    row_count.max(1) as f32 * row_height + 10.
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RailSide {
    Left,
    Right,
}
pub fn rail(
    side: RailSide,
    width: f32,
    background: gpui::Rgba,
    palette: ThemePalette,
    top: gpui::Div,
    bottom: gpui::Div,
) -> gpui::Stateful<gpui::Div> {
    rail_with_chrome(side, width, background, palette, top, bottom, true)
}

pub fn rail_with_chrome(
    side: RailSide,
    width: f32,
    background: gpui::Rgba,
    palette: ThemePalette,
    top: gpui::Div,
    bottom: gpui::Div,
    draw_edge: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .w(px(width))
        .flex_none()
        .flex()
        .flex_col()
        .border_color(rgba(palette.hairline_border_rgba()))
        .when(draw_edge && side == RailSide::Left, |this| {
            this.border_r_1()
        })
        .when(draw_edge && side == RailSide::Right, |this| {
            this.border_l_1()
        })
        .bg(background)
        .id(SharedString::from(match side {
            RailSide::Left => "activity-bar-left",
            RailSide::Right => "activity-bar-right",
        }))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(top.flex_none())
                .child(bottom.flex_none())
                .overflow_y_scrollbar(),
        )
}
