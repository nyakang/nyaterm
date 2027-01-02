use super::panel::{
    TransferBrowserPresentation, TransferChrome, TransferQueuePresentation, TransferSnapshot,
};
use super::transfer_browser_availability;
use crate::features::NyaTermApp;
use crate::models::{TransferJobRowSnapshot, TransferJobStatus};
use gpui::Context;
use std::sync::Arc;

impl NyaTermApp {
    /// Flush the transfers panel once the current effect cycle ends.
    ///
    /// `cx.listener` and `cx.processor` both lease `TransferPanel` for the whole
    /// callback -- GPUI takes the entity out of its map -- so a flush that ran inline
    /// would reach back for `panel.update` and double-lease it, which aborts the
    /// process rather than unwinding. Deferring returns the lease first and still
    /// lands before any paint, so the panel is never drawn stale. The two sibling
    /// panels reach their flushes the same way.
    pub(in crate::features) fn defer_transfer_panel_snapshot_flush(&self, cx: &mut Context<Self>) {
        self.defer_app_update(cx, |app, cx| {
            app.flush_transfer_panel_snapshot(cx);
        });
    }

    fn transfer_chrome(&self) -> TransferChrome {
        let palette = self.theme_palette();
        let viewport_width = self.shell.viewport_size().0;
        let panel_width = match self.panel_side_for_item(crate::models::NavItem::Transfers) {
            Some(crate::models::PanelSide::Right) => {
                let width = self.shell.right_panel_width().clamp(200., 720.);
                if !cfg!(target_os = "macos") && viewport_width < 768. {
                    width.min((viewport_width - 80.).max(120.))
                } else {
                    width
                }
            }
            _ => {
                let width = self.shell.left_panel_width().clamp(160., 720.);
                if !cfg!(target_os = "macos") && viewport_width < 1024. {
                    width.min((viewport_width - 80.).max(120.))
                } else {
                    width
                }
            }
        };
        let modern = self.workspace_modern_chrome();
        let panel_surface = if modern {
            palette.modern_island_surface()
        } else {
            palette.surface
        };
        TransferChrome {
            metrics: self.effective_ui_metrics(),
            modern,
            transparent_surface: self.shell_transparent_color(panel_surface),
            transparent_section_header: self.shell_transparent_color(if modern {
                panel_surface
            } else {
                palette.section_header
            }),
            surface: self.shell_surface_color(panel_surface),
            panel_width,
            ui_font_size: self.settings.summary().ui_font_size.clamp(12, 24) as f32,
            palette,
        }
    }

    /// Rebuild the transfers panel snapshot.
    ///
    /// Never called from a render. The panel used to be drawn by re-entering the app
    /// from the root's own render, which made a paint the reconciliation pump; this
    /// runs at the boundaries that change something instead -- every panel
    /// interaction (through `TransferPanel::with_app`), every store reply, the theme,
    /// the panel-stack transitions, and each coalesced transfer-event batch.
    ///
    /// Unconditional rather than key-compared. The two costly derivations are already
    /// memoised behind their real inputs -- the listing in the state's filter cache,
    /// which a progress batch never invalidates -- so a rebuild on the hot path is a
    /// refcount bump plus a handful of small clones. Comparing a key would mean
    /// hashing or cloning the very things the memo exists to avoid touching.
    pub(in crate::features) fn flush_transfer_panel_snapshot(&mut self, cx: &mut Context<Self>) {
        let snapshot = self.build_transfer_snapshot(cx);
        let panel = self.transfer_panel.clone();
        panel.update(cx, |panel, cx| panel.set_snapshot(snapshot, cx));
    }

