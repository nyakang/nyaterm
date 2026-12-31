mod browser;
mod browser_context;
mod documents;
mod drain;
mod effects;
mod external_edit;
mod jobs;
#[cfg(test)]
mod tests;
#[cfg(test)]
use drain::TRANSFER_UI_COALESCE_WINDOW;
use effects::{
    ExternalUploadStart, ExternalWatchStart, TransferEventContext, TransferEventEffects,
    ZmodemUploadStart,
};

use crate::features::NyaTermApp;
use crate::features::transfers::transfer_widgets::format_transfer_progress;
use crate::models::{
    TransferExternalSyncPromptState, TransferJobEvent, TransferJobKind, TransferJobOutput,
    TransferJobResult, TransferJobState, TransferJobStatus,
};
use gpui::{Context, Window};
use nyaterm_files::sftp::{RemoteFilePath, SFTP_TRANSFER_CANCELLED};
use nyaterm_i18n::t;
use std::collections::HashMap;

impl NyaTermApp {
    /// Apply one job event, reporting whether the UI needs a repaint.
    pub(super) fn apply_transfer_event(
        &mut self,
        event: TransferJobResult,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // Progress never changes queue membership or admission. Apply it in place
        // so a byte-count update cannot shift the entire historical job vector.
        if let TransferJobEvent::Progress(progress) = &event.event
            && (self.transfer.file_operation(&event.id).is_some()
                || self
                    .transfer
                    .transfer_job(&event.id)
                    .is_some_and(|job| job.is_user_transfer()))
        {
            let file_operation = self.transfer.file_operation(&event.id).is_some();
            let active_session = self.session.active_id_owned();
            let Some(job) = self.transfer.transfer_job_mut(&event.id) else {
                return false;
            };
            if job.status == TransferJobStatus::Running {
                job.detail = format_transfer_progress(progress);
            }
            if file_operation {
                job.speed
                    .record(progress.bytes_transferred, std::time::Instant::now());
                job.progress = Some(progress.clone());
            } else {
                job.update_progress(progress.clone());
            }
            return file_operation || job.session_id.as_deref() == active_session.as_deref();
        }
        if let TransferJobEvent::FileRefreshFailed(error) = &event.event {
            if crate::features::android::labels::file_error_code(error) != "Cancelled" {
                let message = t!(
                    "fileExplorer.transferRefreshFailed",
                    error = crate::features::android::labels::file_error_message(error)
                )
                .to_string();
                self.shell.set_status(message.clone());
                self.notify_background_operation(
                    "file-transfer-refresh-error",
                    nyaterm_ui::notification::NyaNotificationKind::Warning,
                    message,
                    cx,
                );
            }
            return true;
        }
        if let TransferJobEvent::Finished(Err(error)) = &event.event
            && error != SFTP_TRANSFER_CANCELLED
            && self.transfer.transfer_job(&event.id).is_some_and(|job| {
                matches!(
                    job.kind,
                    TransferJobKind::Upload { .. } | TransferJobKind::Download { .. }
                )
            })
        {
            let backend = self
                .transfer
                .promised_download_source(&event.id)
                .map(|source| source.kind())
                .unwrap_or_else(|| {
                    if self.transfer.transfer_job_is_local(&event.id) {
                        nyaterm_files::file_browser::FileBrowserBackendKind::Local
                    } else {
                        nyaterm_files::file_browser::FileBrowserBackendKind::Remote
                    }
                });
            crate::features::android::labels::log_file_error(
                "transfer-worker",
                backend,
                &event.id,
                &anyhow::anyhow!("transfer worker failed"),
            );
        }
        if let TransferJobEvent::SourceType(source_type) = &event.event {
            if let Some(job) = self.transfer.transfer_job_mut(&event.id) {
                job.source_type = Some(*source_type);
                return true;
            }
            return false;
        }
        let event = TransferJobResult {
            id: event.id,
            event: match event.event {
                TransferJobEvent::FileFinished(result) => {
                    TransferJobEvent::Finished(result.map_err(|error| {
                        if crate::features::android::labels::file_error_code(&error) == "Cancelled"
                        {
                            SFTP_TRANSFER_CANCELLED.into()
                        } else {
                            crate::features::android::labels::file_error_message(&error)
                        }
                    }))
                }
                event => event,
            },
        };
        let upload_parent = match &event.event {
            TransferJobEvent::Finished(Ok(TransferJobOutput::Uploaded { parent_path, .. })) => {
                Some(parent_path.clone())
            }
            TransferJobEvent::Finished(Ok(TransferJobOutput::Summary(summary)))
                if !summary.skipped
                    && self
                        .transfer
                        .transfer_job(&event.id)
                        .is_some_and(|job| matches!(job.kind, TransferJobKind::Upload { .. })) =>
            {
                let backend = self
                    .transfer
                    .promised_download_source(&event.id)
                    .map(|source| source.kind())
                    .unwrap_or(nyaterm_files::file_browser::FileBrowserBackendKind::Local);
                Some(nyaterm_files::file_browser::file_browser_parent(
                    backend,
                    &summary.remote_path,
                ))
            }
            _ => None,
        };
        let uploaded_directory = if let Some(parent_path) = upload_parent {
            let endpoint = match self.transfer.promised_download_source(&event.id) {
                Some(nyaterm_files::file_browser::WeakFileBrowserService::Mtp(_)) => None,
                Some(nyaterm_files::file_browser::WeakFileBrowserService::Adb(service)) => self
                    .android
                    .key_for_file_service(&service)
                    .map(crate::features::file_manager::PaneEndpoint::Adb),
                Some(
                    nyaterm_files::file_browser::WeakFileBrowserService::Remote(_)
                    | nyaterm_files::file_browser::WeakFileBrowserService::Ftp(_),
                ) => self
                    .transfer
                    .transfer_job(&event.id)
                    .and_then(|job| job.session_id.clone())
                    .map(crate::features::file_manager::PaneEndpoint::Session),
                None => Some(crate::features::file_manager::PaneEndpoint::Local),
            };
            endpoint.map(|endpoint| {
                (
                    endpoint,
                    nyaterm_files::sftp::RemoteFilePath::new(parent_path),
                )
            })
        } else {
            None
        };
        if let TransferJobEvent::DragExportOpened {
            session_id,
            remote_path,
            control,
            destination,
        } = event.event
        {
            // Native consumers can submit after the originating view closed.
            // The captured service/device lease owns cancellation, not the view.
            let kind = match destination {
                Some(destination) => {
                    self.transfer.bind_promised_download(
                        &event.id,
                        destination.options,
                        destination.source,
                    );
                    TransferJobKind::Download {
                        remote_path,
                        raw_path_token: destination.raw_path_token,
                        local_path: destination.local_path,
                    }
                }
                None => TransferJobKind::DragExport { remote_path },
            };
            self.transfer.enqueue_transfer_job(TransferJobState {
                source_type: None,
                id: event.id,
                session_id: Some(session_id),
                kind,
                status: TransferJobStatus::Running,
                detail: t!("fileExplorer.exportContent").to_string(),
                created_at_ms: TransferJobState::now_ms(),
                display_name: String::new(),
                entries: Vec::new(),
                summary: None,
                progress: None,
                control: Some(control),
                speed: Default::default(),
            });
            return true;
        }
        let event_finished = matches!(event.event, TransferJobEvent::Finished(_));
        if event_finished {
            self.transfer.directory_cancellations.remove(&event.id);
            self.transfer.browser.navigation_handles.remove(&event.id);
        }
        let Some((job_index, mut job)) = self.transfer.take_transfer_job_for_event(&event.id)
        else {
            // A removed job must release both its slot and its node's pending generation.
            let tree_slot_released =
                event_finished && self.transfer.discard_tree_listing(&event.id);
            if tree_slot_released {
                self.request_missing_expanded_tree_listings(cx);
            }
            return tree_slot_released;
        };
        if self.transfer.file_operation(&event.id).is_some() {
            return self.apply_file_operation_event(event, job_index, job, cx);
        }
        let editor_event = match &job.kind {
            TransferJobKind::LoadEditor {
                tab_id, generation, ..
            }
            | TransferJobKind::SaveEditor {
                tab_id, generation, ..
            } => self
                .transfer
                .editor_tab(tab_id)
                .filter(|tab| tab.generation == *generation)
                .map(|tab| tab.display),
            _ => None,
        };
        let mut dirty = false;
        let event_id = event.id.clone();
        let job_session_id = job.session_id.clone();
        if event_finished
            && matches!(
                &job.kind,
                TransferJobKind::Upload { .. }
                    | TransferJobKind::Rename { .. }
                    | TransferJobKind::Move { .. }
                    | TransferJobKind::Delete { .. }
                    | TransferJobKind::SendTo { .. }
                    | TransferJobKind::Mkdir { .. }
                    | TransferJobKind::CreateFile { .. }
                    | TransferJobKind::Symlink { .. }
                    | TransferJobKind::UpdateProperties { .. }
                    | TransferJobKind::SaveEditor { .. }
            )
        {
            if let Some(session) = &job_session_id {
                self.transfer.directory_browser.invalidate_endpoint(
                    &crate::features::file_manager::PaneEndpoint::Session(session.clone()),
                );
            }
            if let TransferJobEvent::Finished(Ok(TransferJobOutput::Sent {
                target_session_id,
                ..
            })) = &event.event
            {
                self.transfer.directory_browser.invalidate_endpoint(
                    &crate::features::file_manager::PaneEndpoint::Session(
                        target_session_id.clone(),
                    ),
                );
            }
        }

        if let (TransferJobKind::Delete { batch_id, .. }, TransferJobEvent::Finished(result)) =
            (&job.kind, &event.event)
        {
            if let Some(outcome) = self.transfer.settle_delete_job(
                batch_id,
                &event.id,
                result.as_ref().map(|_| ()).map_err(Clone::clone),
            ) {
                self.finish_transfer_delete_batch(job_session_id.as_deref(), outcome, window, cx);
                return true;
            }
            return false;
        }
        if let TransferJobKind::ListTree { path, generation } = &job.kind {
            if let TransferJobEvent::Finished(result) = event.event {
                let tree_slot_released = self.transfer.finish_tree_listing(&event.id);
                let result = match result {
                    Ok(TransferJobOutput::TreeEntries(entries)) => Ok(entries),
                    Err(error) => Err(error),
                    _ => Err(t!("fileExplorer.treeUnexpectedResult").to_string()),
                };
                let changed = job_session_id.as_deref().is_some_and(|session| {
                    self.transfer
                        .complete_tree_request(session, path, *generation, result)
                });
                self.request_missing_expanded_tree_listings(cx);
                return changed || tree_slot_released;
            }
            self.transfer
                .restore_transfer_job_after_event((job_index, job));
            return false;
        }
        let navigation_job_key = matches!(
            &job.kind,
            TransferJobKind::InitialDirectory
                | TransferJobKind::ListDir { .. }
                | TransferJobKind::SyncCwd { .. }
        )
        .then(|| job_session_id.clone().unwrap_or_default());
        if transfer_navigation_job_is_stale(
            &self.transfer.browser.navigation_jobs,
            navigation_job_key.as_deref(),
            &event_id,
        ) {
            if matches!(event.event, TransferJobEvent::Finished(_)) {
                self.transfer.browser.pending_navigations.remove(&event_id);
            } else {
                self.transfer
                    .restore_transfer_job_after_event((job_index, job));
            }
            return false;
        }
        let navigation_position_owned = if let (Some(session), TransferJobEvent::Finished(result)) =
            (navigation_job_key.as_deref(), &event.event)
        {
            self.transfer
                .settle_tree_navigation(session, &event_id, result.is_ok())
        } else {
            false
        };
        let tree_uninitialized = job_session_id
            .as_deref()
            .is_some_and(|id| !self.transfer.tree_is_initialized(id));
        let directory_changed = match &job.kind {
            TransferJobKind::ListDir { remote_path, .. } => self
                .transfer
                .browser
                .pending_navigations
                .get(&event_id)
                .is_some_and(|snapshot| {
                    let backend = job_session_id.as_deref().and_then(|session| {
                        self.session
                            .file_browser_backend_support_for_session(session)
                    });
                    backend.is_some_and(|backend| {
                        if self.session.active_id() == job_session_id.as_deref() {
                            !self.transfer.tree_paths_equal(
                                backend,
                                &RemoteFilePath {
                                    mtp_object: None,
                                    display_path: snapshot.browser_path.clone(),
                                    raw_path_token: snapshot.browser_raw_path_token.clone(),
                                },
                                &self.transfer.browser_remote_file_path(),
                            )
                        } else {
                            !super::cwd_sync::cwd_paths_equal(
                                backend,
                                &snapshot.browser_path,
                                remote_path,
                            )
                        }
                    })
                }),
            TransferJobKind::InitialDirectory => true,
            _ => false,
        };
        let reveal_tree_after_navigation = if navigation_job_key.is_some() {
            navigation_position_owned && (directory_changed || tree_uninitialized)
        } else {
            tree_uninitialized
        };
        dirty |= transfer_event_needs_ui_refresh(
            self.session.active_id(),
            job_session_id.as_deref(),
            &event.event,
        );
        if let (Some(session), TransferJobEvent::Finished(Ok(output))) =
            (job_session_id.as_deref(), &event.event)
        {
            self.update_transfer_tree_from_output(session, output);
        }
        let inactive_browser_snapshot = job_session_id
            .as_deref()
            .filter(|session_id| self.session.active_id() != Some(*session_id))
            .filter(|_| transfer_event_needs_browser_context(&job.kind, &event.event))
            .map(|session_id| {
                let snapshot = self.transfer.browser_event_snapshot();
                self.load_transfer_browser_event_session(session_id);
                snapshot
            });
        let mut effects = TransferEventEffects {
            dirty,
            ..Default::default()
        };
        let event_failed = matches!(&event.event, TransferJobEvent::Finished(Err(_)));
        let event_succeeded = matches!(&event.event, TransferJobEvent::Finished(Ok(_)));
        let event_finished = event_failed || event_succeeded;
        if let TransferJobEvent::Finished(Err(error)) = &event.event
            && matches!(
                job.kind,
                TransferJobKind::Upload { .. }
                    | TransferJobKind::Download { .. }
                    | TransferJobKind::DragExport { .. }
                    | TransferJobKind::OpenExternal { .. }
            )
            && error != SFTP_TRANSFER_CANCELLED
        {
            self.notify_background_operation(
                "file-transfer-error",
                nyaterm_ui::notification::NyaNotificationKind::Error,
                error.clone(),
                cx,
            );
        }
        if let (TransferJobKind::SendTo { .. }, TransferJobEvent::Finished(result)) =
            (&job.kind, &event.event)
        {
            use nyaterm_ui::notification::NyaNotificationKind;

            match result {
                Ok(TransferJobOutput::Sent { .. }) => self.notify_background_operation(
                    "file-copy-result",
                    NyaNotificationKind::Success,
                    t!("common.operationSucceeded").to_string(),
                    cx,
                ),
                Err(error) if error != SFTP_TRANSFER_CANCELLED => self.notify_background_operation(
                    "file-copy-result",
                    NyaNotificationKind::Error,
                    t!("common.operationFailed").to_string(),
                    cx,
                ),
                _ => {}
            }
        }
        if event_finished {
            self.transfer.settle_cut_job(
                &event_id,
                matches!(
                    &event.event,
                    TransferJobEvent::Finished(Ok(TransferJobOutput::Sent { .. }))
                ),
            );
        }
        let cleanup_internal_job = event_finished
            && !job.is_user_transfer()
            && (!matches!(&job.kind, TransferJobKind::OpenExternal { .. })
                || (event_failed && self.transfer.external_edit_target(&event_id).is_none()));
        let context = TransferEventContext {
            event_id: &event_id,
            job_session_id: &job_session_id,
            inactive_browser: inactive_browser_snapshot.is_some(),
        };
        match &event.event {
            TransferJobEvent::ExternalWorkspacePrepared { .. }
            | TransferJobEvent::ExternalModified { .. }
            | TransferJobEvent::Finished(Ok(
                TransferJobOutput::SystemOpened { .. }
                | TransferJobOutput::ExternalOpened { .. }
                | TransferJobOutput::ExternalConflict { .. },
            )) => self.apply_transfer_external_edit_event(
                event.event,
                &mut job,
                context,
                &mut effects,
                window,
                cx,
            ),
            TransferJobEvent::Finished(Ok(
                TransferJobOutput::PropertiesLoaded { .. }
                | TransferJobOutput::PropertiesUpdated { .. }
                | TransferJobOutput::EditorLoaded { .. }
                | TransferJobOutput::EditorSaved { .. }
                | TransferJobOutput::PreviewLoaded { .. }
                | TransferJobOutput::PdfPageRendered { .. }
                | TransferJobOutput::AiFileActionLoaded { .. },
            )) => self.apply_transfer_documents_event(
                event.event,
                &mut job,
                context,
                &mut effects,
                window,
                cx,
            ),
            TransferJobEvent::Finished(Ok(
                TransferJobOutput::InitialDirectory { .. }
                | TransferJobOutput::Entries(_)
                | TransferJobOutput::TreeEntries(_)
                | TransferJobOutput::ChildEntries { .. }
                | TransferJobOutput::HomeDir(_)
                | TransferJobOutput::CwdSynced { .. }
                | TransferJobOutput::Renamed { .. }
                | TransferJobOutput::Moved { .. }
                | TransferJobOutput::Deleted
                | TransferJobOutput::Sent { .. }
                | TransferJobOutput::CreatedDirectory { .. }
                | TransferJobOutput::CreatedFile { .. }
                | TransferJobOutput::CreatedSymlink { .. }
                | TransferJobOutput::Uploaded { .. },
            )) => self.apply_transfer_browser_event(
                event.event,
                &mut job,
                context,
                &mut effects,
                window,
                cx,
            ),
            TransferJobEvent::Started { .. }
            | TransferJobEvent::Progress(_)
            | TransferJobEvent::Finished(Err(_))
            | TransferJobEvent::Finished(Ok(
                TransferJobOutput::Summary(_) | TransferJobOutput::ZmodemProbeReady { .. },
            ))
            | TransferJobEvent::DragExportOpened { .. }
            | TransferJobEvent::SourceType(_)
            | TransferJobEvent::FileFinished(_)
            | TransferJobEvent::FileRefreshFailed(_) => self.apply_transfer_jobs_event(
                event.event,
                &mut job,
                context,
                &mut effects,
                window,
                cx,
            ),
        }
        if event_finished {
            let pending = self.transfer.finish_external_upload(&event_id);
            if let TransferJobKind::OpenExternal {
                remote_path,
                local_path: Some(local_path),
            } = &job.kind
                && self.transfer.external_edit_target(&event_id).is_some()
            {
                if pending && job.status == TransferJobStatus::Completed {
                    effects.external_sync_to_start = Some(ExternalUploadStart {
                        session_id: job_session_id.clone(),
                        job_id: event_id.clone(),
                        remote_path: remote_path.clone(),
                        raw_path_token: None,
                        local_path: local_path.clone(),
                    });
                } else if event_failed && job.status == TransferJobStatus::Failed {
                    self.transfer.insert_external_sync_prompt(
                        event_id.clone(),
                        TransferExternalSyncPromptState {
                            session_id: job_session_id.clone(),
                            job_id: event_id.clone(),
                            remote_path: remote_path.clone(),
                            raw_path_token: None,
                            local_path: local_path.clone(),
                        },
                    );
                    effects.external_sync_prompt_to_open = Some(event_id.clone());
                }
            }
            job.speed.reset();
            if append_retained_backup_warning(&mut job) {
                self.shell.set_status(job.detail.clone());
            }
        }
        if !cleanup_internal_job {
            self.transfer
                .restore_transfer_job_after_event((job_index, job));
        }
        if let Some(remote_path) = effects.remote_path_to_set {
            self.transfer.set_remote_path(remote_path);
        }
        if effects.sync_properties_inputs {
            self.sync_transfer_properties_inputs(cx);
        }
        if let Some((snapshot, error)) = effects.browser_navigation_rollback {
            self.restore_transfer_browser_navigation(snapshot);
            self.transfer.browser.status = format!("directory load failed: {error}");
            if self.transfer.browser.entries.is_empty() {
                self.transfer.browser.error = Some(error);
            }
        }
        if let Some(ExternalUploadStart {
            session_id,
            job_id,
            remote_path,
            raw_path_token,
            local_path,
        }) = effects.external_sync_to_start
        {
            self.spawn_external_editor_sync_upload(
                session_id,
                job_id,
                remote_path,
                raw_path_token,
                local_path,
            );
        }
        if let Some((id, target)) = effects.external_target_to_store {
            self.transfer.register_external_edit_target(id, target);
        }
        if let Some(ExternalWatchStart {
            session_id,
            job_id,
            remote_path,
            raw_path_token,
            local_path,
            baseline,
        }) = effects.external_watch_to_start
            && session_id
                .as_deref()
                .is_none_or(|session_id| self.session.has_session(session_id))
            && let Err(error) = self.transfer.start_external_editor_watcher(
                session_id,
                job_id,
                remote_path,
                raw_path_token,
                local_path,
                baseline,
            )
        {
            self.shell.set_status(error);
        }
        if let Some(ZmodemUploadStart {
            session_id,
            files,
            overwrite,
        }) = effects.zmodem_upload_after_probe
        {
            self.begin_zmodem_upload_after_probe(session_id, files, overwrite, cx);
        }
        if let Some(entry) = effects.open_after_create
            && inactive_browser_snapshot.is_none()
            && self.session.active_id() == job_session_id.as_deref()
        {
            self.open_transfer_default(entry, window, cx);
        }
        if self.transfer.browser_view().path_editing
            && !self.transfer.browser_view().home_dir_pending
            && self.transfer.browser_view().completion.presentation.status
                == nyaterm_file_browser_gpui::completion::CompletionStatus::WaitingHome
        {
            self.refresh_transfer_path_completion(cx);
        }
        if effects.browser_listing_completed
            && let Some(session_id) = job_session_id.as_deref()
            && let Some(backend) = self
                .session
                .file_browser_backend_support_for_session(session_id)
        {
            self.transfer.seed_tree_listing(
                session_id,
                backend,
                self.transfer.browser_remote_file_path(),
                self.transfer.browser.entries.clone(),
            );
            self.cache_transfer_browser_session(session_id);
        }
        if let Some(snapshot) = inactive_browser_snapshot {
            self.transfer.restore_browser_event_snapshot(snapshot);
        }
        if let Some((endpoint, path)) = uploaded_directory {
            self.refresh_file_manager_directory(&endpoint, &path, cx);
        }
        if event_succeeded && self.session.active_id() == job_session_id.as_deref() {
            if reveal_tree_after_navigation {
                self.reveal_transfer_tree_current_path(cx);
            }
            self.request_missing_expanded_tree_listings(cx);
        }
        if event_finished
            && let Some(key) = navigation_job_key
            && self
                .transfer
                .browser
                .navigation_jobs
                .get(&key)
                .is_some_and(|latest_id| latest_id == &event_id)
        {
            self.transfer.browser.navigation_jobs.remove(&key);
        }
        if event_finished {
            self.transfer.browser.pending_navigations.remove(&event_id);
        }
        if event_succeeded {
            self.transfer.release_transfer_job_path_options(&event_id);
        }
        if let Some(prompt_id) = effects.external_sync_prompt_to_open {
            self.open_transfer_external_sync_window(prompt_id, cx);
        }
        if event_finished {
            if let Some(session_id) = job_session_id.as_deref()
                && self
                    .ftp
                    .service(session_id)
                    .is_some_and(|service| !service.is_available())
            {
                self.mark_session_disconnected(session_id, cx);
            }
            if let Some(display) = editor_event {
                if display == nyaterm_core::InternalEditorDisplay::Window {
                    cx.emit(super::EditorWindowChanged);
                }
                effects.notify_app = true;
            }
            self.continue_workspace_tabs_close(cx);
            self.release_unreferenced_editor_sessions(cx);
        }
        if effects.notify_preview {
            cx.emit(super::preview::PreviewChanged);
        }
        if effects.notify_app {
            cx.notify();
        }
        effects.dirty
    }
}

