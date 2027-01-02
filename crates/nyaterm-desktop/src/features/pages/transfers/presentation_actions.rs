use super::panel::TransferPanel;
use gpui::{Context, MouseButton, MouseDownEvent, Window, px};
use nyaterm_file_browser_gpui::transfer_view::actions::{BrowserAction, BrowserViewHost};

impl TransferPanel {
    pub(super) fn capture_browser_mouse_down(
        &self,
        cx: &Context<Self>,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut gpui::App) + 'static {
        let browser = &self.snapshot().expect("transfer snapshot").browser;
        let target = browser.toolbar_target.clone();
        cx.listener(
            move |panel, event: &MouseDownEvent, _, cx| match event.button {
                MouseButton::Right => {
                    panel.with_app(cx, |app, cx| app.begin_transfer_browser_context_menu(cx))
                }
                MouseButton::Middle => {
                    let Some(snapshot) = panel.snapshot() else {
                        cx.stop_propagation();
                        return;
                    };
                    // Overlay scrollbars only consume left presses. Exclude their tracks
                    // before either the underlying row or the background sees the click.
                    let browser = &snapshot.browser;
                    let width = nyaterm_ui::NyaHorizontalScrollbar::height();
                    let tree = browser.view_mode == nyaterm_core::TransferBrowserViewMode::Tree;
                    let vertical = if tree {
                        &browser.tree.scroll
                    } else {
                        &browser.list_scroll
                    };
                    let bounds = if tree {
                        vertical.0.borrow().base_handle.bounds()
                    } else {
                        browser.horizontal_scroll.bounds()
                    };
                    if (!tree
                        && browser.horizontal_scroll.max_offset().x > px(0.)
                        && event.position.y >= bounds.bottom() - width)
                        || (vertical.is_scrolled_to_end().is_some()
                            && event.position.x >= bounds.right() - width)
                        || !panel
                            .app_handle()
                            .upgrade()
                            .is_some_and(|app| app.read(cx).file_toolbar_target_is_current(&target))
                    {
                        cx.stop_propagation();
                    }
                }
                _ => {}
            },
        )
    }
}

