use gpui::{
    Context, FontWeight, Point, Render, SharedString, Window, div, prelude::*, px, rgb, rgba,
};
use nyaterm_ui::visual::radius;
use nyaterm_ui::{
    ThemePalette,
    icons::{connection_type_icon, mono_icon, resolve_connection_icon},
};
pub struct ConnectionTypeDragPreview {
    pub palette: ThemePalette,
    pub kind: &'static str,
    pub label: SharedString,
    pub position: Point<gpui::Pixels>,
}

impl Render for ConnectionTypeDragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let palette = self.palette;
        let icon_def = resolve_connection_icon(None, self.kind);
        div()
            .absolute()
            .left(self.position.x - px(24.))
            .top(self.position.y - px(17.))
            .h(px(34.))
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .rounded(radius::CONTROL)
            .border_1()
            .border_color(rgb(palette.primary))
            .bg(rgba((palette.surface_elevated << 8) | 0xf2))
            .shadow_lg()
            .child(mono_icon(
                "icons/drag.svg",
                rgb(palette.text_muted).into(),
                13.,
            ))
            .child(connection_type_icon(palette, icon_def, false, 15.))
            .child(
                div()
                    .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                    .font_weight(FontWeight(600.))
                    .text_color(rgb(palette.text))
                    .whitespace_nowrap()
                    .child(self.label.clone()),
            )
    }
}

/// Computes the post-removal destination index for dropping `from_index` before or after
/// `target_index`, returning `None` when the drop leaves the order unchanged.
pub fn drop_target_index(from_index: usize, target_index: usize, after: bool) -> Option<usize> {
    let slot = if after {
        target_index + 1
    } else {
        target_index
    };
    if slot == from_index || slot == from_index + 1 {
        return None;
    }
    Some(if from_index < slot { slot - 1 } else { slot })
}

#[cfg(test)]
mod tests {
    use super::drop_target_index;
    #[test]
    fn drop_target_index_skips_no_op_slots_and_handles_both_directions() {
        // Dropping on self (before or after) or into an adjacent boundary is a no-op.
        assert_eq!(drop_target_index(0, 0, false), None);
        assert_eq!(drop_target_index(0, 0, true), None);
        assert_eq!(drop_target_index(0, 1, false), None);
        assert_eq!(drop_target_index(2, 1, true), None);

        // Dragging downward shifts intermediate items left by 1.
        assert_eq!(drop_target_index(0, 1, true), Some(1));
        assert_eq!(drop_target_index(0, 8, false), Some(7));
        assert_eq!(drop_target_index(0, 8, true), Some(8));

        // Dragging upward inserts directly at the slot index.
        assert_eq!(drop_target_index(8, 0, false), Some(0));
        assert_eq!(drop_target_index(8, 0, true), Some(1));
        assert_eq!(drop_target_index(5, 2, false), Some(2));
        assert_eq!(drop_target_index(5, 2, true), Some(3));
    }
}
