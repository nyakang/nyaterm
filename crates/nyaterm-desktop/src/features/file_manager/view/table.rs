use super::interaction::{
    FileManagerDragPayload, FileManagerDragPreview, accepts_drop, drag_operation,
};
use crate::features::file_manager::layout::{COLUMNS, column_key};
use crate::features::file_manager::pane::{PaneEndpoint, PaneId};
use crate::features::file_manager::workspace::FileManagerWorkspace;
use crate::features::transfers::file_open::FileOpenMode;
use crate::features::transfers::file_operations::FileTransferOperation;
use crate::theme::ThemePalette;
use gpui::{
    AnyElement, Context, DragMoveEvent, IntoElement, MouseButton, MouseDownEvent, SharedString,
    div, prelude::*, px, rgb, uniform_list,
};
use nyaterm_files::file_browser::listing::{FileBrowserSortColumn, FileBrowserSortDirection};
use nyaterm_files::sftp::SftpFileEntry;
use nyaterm_i18n::t;
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaContextMenu, NyaHorizontalScrollbar, NyaMenuItem,
    NyaUniformListScrollbar,
};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

fn directory_failure(endpoint: &PaneEndpoint, error: &str, locale: &str) -> String {
    if matches!(endpoint, PaneEndpoint::Adb(_)) {
        t!(
            "android.directoryLoadFailed",
            locale = locale,
            error = error
        )
        .into_owned()
    } else {
        t!(
            "fileManager.directoryLoadFailed",
            locale = locale,
            error = error
        )
        .into_owned()
    }
}

#[test]
fn directory_failure_uses_the_display_locale_and_preserves_detail() {
    crate::preload_i18n().unwrap();
    let endpoint = PaneEndpoint::Local;
    assert_eq!(
        directory_failure(&endpoint, "denied", "en"),
        "Directory load failed: denied"
    );
    assert_eq!(
        directory_failure(&endpoint, "denied", "zh-CN"),
        "目录加载失败：denied"
    );
}

