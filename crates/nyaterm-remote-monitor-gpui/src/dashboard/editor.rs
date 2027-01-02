use gpui::{FontWeight, SharedString, Window, div, prelude::*, px, rgb, svg};
use nyaterm_ui::ThemePalette;
use nyaterm_ui::presentation::gpui_code_font_family;
use nyaterm_ui::visual::radius;
pub fn editor_selected_fill(palette: ThemePalette) -> u32 {
    let mix = if palette.is_dark() { 0.22 } else { 0.12 };
    let channel = |shift: u32| {
        let base = ((palette.surface >> shift) & 0xff) as f32;
        let accent = ((palette.primary >> shift) & 0xff) as f32;
        (base * (1. - mix) + accent * mix).round().clamp(0., 255.) as u32
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

pub fn metric_toggle_card(
    palette: ThemePalette,
    id: &'static str,
    icon: &'static str,
    label: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    checked: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    let border = if checked {
        palette.primary
    } else {
        palette.border
    };
    let bg = if checked {
        editor_selected_fill(palette)
    } else {
        palette.bg
    };
    div()
        .id(id)
        .w_full()
        .px_3()
        .py_2()
        .rounded(radius::CONTROL)
        .border_1()
        .border_color(rgb(border))
        .bg(rgb(bg))
        .cursor_pointer()
        .hover(|el| el.border_color(rgb(palette.primary)))
        .on_click(on_click)
        .flex()
        .items_center()
        .gap_2p5()
        .child(svg().path(icon).size(px(16.)).text_color(rgb(if checked {
            palette.primary
        } else {
            palette.text_muted
        })))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .font_weight(FontWeight(600.))
                        .text_color(rgb(palette.text))
                        .child(label.into()),
                )
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(hint.into()),
                ),
        )
        .child(
            div()
                .size(px(16.))
                .rounded(radius::SMALL)
                .border_1()
                .border_color(rgb(if checked {
                    palette.primary
                } else {
                    palette.border
                }))
                .bg(rgb(if checked {
                    palette.primary
                } else {
                    palette.surface
                }))
                .flex()
                .items_center()
                .justify_center()
                .when(checked, |box_el| {
                    box_el.child(
                        svg()
                            .path("icons/check.svg")
                            .size(px(11.))
                            .text_color(rgb(0xffffff)),
                    )
                }),
        )
}

use gpui::{AnyElement, App, MouseButton};
use nyaterm_i18n::t;
use nyaterm_ui::{
    NyaCheckbox, NyaScrollable as _,
    icons::{IconDef, connection_type_icon},
};
use std::{rc::Rc, sync::Arc};
#[derive(Clone)]
pub struct HostPresentation {
    pub id: String,
    pub name: String,
    pub endpoint: String,
    pub icon: IconDef,
    pub custom_icon: Option<Arc<gpui::RenderImage>>,
}
pub enum HostAction {
    Local(bool),
    Remove(String),
    Fold(String),
    Group(Vec<(String, String)>, bool),
    Select(String, String, bool),
}
pub type HostHandler = Rc<dyn Fn(HostAction, &mut App)>;
pub fn editor_layout(
    narrow: bool,
    body_height: f32,
    left: AnyElement,
    right: AnyElement,
) -> AnyElement {
    if narrow {
        div()
            .id("monitoring-editor-modal")
            .w_full()
            .max_h(px(body_height))
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap_4()
            .child(left)
            .child(right)
            .into_any_element()
    } else {
        div()
            .id("monitoring-editor-modal")
            .w_full()
            .h(px(body_height))
            .flex()
            .items_stretch()
            .gap_4()
            .child(left)
            .child(right)
            .into_any_element()
    }
}

const EDITOR_HOST_ROW_HEIGHT: f32 = 44.;

#[derive(Clone)]
pub enum HostSelectorRow {
    Local {
        checked: bool,
        available: bool,
    },
    Missing {
        id: String,
        label: String,
    },
    GroupHeader {
        group_key: String,
        label: String,
        total: usize,
        selected: usize,
        collapsed: bool,
        targets: Vec<(String, String)>,
    },
    Host {
        connection: HostPresentation,
        checked: bool,
        indented: bool,
    },
}