fn append_retained_backup_warning(job: &mut TransferJobState) -> bool {
    let Some(summary) = &job.summary else {
        return false;
    };
    if summary.retained_backups.is_empty() {
        return false;
    }
    let warning = t!(
        "ftpErrors.backupRetained",
        backup = summary.retained_backups.join(" · ")
    );
    job.detail = format!("{} — {warning}", job.detail);
    true
}

fn transfer_event_paths_match(left: &str, right: &str) -> bool {
    transfer_event_normalized_path(left) == transfer_event_normalized_path(right)
}

fn transfer_event_needs_browser_context(kind: &TransferJobKind, event: &TransferJobEvent) -> bool {
    matches!(event, TransferJobEvent::Finished(_))
        && !matches!(
            kind,
            TransferJobKind::ListChildren { .. } | TransferJobKind::ListTree { .. }
        )
}

fn transfer_event_needs_ui_refresh(
    active_session_id: Option<&str>,
    job_session_id: Option<&str>,
    event: &TransferJobEvent,
) -> bool {
    !matches!(event, TransferJobEvent::Progress(_)) || job_session_id == active_session_id
}

fn transfer_event_remote_parent_path(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() || trimmed == "/" {
        return "/".to_string();
    }
    match trimmed.rsplit_once('/') {
        Some(("", _)) => "/".to_string(),
        Some((parent, _)) if !parent.is_empty() => parent.to_string(),
        _ => ".".to_string(),
    }
}

fn transfer_event_normalized_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        ".".to_string()
    } else if trimmed == "/" {
        "/".to_string()
    } else {
        trimmed.trim_end_matches('/').to_string()
    }
}

fn transfer_navigation_job_is_stale(
    latest_jobs: &HashMap<String, String>,
    session_key: Option<&str>,
    event_id: &str,
) -> bool {
    session_key.is_some_and(|key| {
        latest_jobs
            .get(key)
            .is_none_or(|latest_id| latest_id != event_id)
    })
}