    fn build_transfer_snapshot(&mut self, cx: &mut Context<Self>) -> TransferSnapshot {
        self.validate_transfer_path_completion();
        let chrome = self.transfer_chrome();
        let active_session_id = self.session.active_id().map(str::to_string);
        let availability = transfer_browser_availability(
            active_session_id.is_some(),
            active_session_id.as_deref().is_some_and(|session_id| {
                self.session
                    .file_browser_backend_support_for_session(session_id)
                    .is_some()
            }),
            active_session_id
                .as_deref()
                .is_some_and(|session_id| self.session.is_disconnected(session_id)),
        );
        let panel_height = self.transfer.panel_height().clamp(60., 600.);
        let height_is_resizing = self.transfer.panel_height_is_resizing();
        let resize_handle_highlighted = self
            .shell
            .resize_handle_is_highlighted(&gpui::SharedString::from("transfer-height-resize"));
        let auto_sync_cwd_enabled = self.transfer_browser_auto_sync_cwd_enabled();
        let connection_id = self.active_transfer_browser_connection_id();
        let download_path = self
            .resolved_transfer_download_dir()
            .map(|path| path.display().to_string());
        let show_hidden = self.settings.summary().ui_file_explorer_show_hidden_files;
        if let Some((key, entries)) = self.transfer.request_browser_projection(show_hidden) {
            let projection_key = key.clone();
            let task = cx.background_executor().spawn(async move {
                crate::features::transfers::BrowserFilterCache::project(&projection_key, &entries)
            });
            cx.spawn(async move |app, cx| {
                let entries = task.await;
                let _ = app.update(cx, |app, cx| {
                    let hidden = app.settings.summary().ui_file_explorer_show_hidden_files;
                    if app.transfer.finish_browser_projection(key, entries, hidden) {
                        app.defer_transfer_panel_snapshot_flush(cx);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        let visible_entries = self.visible_transfer_browser_entries();
        let queue = self.build_transfer_queue_presentation(active_session_id.as_deref());

        let search_field = self.existing_text_input("transfer.browser.search");
        let path_field = self.existing_text_input("transfer.browser.path");
        let rename = self.transfer.rename_dialog().cloned();
        let rename_field = rename.as_ref().and_then(|state| {
            self.existing_text_input(format!("transfer.rename.{}", state.old_path))
        });
        let show_hidden_files = self.settings.summary().ui_file_explorer_show_hidden_files;
        let view_mode = self.settings.summary().ui_file_explorer_view_mode;
        if let Some(session) = active_session_id.as_deref()
            && let Some((session, revision, build)) = self
                .transfer
                .request_tree_projection(session, show_hidden_files)
        {
            let task = cx.background_executor().spawn(async move { build() });
            cx.spawn(async move |app, cx| {
                let rows = task.await;
                let _ = app.update(cx, |app, cx| {
                    if app.transfer.finish_tree_projection(
                        &session,
                        revision,
                        show_hidden_files,
                        app.settings.summary().ui_file_explorer_show_hidden_files,
                        rows,
                    ) {
                        app.defer_transfer_panel_snapshot_flush(cx);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        let tree = self
            .transfer
            .tree_presentation(active_session_id.as_deref(), show_hidden_files);
        let tree_focus = self.transfer.tree_focus().clone();
        let browser = self.transfer.browser_view();
        let cut_paths = self.transfer.file_clipboard().filter(|clipboard| {
            clipboard.cut && clipboard.matches_system_clipboard(cx)
                && (clipboard.source.session_id() == active_session_id.as_deref()
                    || clipboard.source == crate::features::transfers::file_operations::FileOperationEndpoint::Local && self.session.active_file_browser_backend() == Some(nyaterm_files::file_browser::FileBrowserBackendKind::Local))
        }).map(|clipboard| clipboard.entries.iter().map(|entry| entry.identity_key()).collect()).unwrap_or_default();
        let browser = TransferBrowserPresentation {
            toolbar_layout: self
                .settings
                .summary()
                .action_layouts
                .file_browser_toolbar
                .clone(),
            toolbar_target: Arc::new(super::browser::toolbar::ToolbarTarget {
                session: active_session_id.clone(),
                view_mode,
                tree_selection: tree.selected.clone(),
                path: browser.path.clone(),
                raw_path: browser.raw_path_token.clone(),
                selected: browser.selected_remote_path.clone(),
                selection: browser.selected_remote_paths.clone(),
            }),
            upload_shortcut: self.display_shortcut_for("fileExplorer.upload", "F3"),
            download_shortcut: self.display_shortcut_for("fileExplorer.downloadSelected", "F4"),
            cut_paths,
            view_mode,
            tree,
            tree_focus,
            local_backend: self.session.active_file_browser_backend()
                == Some(nyaterm_files::file_browser::FileBrowserBackendKind::Local),
            ordinary_transfer: self.browser_supports_ordinary_transfer(),
            path: browser.path.clone(),
            terminal_cwd: active_session_id
                .as_deref()
                .and_then(|session| self.transfer_browser_cwd_for_session(session)),
            home_dir: browser.home_dir.clone(),
            path_editing: browser.path_editing,
            path_completion: browser.completion.presentation.clone(),
            path_completion_scroll: browser.completion.scroll.clone(),
            path_completion_edited: browser.completion.edited,
            expanded_children_path: browser
                .path_menu
                .as_ref()
                .and_then(|menu| match &menu.kind {
                    crate::models::TransferBrowserPathMenuKind::Children { path, .. } => {
                        Some(path.clone())
                    }
                    crate::models::TransferBrowserPathMenuKind::Overflow { .. } => None,
                }),
            all_entries: browser.entries.clone(),
            visible_entries,
            loading: browser.loading,
            error: browser.error.clone(),
            search: browser.search.clone(),
            search_expanded: browser.search_expanded,
            list_scroll: browser.list_scroll.clone(),
            horizontal_scroll: browser.horizontal_scroll.clone(),
            visited_history: browser.visited_history.clone(),
            favorites: browser.favorites.clone(),
            sort_column: browser.sort_column,
            sort_direction: browser.sort_direction,
            column_widths: browser.column_widths,
            manual_columns: browser.manual_columns.to_vec(),
            column_resize: *browser.column_resize,
            selected_remote_path: browser.selected_remote_path.clone(),
            selected_remote_paths: browser.selected_remote_paths.clone(),
            external_drop_hover: browser.external_drop_hover,
            focus: browser.focus.clone(),
            rename,
            auto_sync_cwd_enabled,
            cwd_tracking: active_session_id
                .as_deref()
                .map(|session| self.transfer_cwd_tracking(session))
                .unwrap_or(crate::models::transfer_ui::TransferCwdTracking::Unavailable),
            connection_id,
            search_field,
            path_field,
            rename_field,
            show_hidden_files,
        };

        TransferSnapshot {
            chrome,
            availability,
            panel_height,
            height_is_resizing,
            resize_handle_highlighted,
            has_session: active_session_id.is_some(),
            browser,
            queue: TransferQueuePresentation {
                download_path: download_path
                    .map(|path| nyaterm_core::truncate_preview(&path, 64))
                    .unwrap_or_else(|| {
                        format!("{}: -", nyaterm_i18n::t!("fileTransfer.downloadPath"))
                    }),
                ..queue
            },
        }
    }

    /// The queue rows, filtered to the active session and ordered for display.
    ///
    /// Both used to happen in render, each with a full deep copy of every job --
    /// including the directory listing a navigation job carries. Rows keep only the
    /// presentation fields drawn, so this is cheap enough to redo per progress batch.
    fn build_transfer_queue_presentation(
        &self,
        active_session_id: Option<&str>,
    ) -> TransferQueuePresentation {
        let visible = self
            .transfer
            .transfer_jobs()
            .iter()
            .filter(|job| job.is_visible_for_session(active_session_id))
            .collect::<Vec<_>>();

        let has_running = visible.iter().any(|job| {
            matches!(
                job.status,
                TransferJobStatus::Queued | TransferJobStatus::Running
            ) && job.control.is_some()
                && self
                    .transfer
                    .file_operation(&job.id)
                    .is_none_or(|context| context.can_pause())
        });
        let has_paused = visible
            .iter()
            .any(|job| job.status == TransferJobStatus::Paused && job.control.is_some());
        let has_active = visible.iter().any(|job| {
            job.control.is_some()
                && matches!(
                    job.status,
                    TransferJobStatus::Queued
                        | TransferJobStatus::Running
                        | TransferJobStatus::Paused
                )
        });
        let has_completed = visible
            .iter()
            .any(|job| job.status == TransferJobStatus::Completed);
        let has_stopped = visible.iter().any(|job| {
            !matches!(
                job.status,
                TransferJobStatus::Queued
                    | TransferJobStatus::Running
                    | TransferJobStatus::Paused
                    | TransferJobStatus::Cancelling
            )
        });

        let rows: Arc<[TransferJobRowSnapshot]> = visible
            .into_iter()
            .rev()
            .map(|job| {
                let mut row = job.row_snapshot();
                if let Some(operation) = self.transfer.file_operation(&job.id) {
                    row.operation_label = Some(format!(
                        "{} · {} → {}",
                        nyaterm_i18n::t!(operation.action_key()),
                        operation.source_label,
                        operation.target_label
                    ));
                }
                row
            })
            .collect();

        TransferQueuePresentation {
            running_index: rows
                .iter()
                .position(|r| r.status == TransferJobStatus::Running),
            running_count: rows
                .iter()
                .filter(|r| r.status == TransferJobStatus::Running)
                .count(),
            failed_count: rows
                .iter()
                .filter(|r| r.status == TransferJobStatus::Failed)
                .count(),
            rows,
            has_running,
            has_paused,
            has_active,
            has_completed,
            has_stopped,
            selected_job_id: self.transfer.selected_transfer_job_id().map(str::to_string),
            download_path: String::new(),
            focus: self.transfer.queue_focus().clone(),
        }
    }
}
