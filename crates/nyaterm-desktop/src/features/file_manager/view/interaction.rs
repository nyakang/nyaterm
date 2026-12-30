use super::FileManagerNameKind;
use crate::features::file_manager::pane::{PaneEndpoint, PaneId};
use crate::features::file_manager::workspace::FileManagerWorkspace;
use crate::features::transfers::file_open::FileOpenMode;
use crate::features::transfers::file_operations::{FileTransferIntent, FileTransferOperation};
use gpui::{Context, KeyDownEvent, Modifiers, Render, Window, div, prelude::*};
use nyaterm_core::FileExplorerTypingMode;
use nyaterm_files::file_browser::file_browser_copy_destination_invalid;
use nyaterm_files::sftp::{RemoteFilePath, SftpFileEntry};
use nyaterm_i18n::t;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

#[derive(Clone)]
pub(super) struct FileManagerDragPayload {
    pub manager_id: String,
    pub pane_id: PaneId,
    pub access_generation: Option<u64>,
    pub endpoint: PaneEndpoint,
    pub entries: Vec<SftpFileEntry>,
    pub feedback: Rc<Cell<FileTransferOperation>>,
    pub valid_target: Rc<Cell<bool>>,
    pub same_pane_target: Rc<Cell<bool>>,
}

pub(super) fn drag_operation(same_pane: bool, modifiers: Modifiers) -> FileTransferOperation {
    let copy = if cfg!(target_os = "macos") {
        modifiers.alt
    } else {
        modifiers.control
    };
    let moving = if cfg!(target_os = "macos") {
        modifiers.platform
    } else {
        modifiers.shift
    };
    if copy {
        FileTransferOperation::Copy
    } else if moving || same_pane {
        FileTransferOperation::Move
    } else {
        FileTransferOperation::Copy
    }
}

pub(super) fn accepts_drop(
    payload: &FileManagerDragPayload,
    endpoint: &PaneEndpoint,
    directory: &RemoteFilePath,
    writable: bool,
) -> bool {
    writable
        && !directory.display_path.is_empty()
        && !matches!(endpoint, PaneEndpoint::OfflineConnection(_))
        && !payload.entries.is_empty()
        && payload.entries.iter().all(|entry| {
            !nyaterm_files::file_browser::file_browser_path_is_root(
                payload.endpoint.kind(),
                &entry.path,
            ) && (payload.endpoint != *endpoint
                || !file_browser_copy_destination_invalid(
                    endpoint.kind(),
                    &entry.path,
                    &nyaterm_files::file_browser::file_browser_join(
                        endpoint.kind(),
                        &directory.display_path,
                        &entry.name,
                    ),
                    entry.is_directory(),
                ))
        })
}

impl FileManagerWorkspace {
    fn handle_typeahead_text(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let selecting = self.read_app(cx, |app| {
            app.settings.summary().ui_file_explorer_typing_mode == FileExplorerTypingMode::Select
        });
        if !selecting {
            return false;
        }

        let visible = self.current_visible(self.active, cx);
        let now = Instant::now();
        let restarted = self.pane_mut(self.active).typeahead.push(text, now);
        let query = self.pane(self.active).typeahead.query().to_string();
        let current = self
            .active_pane()
            .selected_path
            .as_deref()
            .and_then(|key| visible.iter().position(|entry| entry.matches_identity(key)));
        let start = if restarted {
            0
        } else {
            current.map(|index| index + 1).unwrap_or(0)
        };
        let match_index = (0..visible.len()).find_map(|offset| {
            let index = (start + offset) % visible.len().max(1);
            visible
                .get(index)
                .filter(|entry| {
                    crate::features::file_typeahead::name_matches_prefix(&entry.name, &query)
                })
                .map(|_| index)
        });
        if let Some(index) = match_index {
            let identity = visible[index].identity_key();
            let pane = self.pane_mut(self.active);
            pane.select_visible(identity, false, false, &visible);
            pane.list_scroll
                .scroll_to_item(index + 1, gpui::ScrollStrategy::Nearest);
            window.focus(&pane.focus, cx);
        } else if !restarted {
            self.pane_mut(self.active).typeahead.clear();
            let _ = self.pane_mut(self.active).typeahead.push(text, now);
        }
        cx.notify();
        true
    }

