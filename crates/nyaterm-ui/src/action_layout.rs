//! Stateless layout editor. The host owns preferences, validation and persistence.
use crate::icons::mono_icon;
use crate::visual::radius;
use crate::{NyaButton, NyaButtonVariant, NyaIconButton, NyaSwitch, ThemePalette};
use gpui::{
    App, Context, IntoElement, Point, Render, SharedString, Window, div, prelude::*, px, rgb, rgba,
};
use nyaterm_core::models::settings::action_layout::{ActionRegion, LayoutEdit};
use std::rc::Rc;

type LayoutEditHandler = Rc<dyn Fn(LayoutEdit, &mut Window, &mut App)>;

#[derive(Clone)]
pub struct LayoutRow {
    pub id: &'static str,
    pub label: SharedString,
    pub visible: bool,
}

pub struct LayoutEditorLabels {
    pub hint: SharedString,
    pub reset: SharedString,
    pub up: SharedString,
    pub down: SharedString,
    pub visibility: SharedString,
}

pub struct DualLayoutEditorLabels {
    pub hint: SharedString,
    pub reset: SharedString,
    pub header: SharedString,
    pub toolbar: SharedString,
    pub up: SharedString,
    pub down: SharedString,
    pub visibility: SharedString,
    pub move_to_header: SharedString,
    pub move_to_toolbar: SharedString,
}

