use nyaterm_ui::icons::{resolve_connection_icon, saved_connection_icon};
use nyaterm_ui::visual::radius;
use std::sync::Arc;

use gpui::{
    AnyElement, AppContext as _, Context, FontWeight, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, SharedString, div,
    prelude::{
        FluentBuilder, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled,
    },
    px, relative, rgb, rgba, svg,
};
use nyaterm_core::SavedConnection;

use crate::details::{ConnectionDetailRow, connection_detail_rows, connection_share_text};
use crate::forms::connection_tree_indent_px;
use crate::panel::actions::ConnectionPanelAction as A;
use crate::panel::interaction::{
    ConnectionDragKind, ConnectionDragPayload, ConnectionDragPreview, ConnectionDropPosition,
};
use crate::panel::{ConnectionListSnapshot, ConnectionPanel};
use nyaterm_core::connection_list::ConnectionSectionHeader;
use nyaterm_ui::icons::mono_icon;
fn connection_group_icon(expanded: bool, palette: nyaterm_ui::ThemePalette) -> gpui::Svg {
    let path = if expanded {
        "icons/session/folder-open.svg"
    } else {
        "icons/conn/folder.svg"
    };
    mono_icon(path, rgb(palette.warning).into(), 16.)
}

pub(crate) fn connection_section(
    snapshot: &ConnectionListSnapshot,
    section: ConnectionSectionHeader,
    viewport: &gpui::ScrollHandle,
    cx: &mut Context<ConnectionPanel>,
) -> impl IntoElement {
    // The flat list only ever emits headers for real groups; root sections are
    // spread into `Connection` rows by `flatten_connection_rows`. The nested
    // body this used to draw under a header went away with virtualization.
    debug_assert!(!section.is_root, "root sections do not become header rows");
    let palette = snapshot.chrome.palette;
    let expanded = snapshot.group_is_expanded(section.group_id.as_deref());
    let group_id = section.group_id.clone();
    let group_label = section.label.clone();
    let count = section.total_count;
    let editing_group = section
        .group_id
        .as_deref()
        .is_some_and(|id| snapshot.group_editor_is_renaming(id));
    let editor_error = editing_group
        .then(|| {
            snapshot
                .group_editor
                .as_ref()
                .and_then(|editor| editor.error.clone())
        })
        .flatten();
    let selector = group_id.clone().unwrap_or_default();
    let group_header = div()
        .debug_selector(move || format!("connection-group-{selector}"))
        .id(SharedString::from(format!(
            "connection-section-{}",
            section.group_id.clone().unwrap_or_else(|| "root".into())
        )))
        .relative()
        .h(px(snapshot.chrome.metrics.connection_group_height()))
        .min_w(relative(1.))
        .flex()
        .items_center()
        .gap(px(6.))
        .px_2()
        .pl(px(8. + section.depth as f32 * 16.))
        .rounded(radius::SMALL)
        .cursor_default()
        .bg({
            let drop_inside = snapshot.drop_position_for_kind_target(
                ConnectionDragKind::Group,
                section.group_id.as_deref(),
            ) == Some(ConnectionDropPosition::Inside);
            if drop_inside || snapshot.group_is_hovered(section.group_id.as_deref()) {
                rgb(palette.hover)
            } else {
                rgba(0x00000000)
            }
        })
        .when(
            snapshot.drop_position_for_kind_target(
                ConnectionDragKind::Group,
                section.group_id.as_deref(),
            ) == Some(ConnectionDropPosition::Inside),
            |this| {
                this.border_1()
                    .border_color(rgb(snapshot.chrome.palette.link))
            },
        )
        .on_hover({
            let hover_group = section.group_id.clone();
            cx.listener(move |panel, hovered: &bool, _, cx| {
                if let Some(id) = hover_group.clone() {
                    panel.dispatch(A::HoverGroup(id, *hovered), None, cx);
                }
            })
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|_, _, _, cx| cx.stop_propagation()),
        )
        // Aims the list's one context menu at this group. Capture, so it runs
        // before the menu is built and regardless of who stops the bubble.
        .capture_any_mouse_down({
            let menu_group_id = section.group_id.clone().unwrap_or_default();
            cx.listener(move |panel, event: &MouseDownEvent, _, cx| {
                if event.button == MouseButton::Right {
                    panel.dispatch(A::PrepareGroupMenu(menu_group_id.clone()), None, cx);
                }
            })
        })
        .when_some(
            (!editing_group)
                .then_some(section.group_id.clone())
                .flatten(),
            |this, drag_group_id| {
                let label = section.label.clone();
                let drag_scroll = viewport.clone();
                this.on_drag(
                    ConnectionDragPayload {
                        icon: None,
                        custom_icon: None,
                        palette,
                        panel: cx.weak_entity(),
                        kind: ConnectionDragKind::Group,
                        id: drag_group_id.clone(),
                        label,
                    },
                    move |payload, position, window, cx| {
                        // GPUI installs the active drag after this constructor returns.
                        window.defer(cx, |window, cx| {
                            cx.set_active_drag_cursor_style(gpui::CursorStyle::ClosedHand, window);
                        });
                        let _ = payload.panel.update(cx, |panel, cx| {
                            panel.arm_tree_drag(
                                payload,
                                window.mouse_position(),
                                drag_scroll.bounds(),
                                drag_scroll.clone(),
                                cx,
                            )
                        });
                        cx.new(|_| ConnectionDragPreview::new(payload.clone(), position))
                    },
                )
            },
        )
        .on_click(cx.listener(move |panel, _, _, cx| {
            cx.stop_propagation();
            if !editing_group && let Some(id) = group_id.clone() {
                panel.dispatch(A::ToggleGroup(id), None, cx);
            }
        }))
        .on_key_down(cx.listener(|panel, event: &KeyDownEvent, _, cx| {
            panel.dispatch(A::GroupEditorKey(event.clone()), None, cx)
        }))
        // The name takes the slack so the count sits against the right
        // edge of the panel, where Tauri puts it.
        .child(
            svg()
                .size(px(14.))
                .flex_none()
                .path(if expanded {
                    "icons/chevron-down.svg"
                } else {
                    "icons/fe/forward.svg"
                })
                .text_color(rgb(palette.text_muted)),
        )
        .child(connection_group_icon(expanded, palette))
        .child(if editing_group {
            connection_group_editor_input_box(snapshot, cx)
        } else {
            div()
                .min_w_0()
                .flex_1()
                // Same size as connection names; weight carries the hierarchy.
                .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(palette.text))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(group_label.clone())
                .into_any_element()
        })
        .child(
            div()
                .flex_none()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(if editor_error.is_some() {
                    palette.danger
                } else {
                    palette.text_dimmed
                }))
                .child(editor_error.unwrap_or_else(|| count.to_string())),
        );
    div().flex().flex_col().child(group_header)
}

