//! Stateless layout editor. The host owns preferences, validation and persistence.
use crate::icons::mono_icon;
use crate::{NyaButton, NyaButtonVariant, NyaSwitch, ThemePalette};
use gpui::{
    App, Context, IntoElement, Point, Render, SharedString, Window, div, prelude::*, px, rgb,
};
use nyaterm_core::models::settings::action_layout::LayoutEdit;
use std::rc::Rc;

#[derive(Clone)]
pub struct LayoutRow {
    pub id: &'static str,
    pub label: SharedString,
    pub visible: bool,
}

pub struct LayoutEditorLabels {
    pub reset: SharedString,
    pub up: SharedString,
    pub down: SharedString,
    pub visibility: SharedString,
}

#[derive(Clone)]
struct LayoutDrag {
    scope: &'static str,
    id: &'static str,
    label: SharedString,
    palette: ThemePalette,
}
struct LayoutDragPreview {
    drag: LayoutDrag,
    position: Point<gpui::Pixels>,
}
impl Render for LayoutDragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .left(self.position.x)
            .top(self.position.y)
            .px_3()
            .py_2()
            .rounded_md()
            .bg(rgb(self.drag.palette.surface_elevated))
            .text_color(rgb(self.drag.palette.text))
            .child(self.drag.label.clone())
    }
}

pub fn layout_editor(
    scope: &'static str,
    palette: ThemePalette,
    rows: Vec<LayoutRow>,
    is_default: bool,
    labels: LayoutEditorLabels,
    on_edit: impl Fn(LayoutEdit, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let handler = Rc::new(on_edit);
    let reset = handler.clone();
    let count = rows.len();
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .debug_selector(move || format!("{scope}-reset"))
                .child(
                    NyaButton::new(format!("{scope}-reset"), labels.reset)
                        .variant(NyaButtonVariant::Ghost)
                        .disabled(is_default)
                        .on_click(move |_, window, cx| reset(LayoutEdit::Reset, window, cx)),
                ),
        )
        .child(
            div()
                .rounded_md()
                .border_1()
                .border_color(rgb(palette.border))
                .overflow_hidden()
                .flex()
                .flex_col()
                .children(rows.into_iter().enumerate().map(|(index, row)| {
                    let drag = LayoutDrag {
                        scope,
                        id: row.id,
                        label: row.label.clone(),
                        palette,
                    };
                    let drop_handler = handler.clone();
                    let up = handler.clone();
                    let down = handler.clone();
                    let visibility = handler.clone();
                    let id = row.id;
                    div()
                        .id(SharedString::from(format!("{scope}-row-{id}")))
                        .debug_selector(move || format!("{scope}-row-{id}"))
                        .h(px(36.))
                        .px_2()
                        .flex()
                        .items_center()
                        .gap_2()
                        .when(index + 1 < count, |el| {
                            el.border_b_1().border_color(rgb(palette.border))
                        })
                        .drag_over::<LayoutDrag>(move |el, drag, _, _| {
                            if drag.scope == scope && drag.id != id {
                                el.bg(rgb(palette.hover))
                            } else {
                                el
                            }
                        })
                        .on_drop(move |drag: &LayoutDrag, window, cx| {
                            if drag.scope == scope && drag.id != id {
                                drop_handler(
                                    LayoutEdit::Move {
                                        id: drag.id.into(),
                                        index,
                                    },
                                    window,
                                    cx,
                                );
                            }
                        })
                        .child(
                            div()
                                .id(SharedString::from(format!("{scope}-drag-{id}")))
                                .debug_selector(move || format!("{scope}-drag-{id}"))
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .flex()
                                .items_center()
                                .gap_2()
                                .cursor_grab()
                                .on_drag(drag, |drag, position, _, cx| {
                                    cx.new(|_| LayoutDragPreview {
                                        drag: drag.clone(),
                                        position,
                                    })
                                })
                                .child(mono_icon(
                                    "icons/drag.svg",
                                    rgb(palette.text_muted).into(),
                                    14.,
                                ))
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(13.))
                                        .text_color(rgb(palette.text))
                                        .child(row.label),
                                ),
                        )
                        .child(
                            div()
                                .debug_selector(move || format!("{scope}-up-{id}"))
                                .child(
                                    NyaButton::new(format!("{scope}-up-{id}"), "↑")
                                        .variant(NyaButtonVariant::Ghost)
                                        .tooltip(labels.up.clone())
                                        .disabled(index == 0)
                                        .on_click(move |_, window, cx| {
                                            up(
                                                LayoutEdit::Move {
                                                    id: id.into(),
                                                    index: index.saturating_sub(1),
                                                },
                                                window,
                                                cx,
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .debug_selector(move || format!("{scope}-down-{id}"))
                                .child(
                                    NyaButton::new(format!("{scope}-down-{id}"), "↓")
                                        .variant(NyaButtonVariant::Ghost)
                                        .tooltip(labels.down.clone())
                                        .disabled(index + 1 == count)
                                        .on_click(move |_, window, cx| {
                                            down(
                                                LayoutEdit::Move {
                                                    id: id.into(),
                                                    index: index + 1,
                                                },
                                                window,
                                                cx,
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .debug_selector(move || format!("{scope}-visible-{id}"))
                                .child(
                                    NyaSwitch::new(format!("{scope}-visible-{id}"))
                                        .checked(row.visible)
                                        .tooltip(labels.visibility.clone())
                                        .on_click(move |_, window, cx| {
                                            visibility(
                                                LayoutEdit::Visibility {
                                                    id: id.into(),
                                                    visible: !row.visible,
                                                },
                                                window,
                                                cx,
                                            )
                                        }),
                                ),
                        )
                })),
        )
}

#[cfg(test)]
mod tests;
