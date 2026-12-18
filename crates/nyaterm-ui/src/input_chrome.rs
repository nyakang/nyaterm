//! Shared ordinary-input shell metrics and focus styling.
use gpui::{BoxShadow, Rgba, px, rgb};
pub const ORDINARY_INPUT_SHELL_PADDING_X_PX: f32 = 4.;

pub fn ordinary_input_shell_border_color(palette: crate::ThemePalette, focused: bool) -> Rgba {
    rgb(if focused {
        palette.focus_ring
    } else {
        palette.control_border_rgb()
    })
}

pub fn ordinary_input_focus_ring(palette: crate::ThemePalette) -> Vec<BoxShadow> {
    vec![
        BoxShadow::new(px(0.), px(0.), rgb(palette.focus_ring).alpha(0.32).into())
            .spread_radius(px(2.)),
    ]
}
