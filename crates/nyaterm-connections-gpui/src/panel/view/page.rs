use crate::panel::actions::{ConnectionMenuKind, ConnectionPanelAction as A};
use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;

use gpui::{
    AnyElement, Context, IntoElement, KeyDownEvent, ListHorizontalSizingBehavior, MouseButton,
    MouseDownEvent, SharedString, div,
    prelude::{
        FluentBuilder as _, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled,
    },
    px, rgb, svg, uniform_list,
};
use nyaterm_ui::{
    NyaContextMenu, NyaDropdownMenu, NyaScrollable, NyaScrollbarAxis, NyaSearchInput,
};

use crate::panel::interaction::ConnectionDragPayload;
use nyaterm_core::connection_list::ConnectionSortMode;

use super::actions::ConnectionRowActionsDecoration;
use super::rows::{connection_inline_group_editor_row, connection_section, saved_connection_row};
use crate::forms::{connection_tree_indent_px, icon_action_button, icon_action_button_styled};
use crate::panel::ConnectionPanel;
use nyaterm_core::connection_list::ConnectionListRow;

/// The panel body.
///
/// Takes no `NyaTermApp`. GPUI records every entity read during a draw, so an app
/// read here -- even a diagnostic one -- would put the panel back on the app's
/// invalidation path and undo the isolation this shape exists for. Everything it
/// draws comes from the snapshot; everything it changes goes back through
/// `ConnectionPanel::dispatch`.
pub(crate) fn connections_panel(
    panel: &mut ConnectionPanel,
    _window: &mut gpui::Window,
    cx: &mut Context<ConnectionPanel>,
) -> AnyElement {
    // Before the first flush there is nothing to draw and nothing to draw it from.
    // The catalog arrives on a store reply, which flushes on its way out.
    let Some(snapshot) = panel.snapshot() else {
        return div().into_any_element();
    };
    let chrome = snapshot.chrome;
    let palette = chrome.palette;

    let empty_connections_label = t!("savedConnections.empty");
    let empty_connections_hint = t!("savedConnections.emptyHint");
    let no_results_label = t!("savedConnections.noResults");
    let empty_group_label = t!("savedConnections.emptyGroup");

    let flat_rows = snapshot.rows.clone();
    let dragging = panel.tree_drag.has_preview();

    let store_is_empty = snapshot.store_is_empty;
    let nothing_matched = flat_rows.is_empty();
    let widest_row = snapshot.widest_row;

    let list_scroll = panel.list_scroll.clone();

    let mut list = div()
        .id(SharedString::from("connections-list-scroll"))
        .debug_selector(|| "connections-list-scroll".to_string())
        .relative()
        .flex_1()
        .min_h_0()
        .p(px(snapshot.chrome.metrics.row_inset()))
        .flex()
        .flex_col()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|panel, _, _, cx| {
                // Click empty background clears multi-select (Tauri list onMouseDown).
                panel.dispatch(A::ClearSelection, None, cx);
            }),
        )
        .on_drag_move(cx.listener({
            let scroll = list_scroll.clone();
            move |panel, event: &gpui::DragMoveEvent<ConnectionDragPayload>, _, cx| {
                let handle = scroll.0.borrow().base_handle.clone();
                let bounds = handle.bounds();
                let payload = event.drag(cx).clone();
                panel.move_tree_drag(&payload, event.event.position, bounds, handle, cx);
            }
        }))
        .on_drop(cx.listener(|panel, _: &ConnectionDragPayload, window, cx| {
            panel.release_tree_drag(window.mouse_position(), cx);
            cx.stop_propagation();
        }));
    use nyaterm_ui::presentation::empty::{Size, state};
    if store_is_empty {
        list = list.child(state(
            palette,
            Size::Panel,
            "icons/conn/server.svg",
            empty_connections_label.into(),
            Some(empty_connections_hint.into()),
        ));
    } else if nothing_matched {
        let restore = panel.focus_handle().clone();
        let clear =
            nyaterm_ui::NyaButton::new("connection-clear-filter", t!("fileExplorer.clearSearch"))
                .small()
                .on_click(cx.listener(move |panel, _, window, cx| {
                    cx.stop_propagation();
                    panel.dispatch(A::ClearSearch(restore.clone()), Some(window), cx);
                }));
        list = list.child(
            state(
                palette,
                Size::Panel,
                "icons/fe/search.svg",
                no_results_label.into(),
                None,
            )
            .child(clear),
        );
    } else {
        let row_count = panel.pending_rows().map_or(flat_rows.len(), <[_]>::len);
        let row_actions =
            ConnectionRowActionsDecoration::new(flat_rows.clone(), cx.weak_entity(), palette);
        // `uniform_list` derives its scrollable width from one measured row, so
        // point it at the row most likely to be the widest or long names would
        // still be unreachable.
        let hover_viewport = list_scroll.0.borrow().base_handle.clone();
        list = list.child(
            uniform_list(
                "connections-list-rows",
                row_count,
                // Still only the visible range, and now built from the snapshot
                // rather than by re-entering the app for every row on screen.
                cx.processor(move |panel, range: std::ops::Range<usize>, window, cx| {
                    let mut items = Vec::with_capacity(range.len());
                    let Some(snapshot) = panel.snapshot() else {
                        return items;
                    };
                    let focused = panel.focus_handle().contains_focused(window, cx);
                    let rows = panel.pending_rows().unwrap_or(&snapshot.rows);
                    for index in range {
                        let Some(row) = panel
                            .pending_rows()
                            .unwrap_or(&snapshot.rows)
                            .get(index)
                            .cloned()
                        else {
                            continue;
                        };
                        // A definite width here, so the rows inside can resolve
                        // their `min_w(relative(1.))` and still overflow it when
                        // the name is long. It tracks the horizontal scroll.
                        let item = div()
                            .h(px(snapshot.chrome.metrics.connection_row_height()))
                            .w_full()
                            .flex_none()
                            .flex()
                            .items_center();
                        let mut item = item
                            .relative()
                            .when(panel.drag_source(&row), |item| item.opacity(0.45));
                        if let Some((at, depth)) = panel.insertion_line()
                            && (index == at || (at == row_count && index + 1 == at))
                        {
                            item = item.child(
                                div()
                                    .absolute()
                                    .left(px(8. + depth as f32 * 16.))
                                    .right_1()
                                    .when(index == at, |line| line.top_0())
                                    .when(index != at, |line| line.bottom_0())
                                    .h(px(2.))
                                    .bg(rgb(palette.link)),
                            );
                        }
                        let item = item.when(panel.drag_receives(&row), |item| {
                            item.rounded(radius::CONTROL).bg(rgb(palette.row_style().inactive))
                        });
                        items.push(match row {
                            ConnectionListRow::Separator => {
                                item.child(div().mx_2().h(px(1.)).w_full().bg(rgb(palette.border)))
                            }
                            ConnectionListRow::GroupHeader(section) => {
                                item.child(div().w_full().child(connection_section(
                                    snapshot,
                                    section,
                                    &hover_viewport,
                                    cx,
                                )))
                            }
                            ConnectionListRow::InlineGroupEditor { parent_id, depth } => item
                                .child(div().w_full().child(connection_inline_group_editor_row(
                                    snapshot, parent_id, depth, cx,
                                ))),
                            ConnectionListRow::EmptyGroup { depth } => item.child(
                                div()
                                    .w_full()
                                    .px_2()
                                    .pl(px(connection_tree_indent_px(depth)))
                                    .h(px(snapshot.chrome.metrics.connection_group_height()))
                                    .flex()
                                    .items_center()
                                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                    .gap(px(nyaterm_ui::visual::space::LABEL))
                                    .text_color(rgb(palette.muted_text_on(palette.surface)))
                                    .child(svg().size(px(14.)).path("icons/conn/folder.svg"))
                                    .child(empty_group_label.clone()),
                            ),
                            ConnectionListRow::Connection {
                                connection_id,
                                depth,
                            } => {
                                let Some(connection) = snapshot.connection(&connection_id).cloned()
                                else {
                                    continue;
                                };
                                let joins = |i: usize| matches!(rows.get(i),
                                    Some(ConnectionListRow::Connection { connection_id, depth: other })
                                    if *other == depth && snapshot.is_selected(connection_id)
                                        && snapshot.rename.as_ref().is_none_or(|r| r.id != *connection_id));
                                let selected = snapshot.is_selected(&connection_id);
                                let state = nyaterm_ui::visual::RowVisualState {
                                    selected,
                                    inactive: !focused,
                                    keyboard: focused && snapshot.is_keyboard_active(&connection_id),
                                    position: if selected {
                                        nyaterm_ui::visual::SelectionPosition::adjacent(index > 0 && joins(index - 1), joins(index + 1))
                                    } else { Default::default() },
                                    ..Default::default()
                                };
                                item.child(div().w_full().child(saved_connection_row(
                                    snapshot,
                                    connection,
                                    state,
                                    depth,
                                    &hover_viewport,
                                    cx,
                                )))
                            }
                        });
                    }
                    #[cfg(any(test, feature = "test-support"))]
                    panel.note_rows_built(items.len());
                    items
                }),
            )
            .debug_selector(|| "connections-list-rows".to_string())
            .when(!dragging && snapshot.rename.is_none(), |list| {
                list.with_decoration(row_actions)
            })
            .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
            .with_width_from_item(if panel.tree_drag.busy {
                None
            } else {
                widest_row
            })
            .flex_1()
            .min_h_0()
            .track_scroll(&list_scroll),
        );
    }

    // Keep the root destination outside the scroll surface. It remains
    // reachable while a long list is being dragged through.
    let header = if panel.tree_drag.active() {
        div()
            .id("connections-drop-root")
            .debug_selector(|| "connections-drop-root".to_string())
            .h(px(chrome.metrics.panel_header_height()))
            .flex()
            .items_center()
            .justify_center()
            .gap_2()
            .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
            .text_color(rgb(palette.link))
            .border_b_1()
            .border_color(rgb(palette.border))
            .bg(chrome.transparent_section_header)
            .when(panel.root_receives(), |zone| {
                zone.bg(rgb(palette.row_style().selected_hover))
                    .border_color(rgb(palette.link))
            })
            .on_drag_move(cx.listener(
                |panel, event: &gpui::DragMoveEvent<ConnectionDragPayload>, _, _| {
                    panel.set_root_bounds(event.bounds, event.event.position);
                },
            ))
            .on_drop(cx.listener(|panel, _: &ConnectionDragPayload, window, cx| {
                panel.release_tree_drag(window.mouse_position(), cx);
                cx.stop_propagation();
            }))
            .child(
                svg()
                    .size(px(15.))
                    .path("icons/conn/folder.svg")
                    .text_color(rgb(palette.link)),
            )
            .child(t!("savedConnections.dropRoot"))
            .into_any_element()
    } else {
        connections_search_bar(panel, cx).into_any_element()
    };

    // Both axes ride this one handle: rows are `Unconstrained` and their names
    // are never clipped, so a long or deeply nested name overflows sideways.
    // One `Scrollbar` for both is the right shape here - a shared reveal state
    // matches a single scroll surface, and the vendor skips painting an axis
    // whose content fits.
    let list = list.scrollbar(&list_scroll, NyaScrollbarAxis::Both);
    // One context menu for the whole list, aimed by whatever the press landed
    // on. Rows and group headers re-aim it from their own capture handlers,
    // which run inside this one, so the reset here is what a press on empty
    // space keeps. Nesting a menu per row instead opens both menus on a single
    // right-click, and the one that never receives the click goes on
    // re-focusing itself every layout pass - stranding any dialog opened
    // afterwards, because a dialog is dismissed through actions routed along
    // the focused element's path.
    //
    // Resolve current targets through the host only when the menu opens.
    let menu_app = panel.menu_provider();
    let list = NyaContextMenu::new_dynamic(
        list.capture_any_mouse_down(cx.listener(|panel, event: &MouseDownEvent, _, cx| {
            if event.button == MouseButton::Right {
                panel.dispatch(A::PrepareListMenu, None, cx);
            }
        })),
        move |_, cx| menu_app(ConnectionMenuKind::Context, cx),
    );

    // Tauri: PanelHeader (shared stack) + search/action strip + flat tree list.
    // Count is shown in the shared panel header via meta; strip hosts search + icons.
    div()
        .relative()
        .key_context(crate::panel::SAVED_CONNECTIONS_KEY_CONTEXT)
        .track_focus(panel.focus_handle())
        .flex()
        .flex_col()
        .size_full()
        .overflow_hidden()
        .bg(chrome.transparent_surface)
        .child(header)
        .child(list)
        .into_any_element()
}