pub(crate) fn connection_inline_group_editor_row(
    snapshot: &ConnectionListSnapshot,
    parent_id: Option<String>,
    depth: usize,
    cx: &mut Context<ConnectionPanel>,
) -> impl IntoElement {
    let palette = snapshot.chrome.palette;
    let editor_error = snapshot
        .group_editor
        .as_ref()
        .and_then(|editor| editor.error.clone());
    div()
        .id(SharedString::from(format!(
            "connection-inline-group-editor-{}",
            parent_id.unwrap_or_else(|| "root".to_string())
        )))
        .relative()
        .h(px(snapshot.chrome.metrics.connection_group_height()))
        .min_w(relative(1.))
        .flex()
        .items_center()
        .gap(px(6.))
        .px_2()
        .pl(px(connection_tree_indent_px(depth)))
        .rounded(radius::SMALL)
        .bg(rgb(palette.hover))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|_, _, _, cx| cx.stop_propagation()),
        )
        .on_key_down(cx.listener(|panel, event: &KeyDownEvent, _, cx| {
            panel.dispatch(A::GroupEditorKey(event.clone()), None, cx)
        }))
        .child(
            svg()
                .size(px(14.))
                .flex_none()
                .path("icons/fe/forward.svg")
                .text_color(rgb(palette.text_muted)),
        )
        .child(connection_group_icon(false, palette))
        .child(connection_group_editor_input_box(snapshot, cx))
        .when_some(editor_error, |this, error| {
            this.child(
                div()
                    .flex_none()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.danger))
                    .child(error),
            )
        })
}

fn connection_group_editor_input_box(
    snapshot: &ConnectionListSnapshot,
    cx: &mut Context<ConnectionPanel>,
) -> AnyElement {
    let palette = snapshot.chrome.palette;
    let Some(field) = snapshot.group_editor_field.clone() else {
        return div().min_w_0().flex_1().into_any_element();
    };
    let has_error = snapshot
        .group_editor
        .as_ref()
        .is_some_and(|editor| editor.error.is_some());
    crate::rows::inline_name_input(field, palette, snapshot.chrome.metrics, has_error, cx)
        .into_any_element()
}

