use super::helpers::normalized_transfer_browser_path;
use super::menu_input::menu_input_boundary;
use super::panel::TransferPanel;
use super::transfer_menu_position;
use crate::features::{NyaTermApp, text_inputs::TextInputSetup};
use crate::models::{
    TransferBrowserBreadcrumbSegment, TransferBrowserChildrenMenuStatus,
    TransferBrowserPathMenuKind, TransferBrowserPathMenuState,
};
use gpui::{
    Context, IntoElement, MouseDownEvent, SharedString, StatefulInteractiveElement as _, Window,
    div, prelude::*, px, rgb,
};
use nyaterm_core::truncate_preview;
use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;
use nyaterm_ui::{NyaInputShell, NyaScrollable};

/// The browser path bar.
///
/// A free function over the snapshot: it is part of the panel body, so it must not
/// reach the app during a draw. Its handlers still do, at event time.
pub(in crate::features::pages::transfers) fn transfer_browser_path_row(
    panel: &TransferPanel,
    current_browser_path: String,
    cx: &mut Context<TransferPanel>,
) -> impl IntoElement {
    let snapshot = panel
        .snapshot()
        .expect("the caller returns early without a snapshot");
    let chrome = snapshot.chrome;
    let metrics = TransferBrowserPathMetrics::new(chrome.ui_font_size);
    let browser = &snapshot.browser;
    let display_browser_path =
        display_transfer_browser_home_path(&current_browser_path, &browser.home_dir);
    let is_current_favorite = browser
        .favorites
        .iter()
        .any(|path| path == &current_browser_path);
    let history_paths = browser
        .visited_history
        .iter()
        .take(if browser.path_completion_edited { 0 } else { 5 })
        .cloned()
        .collect::<Vec<_>>();
    let palette = chrome.palette;
    let completion_height = (snapshot.panel_height - metrics.row_height() - 48.).clamp(28., 224.);
    // Built by `begin_transfer_browser_path_edit`, which is the only thing that
    // can set `path_editing`. Render only reads it.
    let path_input = browser
        .path_editing
        .then(|| browser.path_field.clone())
        .flatten()
        .map(|field| {
            let focus = field.read(cx).focus_handle();
            div()
                .id("transfer-path-bar-input-shell")
                .debug_selector(|| "transfer-path-bar-input-shell".to_string())
                .h(px(metrics.control_height))
                .min_w_0()
                .flex_1()
                .px_1()
                .flex()
                .items_center()
                .rounded(radius::SMALL)
                .border_1()
                .border_color(rgb(palette.primary))
                .bg(rgb(palette.input_surface()))
                .cursor_text()
                .on_click(move |_, window, cx| {
                    window.focus(&focus, cx);
                })
                .child(
                    div()
                        .h_full()
                        .min_w_0()
                        .flex_1()
                        .text_color(rgb(palette.text))
                        .child({
                            let enter = cx.entity();
                            let tab = cx.entity();
                            let escape = cx.entity();
                            NyaInputShell::new("transfer-path-completion-input", &field)
                                .compact()
                                .bare()
                                .height(px(metrics.control_height - 2.))
                                .on_plain_enter(move |window, cx| {
                                    enter.update(cx, |panel, cx| {
                                        panel.with_app(cx, |app, cx| {
                                            app.submit_transfer_browser_path_edit(window, cx)
                                        })
                                    })
                                })
                                .on_vertical_navigation(cx.listener(|panel, down, _, cx| {
                                    panel.with_app(cx, |app, cx| {
                                        app.transfer.path_completion_mut().move_selection(*down);
                                        cx.notify();
                                    })
                                }))
                                .on_completion_tab(move |window, cx| {
                                    tab.update(cx, |panel, cx| {
                                        panel.with_app(cx, |app, cx| {
                                            let index = app
                                                .transfer
                                                .browser_view()
                                                .completion
                                                .presentation
                                                .selected
                                                .unwrap_or(0);
                                            app.accept_transfer_path_candidate(index, window, cx)
                                        })
                                    })
                                })
                                .on_escape(move |window, cx| {
                                    escape.update(cx, |panel, cx| {
                                        panel.with_app(cx, |app, cx| {
                                            app.escape_transfer_path_completion(window, cx)
                                        })
                                    })
                                })
                        }),
                )
                .into_any_element()
        });

    use nyaterm_file_browser_gpui::transfer_view::navigation::{PathBarProps, path_bar};
    path_bar(
        PathBarProps {
            palette,
            metrics,
            current_browser_path,
            home_dir: &browser.home_dir,
            display_browser_path,
            panel_width: chrome.panel_width,
            transparent_surface: chrome.transparent_surface,
            surface: chrome.surface,
            path_editing: browser.path_editing,
            path_input,
            expanded_children_path: browser.expanded_children_path.clone(),
            is_current_favorite,
            history_paths,
            completion: &browser.path_completion,
            completion_scroll: &browser.path_completion_scroll,
            completion_height,
        },
        cx,
    )
}
impl NyaTermApp {
    pub(super) fn copy_current_transfer_browser_path(&mut self, cx: &mut Context<Self>) {
        let path = normalized_transfer_browser_path(self.transfer.browser_view().path);
        self.copy_text_with_feedback("copy-directory-path", path.clone(), cx);
        self.shell
            .set_status("copied current remote directory".to_string());
        self.transfer
            .set_browser_status(truncate_preview(&path, 92));
        cx.notify();
    }