#[derive(Clone)]
struct LayoutDrag {
    scope: &'static str,
    index: usize,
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
            .rounded(radius::CONTROL)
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
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x_2()
                .gap_y_1()
                .child(
                    div()
                        .max_w_full()
                        .text_size(crate::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(labels.hint),
                )
                .child(
                    div()
                        .flex_none()
                        .ml_auto()
                        .debug_selector(move || format!("{scope}-reset"))
                        .child(
                            NyaButton::new(format!("{scope}-reset"), labels.reset)
                                .variant(NyaButtonVariant::Ghost)
                                .small()
                                .disabled(is_default)
                                .on_click(move |_, window, cx| {
                                    reset(LayoutEdit::Reset, window, cx)
                                }),
                        ),
                ),
        )
        .child(
            div()
                .bg(rgb(palette.input))
                .rounded(radius::CONTROL)
                .border_1()
                .border_color(rgba(palette.card_border_rgba()))
                .overflow_hidden()
                .flex()
                .flex_col()
                .children(rows.into_iter().enumerate().map(|(index, row)| {
                    let drag = LayoutDrag {
                        scope,
                        index,
                        id: row.id,
                        label: row.label.clone(),
                        palette,
                    };
                    let drop_handler = handler.clone();
                    let moves = [
                        (
                            "up",
                            "icons/fe/up.svg",
                            labels.up.clone(),
                            index.checked_sub(1),
                        ),
                        (
                            "down",
                            "icons/arrow-down.svg",
                            labels.down.clone(),
                            (index + 1 < count).then_some(index + 1),
                        ),
                    ];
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
                            el.border_b_1()
                                .border_color(rgba(palette.divider_border_rgba()))
                        })
                        .drag_over::<LayoutDrag>(move |el, drag, _, _| {
                            if drag.scope == scope && drag.id != id {
                                // Move uses the final index after removing the source row.
                                let target =
                                    el.bg(rgb(palette.hover)).border_color(rgb(palette.primary));
                                if drag.index < index {
                                    target.border_b_2()
                                } else {
                                    target.border_b_0().border_t_2()
                                }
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
                                        .text_size(crate::typography::UI_COMPACT_REMS)
                                        .text_color(rgb(palette.text))
                                        .child(row.label),
                                ),
                        )
                        .children(moves.map(|(direction, icon, tooltip, target)| {
                            let handler = handler.clone();
                            div()
                                .debug_selector(move || format!("{scope}-{direction}-{id}"))
                                .child(
                                    NyaIconButton::new(format!("{scope}-{direction}-{id}"), icon)
                                        .size(px(26.))
                                        .icon_size(px(15.))
                                        .color(rgb(palette.text_muted))
                                        .tooltip(tooltip)
                                        .disabled(target.is_none())
                                        .on_click(move |_, window, cx| {
                                            if let Some(index) = target {
                                                handler(
                                                    LayoutEdit::Move {
                                                        id: id.into(),
                                                        index,
                                                    },
                                                    window,
                                                    cx,
                                                );
                                            }
                                        }),
                                )
                        }))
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

/// Two-region editor used by side-panel toolbars. Each row remains in one
/// region while the switch controls direct visibility. Moving a row across
/// regions is available through drag and the directional action button.
pub fn dual_layout_editor(
    scope: &'static str,
    palette: ThemePalette,
    header_rows: Vec<LayoutRow>,
    toolbar_rows: Vec<LayoutRow>,
    is_default: bool,
    labels: DualLayoutEditorLabels,
    on_edit: impl Fn(LayoutEdit, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let handler: LayoutEditHandler = Rc::new(on_edit);
    let reset = handler.clone();
    let header_list = layout_list(
        LayoutListConfig {
            scope,
            palette,
            region: ActionRegion::Header,
            up_label: labels.up.clone(),
            down_label: labels.down.clone(),
            visibility_label: labels.visibility.clone(),
            move_label: labels.move_to_toolbar.clone(),
            handler: handler.clone(),
        },
        header_rows,
    );
    let toolbar_list = layout_list(
        LayoutListConfig {
            scope,
            palette,
            region: ActionRegion::Toolbar,
            up_label: labels.up.clone(),
            down_label: labels.down.clone(),
            visibility_label: labels.visibility.clone(),
            move_label: labels.move_to_header.clone(),
            handler: handler.clone(),
        },
        toolbar_rows,
    );
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x_2()
                .gap_y_1()
                .child(
                    div()
                        .max_w_full()
                        .text_size(crate::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(labels.hint),
                )
                .child(
                    div()
                        .flex_none()
                        .ml_auto()
                        .debug_selector(move || format!("{scope}-reset"))
                        .child(
                            NyaButton::new(format!("{scope}-reset"), labels.reset)
                                .variant(NyaButtonVariant::Ghost)
                                .small()
                                .disabled(is_default)
                                .on_click(move |_, window, cx| {
                                    reset(LayoutEdit::Reset, window, cx)
                                }),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(crate::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(labels.header),
                )
                .child(header_list),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(crate::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(labels.toolbar),
                )
                .child(toolbar_list),
        )
}

struct LayoutListConfig {
    scope: &'static str,
    palette: ThemePalette,
    region: ActionRegion,
    up_label: SharedString,
    down_label: SharedString,
    visibility_label: SharedString,
    move_label: SharedString,
    handler: LayoutEditHandler,
}

fn layout_list(config: LayoutListConfig, rows: Vec<LayoutRow>) -> gpui::Div {
    let LayoutListConfig {
        scope,
        palette,
        region,
        up_label,
        down_label,
        visibility_label,
        move_label,
        handler,
    } = config;
    let count = rows.len();
    let region_prefix = match region {
        ActionRegion::Header => "header-",
        ActionRegion::Toolbar => "",
    };
    div()
        .bg(rgb(palette.input))
        .rounded(radius::CONTROL)
        .border_1()
        .border_color(rgba(palette.card_border_rgba()))
        .overflow_hidden()
        .flex()
        .flex_col()
        .children(rows.into_iter().enumerate().map(|(index, row)| {
            let id = row.id;
            let drag = LayoutDrag {
                scope,
                index,
                id,
                label: row.label.clone(),
                palette,
            };
            let drop_handler = handler.clone();
            let moves = [
                (
                    "up",
                    "icons/fe/up.svg",
                    up_label.clone(),
                    index.checked_sub(1),
                ),
                (
                    "down",
                    "icons/arrow-down.svg",
                    down_label.clone(),
                    (index + 1 < count).then_some(index + 1),
                ),
            ];
            let visibility = handler.clone();
            let move_handler = handler.clone();
            let other_region = match region {
                ActionRegion::Header => ActionRegion::Toolbar,
                ActionRegion::Toolbar => ActionRegion::Header,
            };
            let move_icon = match region {
                ActionRegion::Header => "icons/fe/arrow-down.svg",
                ActionRegion::Toolbar => "icons/fe/arrow-right.svg",
            };
            div()
                .id(SharedString::from(format!(
                    "{scope}-{region_prefix}row-{id}"
                )))
                .debug_selector({
                    let selector = format!("{scope}-{region_prefix}row-{id}");
                    move || selector.clone()
                })
                .h(px(36.))
                .px_2()
                .flex()
                .items_center()
                .gap_2()
                .when(index + 1 < count, |el| {
                    el.border_b_1()
                        .border_color(rgba(palette.divider_border_rgba()))
                })
                .drag_over::<LayoutDrag>(move |el, drag, _, _| {
                    if drag.scope == scope && drag.id != id {
                        el.bg(rgb(palette.hover)).border_color(rgb(palette.primary))
                    } else {
                        el
                    }
                })
                .on_drop(move |drag: &LayoutDrag, window, cx| {
                    if drag.scope == scope && drag.id != id {
                        drop_handler(
                            LayoutEdit::MoveTo {
                                id: drag.id.into(),
                                index,
                                region,
                            },
                            window,
                            cx,
                        );
                    }
                })
                .child(
                    div()
                        .id(SharedString::from(format!(
                            "{scope}-{region_prefix}drag-{id}"
                        )))
                        .debug_selector({
                            let selector = format!("{scope}-{region_prefix}drag-{id}");
                            move || selector.clone()
                        })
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
                                .text_size(crate::typography::UI_COMPACT_REMS)
                                .text_color(rgb(palette.text))
                                .child(row.label),
                        ),
                )
                .children(moves.map(|(direction, icon, tooltip, target)| {
                    let handler = handler.clone();
                    div()
                        .debug_selector(move || format!("{scope}-{region_prefix}{direction}-{id}"))
                        .child(
                            NyaIconButton::new(
                                format!("{scope}-{region_prefix}{direction}-{id}"),
                                icon,
                            )
                            .size(px(26.))
                            .icon_size(px(15.))
                            .color(rgb(palette.text_muted))
                            .tooltip(tooltip)
                            .disabled(target.is_none())
                            .on_click(move |_, window, cx| {
                                if let Some(index) = target {
                                    handler(
                                        LayoutEdit::MoveTo {
                                            id: id.into(),
                                            index,
                                            region,
                                        },
                                        window,
                                        cx,
                                    );
                                }
                            }),
                        )
                }))
                .child(
                    NyaIconButton::new(format!("{scope}-{region_prefix}move-{id}"), move_icon)
                        .size(px(26.))
                        .icon_size(px(15.))
                        .color(rgb(palette.text_muted))
                        .tooltip(move_label.clone())
                        .on_click(move |_, window, cx| {
                            move_handler(
                                LayoutEdit::MoveTo {
                                    id: id.into(),
                                    index: usize::MAX,
                                    region: other_region,
                                },
                                window,
                                cx,
                            );
                        }),
                )
                .child(
                    div()
                        .debug_selector(move || format!("{scope}-{region_prefix}visible-{id}"))
                        .child(
                            NyaSwitch::new(format!("{scope}-{region_prefix}visible-{id}"))
                                .checked(row.visible)
                                .tooltip(visibility_label.clone())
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
        }))
}

#[cfg(test)]
mod tests;
