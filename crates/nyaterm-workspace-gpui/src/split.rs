use gpui::{AnyElement, SharedString, div, prelude::*, px, relative};
use nyaterm_core::workspace_layout::pane::{WorkspacePaneNode, WorkspaceSplitDirection};
pub fn split(
    id: String,
    direction: WorkspaceSplitDirection,
    ratio_percent: u8,
    first_el: AnyElement,
    divider: impl IntoElement,
    second_el: AnyElement,
) -> AnyElement {
    let primary_basis = relative(WorkspacePaneNode::primary_weight(ratio_percent) / 100.);
    let secondary_basis = relative(WorkspacePaneNode::secondary_weight(ratio_percent) / 100.);

    match direction {
        WorkspaceSplitDirection::Horizontal => div()
            .id(SharedString::from(format!("workspace-split-{id}")))
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .flex_basis(primary_basis)
                    .min_h(px(80.))
                    .overflow_hidden()
                    .child(first_el),
            )
            .child(divider)
            .child(
                div()
                    .flex_none()
                    .flex_basis(secondary_basis)
                    .min_h(px(80.))
                    .overflow_hidden()
                    .child(second_el),
            )
            .into_any_element(),
        WorkspaceSplitDirection::Vertical => div()
            .id(SharedString::from(format!("workspace-split-{id}")))
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .child(
                div()
                    .flex_none()
                    .flex_basis(primary_basis)
                    .min_w(px(120.))
                    .overflow_hidden()
                    .child(first_el),
            )
            .child(divider)
            .child(
                div()
                    .flex_none()
                    .flex_basis(secondary_basis)
                    .min_w(px(120.))
                    .overflow_hidden()
                    .child(second_el),
            )
            .into_any_element(),
    }
}
