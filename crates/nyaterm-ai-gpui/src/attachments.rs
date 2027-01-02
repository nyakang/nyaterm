//! Stateless attachment presentation. Desktop owns bytes, decoding and actions.
use gpui::{AnyElement, RenderImage, div, img, prelude::*, px, rgb};
use nyaterm_ui::ThemePalette;
use nyaterm_ui::visual::radius;
use std::sync::Arc;

pub fn card(
    palette: ThemePalette,
    status: String,
    thumbnail: Option<Arc<RenderImage>>,
    open: AnyElement,
    remove: Option<AnyElement>,
) -> AnyElement {
    div()
        .min_w_0()
        .w_full()
        .flex()
        .items_center()
        .gap_2()
        .p_1()
        .rounded(radius::CONTROL)
        .border_1()
        .border_color(rgb(palette.border))
        .when_some(thumbnail, |this, image| {
            this.child(
                img(image)
                    .size(px(36.))
                    .object_fit(gpui::ObjectFit::Contain),
            )
        })
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .child(open)
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(status),
                ),
        )
        .when_some(remove, |this, remove| this.child(remove))
        .into_any_element()
}