    /// Hand a keystroke back to an open path editor whose field lost focus.
    ///
    /// Without this the key would fall through to the list shortcuts and a
    /// printable character would open the search instead of typing.
    fn route_key_to_path_editor(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.active_pane().path_editing {
            return false;
        }
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            self.escape_path_completion(self.active, window, cx);
        } else if !event.keystroke.modifiers.modified() && key == "f2" {
            self.open_name_dialog(self.active, FileManagerNameKind::Rename, window, cx);
        } else {
            let handle = self
                .inputs(self.active)
                .path
                .read(cx)
                .component_focus_handle(cx);
            window.focus(&handle, cx);
        }
        cx.stop_propagation();
        true
    }

    pub(super) fn handle_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focused_input = self.focused_input_pane(window, cx);
        if let Some(pane) = focused_input {
            self.active = pane;
        }
        if focused_input.is_none() && self.route_key_to_path_editor(event, window, cx) {
            return;
        }
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        let primary = if cfg!(target_os = "macos") {
            modifiers.platform
        } else {
            modifiers.control
        };
        if primary && key == "l" {
            self.begin_path_edit(self.active, window, cx);
            cx.stop_propagation();
            return;
        }
        if primary && key == "f" {
            self.focus_search(self.active, None, window, cx);
            cx.stop_propagation();
            return;
        }
        if focused_input.is_some() {
            if key == "escape" && self.active_pane().path_editing {
                self.escape_path_completion(self.active, window, cx);
                cx.stop_propagation();
            } else if key == "escape" {
                self.clear_or_close_search(self.active, window, cx);
                cx.stop_propagation();
            } else if !modifiers.modified() && key == "f2" {
                // Function keys are not text input: renaming must still
                // work while the search or path field holds focus, e.g.
                // right after Ctrl+F. Without this the key is swallowed
                // here and F2 silently does nothing.
                self.open_name_dialog(self.active, FileManagerNameKind::Rename, window, cx);
                cx.stop_propagation();
            }
            return;
        }
        if !modifiers.modified() && self.handle_path_menu_key(key, window, cx) {
            cx.stop_propagation();
            return;
        }
        if primary && !modifiers.alt && !modifiers.shift && matches!(key, "c" | "x" | "v") {
            self.clipboard_action(key, window, cx);
        } else if primary && key == "a" {
            let visible = self.current_visible(self.active, cx);
            self.pane_mut(self.active).select_all(&visible);
        } else if modifiers.alt && matches!(key, "left" | "right") {
            if let Some(path) =
                self.pane_mut(self.active)
                    .history_path(if key == "left" { -1 } else { 1 })
            {
                self.navigate_to(self.active, path, window, cx);
            }
        } else if matches!(key, "up" | "down" | "home" | "end") && !primary && !modifiers.alt {
            let visible = self.current_visible(self.active, cx);
            if !visible.is_empty() {
                let current =
                    self.active_pane().selected_path.as_deref().and_then(|key| {
                        visible.iter().position(|entry| entry.matches_identity(key))
                    });
                let index = match key {
                    "home" => 0,
                    "end" => visible.len() - 1,
                    "up" => current.unwrap_or(1).saturating_sub(1),
                    _ => current
                        .map(|index| (index + 1).min(visible.len() - 1))
                        .unwrap_or(0),
                };
                let pane = self.pane_mut(self.active);
                pane.select_visible(
                    visible[index].identity_key(),
                    false,
                    modifiers.shift,
                    &visible,
                );
                pane.list_scroll
                    .scroll_to_item(index + 1, gpui::ScrollStrategy::Nearest);
            }
        } else if !modifiers.modified() {
            match key {
                "tab" => self.focus_pane(self.active.other(), window, cx),
                "enter" => self.open_current(FileOpenMode::Default, window, cx),
                "backspace" => self.navigate_parent(self.active, window, cx),
                "f2" => self.open_name_dialog(self.active, FileManagerNameKind::Rename, window, cx),
                "f3" => self.open_current(FileOpenMode::Preview, window, cx),
                "f4" => self.open_current(FileOpenMode::Edit, window, cx),
                "f5" => self.send_transfer(FileTransferOperation::Copy, window, cx),
                "f6" => self.send_transfer(FileTransferOperation::Move, window, cx),
                "f7" => self.open_name_dialog(self.active, FileManagerNameKind::Folder, window, cx),
                "delete" => self.delete_selection(window, cx),
                "escape" => {
                    self.pane_mut(self.active).path_menu = None;
                    self.pane_mut(self.active).clear_selection();
                }
                _ => {
                    if !modifiers.function
                        && let Some(text) =
                            event.keystroke.key_char.as_deref().filter(|text| {
                                !text.is_empty() && !text.chars().any(char::is_control)
                            })
                    {
                        if !self.handle_typeahead_text(text, window, cx) {
                            self.focus_search(self.active, Some(text.to_string()), window, cx);
                        }
                    } else if key == "space" {
                        if !self.handle_typeahead_text(" ", window, cx) {
                            self.focus_search(self.active, Some(" ".into()), window, cx);
                        }
                    } else {
                        return;
                    }
                }
            }
        } else if modifiers.shift
            && !modifiers.control
            && !modifiers.platform
            && !modifiers.alt
            && !modifiers.function
        {
            if let Some(text) = event
                .keystroke
                .key_char
                .as_deref()
                .filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
            {
                self.focus_search(self.active, Some(text.to_string()), window, cx);
            } else {
                return;
            }
        } else {
            return;
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn clipboard_action(&self, key: &str, window: &Window, cx: &mut Context<Self>) {
        let selection = self.selection(self.active);
        let paste = key == "v";
        let cut = key == "x";
        self.dispatch_app(window, cx, move |app, _, cx| {
            if paste {
                app.paste_file_clipboard(selection.endpoint, selection.directory, cx);
            } else {
                app.capture_file_clipboard(selection.endpoint, selection.entries, cut, cx);
            }
        });
    }

    pub(super) fn current_visible(
        &mut self,
        pane: PaneId,
        cx: &mut Context<Self>,
    ) -> std::sync::Arc<[SftpFileEntry]> {
        let show_hidden = self.read_app(cx, |app| {
            app.settings.summary().ui_file_explorer_show_hidden_files
        });
        if let Some((key, entries)) = self.pane_mut(pane).request_projection(show_hidden) {
            let projection_key = key.clone();
            let task = cx.background_executor().spawn(async move {
                crate::features::transfers::BrowserFilterCache::project(&projection_key, &entries)
            });
            cx.spawn(async move |workspace, cx| {
                let entries = task.await;
                let _ = workspace.update(cx, |workspace, cx| {
                    let hidden = workspace.read_app(cx, |app| {
                        app.settings.summary().ui_file_explorer_show_hidden_files
                    });
                    if workspace
                        .pane_mut(pane)
                        .finish_projection(key, entries, hidden)
                    {
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        self.pane_mut(pane).visible_entries(show_hidden)
    }

    pub(super) fn navigate_to(
        &mut self,
        pane: PaneId,
        path: RemoteFilePath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_pane(pane, window, cx);
        self.pane_mut(pane).path_editing = false;
        self.pane_mut(pane).path_menu = None;
        let endpoint = self.pane(pane).endpoint.clone();
        let id = self.id.clone();
        self.dispatch_app(window, cx, move |app, _, cx| {
            if app
                .file_manager
                .workspace(&id)
                .is_some_and(|workspace| workspace.read(cx).pane(pane).endpoint == endpoint)
            {
                app.navigate_file_manager_pane(id, pane, path, cx);
            }
        });
    }

    pub(super) fn navigate_parent(
        &mut self,
        pane: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = self.pane(pane);
        let path = if state.endpoint.kind()
            == nyaterm_files::file_browser::FileBrowserBackendKind::Remote
        {
            match state.path.parent() {
                Ok(path) => path,
                Err(_) => return,
            }
        } else {
            RemoteFilePath::new(nyaterm_files::file_browser::file_browser_parent(
                state.endpoint.kind(),
                &state.path.display_path,
            ))
        };
        self.navigate_to(pane, path, window, cx);
    }

    fn open_current(&mut self, mode: FileOpenMode, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.active_pane();
        if let Some(entry) = pane
            .selected_path
            .as_deref()
            .and_then(|key| {
                pane.entries
                    .iter()
                    .find(|entry| entry.matches_identity(key))
            })
            .cloned()
        {
            self.open_entry(self.active, entry, mode, window, cx);
        }
    }

    pub(super) fn open_entry(
        &mut self,
        pane: PaneId,
        entry: SftpFileEntry,
        mode: FileOpenMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .pane(pane)
            .pending_links
            .contains(&entry.identity_key())
        {
            return;
        }
        if entry.is_directory() {
            self.navigate_to(pane, entry.remote_path(), window, cx);
        } else {
            let endpoint = self.pane(pane).endpoint.clone();
            self.dispatch_app(window, cx, move |app, window, cx| {
                app.open_file_for_endpoint(endpoint, entry, mode, window, cx)
            });
        }
    }

    pub(super) fn drop_files(
        &self,
        payload: &FileManagerDragPayload,
        pane: PaneId,
        directory: RemoteFilePath,
        writable: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let endpoint = self.pane(pane).endpoint.clone();
        if self.pane(pane).disconnected || !accepts_drop(payload, &endpoint, &directory, writable) {
            return;
        }
        let operation = drag_operation(
            payload.manager_id == self.id && payload.pane_id == pane,
            window.modifiers(),
        );
        let intent = FileTransferIntent {
            source: payload.endpoint.clone(),
            entries: payload.entries.clone(),
            target: endpoint,
            target_directory: directory,
            operation,
        };
        let id = self.id.clone();
        let generation = payload.access_generation;
        self.dispatch_app(window, cx, move |app, _, cx| {
            if intent
                .source
                .session_id()
                .is_some_and(|id| app.file_access_generation(id) != generation)
            {
                return;
            }
            app.submit_file_transfer(id, intent, cx)
        });
    }

    pub(super) fn drop_external_files(
        &self,
        paths: &gpui::ExternalPaths,
        pane: PaneId,
        directory: RemoteFilePath,
        writable: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let endpoint = self.pane(pane).endpoint.clone();
        let paths = paths.paths().to_vec();
        let disconnected = self.pane(pane).disconnected;
        self.dispatch_app(window, cx, move |app, _, cx| {
            if disconnected || !writable {
                app.report_transfer_entry_error(
                    "drop-upload",
                    endpoint.kind(),
                    &anyhow::Error::new(if disconnected {
                        nyaterm_files::file_browser::FileTransferEntryError::Unavailable
                    } else {
                        nyaterm_files::file_browser::FileTransferEntryError::InvalidDestination
                    }),
                    cx,
                );
            } else {
                app.upload_external_paths_to_endpoint(endpoint, directory, paths, cx);
            }
        });
    }
}

pub(super) struct FileManagerDragPreview {
    pub payload: FileManagerDragPayload,
}

impl Render for FileManagerDragPreview {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let operation =
            match drag_operation(self.payload.same_pane_target.get(), window.modifiers()) {
                FileTransferOperation::Copy => t!("fileManager.copy"),
                FileTransferOperation::Move => t!("fileManager.move"),
            };
        let validity = if self.payload.valid_target.get() {
            ""
        } else {
            " · ⊘"
        };
        div().px_2().py_1().text_xs().child(format!(
            "{operation} · {}{validity}",
            self.payload.entries.len()
        ))
    }
}
