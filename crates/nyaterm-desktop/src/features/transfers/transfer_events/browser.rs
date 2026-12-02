use super::effects::{TransferEventContext, TransferEventEffects};
use super::transfer_event_paths_match;
use crate::features::NyaTermApp;
use crate::features::transfers::transfer_widgets::format_file_size;
use crate::models::{
    TransferBrowserChildrenMenuStatus, TransferBrowserPathMenuKind, TransferBrowserPathMenuState,
    TransferJobEvent, TransferJobKind, TransferJobOutput, TransferJobState, TransferJobStatus,
};
use gpui::{Context, Window};
use nyaterm_core::truncate_preview;
use nyaterm_files::sftp::{SftpFileEntry, SftpFileType};
use nyaterm_files::sftp_transfer_types::SftpTransferProgress;
use std::sync::Arc;

impl NyaTermApp {
    pub(super) fn apply_transfer_browser_event(
        &mut self,
        event: TransferJobEvent,
        job: &mut TransferJobState,
        context: TransferEventContext<'_>,
        effects: &mut TransferEventEffects,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let event_id = context.event_id;
        let job_session_id = context.job_session_id;
        match event {
            TransferJobEvent::Finished(Ok(TransferJobOutput::InitialDirectory {
                path,
                entries,
            })) => {
                effects.browser_listing_completed = true;
                job.status = TransferJobStatus::Completed;
                job.detail = format!("{} item(s)", entries.len());
                self.transfer.set_remote_path(path.clone());
                self.transfer.browser.path = path.clone();
                self.transfer.browser.home_dir = if path == "/" {
                    String::new()
                } else {
                    path.clone()
                };
                self.transfer.browser.entries = Arc::new(entries.clone());
                self.transfer.browser.loading = false;
                self.transfer.browser.error = None;
                self.transfer.browser.status = job.detail.clone();
                self.transfer.record_browser_history(path);
                job.entries = entries;
            }
            TransferJobEvent::Finished(Ok(TransferJobOutput::Entries(entries))) => {
                effects.browser_listing_completed = true;
                let (listed_path, select_after) = match &job.kind {
                    TransferJobKind::ListDir {
                        remote_path,
                        select_after,
                    } => (remote_path.clone(), select_after.clone()),
                    _ => (self.transfer.browser.path.clone(), None),
                };
                job.status = TransferJobStatus::Completed;
                job.detail = format!("{} item(s)", entries.len());
                self.transfer.browser.path = listed_path;
                self.transfer.browser.entries = Arc::new(entries.clone());
                self.transfer.browser.loading = false;
                self.transfer.browser.error = None;
                self.transfer.browser.status = job.detail.clone();
                self.transfer
                    .browser
                    .selected_remote_paths
                    .retain(|identity| {
                        entries.iter().any(|entry| entry.matches_identity(identity))
                    });
                if let Some(select_after) = select_after {
                    let remote_browser = job_session_id.as_deref().is_some_and(|session_id| {
                        self.session
                            .file_browser_backend_support_for_session(session_id)
                            == Some(nyaterm_files::file_browser::FileBrowserBackendKind::Remote)
                    });
                    if remote_browser {
                        // Inactive listings update the session cache, whose scroll/selection
                        // are not retained. Never mutate the active session's scroll handle.
                        if !context.inactive_browser {
                            effects.remote_path_to_set =
                                self.transfer.restore_browser_navigation_selection(
                                    &select_after,
                                    self.settings.summary().ui_file_explorer_show_hidden_files,
                                );
                        } else {
                            self.transfer
                                .restore_browser_ancestor_path_token(event_id, &select_after);
                        }
                    } else if entries.iter().any(|entry| entry.path == select_after) {
                        self.transfer.select_browser_entry(select_after.clone());
                        effects.remote_path_to_set = Some(select_after);
                    }
                }
                job.entries = entries;
                job.summary = None;
                job.progress = None;
                job.control = None;
                self.shell
                    .set_status(format!("remote file list completed: {}", job.detail));
            }
            TransferJobEvent::Finished(Ok(TransferJobOutput::TreeEntries(_))) => {}
            TransferJobEvent::Finished(Ok(TransferJobOutput::ChildEntries {
                remote_path,
                mut entries,
            })) => {
                entries.retain(|entry| {
                    entry.is_directory()
                        && entry.name != "."
                        && entry.name != ".."
                        && (self.settings.summary().ui_file_explorer_show_hidden_files
                            || !entry.name.starts_with('.'))
                });
                entries.sort_by(|left, right| {
                    left.name
                        .to_lowercase()
                        .cmp(&right.name.to_lowercase())
                        .then_with(|| left.name.cmp(&right.name))
                });
                job.status = TransferJobStatus::Completed;
                job.detail = if entries.len() == 1 {
                    "1 child directory".to_string()
                } else {
                    format!("{} child directories", entries.len())
                };
                job.entries = entries.clone();
                job.summary = None;
                job.progress = None;
                job.control = None;

                if job_session_id.as_deref() == self.session.active_id()
                    && let Some(TransferBrowserPathMenuState {
                        session_id,
                        kind:
                            TransferBrowserPathMenuKind::Children {
                                path,
                                request_id,
                                status,
                                ..
                            },
                        ..
                    }) = self.transfer.browser.path_menu.as_mut()
                    && *session_id == *job_session_id
                    && path == &remote_path
                    && request_id.as_deref() == Some(event_id.as_str())
                {
                    *request_id = None;
                    *status = TransferBrowserChildrenMenuStatus::Ready(entries);
                }
            }
            TransferJobEvent::Finished(Ok(TransferJobOutput::HomeDir(home_dir))) => {
                job.status = TransferJobStatus::Completed;
                job.detail = format!("Home {home_dir}");
                self.transfer.browser.home_dir = home_dir.clone();
                self.transfer.browser.home_dir_pending = false;
                // Metadata replies must not settle a directory request started afterwards.
                if !self.transfer.browser.loading {
                    self.transfer.browser.status =
                        format!("remote home resolved: {}", truncate_preview(&home_dir, 72));
                }
                job.entries.clear();
                job.summary = None;
                job.progress = None;
                job.control = None;
                self.shell.set_status("remote home resolved".to_string());
            }
            TransferJobEvent::Finished(Ok(TransferJobOutput::CwdSynced {
                remote_path,
                entries,
            })) => {
                effects.browser_listing_completed = true;
                job.status = TransferJobStatus::Completed;
                job.detail = format!("Synced cwd {remote_path}");
                effects.remote_path_to_set = Some(remote_path.clone());
                let path_changed = self.transfer.browser.path != remote_path;
                let entries_changed = self.transfer.browser.entries.as_ref() != &entries;
                let was_loading = self.transfer.browser.loading;
                if path_changed {
                    self.transfer.browser.list_scroll = gpui::UniformListScrollHandle::new();
                    self.transfer.browser.horizontal_scroll = gpui::ScrollHandle::new();
                    self.transfer.browser.path = remote_path;
                    self.transfer.browser.selected_remote_path = None;
                    self.transfer.browser.selected_remote_paths.clear();
                }
                if entries_changed && !path_changed {
                    self.transfer.retain_browser_selection(|selected| {
                        entries.iter().any(|entry| entry.matches_identity(selected))
                    });
                }
                if entries_changed {
                    self.transfer.browser.entries = Arc::new(entries.clone());
                }
                if was_loading || path_changed || entries_changed {
                    self.transfer.browser.loading = false;
                    self.transfer.browser.error = None;
                    self.transfer.browser.status = format!("{} item(s)", entries.len());
                } else {
                    // Redundant results must preserve selection and scroll state.
                    effects.dirty = false;
                }
                job.entries = entries;
                job.summary = None;
                job.progress = None;
                job.control = None;
                if was_loading || path_changed || entries_changed {
                    self.shell
                        .set_status("remote cwd sync completed".to_string());
                }
            }
            TransferJobEvent::Finished(Ok(TransferJobOutput::Renamed {
                old_path,
                new_path,
                parent_path,
                entries,
            })) => {
                job.status = TransferJobStatus::Completed;
                job.detail = format!("Renamed {old_path} -> {new_path}");
                self.transfer.browser.path = parent_path.clone();
                self.transfer.browser.entries = Arc::new(entries.clone());
                self.transfer.browser.status = format!("{} item(s)", entries.len());
                job.entries = entries;
                job.summary = None;
                job.progress = None;
                job.control = None;
                self.transfer.browser.selected_remote_path = Some(new_path.clone());
                self.transfer
                    .browser
                    .selected_remote_paths
                    .remove(&old_path);
                self.transfer
                    .browser
                    .selected_remote_paths
                    .insert(new_path.clone());
                self.transfer.set_remote_path(new_path.clone());
                self.shell.set_status(format!(
                    "remote rename completed in {parent_path}: {new_path}"
                ));
            }
            TransferJobEvent::Finished(Ok(TransferJobOutput::Moved {
                old_path,
                new_path,
                parent_path,
                entries,
            })) => {
                job.status = TransferJobStatus::Completed;
                job.detail = format!("Moved {old_path} -> {new_path}");
                self.transfer.browser.path = parent_path.clone();
                self.transfer.browser.entries = Arc::new(entries.clone());
                self.transfer.browser.status = format!("{} item(s)", entries.len());
                job.entries = entries;
                job.summary = None;
                job.progress = None;
                job.control = None;
                self.transfer.browser.selected_remote_path = Some(new_path.clone());
                self.transfer
                    .browser
                    .selected_remote_paths
                    .remove(&old_path);
                self.transfer
                    .browser
                    .selected_remote_paths
                    .insert(new_path.clone());
                self.transfer.set_remote_path(new_path.clone());
                self.shell.set_status(format!(
                    "remote move completed from {parent_path}: {new_path}"
                ));
            }
            TransferJobEvent::Finished(Ok(TransferJobOutput::Deleted)) => {}
            TransferJobEvent::Finished(Ok(TransferJobOutput::Sent {
                retained_backups,
                source_path,
                source_parent_path,
                source_entries,
                target_session_id,
                target_path,
                target_parent_path,
                bytes,
                used_local_staging,
                entries,
            })) => {
                job.status = TransferJobStatus::Completed;
                job.detail = format!("{} sent", format_file_size(Some(bytes)));
                // Keep the row's kind pointing at the resolved destination so a
                // subsequent read shows where it actually landed.
                job.kind = TransferJobKind::SendTo {
                    source_path: source_path.clone(),
                    target_session_id: target_session_id.clone(),
                    target_path: target_path.clone(),
                    target_parent_path: target_parent_path.clone(),
                };
                job.entries.clear();
                job.summary = Some(nyaterm_files::sftp_transfer_types::SftpTransferSummary {
                    retained_backups,
                    remote_path: target_path.clone(),
                    local_path: job
                        .progress
                        .as_ref()
                        .map(|progress| progress.local_path.clone())
                        .unwrap_or_default(),
                    bytes,
                    skipped: false,
                });
                job.control = None;
                if let (Some(source_session_id), Some(parent)) =
                    (job_session_id.as_deref(), source_parent_path.as_deref())
                {
                    if let Some(source_entries) = source_entries {
                        self.transfer.refresh_browser_session_cache_listing(
                            source_session_id,
                            parent,
                            source_entries.clone(),
                        );
                        if self.session.active_id() == Some(source_session_id)
                            && transfer_event_paths_match(&self.transfer.browser.path, parent)
                        {
                            self.transfer.browser.entries = Arc::new(source_entries);
                            self.transfer
                                .retain_browser_selection(|selected| selected != source_path);
                        }
                    } else if self.session.active_id() == Some(source_session_id)
                        && transfer_event_paths_match(&self.transfer.browser.path, parent)
                    {
                        self.refresh_transfer_browser(window, cx);
                    }
                }
                // Refresh the target session's cached listing in place if it is
                // showing the destination directory — never switch the active
                // session, and never touch the source browser.
                let refreshed = self.transfer.refresh_browser_session_cache_listing(
                    &target_session_id,
                    &target_parent_path,
                    entries,
                );
                let staging_note = if used_local_staging { " (staged)" } else { "" };
                self.transfer.browser.status = format!(
                    "sent {} to {}{}",
                    truncate_preview(&source_path, 48),
                    truncate_preview(&target_path, 48),
                    staging_note,
                );
                self.shell.set_status(format!(
                    "remote send completed: {source_path} -> {target_path}{}{}",
                    staging_note,
                    if refreshed {
                        " · target refreshed"
                    } else {
                        ""
                    }
                ));
            }
            TransferJobEvent::Finished(Ok(TransferJobOutput::CreatedDirectory {
                remote_path,
                parent_path,
                entries,
                open_after_create,
            })) => {
                job.status = TransferJobStatus::Completed;
                job.detail = format!("Created {remote_path}");
                self.transfer.browser.path = if open_after_create {
                    remote_path.clone()
                } else {
                    parent_path.clone()
                };
                self.transfer.browser.entries = Arc::new(entries.clone());
                self.transfer.browser.status = format!("{} item(s)", entries.len());
                job.entries = entries;
                job.summary = None;
                job.progress = None;
                job.control = None;
                self.transfer.browser.selected_remote_path = Some(remote_path.clone());
                self.transfer.browser.selected_remote_paths.clear();
                self.transfer
                    .browser
                    .selected_remote_paths
                    .insert(remote_path.clone());
                self.transfer.set_remote_path(remote_path.clone());
                self.shell.set_status(format!(
                    "remote directory created in {parent_path}: {remote_path}"
                ));
            }
            TransferJobEvent::Finished(Ok(TransferJobOutput::CreatedFile {
                remote_path,
                parent_path,
                entries,
                open_after_create: should_open,
            })) => {
                job.status = TransferJobStatus::Completed;
                job.detail = format!("Created {remote_path}");
                self.transfer.browser.path = parent_path.clone();
                self.transfer.browser.entries = Arc::new(entries.clone());
                self.transfer.browser.status = format!("{} item(s)", entries.len());
                job.entries = entries.clone();
                job.summary = None;
                job.progress = None;
                job.control = None;
                self.transfer.browser.selected_remote_path = Some(remote_path.clone());
                self.transfer.browser.selected_remote_paths.clear();
                self.transfer
                    .browser
                    .selected_remote_paths
                    .insert(remote_path.clone());
                self.transfer.set_remote_path(remote_path.clone());
                self.shell.set_status(format!(
                    "remote file created in {parent_path}: {remote_path}"
                ));
                if should_open && job_session_id.as_deref() == self.session.active_id() {
                    effects.open_after_create = Some(
                        entries
                            .iter()
                            .find(|entry| entry.path == remote_path)
                            .cloned()
                            .unwrap_or_else(|| SftpFileEntry {
                                mtp_object: None,
                                name: remote_path
                                    .rsplit('/')
                                    .next()
                                    .unwrap_or(remote_path.as_str())
                                    .to_string(),
                                path: remote_path.clone(),
                                file_type: SftpFileType::File,
                                size: Some(0),
                                permissions: None,
                                owner: String::new(),
                                group: String::new(),
                                modified_at: None,
                                raw_path_token: None,
                                symlink_target_is_directory: false,
                            }),
                    );
                }
            }
            TransferJobEvent::Finished(Ok(TransferJobOutput::CreatedSymlink {
                link_path,
                target_path,
                parent_path,
                entries,
            })) => {
                job.status = TransferJobStatus::Completed;
                job.detail = format!("Linked {link_path} -> {target_path}");
                self.transfer.browser.path = parent_path.clone();
                self.transfer.browser.entries = Arc::new(entries.clone());
                self.transfer.browser.status = format!("{} item(s)", entries.len());
                job.entries = entries;
                job.summary = None;
                job.progress = None;
                job.control = None;
                self.transfer.browser.selected_remote_path = Some(link_path.clone());
                self.transfer.browser.selected_remote_paths.clear();
                self.transfer
                    .browser
                    .selected_remote_paths
                    .insert(link_path.clone());
                self.transfer.set_remote_path(link_path.clone());
                self.shell.set_status(format!(
                    "remote symlink created in {parent_path}: {link_path}"
                ));
            }
            TransferJobEvent::Finished(Ok(TransferJobOutput::Uploaded {
                summary,
                parent_path,
                entries,
            })) => {
                job.status = TransferJobStatus::Completed;
                job.detail = format!("{} uploaded", format_file_size(Some(summary.bytes)));
                job.progress = Some(SftpTransferProgress {
                    phase: None,
                    remote_path: summary.remote_path.clone(),
                    local_path: summary.local_path.clone(),
                    bytes_transferred: summary.bytes,
                    total_bytes: Some(summary.bytes),
                    item_count_completed: job.progress.as_ref().and_then(|progress| {
                        if matches!(job.kind, TransferJobKind::DragExport { .. }) {
                            progress.item_count_completed
                        } else {
                            progress.item_count_total
                        }
                    }),
                    item_count_total: job
                        .progress
                        .as_ref()
                        .and_then(|progress| progress.item_count_total),
                });
                job.summary = Some(summary.clone());
                job.control = None;

                if transfer_event_paths_match(&self.transfer.browser.path, &parent_path) {
                    effects.browser_listing_completed = true;
                    self.transfer.browser.path = parent_path.clone();
                    self.transfer.browser.entries = Arc::new(entries.clone());
                    self.transfer.browser.status = format!("{} item(s)", entries.len());
                    self.transfer.browser.selected_remote_path = Some(summary.remote_path.clone());
                    self.transfer.browser.selected_remote_paths.clear();
                    self.transfer
                        .browser
                        .selected_remote_paths
                        .insert(summary.remote_path.clone());
                    effects.remote_path_to_set = Some(summary.remote_path.clone());
                } else {
                    self.transfer.browser.status =
                        format!("uploaded to {}", truncate_preview(&parent_path, 48));
                }

                job.entries = entries;
                self.shell.set_status(format!(
                    "remote upload completed in {parent_path}: {}",
                    job.detail
                ));
            }
            _ => unreachable!("event routed to the wrong transfer domain"),
        }
    }
}