pub(crate) fn saved_connection_row(
    snapshot: &ConnectionListSnapshot,
    connection: SavedConnection,
    state: nyaterm_ui::visual::RowVisualState,
    depth: usize,
    hover_viewport: &gpui::ScrollHandle,
    cx: &mut Context<ConnectionPanel>,
) -> impl IntoElement {
    let drag_scroll = hover_viewport.clone();
    let selected = state.selected;
    let connect_id = connection.id.clone();
    let select_id = connection.id.clone();
    let menu_id = connection.id.clone();
    let kind = connection.kind_label();
    let icon_def = resolve_connection_icon(connection.icon.as_deref(), kind);
    let custom_icon = connection
        .icon
        .as_ref()
        .and_then(|id| snapshot.custom_icons.get(id))
        .cloned();
    if let Some(edit) = snapshot
        .rename
        .as_ref()
        .filter(|edit| edit.id == connection.id)
    {
        let field = edit.field.entity_id();
        return div()
            .id(SharedString::from(format!("connection-rename-{}", edit.id)))
            .h(px(snapshot.chrome.metrics.connection_row_height()))
            .min_w(relative(1.))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .pl(px(connection_tree_indent_px(depth)))
            .child(saved_connection_icon(
                snapshot.chrome.palette,
                icon_def,
                custom_icon,
                selected,
                16.,
            ))
            .child(crate::rows::inline_name_input(
                edit.field.clone(),
                snapshot.chrome.palette,
                snapshot.chrome.metrics,
                edit.invalid,
                cx,
            ))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(move |panel, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    panel.dispatch(A::CancelRename(field), None, cx);
                }
            }));
    }
    let mut details = connection_detail_rows(&connection, &snapshot.connections_by_id);
    let share_text = connection_share_text(&connection, &details);
    let current = snapshot.key.current_connection.as_ref() == Some(&connection.id);
    if current {
        // Keep transient session state out of the share payload and row width.
        details.insert(
            0,
            ConnectionDetailRow {
                label: "●".into(),
                value: nyaterm_i18n::t!("savedConnections.currentSession").into_owned(),
                copy_value: None,
                multiline: false,
            },
        );
    }
    let warning = snapshot.warnings.get(&connection.id);
    if let Some(message) = warning {
        details.insert(
            0,
            ConnectionDetailRow {
                label: "⚠".into(),
                value: message.clone(),
                copy_value: None,
                multiline: true,
            },
        );
    }
    let details_rows: Arc<[ConnectionDetailRow]> = details.into();
    let drop_position = snapshot
        .drop_position_for_kind_target(ConnectionDragKind::Connection, Some(&connection.id));
    let show_before = drop_position == Some(ConnectionDropPosition::Before);
    let show_after = drop_position == Some(ConnectionDropPosition::After);
    let show_inside = drop_position == Some(ConnectionDropPosition::Inside);
    let palette = snapshot.chrome.palette;
    crate::rows::saved_connection_row_with_metrics(
        crate::rows::ConnectionRow {
            id: connection.id.clone(),
            name: if warning.is_some() {
                format!("⚠ {}", connection.name)
            } else {
                connection.name.clone()
            },
            tags: connection.tags.clone(),
            depth,
            palette,
            state,
            current,
            drop_before: show_before,
            drop_after: show_after,
            drop_inside: show_inside,
            icon: saved_connection_icon(palette, icon_def, custom_icon.clone(), selected, 16.)
                .into_any_element(),
            details: details_rows,
            share_text,
        },
        hover_viewport,
        snapshot.chrome.metrics,
    )
    .on_drag(
        ConnectionDragPayload {
            icon: Some(icon_def),
            custom_icon: custom_icon.clone(),
            palette,
            panel: cx.weak_entity(),
            kind: ConnectionDragKind::Connection,
            id: connection.id.clone(),
            label: connection.name.clone(),
        },
        move |payload, position, window, cx| {
            // GPUI installs the active drag after this constructor returns.
            window.defer(cx, |window, cx| {
                cx.set_active_drag_cursor_style(gpui::CursorStyle::ClosedHand, window);
            });
            let _ = payload.panel.update(cx, |panel, cx| {
                panel.arm_tree_drag(
                    payload,
                    window.mouse_position(),
                    drag_scroll.bounds(),
                    drag_scroll.clone(),
                    cx,
                )
            });
            cx.new(|_| ConnectionDragPreview::new(payload.clone(), position))
        },
    )
    .on_mouse_down(
        MouseButton::Left,
        cx.listener(|_, _, _, cx| {
            cx.stop_propagation();
        }),
    )
    // Aims the list's one context menu at this row. Capture, so it runs
    // before the menu is built and regardless of who stops the bubble.
    .capture_any_mouse_down(
        cx.listener(move |panel, event: &MouseDownEvent, window, cx| {
            window.focus(panel.focus_handle(), cx);
            if event.button == MouseButton::Right {
                panel.dispatch(A::PrepareConnectionMenu(menu_id.clone()), None, cx);
            }
        }),
    )
    .on_click(
        cx.listener(move |panel, event: &gpui::ClickEvent, window, cx| {
            cx.stop_propagation();
            if event.click_count() >= 2 {
                panel.dispatch(A::Connect(connect_id.clone()), Some(window), cx);
            } else {
                let modifiers = event.modifiers();
                panel.dispatch(
                    A::Select {
                        id: select_id.clone(),
                        additive: modifiers.control || modifiers.platform,
                        range: modifiers.shift,
                    },
                    None,
                    cx,
                );
            }
        }),
    )
}