pub fn render_host_selector_row(
    palette: ThemePalette,
    row: &HostSelectorRow,
    handler: &HostHandler,
) -> AnyElement {
    match row {
        HostSelectorRow::Local { checked, available } => {
            let checked = *checked;
            let available = *available;
            div()
                .id("monitor-row-local")
                .h(px(EDITOR_HOST_ROW_HEIGHT))
                .w_full()
                .px_3()
                .border_b_1()
                .border_color(rgb(palette.border))
                .bg(rgb(if checked {
                    editor_selected_fill(palette)
                } else {
                    palette.bg
                }))
                .when(available, |el| {
                    el.cursor_pointer()
                        .hover(|el| el.bg(rgb(palette.hover)))
                        .on_click({
                            let handler = handler.clone();
                            move |_, _, cx| {
                                handler(HostAction::Local(!checked), cx);
                            }
                        })
                })
                .flex()
                .items_center()
                .gap_2p5()
                .child(
                    div()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            NyaCheckbox::new("monitor-target-local")
                                .checked(checked)
                                .disabled(!available)
                                .on_click({
                                    let handler = handler.clone();
                                    move |checked: &bool, _, cx| {
                                        handler(HostAction::Local(*checked), cx);
                                    }
                                }),
                        ),
                )
                .child(
                    svg()
                        .path("icons/conn/terminal.svg")
                        .size(px(15.))
                        .text_color(rgb(palette.primary)),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .font_weight(FontWeight(500.))
                        .text_color(rgb(if available {
                            palette.text
                        } else {
                            palette.text_dimmed
                        }))
                        .child(t!("monitoring.localShell")),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(if available {
                            t!("monitoring.localAvailable")
                        } else {
                            t!("monitoring.localUnavailable")
                        }),
                )
                .into_any_element()
        }
        HostSelectorRow::Missing { id, label } => {
            let id_click = id.clone();
            let id_box = id.clone();
            let (_, warn_border, warn_fg) = palette.tinted_surface(0xf59e0b, 0.14);
            div()
                .id(SharedString::from(format!("monitor-row-missing-{id}")))
                .h(px(EDITOR_HOST_ROW_HEIGHT))
                .w_full()
                .px_3()
                .border_b_1()
                .border_color(rgb(warn_border))
                .bg(rgb(palette.bg))
                .cursor_pointer()
                .hover(|el| el.bg(rgb(palette.hover)))
                .on_click({
                    let handler = handler.clone();
                    move |_, _, cx| {
                        handler(HostAction::Remove(id_click.clone()), cx);
                    }
                })
                .flex()
                .items_center()
                .gap_2p5()
                .child(
                    div()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            NyaCheckbox::new(format!("monitor-target-missing-{id}"))
                                .checked(true)
                                .on_click({
                                    let handler = handler.clone();
                                    move |checked: &bool, _, cx| {
                                        if !*checked {
                                            handler(HostAction::Remove(id_box.clone()), cx);
                                        }
                                    }
                                }),
                        ),
                )
                .child(
                    svg()
                        .path("icons/warning.svg")
                        .size(px(15.))
                        .text_color(rgb(warn_fg)),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text))
                        .child(label.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(warn_fg))
                        .child(t!("monitoring.connectionDeleted")),
                )
                .into_any_element()
        }
        HostSelectorRow::GroupHeader {
            group_key,
            label,
            total,
            selected,
            collapsed,
            targets,
        } => {
            let all_checked = *total > 0 && *selected == *total;
            let fold_key = group_key.clone();
            let check_targets = targets.clone();
            let chevron = if *collapsed {
                "icons/menu/chevron-right.svg"
            } else {
                "icons/chevron-down.svg"
            };
            div()
                .id(SharedString::from(format!(
                    "monitor-group-header-{group_key}"
                )))
                .h(px(EDITOR_HOST_ROW_HEIGHT))
                .w_full()
                .px_2p5()
                .border_b_1()
                .border_color(rgb(palette.border))
                .bg(rgb(palette.section_header))
                .cursor_pointer()
                .hover(|el| el.bg(rgb(palette.hover)))
                .on_click({
                    let handler = handler.clone();
                    move |_, _, cx| {
                        handler(HostAction::Fold(fold_key.clone()), cx);
                    }
                })
                .flex()
                .items_center()
                .gap_2()
                .child(
                    svg()
                        .path(chevron)
                        .size(px(13.))
                        .text_color(rgb(palette.text_muted)),
                )
                .child(
                    div()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            NyaCheckbox::new(format!("monitor-group-check-{group_key}"))
                                .checked(all_checked)
                                .on_click({
                                    let handler = handler.clone();
                                    move |checked: &bool, _, cx| {
                                        handler(
                                            HostAction::Group(check_targets.clone(), *checked),
                                            cx,
                                        );
                                    }
                                }),
                        ),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .font_weight(FontWeight(600.))
                        .text_color(rgb(palette.text))
                        .child(label.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .font_family(gpui_code_font_family())
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(if *selected > 0 {
                            palette.primary
                        } else {
                            palette.text_muted
                        }))
                        .child(format!("{selected}/{total}")),
                )
                .into_any_element()
        }
        HostSelectorRow::Host {
            connection,
            checked,
            indented,
        } => {
            let checked = *checked;
            let indented = *indented;
            let row_id = connection.id.clone();
            let row_name = connection.name.clone();
            let box_id = connection.id.clone();
            let box_name = connection.name.clone();
            let endpoint = connection.endpoint.clone();
            let icon_def = connection.icon;
            let custom_icon = connection.custom_icon.clone();
            div()
                .id(SharedString::from(format!(
                    "monitor-host-row-{}",
                    connection.id
                )))
                .h(px(EDITOR_HOST_ROW_HEIGHT))
                .w_full()
                .when(indented, |el| el.pl_7().pr_3())
                .when(!indented, |el| el.px_3())
                .border_b_1()
                .border_color(rgb(palette.border))
                .bg(rgb(if checked {
                    editor_selected_fill(palette)
                } else {
                    palette.bg
                }))
                .cursor_pointer()
                .hover(|el| el.bg(rgb(palette.hover)))
                .on_click({
                    let handler = handler.clone();
                    move |_, _, cx| {
                        handler(
                            HostAction::Select(row_id.clone(), row_name.clone(), !checked),
                            cx,
                        );
                    }
                })
                .flex()
                .items_center()
                .gap_2p5()
                .child(
                    div()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            NyaCheckbox::new(format!("monitor-target-{}", connection.id))
                                .checked(checked)
                                .on_click({
                                    let handler = handler.clone();
                                    move |next: &bool, _, cx| {
                                        handler(
                                            HostAction::Select(
                                                box_id.clone(),
                                                box_name.clone(),
                                                *next,
                                            ),
                                            cx,
                                        );
                                    }
                                }),
                        ),
                )
                .child(if let Some(image) = custom_icon {
                    gpui::img(image).size(px(16.)).into_any_element()
                } else {
                    connection_type_icon(palette, icon_def, false, 16.).into_any_element()
                })
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .font_weight(FontWeight(if checked { 600. } else { 400. }))
                        .text_color(rgb(palette.text))
                        .child(connection.name.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .max_w(px(210.))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .font_family(gpui_code_font_family())
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(endpoint),
                )
                .into_any_element()
        }
    }
}