fn connections_search_bar(
    panel: &ConnectionPanel,
    cx: &mut Context<ConnectionPanel>,
) -> impl IntoElement {
    let snapshot = panel
        .snapshot()
        .expect("the caller returns early without a snapshot");
    let chrome = snapshot.chrome;
    let palette = chrome.palette;
    let search_expanded = snapshot.search_expanded;
    let search_field = snapshot.search_field.clone();
    // Tauri swaps the glyph, flips it for Z-A and tints it while a name sort is
    // active, so the current mode is readable without hovering for the tooltip.
    let sort_mode = snapshot.sort_mode;
    let sort_label = match sort_mode {
        ConnectionSortMode::Default => "icons/conn/sort.svg",
        ConnectionSortMode::NameAsc | ConnectionSortMode::NameDesc => "icons/conn/sort-alpha.svg",
    };
    let sort_tint = (sort_mode != ConnectionSortMode::Default).then_some(palette.primary);
    let sort_flipped = sort_mode == ConnectionSortMode::NameDesc;
    let sort_tooltip = t!(match sort_mode {
        ConnectionSortMode::Default => "savedConnections.sortDefault",
        ConnectionSortMode::NameAsc => "savedConnections.sortNameAsc",
        ConnectionSortMode::NameDesc => "savedConnections.sortNameDesc",
    });
    // Built when the menu opens, not on every frame that draws this strip. The
    // host freezes current targets and supplies typed action handlers.
    let more_menu_app = panel.menu_provider();
    let more_menu = NyaDropdownMenu::new("connections-more")
        .icon("icons/conn/more.svg")
        .icon_size(px(14.))
        .tooltip(t!("common.more"))
        .min_width(px(180.))
        .items_dynamic(move |_, cx| more_menu_app(ConnectionMenuKind::More, cx))
        .on_trigger(|_, _, cx| cx.stop_propagation());
    let search_key_restore_focus = panel.focus_handle().clone();
    let search_input = NyaSearchInput::new("connection-search-input", &search_field).on_key_down(
        cx.listener(move |panel, event: &KeyDownEvent, window, cx| {
            let event = event.clone();
            panel.dispatch(
                A::SearchKey {
                    event,
                    restore_focus: search_key_restore_focus.clone(),
                },
                Some(window),
                cx,
            );
        }),
    );
    let (compact_search, expanded_search): (Option<AnyElement>, Option<AnyElement>) =
        if search_expanded {
            let close_restore_focus = panel.focus_handle().clone();
            let close = div()
                .id(SharedString::from("connection-search-clear"))
                .size(px(20.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(radius::SMALL)
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(palette.text_muted))
                .cursor_pointer()
                .hover(move |this| {
                    this.bg(rgb(palette.surface_elevated))
                        .text_color(rgb(palette.text))
                })
                .on_click(cx.listener(move |panel, _, window, cx| {
                    cx.stop_propagation();
                    panel.dispatch(
                        A::ClearSearch(close_restore_focus.clone()),
                        Some(window),
                        cx,
                    );
                }))
                .child(
                    svg()
                        .size(px(13.))
                        .path("icons/window/close.svg")
                        .text_color(rgb(palette.text_muted)),
                );
            let overlay = div()
                .id(SharedString::from("connection-search-overlay"))
                .absolute()
                .top(px(4.))
                .bottom(px(4.))
                .left(px(8.))
                .right(px(8.))
                .rounded(radius::CONTROL)
                .border_1()
                .border_color(rgb(palette.primary))
                .bg(rgb(palette.surface))
                .shadow_lg()
                .occlude()
                .flex()
                .items_center()
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(
                    search_input
                        .metrics(chrome.metrics)
                        .compact()
                        .bare()
                        .trailing(close),
                );
            (None, Some(overlay.into_any_element()))
        } else {
            let compact = div()
                .id(SharedString::from("connection-search-expand"))
                .flex_1()
                .min_w_0()
                .h(px(chrome.metrics.connection_group_height()))
                .rounded(radius::CONTROL)
                .bg(rgb(palette.surface_elevated))
                .flex()
                .items_center()
                .on_click(cx.listener(|panel, _, window, cx| {
                    panel.dispatch(A::FocusSearch, Some(window), cx);
                }))
                .child(search_input.metrics(chrome.metrics).compact().bare());
            (Some(compact.into_any_element()), None)
        };

    let mut buttons = std::collections::BTreeMap::new();
    buttons.insert(
        "sort",
        icon_action_button_styled(
            palette,
            "connections-sort",
            sort_label,
            sort_tooltip,
            sort_tint,
            sort_flipped,
            cx.listener(|panel, _, _, cx| {
                panel.dispatch(A::CycleSort, None, cx);
            }),
        )
        .into_any_element(),
    );
    buttons.insert(
        "temporary_ssh",
        icon_action_button(
            palette,
            "connections-temp-ssh",
            "icons/conn/flash.svg",
            t!("temporarySsh.title"),
            cx.listener(|panel, _, window, cx| {
                panel.dispatch(A::TemporarySsh, Some(window), cx);
            }),
        )
        .into_any_element(),
    );
    buttons.insert(
        "new_folder",
        icon_action_button(
            palette,
            "connections-new-group",
            "icons/fe/new-folder.svg",
            t!("savedConnections.newFolder"),
            cx.listener(|panel, _, window, cx| {
                panel.dispatch(A::NewGroup, Some(window), cx);
            }),
        )
        .into_any_element(),
    );
    buttons.insert(
        "new_connection",
        icon_action_button(
            palette,
            "connections-new",
            "icons/conn/add.svg",
            t!("savedConnections.newConnection"),
            cx.listener(|panel, _, window, cx| {
                panel.dispatch(A::NewConnection, Some(window), cx);
            }),
        )
        .into_any_element(),
    );
    // Tauri search strip: px-2 py-1.5, input h-7.
    div()
        .relative()
        .h(px(chrome.metrics.panel_header_height()))
        .px_2()
        .flex()
        .items_center()
        .gap_1()
        .border_b_1()
        .border_color(rgb(palette.border))
        .bg(chrome.transparent_section_header)
        .child(div().flex_1().min_w_0().children(compact_search))
        .children(
            snapshot
                .key
                .toolbar_layout()
                .toolbar_ordered(
                    nyaterm_core::models::settings::action_layout::ActionSurface::ConnectionsToolbar
                        .catalog(),
                )
                .into_iter()
                .filter(|id| snapshot.key.toolbar_layout().is_visible(id))
                .filter_map(|id| buttons.remove(id)),
        )
        .child(more_menu)
        .children(expanded_search)
}

impl ConnectionPanel {
    /// Title-bar actions are rendered by the panel entity so they keep using
    /// the same typed dispatch path as the lower toolbar.
    pub fn header_actions(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(snapshot) = self.snapshot() else {
            return div().into_any_element();
        };
        let layout = snapshot.key.toolbar_layout();
        let catalog =
            nyaterm_core::models::settings::action_layout::ActionSurface::ConnectionsToolbar
                .catalog();
        let (pinned, overflow) =
            layout.header_toolbar(catalog, connection_header_capacity(snapshot.chrome));
        let palette = snapshot.chrome.palette;
        let metrics = snapshot.chrome.metrics;
        let sort_mode = snapshot.sort_mode;
        let sort_label = match sort_mode {
            ConnectionSortMode::Default => "icons/conn/sort.svg",
            ConnectionSortMode::NameAsc | ConnectionSortMode::NameDesc => {
                "icons/conn/sort-alpha.svg"
            }
        };
        let sort_tint = (sort_mode != ConnectionSortMode::Default).then_some(palette.primary);
        let mut buttons = std::collections::BTreeMap::new();
        buttons.insert(
            "sort",
            nyaterm_ui::presentation::panel_header_icon_button_with_metrics(
                palette,
                "connections-header-sort",
                sort_label,
                nyaterm_i18n::t!(match sort_mode {
                    ConnectionSortMode::Default => "savedConnections.sortDefault",
                    ConnectionSortMode::NameAsc => "savedConnections.sortNameAsc",
                    ConnectionSortMode::NameDesc => "savedConnections.sortNameDesc",
                }),
                Some(sort_tint.unwrap_or(palette.text_muted)),
                true,
                metrics,
                cx.listener(|panel, _, _, cx| panel.dispatch(A::CycleSort, None, cx)),
            )
            .into_any_element(),
        );
        buttons.insert(
            "temporary_ssh",
            nyaterm_ui::presentation::panel_header_icon_button_with_metrics(
                palette,
                "connections-header-temporary-ssh",
                "icons/conn/flash.svg",
                t!("temporarySsh.title"),
                None,
                true,
                metrics,
                cx.listener(|panel, _, window, cx| {
                    panel.dispatch(A::TemporarySsh, Some(window), cx)
                }),
            )
            .into_any_element(),
        );
        buttons.insert(
            "new_folder",
            nyaterm_ui::presentation::panel_header_icon_button_with_metrics(
                palette,
                "connections-header-new-group",
                "icons/fe/new-folder.svg",
                t!("savedConnections.newFolder"),
                None,
                true,
                metrics,
                cx.listener(|panel, _, window, cx| panel.dispatch(A::NewGroup, Some(window), cx)),
            )
            .into_any_element(),
        );
        buttons.insert(
            "new_connection",
            nyaterm_ui::presentation::panel_header_icon_button_with_metrics(
                palette,
                "connections-header-new",
                "icons/conn/add.svg",
                t!("savedConnections.newConnection"),
                None,
                true,
                metrics,
                cx.listener(|panel, _, window, cx| {
                    panel.dispatch(A::NewConnection, Some(window), cx)
                }),
            )
            .into_any_element(),
        );
        let mut actions = div().flex().items_center().gap_1().flex_none();
        for id in pinned {
            if let Some(button) = buttons.remove(id) {
                actions = actions.child(button);
            }
        }
        if !overflow.is_empty() {
            let owner = cx.weak_entity();
            let overflow = overflow.into_iter().map(str::to_owned).collect::<Vec<_>>();
            actions = actions.child(
                NyaDropdownMenu::new("connections-header-more")
                    .icon("icons/conn/more.svg")
                    .icon_size(px(14.))
                    .tooltip(t!("common.more"))
                    .items_dynamic(move |_, cx| {
                        owner
                            .update(cx, |panel, cx| {
                                connection_header_overflow_items(panel, &overflow, cx)
                            })
                            .unwrap_or_default()
                    }),
            );
        }
        actions.into_any_element()
    }
}

fn connection_header_capacity(chrome: super::super::ConnectionChrome) -> usize {
    let slot = chrome.metrics.panel_action_size() + 4.;
    ((chrome.panel_width - 116.).max(0.) / slot).floor().min(4.) as usize
}

fn connection_header_overflow_items(
    panel: &ConnectionPanel,
    ids: &[String],
    cx: &mut Context<ConnectionPanel>,
) -> Vec<nyaterm_ui::NyaMenuItem> {
    let mut items: Vec<_> = ids
        .iter()
        .filter_map(|id| {
            let (label, icon) = match id.as_str() {
                "sort" => (
                    match panel.snapshot()?.sort_mode {
                        ConnectionSortMode::Default => t!("savedConnections.sortDefault"),
                        ConnectionSortMode::NameAsc => t!("savedConnections.sortNameAsc"),
                        ConnectionSortMode::NameDesc => t!("savedConnections.sortNameDesc"),
                    },
                    "icons/conn/sort.svg",
                ),
                "temporary_ssh" => (t!("temporarySsh.title"), "icons/conn/flash.svg"),
                "new_folder" => (t!("savedConnections.newFolder"), "icons/fe/new-folder.svg"),
                "new_connection" => (t!("savedConnections.newConnection"), "icons/conn/add.svg"),
                _ => return None,
            };
            let action_id = id.clone();
            Some(
                nyaterm_ui::NyaMenuItem::action(label)
                    .icon(icon)
                    .on_click(cx.listener(move |panel, _, window, cx| {
                        let action = match action_id.as_str() {
                            "sort" => A::CycleSort,
                            "temporary_ssh" => A::TemporarySsh,
                            "new_folder" => A::NewGroup,
                            "new_connection" => A::NewConnection,
                            _ => return,
                        };
                        panel.dispatch(action, Some(window), cx)
                    })),
            )
        })
        .collect();
    if !items.is_empty() {
        items.push(nyaterm_ui::NyaMenuItem::separator());
    }
    items.push(
        nyaterm_ui::NyaMenuItem::action(t!("settings.customizeActions"))
            .icon("icons/settings.svg")
            .on_click(cx.listener(|panel, _, window, cx| {
                panel.dispatch(A::CustomizeToolbar, Some(window), cx)
            })),
    );
    items
}