impl FileManagerWorkspace {
    pub(super) fn pane_view(
        &mut self,
        window: &gpui::Window,
        palette: ThemePalette,
        pane: PaneId,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entries = self.current_visible(pane, cx);
        let state = self.pane(pane);
        let widths = if state.fixed_column_widths {
            state.column_widths
        } else {
            state.column_widths.fitted(window, &[], |column| {
                let key = format!("fileManager.columns.{}", column_key(column));
                t!(&key).to_string()
            })
        };
        let columns = state.table_columns(self.pane_width(pane) - 2., widths);
        let width = columns
            .iter()
            .map(|(_, width)| f32::from(*width))
            .sum::<f32>()
            .max(self.pane_width(pane) - 2.);
        let row_height = self.ui_metrics.file_row_height()
            + self.ui_metrics.choose(state.row_height as f32 - 30., 0.);
        let scroll = state.list_scroll.clone();
        let horizontal = state.horizontal_scroll.clone();
        let endpoint = state.endpoint.clone();
        let directory = state.path.clone();
        let drop_directory = directory.clone();
        let external_directory = directory.clone();
        let can_write = !state.disconnected;
        let count = entries.len();
        let selected = state.selected_paths.len();
        let status = if state.loading {
            format!("{} · {}", t!("fileManager.loading"), state.entries.len())
        } else if state.disconnected {
            t!("fileManager.disconnected").into_owned()
        } else if let Some(error) = &state.error {
            directory_failure(&endpoint, error, &rust_i18n::locale())
        } else {
            t!(
                "fileManager.selectionStatus",
                count = count,
                selected = selected
            )
            .to_string()
        };
        let row_entries = entries.clone();
        let row_columns = columns.clone();
        let mut list = uniform_list(
            SharedString::from(format!("fm-list-{}-{}", self.id, pane.as_str())),
            entries.len() + 1,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|index| {
                        if index == 0 {
                            div()
                                .id(SharedString::from(format!("fm-parent-{}", pane.as_str())))
                                .h(px(row_height))
                                .w(px(width))
                                .flex()
                                .items_center()
                                .px_2()
                                .text_xs()
                                .cursor_default()
                                .child("..")
                                .on_click(cx.listener(
                                    move |this, event: &gpui::ClickEvent, window, cx| {
                                        cx.stop_propagation();
                                        this.focus_pane(pane, window, cx);
                                        if event.click_count() >= 2 {
                                            this.navigate_parent(pane, window, cx);
                                        }
                                    },
                                ))
                                .into_any_element()
                        } else {
                            this.entry_row(
                                palette,
                                pane,
                                row_entries[index - 1].clone(),
                                &row_entries,
                                &row_columns,
                                cx,
                            )
                        }
                    })
                    .collect()
            }),
        );
        list.style().restrict_scroll_to_axis = Some(true);
        let drop_endpoint = endpoint.clone();
        let list = list.h_full().min_h_0().w(px(width)).track_scroll(&scroll);
        let table = div()
            .id(SharedString::from(format!(
                "fm-table-scroll-{}",
                pane.as_str()
            )))
            .size_full()
            .min_h_0()
            .overflow_x_scroll()
            .track_scroll(&horizontal)
            .child(
                div()
                    .w(px(width))
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(self.table_header(palette, pane, &columns, cx))
                    .child(list),
            );
        div()
            .size_full()
            .min_h_0()
            .min_w_0()
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            .border_1()
            .border_color(rgb(if self.active == pane {
                palette.primary
            } else {
                palette.border
            }))
            .track_focus(&self.pane(pane).focus)
            .child(self.measure(Some(pane), cx))
            .child(self.navigation_view(palette, pane, cx))
            .child(
                div()
                    .id(SharedString::from(format!(
                        "fm-list-viewport-{}",
                        pane.as_str()
                    )))
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .overflow_hidden()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.focus_pane(pane, window, cx);
                        this.pane_mut(pane).clear_selection();
                        cx.notify();
                    }))
                    .can_drop(move |drag, _, _| {
                        drag.is::<gpui::ExternalPaths>()
                            || drag.downcast_ref::<FileManagerDragPayload>().is_some_and(
                                |payload| {
                                    accepts_drop(payload, &drop_endpoint, &directory, can_write)
                                },
                            )
                    })
                    .on_drag_move(cx.listener(
                        move |this, event: &DragMoveEvent<FileManagerDragPayload>, window, cx| {
                            let payload = event.drag(cx);
                            payload
                                .same_pane_target
                                .set(payload.manager_id == this.id && payload.pane_id == pane);
                            let operation = drag_operation(
                                payload.manager_id == this.id && payload.pane_id == pane,
                                event.event.modifiers,
                            );
                            let valid = accepts_drop(
                                payload,
                                &this.pane(pane).endpoint,
                                &this.pane(pane).path,
                                can_write,
                            );
                            let changed = payload.feedback.replace(operation) != operation;
                            if payload.valid_target.replace(valid) != valid || changed {
                                window.refresh();
                            }
                        },
                    ))
                    .on_drop(cx.listener(
                        move |this, payload: &FileManagerDragPayload, window, cx| {
                            this.drop_files(
                                payload,
                                pane,
                                drop_directory.clone(),
                                can_write,
                                window,
                                cx,
                            );
                            cx.stop_propagation();
                        },
                    ))
                    .on_drop(
                        cx.listener(move |this, paths: &gpui::ExternalPaths, window, cx| {
                            this.drop_external_files(
                                paths,
                                pane,
                                external_directory.clone(),
                                can_write,
                                window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    )
                    .child(table)
                    .child(
                        div()
                            .absolute()
                            .top(px(self.ui_metrics.table_header_height()))
                            .left_0()
                            .right_0()
                            .bottom(px(12.))
                            .child(NyaUniformListScrollbar::new(
                                format!("fm-scroll-{}", pane.as_str()),
                                &scroll,
                            )),
                    )
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .child(NyaHorizontalScrollbar::new(
                                format!("fm-hscroll-{}", pane.as_str()),
                                &horizontal,
                            )),
                    ),
            )
            .child(
                div()
                    .h(px(22.))
                    .min_w_0()
                    .px_2()
                    .flex()
                    .items_center()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .truncate()
                    .child(status),
            )
            .into_any_element()
    }

    fn table_header(
        &self,
        palette: ThemePalette,
        pane: PaneId,
        columns: &[(FileBrowserSortColumn, gpui::Pixels)],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut header = div()
            .h(px(self.ui_metrics.table_header_height()))
            .flex_none()
            .flex()
            .items_center()
            .border_b_1()
            .border_color(rgb(palette.border));
        let mut rendered = self.pane(pane).column_widths;
        for &(column, width) in columns {
            rendered.set(column, width);
        }
        for &(column, width) in columns {
            let label_key = format!("fileManager.columns.{}", column_key(column));
            let is_active = self.pane(pane).sort_column == column;
            let direction_icon = match self.pane(pane).sort_direction {
                FileBrowserSortDirection::Ascending => "icons/fe/sort-ascending.svg",
                FileBrowserSortDirection::Descending => "icons/fe/sort-descending.svg",
            };
            let mut label = div()
                .id(SharedString::from(format!(
                    "fm-column-{}-{}",
                    pane.as_str(),
                    column_key(column)
                )))
                .w(width)
                .h_full()
                .flex_none()
                .relative()
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .text_xs()
                .cursor_pointer()
                .child(div().min_w_0().truncate().child(t!(&label_key).to_string()))
                .when(is_active, |label| {
                    label.child(
                        gpui::svg()
                            .size(px(14.))
                            .flex_none()
                            .path(direction_icon)
                            .text_color(rgb(palette.link)),
                    )
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    let state = this.pane_mut(pane);
                    state.sort_direction = if state.sort_column == column {
                        state.sort_direction.toggled()
                    } else {
                        column.default_direction()
                    };
                    state.sort_column = column;
                    this.save_layout(window, cx);
                    cx.notify();
                }));
            let resize_id = SharedString::from(format!(
                "fm-resize-{}-{}",
                pane.as_str(),
                column_key(column)
            ));
            let resizing = self
                .column_resize
                .is_some_and(|(side, active, _, _)| side == pane && active == column);
            label = label.child(
                div()
                    .id(resize_id.clone())
                    .group(resize_id.clone())
                    .absolute()
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .w(px(7.))
                    .cursor_col_resize()
                    .child(
                        div()
                            .absolute()
                            .right_0()
                            .top(px(4.))
                            .bottom(px(4.))
                            .w(px(1.))
                            .bg(rgb(if resizing {
                                palette.primary
                            } else {
                                palette.border
                            }))
                            .group_hover(resize_id, |line| line.bg(rgb(palette.primary))),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            this.column_resize =
                                Some((pane, column, f32::from(event.position.x), rendered));
                            cx.notify();
                            cx.stop_propagation();
                        }),
                    )
                    .on_click(|_, _, cx| cx.stop_propagation()),
            );
            header = header.child(label);
        }
        let mut items = Vec::new();
        for column in COLUMNS {
            let key = column_key(column);
            let label_key = format!("fileManager.columns.{key}");
            items.push(
                NyaMenuItem::action(t!(&label_key).to_string())
                    .checked(
                        self.pane(pane)
                            .visible_columns
                            .iter()
                            .any(|visible| visible == key),
                    )
                    .disabled(column == FileBrowserSortColumn::Name)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let visible = &mut this.pane_mut(pane).visible_columns;
                        if visible.iter().any(|visible| visible == key) {
                            visible.retain(|visible| visible != key);
                        } else {
                            visible.push(key.into());
                        }
                        this.save_layout(window, cx);
                        cx.notify();
                    })),
            );
        }
        items.push(NyaMenuItem::separator());
        items.push(
            NyaMenuItem::action(t!("fileManager.compactRows"))
                .checked(self.pane(pane).row_height == 28)
                .on_click(cx.listener(move |this, _, window, cx| {
                    let state = this.pane_mut(pane);
                    state.row_height = if state.row_height == 28 { 30 } else { 28 };
                    state.list_scroll = gpui::UniformListScrollHandle::new();
                    this.save_layout(window, cx);
                    cx.notify();
                })),
        );
        NyaContextMenu::new(header, items).into_any_element()
    }

    fn entry_row(
        &self,
        palette: ThemePalette,
        pane: PaneId,
        entry: SftpFileEntry,
        visible: &Arc<[SftpFileEntry]>,
        columns: &[(FileBrowserSortColumn, gpui::Pixels)],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = self.pane(pane);
        let identity = entry.identity_key();
        let selected = state.selected_paths.contains(&identity);
        let focused = state.selected_path.as_deref() == Some(&identity);
        let payload = FileManagerDragPayload {
            manager_id: self.id.clone(),
            pane_id: pane,
            access_generation: state
                .endpoint
                .session_id()
                .and_then(|session| self.read_app(cx, |app| app.file_access_generation(session))),
            endpoint: state.endpoint.clone(),
            entries: state.drag_entries(&entry),
            feedback: Rc::new(Cell::new(FileTransferOperation::Copy)),
            valid_target: Rc::new(Cell::new(false)),
            same_pane_target: Rc::new(Cell::new(false)),
        };
        let click_entry = entry.clone();
        let press_identity = identity.clone();
        let visible = visible.clone();

        let row_selector = format!("file-manager-row-{}-{}", pane.as_str(), entry.name);
        let row_group = SharedString::from(format!("fm-row-{}-{identity}", pane.as_str()));
        let cut = self.read_app(cx, |app| {
            app.transfer.file_clipboard().is_some_and(|clipboard| {
                clipboard.cut
                    && clipboard
                        .os_revision
                        .is_none_or(|revision| cx.clipboard_revision() == Some(revision))
                    && clipboard.source == state.endpoint
                    && clipboard
                        .entries
                        .iter()
                        .any(|item| item.identity_key() == identity)
            })
        });
        let mut row = div()
            .opacity(if cut { 0.5 } else { 1.0 })
            .debug_selector(move || row_selector.clone())
            .group(row_group.clone())
            .id(SharedString::from(format!(
                "fm-row-{}-{identity}",
                pane.as_str()
            )))
            .w_full()
            .h(px(self.ui_metrics.file_row_height()
                + self
                    .ui_metrics
                    .choose(state.row_height as f32 - 30., 0.)))
            .flex()
            .items_center()
            .overflow_hidden()
            .cursor_default()
            .bg(rgb(if selected { palette.hover } else { palette.bg }))
            .border_b_1()
            .border_color(rgb(if focused { palette.border } else { palette.bg }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.focus_pane(pane, window, cx);
                    let state = this.pane_mut(pane);
                    if event.modifiers.modified() || !state.selected_paths.contains(&press_identity)
                    {
                        state.select_visible(
                            press_identity.clone(),
                            event.modifiers.control || event.modifiers.platform,
                            event.modifiers.shift,
                            &visible,
                        );
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_click(
                cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    cx.stop_propagation();
                    if !event.modifiers().modified() {
                        this.pane_mut(pane).select_entry(click_entry.identity_key());
                    }
                    if event.click_count() >= 2 {
                        this.open_entry(
                            pane,
                            click_entry.clone(),
                            FileOpenMode::Default,
                            window,
                            cx,
                        );
                    }
                    cx.notify();
                }),
            )
            .on_drag(payload, |payload, _, _, cx| {
                cx.new(|_| FileManagerDragPreview {
                    payload: payload.clone(),
                })
            });
        row = row.children(nyaterm_file_browser_gpui::table::entry_cells(
            palette,
            pane.as_str(),
            &entry,
            columns,
            Some(self.peer_send_button(palette, pane, &entry, row_group, selected, cx)),
        ));
        let drop_directory = entry.remote_path();
        let external_directory = drop_directory.clone();
        let external_is_directory = entry.is_directory();
        let hover_directory = drop_directory.clone();
        let writable = entry.is_directory()
            && !entry.is_symlink()
            && !state.disconnected
            && (state.endpoint.session_id().is_some_and(|session| {
                self.read_app(cx, |app| app.file_sudo_status(session).is_sudo())
            }) || !entry
                .permissions
                .is_some_and(|permissions| permissions & 0o222 == 0));
        row = row
            .can_drop(move |drag, _, _| {
                drag.is::<gpui::ExternalPaths>()
                    || drag.downcast_ref::<FileManagerDragPayload>().is_some()
            })
            .drag_over::<FileManagerDragPayload>(move |style, _, _, _| style.bg(rgb(palette.hover)))
            .on_drag_move(cx.listener(
                move |this, event: &DragMoveEvent<FileManagerDragPayload>, window, cx| {
                    let payload = event.drag(cx);
                    payload
                        .same_pane_target
                        .set(payload.manager_id == this.id && payload.pane_id == pane);
                    let operation = drag_operation(
                        payload.manager_id == this.id && payload.pane_id == pane,
                        event.event.modifiers,
                    );
                    let valid = accepts_drop(
                        payload,
                        &this.pane(pane).endpoint,
                        &hover_directory,
                        writable,
                    );
                    let changed = payload.feedback.replace(operation) != operation;
                    if payload.valid_target.replace(valid) != valid || changed {
                        window.refresh();
                    }
                    cx.stop_propagation();
                },
            ))
            .on_drop(
                cx.listener(move |this, payload: &FileManagerDragPayload, window, cx| {
                    this.drop_files(payload, pane, drop_directory.clone(), writable, window, cx);
                    cx.stop_propagation();
                }),
            );
        row = row.on_drop(
            cx.listener(move |this, paths: &gpui::ExternalPaths, window, cx| {
                if external_is_directory {
                    this.drop_external_files(
                        paths,
                        pane,
                        external_directory.clone(),
                        writable,
                        window,
                        cx,
                    );
                    cx.stop_propagation();
                }
            }),
        );
        let workspace = cx.weak_entity();
        NyaContextMenu::new_dynamic(row, move |window, cx| {
            workspace
                .update(cx, |this, cx| {
                    this.focus_pane(pane, window, cx);
                    if !this.pane(pane).selected_paths.contains(&identity) {
                        this.pane_mut(pane).select_entry(identity.clone());
                    }
                    this.entry_menu(pane, entry.clone(), cx)
                })
                .unwrap_or_default()
        })
        .into_any_element()
    }

    fn peer_send_button(
        &self,
        palette: ThemePalette,
        pane: PaneId,
        entry: &SftpFileEntry,
        row_group: SharedString,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = entry.identity_key();
        let enabled = self.can_send_to_peer(pane);
        let target = self.pane(pane.other());
        let side = t!(if pane == PaneId::Left {
            "fileManager.rightSide"
        } else {
            "fileManager.leftSide"
        });
        let target_label = self.read_app(cx, |app| app.endpoint_label(&target.endpoint));
        let label = t!(
            "fileManager.copyToPane",
            side = side.as_ref(),
            target = target_label
        );
        let selector = format!("file-manager-send-{}-{}", pane.as_str(), entry.name);
        div()
            .id(SharedString::from(format!(
                "fm-send-slot-{}-{key}",
                pane.as_str()
            )))
            .debug_selector(move || selector.clone())
            .flex_none()
            .opacity(if selected { 1.0 } else { 0.5 })
            .group_hover(row_group, |this| this.opacity(1.0))
            // Keep button presses out of row selection and native drag handling.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                NyaButton::new(format!("fm-send-{}-{key}", pane.as_str()), "")
                    .variant(NyaButtonVariant::Ghost)
                    .compact()
                    .width(px(22.))
                    .height(px(22.))
                    .icon(if pane == PaneId::Left {
                        "icons/send.svg"
                    } else {
                        "icons/send-left.svg"
                    })
                    .text_color(rgb(palette.text_muted))
                    .tooltip(label.to_string())
                    .accessibility_label(label.to_string())
                    .disabled(!enabled)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        let Some(intent) = this.peer_transfer_intent(pane, &key) else {
                            return;
                        };
                        this.focus_pane(pane, window, cx);
                        let id = this.id.clone();
                        this.dispatch_app(window, cx, move |app, _, cx| {
                            app.submit_file_transfer(id, intent, cx);
                        });
                    })),
            )
            .into_any_element()
    }
}
