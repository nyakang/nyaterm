use gpui::{Context, FontWeight, Point, Render, Window, div, prelude::*, px, rgb, svg};
use nyaterm_ui::visual::radius;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickCommandDragKind {
    Command,
    Category,
}

#[derive(Clone, Debug)]
pub struct QuickCommandDragPayload {
    pub kind: QuickCommandDragKind,
    pub id: String,
    pub label: String,
}

pub struct QuickCommandDragPreview {
    pub payload: QuickCommandDragPayload,
    pub position: Point<gpui::Pixels>,
}

impl Render for QuickCommandDragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = nyaterm_ui::visual::FloatingColors::current(cx);
        let icon = match self.payload.kind {
            QuickCommandDragKind::Command => "icons/conn/terminal.svg",
            QuickCommandDragKind::Category => "icons/conn/folder.svg",
        };
        div()
            .absolute()
            .left(self.position.x - px(88.))
            .top(self.position.y - px(16.))
            .w(px(196.))
            .h(px(34.))
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .rounded(radius::CONTROL)
            .border_1()
            .border_color(rgb(colors.accent))
            .bg(rgb(colors.surface.background))
            .shadow_lg()
            .child(
                svg()
                    .size(px(13.))
                    .path(icon)
                    .text_color(rgb(colors.accent)),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .text_xs()
                    .font_weight(FontWeight(600.))
                    .text_color(rgb(colors.surface.text))
                    .overflow_hidden()
                    .child(nyaterm_core::truncate_preview(&self.payload.label, 24)),
            )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickCommandDropPosition {
    Before,
    After,
    Inside,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickCommandDropTarget {
    pub id: String,
    pub position: QuickCommandDropPosition,
}
