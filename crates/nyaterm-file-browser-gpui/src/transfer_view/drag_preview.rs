use gpui::{Context, IntoElement, Pixels, Point, Render, Window, div, prelude::*, px, rgb};
use nyaterm_ui::ThemePalette;
use nyaterm_ui::visual::radius;

pub struct TransferDragPreview {
    pub label: String,
    pub position: Point<Pixels>,
    pub palette: ThemePalette,
}

impl Render for TransferDragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .pl(self.position.x + px(12.))
            .pt(self.position.y + px(12.))
            .child(
                div()
                    .debug_selector(|| "transfer-file-drag-preview".into())
                    .w(px(240.))
                    .h(px(36.))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(radius::CONTROL)
                    .border_1()
                    .border_color(rgb(self.palette.primary))
                    .bg(rgb(self.palette.surface_elevated))
                    .shadow_lg()
                    .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                    .text_color(rgb(self.palette.text))
                    .child(nyaterm_ui::icons::mono_icon(
                        "icons/fe/download.svg",
                        rgb(self.palette.primary).into(),
                        14.,
                    ))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .child(self.label.clone()),
                    ),
            )
    }
}