impl BrowserViewHost for TransferPanel {
    fn dispatch_browser(
        &mut self,
        action: BrowserAction<'_>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| match action {
            BrowserAction::EntryMouseMove { key, event } => {
                app.handle_transfer_browser_entry_mouse_move(key.to_owned(), event, cx)
            }
            BrowserAction::EntryMouseUp(event) => {
                app.finish_transfer_browser_selection_drag(event, cx)
            }
            BrowserAction::EntryMouseUpOutside { key } => {
                app.transfer.consume_browser_selection_click(key);
            }
            BrowserAction::NameClick { key, event } => {
                app.schedule_transfer_browser_name_rename(key.to_owned(), event, cx)
            }
            BrowserAction::SuppressContext => app.suppress_transfer_browser_context_menu(cx),
            BrowserAction::BeginContext => app.begin_transfer_browser_context_menu(cx),
            action => {
                let Some(window) = window else {
                    return;
                };
                match action {
                    BrowserAction::Favorites(event) => {
                        app.open_transfer_browser_favorites_menu(event, window, cx)
                    }
                    BrowserAction::CancelPath => app.cancel_transfer_browser_path_edit(window, cx),
                    BrowserAction::AcceptCandidate(index, expected_path) => {
                        if app
                            .transfer
                            .browser_view()
                            .completion
                            .presentation
                            .candidates
                            .get(index)
                            .is_some_and(|c| &c.path == expected_path)
                        {
                            app.accept_transfer_path_candidate(index, window, cx);
                        }
                    }
                    BrowserAction::EditPath => app.begin_transfer_browser_path_edit(window, cx),
                    BrowserAction::OpenPath(path) => {
                        app.open_transfer_browser_directory(path, window, cx)
                    }
                    BrowserAction::History(path) => {
                        app.transfer.dismiss_browser_path_edit();
                        app.open_transfer_browser_directory(path, window, cx);
                        app.restore_transfer_browser_focus(window, cx);
                    }
                    BrowserAction::Children(path, branch, event) => {
                        window.focus(app.transfer.browser_view().focus, cx);
                        app.open_transfer_browser_children_menu(path, branch, event, cx);
                    }
                    BrowserAction::Overflow(segments, event) => {
                        window.focus(app.transfer.browser_view().focus, cx);
                        app.open_transfer_browser_breadcrumb_overflow(segments, event, cx);
                    }
                    BrowserAction::UploadMenu(event) => {
                        app.open_transfer_browser_upload_menu(event, cx)
                    }
                    BrowserAction::SendPathToTerminal(path) => {
                        if app.transfer_context_terminal_available() {
                            app.send_transfer_path_to_terminal(
                                super::terminal_directory::TransferPathSource::MiddleClick(path),
                                window,
                                cx,
                            );
                        }
                    }
                    BrowserAction::ParentOpen => app.open_transfer_parent_directory(window, cx),
                    BrowserAction::ParentContext => {
                        app.prepare_transfer_browser_parent_context_menu(window, cx)
                    }
                    BrowserAction::EntryMouseDown { key, event } => app
                        .handle_transfer_browser_entry_mouse_down(
                            key.to_owned(),
                            event,
                            window,
                            cx,
                        ),
                    BrowserAction::EntryClick { key, event } => app
                        .select_transfer_browser_entry_from_click(
                            key.to_owned(),
                            event,
                            window,
                            cx,
                        ),
                    BrowserAction::EntryContext { key } => {
                        app.prepare_transfer_browser_entry_context_menu(key.to_owned(), window, cx)
                    }
                    BrowserAction::RenameDoubleClick { key } => app
                        .open_transfer_browser_entry_from_double_click(key.to_owned(), window, cx),
                    BrowserAction::RenameKey(event) => {
                        app.handle_transfer_rename_key_down(event, window, cx)
                    }
                    BrowserAction::TreeClick { key, event } => {
                        let modifiers = event.modifiers();
                        app.select_transfer_tree_row(
                            key.to_owned(),
                            modifiers.platform || modifiers.control,
                            modifiers.shift,
                            window,
                            cx,
                        );
                        if event.click_count() == 2 {
                            app.double_click_transfer_tree_row(window, cx);
                        }
                    }
                    BrowserAction::TreeExpand { key } => {
                        app.select_transfer_tree_row(key.to_owned(), false, false, window, cx);
                        app.expand_transfer_tree_row(key, None, cx);
                    }
                    BrowserAction::TreeContext { key, root } => {
                        if root {
                            app.prepare_transfer_tree_current_context_menu(window, cx);
                        } else {
                            app.prepare_transfer_tree_entry_context_menu(
                                key.to_owned(),
                                window,
                                cx,
                            );
                        }
                    }
                    BrowserAction::CurrentContext => {
                        app.prepare_transfer_tree_current_context_menu(window, cx)
                    }
                    BrowserAction::KeyDown(event) => {
                        app.handle_transfer_browser_key_down(event, window, cx);
                    }
                    _ => unreachable!("windowless actions handled above"),
                }
            }
        });
    }
}

use nyaterm_file_browser_gpui::transfer_view::actions::{TransferQueueAction, TransferQueueHost};
impl TransferQueueHost for TransferPanel {
    fn dispatch_queue(
        &mut self,
        action: TransferQueueAction<'_>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if matches!(action, TransferQueueAction::Toggle) {
            self.toggle_queue(cx);
            return;
        }
        self.with_app(cx, |app, cx| match action {
            TransferQueueAction::PauseAll => app.pause_all_transfer_jobs(cx),
            TransferQueueAction::ResumeAll => app.resume_all_transfer_jobs(cx),
            TransferQueueAction::CancelAll => app.cancel_all_transfer_jobs(cx),
            TransferQueueAction::ClearCompleted => app.clear_completed_transfer_jobs(cx),
            TransferQueueAction::ClearStopped => app.clear_stopped_transfer_jobs(cx),
            TransferQueueAction::RevealDownloadDirectory => app.reveal_transfer_download_dir(cx),
            action => {
                let Some(window) = window else {
                    return;
                };
                match action {
                    TransferQueueAction::Focus => {
                        window.focus(app.transfer.queue_focus(), cx);
                        cx.notify();
                    }
                    TransferQueueAction::Select(id) => {
                        window.focus(app.transfer.queue_focus(), cx);
                        app.select_transfer_job(id.to_owned(), cx);
                    }
                    TransferQueueAction::Context { id, event } => {
                        app.open_transfer_job_menu(id.to_owned(), event, window, cx)
                    }
                    TransferQueueAction::KeyDown(event) => {
                        app.handle_transfer_queue_key_down(event, window, cx)
                    }
                    _ => unreachable!("windowless actions handled above"),
                }
            }
        });
    }
}
