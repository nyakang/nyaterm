use super::browser_filter::transfer_browser_search_text_for_key;
use gpui::{Context, KeyDownEvent, Window};
use nyaterm_core::FileExplorerTypingMode;
use std::time::Instant;

use crate::features::NyaTermApp;

impl NyaTermApp {
    fn handle_transfer_browser_typeahead_text(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.settings.summary().ui_file_explorer_typing_mode != FileExplorerTypingMode::Select {
            return false;
        }
        let visible = self.visible_transfer_browser_entries();
        let now = Instant::now();
        let restarted = self.transfer.push_browser_typeahead(text, now);
        let query = self.transfer.browser_typeahead_query().to_string();
        let current = self
            .transfer
            .browser_view()
            .selected_remote_path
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
            self.transfer
                .select_browser_entry(visible[index].identity_key());
            let parent_count = usize::from(
                !nyaterm_files::file_browser::navigation::browser_path_is_root(
                    &self.transfer.browser_view().path,
                ),
            );
            self.transfer.scroll_browser_to_item(index + parent_count);
            window.focus(self.transfer.browser_view().focus, cx);
        } else if !restarted {
            self.transfer.clear_browser_typeahead();
            let _ = self.transfer.push_browser_typeahead(text, now);
        }
        cx.stop_propagation();
        cx.notify();
        true
    }

    fn transfer_browser_file_shortcuts_available(&self) -> bool {
        let browser = self.transfer.browser_view();
        self.session
            .active_file_browser_backend()
            .is_some_and(|backend| {
                backend != nyaterm_files::file_browser::FileBrowserBackendKind::Local
            })
            && !browser.path_editing
            && !browser.search_expanded
            && !self.transfer.rename_dialog_is_open()
            && !self.transfer.path_prompt_is_open()
    }

    pub(in crate::features) fn upload_transfer_browser_files_shortcut(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if self.transfer_browser_file_shortcuts_available() {
            self.close_transfer_browser_upload_menu(cx);
            self.prompt_transfer_browser_upload_path(
                crate::models::TransferPathPromptKind::UploadFile,
                cx,
            );
        }
    }

    pub(in crate::features) fn download_transfer_browser_files_shortcut(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.transfer_browser_file_shortcuts_available()
            && !self.selected_transfer_entries().is_empty()
        {
            self.start_selected_sftp_download_jobs(window, cx);
        }
    }

    pub(in crate::features::pages::transfers) fn handle_transfer_browser_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "escape" && self.close_open_transfer_browser_menu(cx) {
            cx.stop_propagation();
            return;
        }
        // The input can propagate Backspace at offset zero. Never navigate while editing.
        if self.transfer.rename_dialog_is_open() {
            return;
        }
        if self.transfer.browser_view().path_editing || self.transfer.browser_view().search_expanded
        {
            return;
        }
        let keystroke = &event.keystroke;
        let modified_for_location = (keystroke.modifiers.platform || keystroke.modifiers.control)
            && !keystroke.modifiers.alt
            && !keystroke.modifiers.shift;
        if modified_for_location && keystroke.key.eq_ignore_ascii_case("l") {
            cx.stop_propagation();
            self.begin_transfer_browser_path_edit(window, cx);
            return;
        }

        if self.settings.summary().ui_file_explorer_view_mode
            == nyaterm_core::TransferBrowserViewMode::Tree
        {
            if let Some(text) = transfer_browser_search_text_for_key(event)
                && self.settings.summary().ui_file_explorer_typing_mode
                    == FileExplorerTypingMode::Select
            {
                if let Some(session) = self.session.active_id_owned() {
                    self.transfer
                        .typeahead_select_tree(&session, &text, Instant::now());
                    cx.stop_propagation();
                    cx.notify();
                }
                return;
            }
            self.handle_transfer_tree_key_down(event, window, cx);
            return;
        }

        if modified_for_location {
            match keystroke.key.to_ascii_lowercase().as_str() {
                "c" => self.capture_transfer_file_clipboard(false, cx),
                "x" => self.capture_transfer_file_clipboard(true, cx),
                "v" => self.paste_transfer_file_clipboard(window, cx),
                _ => {}
            }
            if matches!(keystroke.key.to_ascii_lowercase().as_str(), "c" | "x" | "v") {
                cx.stop_propagation();
                return;
            }
        }

        if let Some(text) = transfer_browser_search_text_for_key(event) {
            if self.handle_transfer_browser_typeahead_text(&text, window, cx) {
                return;
            }
            cx.stop_propagation();
            self.focus_transfer_browser_search(Some(text), window, cx);
            return;
        }

        let modified_for_select_all = (keystroke.modifiers.platform || keystroke.modifiers.control)
            && !keystroke.modifiers.alt
            && !keystroke.modifiers.shift;

        if modified_for_select_all && keystroke.key.eq_ignore_ascii_case("a") {
            cx.stop_propagation();
            self.select_all_visible_transfer_entries(cx);
            return;
        }

        let unmodified = !keystroke.modifiers.alt
            && !keystroke.modifiers.control
            && !keystroke.modifiers.platform
            && !keystroke.modifiers.shift;

        if unmodified && keystroke.key.eq_ignore_ascii_case("enter") {
            cx.stop_propagation();
            if let Some(entry) = self.selected_transfer_entry() {
                if entry.is_directory() {
                    self.open_transfer_browser_entry_directory(entry, window, cx);
                } else {
                    self.open_transfer_default(entry, window, cx);
                }
            } else {
                self.shell
                    .set_status("select a remote item before opening".to_string());
                cx.notify();
            }
            return;
        }

        if unmodified && keystroke.key.eq_ignore_ascii_case("backspace") {
            cx.stop_propagation();
            self.open_transfer_parent_directory(window, cx);
            return;
        }

        if unmodified && keystroke.key.eq_ignore_ascii_case("f5") {
            cx.stop_propagation();
            self.refresh_transfer_browser(window, cx);
            return;
        }

        if keystroke.key == "delete" && unmodified && !self.selected_transfer_entries().is_empty() {
            cx.stop_propagation();
            self.open_selected_transfer_delete_dialog(window, cx);
        }
    }

    /// Close whichever browser popup menu is open; false when none was.
    fn close_open_transfer_browser_menu(&mut self, cx: &mut Context<Self>) -> bool {
        let view = self.transfer.browser_view();
        let (upload, favorites, path) = (
            view.upload_menu.is_some(),
            view.favorites_menu.is_some(),
            view.path_menu.is_some(),
        );
        if upload {
            self.close_transfer_browser_upload_menu(cx);
        } else if favorites {
            self.close_transfer_browser_favorites_menu(cx);
        } else if path {
            self.close_transfer_browser_path_menu(cx);
        } else if self.transfer.transfer_job_menu().is_some() {
            self.close_transfer_job_menu(cx);
        } else {
            return false;
        }
        true
    }
}
