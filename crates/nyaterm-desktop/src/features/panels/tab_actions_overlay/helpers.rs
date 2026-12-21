pub(super) const TAB_ACTIONS_MENU_WIDTH: f32 = 220.;

pub(super) fn clamp_tab_actions_position(
    x: f32,
    y: f32,
    menu_w: f32,
    menu_h: f32,
    viewport_w: f32,
    viewport_h: f32,
) -> (f32, f32) {
    let max_x = (viewport_w - menu_w - 8.0).max(8.0);
    let max_y = (viewport_h - menu_h - 8.0).max(8.0);
    (x.clamp(8.0, max_x), y.clamp(8.0, max_y))
}

#[cfg(test)]
mod tests {
    use super::{TAB_ACTIONS_MENU_WIDTH, clamp_tab_actions_position};

    #[test]
    fn main_menu_position_stays_inside_the_viewport() {
        assert_eq!(
            clamp_tab_actions_position(760., 580., TAB_ACTIONS_MENU_WIDTH, 440., 800., 600.),
            (572., 152.)
        );
    }

    #[test]
    fn menu_clamps_all_viewport_edges_using_its_visible_height() {
        let height = 600. - 16.;

        assert_eq!(
            clamp_tab_actions_position(-20., -30., TAB_ACTIONS_MENU_WIDTH, height, 800., 600.),
            (8., 8.)
        );
        assert_eq!(
            clamp_tab_actions_position(900., 700., TAB_ACTIONS_MENU_WIDTH, height, 800., 600.),
            (572., 8.)
        );
    }
}