    pub(in crate::features) fn close_transfer_browser_path_menu(&mut self, cx: &mut Context<Self>) {
        self.transfer.close_browser_path_menu();
        self.defer_transfer_panel_snapshot_flush(cx);
        cx.notify();
    }

    pub(super) fn open_transfer_browser_breadcrumb_overflow(
        &mut self,
        segments: Vec<TransferBrowserBreadcrumbSegment>,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        self.transfer
            .open_browser_path_menu(TransferBrowserPathMenuState {
                session_id: self.session.active_id_owned(),
                x: event.position.x,
                y: event.position.y,
                kind: TransferBrowserPathMenuKind::Overflow { segments },
            });
        cx.notify();
    }

    pub(super) fn open_transfer_browser_children_menu(
        &mut self,
        path: String,
        branch_child_path: Option<String>,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        let path = normalized_transfer_browser_path(&path);
        let current_path = normalized_transfer_browser_path(self.transfer.browser_view().path);
        let status = if path == current_path {
            TransferBrowserChildrenMenuStatus::Ready(transfer_browser_child_directories(
                self.transfer.browser_view().entries,
                self.settings.summary().ui_file_explorer_show_hidden_files,
            ))
        } else {
            TransferBrowserChildrenMenuStatus::Loading
        };
        self.transfer
            .open_browser_path_menu(TransferBrowserPathMenuState {
                session_id: self.session.active_id_owned(),
                x: event.position.x,
                y: event.position.y,
                kind: TransferBrowserPathMenuKind::Children {
                    path: path.clone(),
                    branch_child_path,
                    request_id: None,
                    status,
                },
            });
        if path != current_path {
            self.start_transfer_browser_children_job(path, cx);
        } else {
            cx.notify();
        }
    }

    fn retry_transfer_browser_children_menu(&mut self, cx: &mut Context<Self>) {
        let path = self
            .transfer
            .browser_view()
            .path_menu
            .as_ref()
            .and_then(|menu| match &menu.kind {
                TransferBrowserPathMenuKind::Children { path, .. } => Some(path.clone()),
                TransferBrowserPathMenuKind::Overflow { .. } => None,
            });
        if let Some(path) = path {
            self.start_transfer_browser_children_job(path, cx);
        }
    }

    pub(in crate::features) fn transfer_browser_path_menu_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let menu = self.transfer.browser_view().path_menu.clone().unwrap_or(
            TransferBrowserPathMenuState {
                session_id: None,
                x: px(8.),
                y: px(8.),
                kind: TransferBrowserPathMenuKind::Overflow {
                    segments: Vec::new(),
                },
            },
        );
        let preferred_height = match &menu.kind {
            TransferBrowserPathMenuKind::Overflow { segments } => 16. + segments.len() as f32 * 28.,
            TransferBrowserPathMenuKind::Children { status, .. } => match status {
                TransferBrowserChildrenMenuStatus::Ready(entries) => {
                    if entries.is_empty() {
                        56.
                    } else {
                        16. + entries.len() as f32 * 28.
                    }
                }
                TransferBrowserChildrenMenuStatus::Loading => 56.,
                TransferBrowserChildrenMenuStatus::Error(_) => 112.,
            },
        };
        let content_height = preferred_height;
        let preferred_height = preferred_height.min(324.);
        let viewport = window.viewport_size();
        let (viewport_w, viewport_h) = (f32::from(viewport.width), f32::from(viewport.height));
        let font = self.gpui_ui_font().font();
        let padding = f32::from(window.rem_size()) / 4.;
        // The scrollbar overlays the viewport; leave room in the content instead
        // of reserving a second scrollbar gutter on the scrolling element.
        let scrollbar_clearance =
            if content_height > preferred_height.min((viewport_h - 16.).max(80.)) {
                12.
            } else {
                0.
            };
        let menu_width =
            transfer_browser_path_menu_width(&menu.kind, &font, scrollbar_clearance, window);
        let (menu_x, menu_y, menu_max_height) = transfer_menu_position(
            f32::from(menu.x),
            f32::from(menu.y),
            menu_width,
            preferred_height,
            viewport_w,
            viewport_h,
        );
        let menu_height = preferred_height.min(menu_max_height);
        let scroll = self.transfer.browser_view().path_menu_scroll.clone();

