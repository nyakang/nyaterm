use gpui::prelude::*;
use gpui::{Context, FontWeight, IntoElement, Render, Window, div, px, rgb};
use nyaterm_core::truncate_preview;
use nyaterm_ui::visual::radius;

#[derive(Clone)]
pub struct ConnectionDragPayload {
    pub kind: ConnectionDragKind,
    pub id: String,
    pub label: String,
    pub icon: Option<nyaterm_ui::icons::IconDef>,
    pub custom_icon: Option<std::sync::Arc<gpui::RenderImage>>,
    pub palette: nyaterm_ui::ThemePalette,
    pub panel: gpui::WeakEntity<crate::panel::ConnectionPanel>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionDragKind {
    Connection,
    Group,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionDropPosition {
    Before,
    After,
    Inside,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionDropTarget {
    pub id: Option<String>,
    pub kind: ConnectionDragKind,
    pub position: ConnectionDropPosition,
}

pub struct ConnectionDragPreview {
    payload: ConnectionDragPayload,
    position: gpui::Point<gpui::Pixels>,
}

impl ConnectionDragPreview {
    pub fn new(payload: ConnectionDragPayload, position: gpui::Point<gpui::Pixels>) -> Self {
        Self { payload, position }
    }
}

impl Render for ConnectionDragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = nyaterm_ui::visual::FloatingColors::current(cx);
        let destination = self
            .payload
            .panel
            .upgrade()
            .and_then(|panel| panel.read(cx).drag_preview_label());
        let icon = match self.payload.icon {
            Some(def) => nyaterm_ui::icons::saved_connection_icon(
                self.payload.palette,
                def,
                self.payload.custom_icon.clone(),
                false,
                16.,
            ),
            None => nyaterm_ui::icons::mono_icon(
                "icons/conn/folder.svg",
                rgb(colors.accent).into(),
                13.,
            )
            .into_any_element(),
        };
        div()
            .pl(self.position.x - px(90.))
            .pt(self.position.y - px(16.))
            .child(
                div()
                    .w(px(200.))
                    .min_h(px(36.))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(radius::CONTROL)
                    .border_1()
                    .border_color(rgb(colors.accent))
                    .bg(rgb(colors.surface.background))
                    .shadow_lg()
                    .child(icon)
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                            .font_weight(nyaterm_ui::typography::UI_WEIGHT_ACTIVE)
                            .text_color(rgb(colors.surface.text))
                            .flex()
                            .flex_col()
                            .child(truncate_preview(&self.payload.label, 24))
                            .when_some(destination, |row, label| {
                                row.child(
                                    div()
                                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                        .font_weight(FontWeight(400.))
                                        .child(truncate_preview(&label, 32)),
                                )
                            }),
                    ),
            )
    }
}