        let content = match menu.kind {
            TransferBrowserPathMenuKind::Overflow { segments } => {
                path_menu_entries(palette, segments, None, cx).into_any_element()
            }
            TransferBrowserPathMenuKind::Children {
                branch_child_path,
                status,
                ..
            } => match status {
                TransferBrowserChildrenMenuStatus::Loading => div()
                    .px_2()
                    .py_2()
                    .text_xs()
                    .truncate()
                    .text_color(rgb(palette.text_muted))
                    .child(t!("fileExplorer.loadingChildDirectories"))
                    .into_any_element(),
                TransferBrowserChildrenMenuStatus::Error(error) => div()
                    .px_2()
                    .py_2()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .truncate()
                            .text_color(rgb(palette.danger))
                            .child(t!("fileExplorer.childDirectoriesFailed")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .truncate()
                            .text_color(rgb(palette.text_muted))
                            .child(transfer_browser_path_menu_label(&truncate_preview(
                                &error, 120,
                            ))),
                    )
                    .child(
                        div()
                            .id(SharedString::from("transfer-browser-path-menu-retry"))
                            .h(px(26.))
                            .px_2()
                            .rounded(radius::SMALL)
                            .flex()
                            .items_center()
                            .text_xs()
                            .text_color(rgb(palette.link))
                            .cursor_pointer()
                            .hover(|this| this.bg(rgb(palette.hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.retry_transfer_browser_children_menu(cx);
                                this.defer_transfer_panel_snapshot_flush(cx);
                            }))
                            .child(t!("common.retry")),
                    )
                    .into_any_element(),
                TransferBrowserChildrenMenuStatus::Ready(entries) if entries.is_empty() => div()
                    .px_2()
                    .py_2()
                    .text_xs()
                    .truncate()
                    .text_color(rgb(palette.text_muted))
                    .child(t!("fileExplorer.noChildDirectories"))
                    .into_any_element(),
                TransferBrowserChildrenMenuStatus::Ready(entries) => {
                    let segments = entries
                        .into_iter()
                        .map(|entry| TransferBrowserBreadcrumbSegment {
                            label: entry.name,
                            path: entry.path,
                        })
                        .collect();
                    path_menu_entries(palette, segments, branch_child_path.as_deref(), cx)
                        .into_any_element()
                }
            },
        };

        div()
            .id(SharedString::from("transfer-browser-path-menu-overlay"))
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .right_0()
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.close_transfer_browser_path_menu(cx);
            }))
            .child(
                menu_input_boundary(
                    div()
                        .id(SharedString::from("transfer-browser-path-menu"))
                        .debug_selector(|| "transfer-browser-path-menu".to_string())
                        .absolute()
                        .top(px(menu_y))
                        .left(px(menu_x))
                        .w(px(menu_width))
                        .h(px(menu_height))
                        .rounded(radius::CONTROL)
                        .border_1()
                        .border_color(rgb(palette.border))
                        .bg(self.shell_surface_color(palette.bg))
                        .shadow_lg()
                        .font(font),
                )
                .child(
                    div()
                        .id("transfer-browser-path-menu-scroll")
                        .debug_selector(|| "transfer-browser-path-menu-scroll".to_string())
                        .h_full()
                        .w_full()
                        .overflow_y_scroll()
                        .track_scroll(&scroll)
                        .p(px(padding))
                        .pr(px(padding + scrollbar_clearance))
                        .child(content),
                )
                .vertical_scrollbar(&scroll),
            )
    }

    pub(super) fn send_current_transfer_browser_path_to_terminal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_transfer_path_to_terminal(
            super::terminal_directory::TransferPathSource::Current,
            window,
            cx,
        );
    }

    pub(in crate::features) fn begin_transfer_browser_path_edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(session_id) = self.session.active_id_owned()
            && self.transfer.cancel_browser_auto_cwd_sync(&session_id)
        {
            self.transfer.defer_browser_cwd_sync();
        }
        let path = normalized_transfer_browser_path(self.transfer.browser_view().path);
        self.transfer.begin_browser_path_edit(path);
        let anchor = nyaterm_files::sftp::RemoteFilePath {
            mtp_object: None,
            display_path: self.transfer.browser_view().path.clone(),
            raw_path_token: self.transfer.browser_view().raw_path_token.clone(),
        };
        self.transfer.path_completion_mut().begin(anchor);
        self.forget_text_inputs("transfer.browser.path");
        self.start_transfer_browser_home_dir_job(cx);
        let field = self.text_input(
            "transfer.browser.path",
            &self.transfer.browser_view().path_draft.clone(),
            TextInputSetup::placeholder(t!("fileExplorer.editPath")),
            cx,
        );
        field.update(cx, |field, cx| field.enable_position_tracking(cx));
        self.transfer.path_completion_mut().subscription = Some(cx.subscribe(
            &field,
            |app, _, event: &nyaterm_ui::NyaInputPositionChanged, cx| {
                if !app.transfer.browser_view().path_editing {
                    return;
                }
                if !event.0 {
                    app.transfer.path_completion_mut().hide();
                    app.transfer.path_completion_mut().suppressed = false;
                    app.defer_transfer_panel_snapshot_flush(cx);
                } else if !app.transfer.browser_view().completion.suppressed {
                    app.refresh_transfer_path_completion(cx);
                }
            },
        ));
        window.focus(&field.read(cx).focus_handle(), cx);
        // The input is not in the window's dispatch tree until the next paint.
        // Set its selection directly instead of dispatching SelectAll too early.
        field.update(cx, |field, cx| {
            field.select_all_with_cursor_at_end(window, cx)
        });
        cx.notify();
    }

    pub(in crate::features) fn cancel_transfer_browser_path_edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.transfer.browser_view().path_editing {
            return;
        }
        self.transfer.cancel_browser_path_edit();
        if self.transfer.take_pending_cwd_sync() {
            self.sync_transfer_browser_to_cwd(crate::models::TransferCwdSyncReason::Automatic, cx);
        }
        self.forget_text_inputs("transfer.browser.path");
        self.restore_transfer_browser_focus(window, cx);
        cx.notify();
    }

    pub(in crate::features::pages::transfers) fn restore_transfer_browser_focus(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = if self.settings.summary().ui_file_explorer_view_mode
            == nyaterm_core::TransferBrowserViewMode::Tree
        {
            self.transfer.tree_focus()
        } else {
            self.transfer.browser_view().focus
        };
        window.focus(focus, cx);
    }

    pub(in crate::features) fn apply_transfer_browser_path_input(
        &mut self,
        text: String,
        cx: &mut Context<Self>,
    ) {
        if !self.transfer.browser_view().path_editing {
            return;
        }

        self.transfer.update_browser_path_draft(text.clone());
        if let Some(field) = self.existing_text_input("transfer.browser.path")
            && field.read(cx).value(cx) != text
        {
            field.update(cx, |field, cx| field.set_content_silent(&text, cx));
        }
        self.transfer.path_completion_mut().changed();
        self.refresh_transfer_path_completion(cx);
        cx.notify();
    }

    pub(in crate::features) fn submit_transfer_browser_path_edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.submit_completed_transfer_path(window, cx);
    }
}

use nyaterm_file_browser_gpui::transfer_view::navigation::{
    display_transfer_browser_home_path, transfer_browser_child_directories,
    transfer_browser_path_menu_entries, transfer_browser_path_menu_label,
    transfer_browser_path_menu_width,
};
use nyaterm_ui::file_navigation::PathMetrics as TransferBrowserPathMetrics;
fn path_menu_entries(
    palette: crate::theme::ThemePalette,
    segments: Vec<TransferBrowserBreadcrumbSegment>,
    branch_child_path: Option<&str>,
    cx: &mut Context<NyaTermApp>,
) -> impl IntoElement {
    let app = cx.weak_entity();
    transfer_browser_path_menu_entries(
        palette,
        segments,
        branch_child_path,
        std::rc::Rc::new(move |path, window, cx| {
            app.update(cx, |this, cx| {
                window.focus(this.transfer.browser_view().focus, cx);
                this.close_transfer_browser_path_menu(cx);
                this.open_transfer_browser_directory(path, window, cx);
                this.defer_transfer_panel_snapshot_flush(cx);
            })
            .ok();
        }),
    )
}
