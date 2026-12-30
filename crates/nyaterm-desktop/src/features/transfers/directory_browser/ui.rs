use super::DirectoryKey;
use crate::features::NyaTermApp;
use crate::features::transfers::file_operations::FileOperationEndpoint;
use crate::models::{
    TransferBrowserChildrenMenuStatus, TransferBrowserPathMenuKind, TransferJobEvent,
    TransferJobKind, TransferJobOutput, TransferJobResult,
};
use gpui::Context;
use nyaterm_files::file_browser::FileBrowserService;
use nyaterm_files::sftp::{RemoteFilePath, SFTP_TRANSFER_CANCELLED};
use nyaterm_i18n::t;

impl NyaTermApp {
    pub(in crate::features) fn start_progressive_transfer_listing(
        &mut self,
        id: String,
        path: RemoteFilePath,
        service: FileBrowserService,
        cx: &mut Context<Self>,
    ) {
        let Some(job) = self.transfer.transfer_job(&id) else {
            return;
        };
        let kind = job.kind.clone();
        let Some(session) = job.session_id.clone() else {
            return;
        };
        let access = self.file_access_generation(&session);
        let endpoint = FileOperationEndpoint::Session(session.clone());
        let key = DirectoryKey::new(endpoint, access, &service, &path);
        let retry_service = service.clone();
        let mut subscription = if matches!(kind, TransferJobKind::ListTree { .. }) {
            self.transfer.directory_browser.request_tree(
                key,
                path.clone(),
                service,
                &self.blocking_jobs,
            )
        } else {
            self.transfer
                .directory_browser
                .request(key, path.clone(), service, &self.blocking_jobs)
        };
        let cancellation = subscription.cancellation();
        self.transfer
            .directory_cancellations
            .insert(id.clone(), cancellation.clone());
        if matches!(kind, TransferJobKind::ListTree { .. }) {
            self.transfer
                .bind_tree_listing_cancellation(&id, cancellation);
        }
        let tx = self.transfer.transfer_event_sender();
        cx.spawn(async move |app, cx| {
            loop {
                let snapshot = subscription.snapshot();
                let finished = snapshot.finished
                    || (snapshot.complete
                        && !snapshot.cached
                        && matches!(
                            kind,
                            TransferJobKind::ListTree { .. } | TransferJobKind::ListChildren { .. }
                        ));
                if finished
                    && snapshot.error.is_some()
                    && snapshot.entries.is_empty()
                    && matches!(kind, TransferJobKind::InitialDirectory)
                    && path.display_path != "/"
                {
                    let _ = app.update(cx, |app, cx| {
                        if app.transfer.browser.navigation_jobs.get(&session) != Some(&id)
                            || app.file_access_generation(&session) != access
                        {
                            return;
                        }
                        if app.session.active_id() == Some(session.as_str()) {
                            app.transfer.browser.path = "/".into();
                            app.transfer.browser.raw_path_token = None;
                            app.transfer.set_remote_path("/");
                        }
                        app.start_progressive_transfer_listing(
                            id.clone(),
                            RemoteFilePath::new("/"),
                            retry_service.clone(),
                            cx,
                        );
                    });
                    return;
                }

                let keep = app
                    .update(cx, |app, cx| {
                        if app.file_access_generation(&session) != access
                            || app.session.is_disconnected(&session)
                        {
                            return false;
                        }
                        if app.transfer.transfer_job(&id).is_none() {
                            return false;
                        }
                        if matches!(
                            kind,
                            TransferJobKind::ListDir { .. }
                                | TransferJobKind::SyncCwd { .. }
                                | TransferJobKind::InitialDirectory
                        ) && app.transfer.browser.navigation_jobs.get(&session) != Some(&id)
                        {
                            return false;
                        }
                        match &kind {
                            TransferJobKind::ListTree { generation, .. } => {
                                if !snapshot.entries.is_empty() || snapshot.complete {
                                    app.transfer.preview_tree_listing(
                                        &session,
                                        &path,
                                        *generation,
                                        snapshot.entries.clone(),
                                    );
                                }
                            }
                            TransferJobKind::ListChildren { remote_path } => {
                                if app.session.active_id() == Some(session.as_str())
                                    && let Some(menu) = app.transfer.browser.path_menu.as_mut()
                                    && let TransferBrowserPathMenuKind::Children {
                                        path,
                                        request_id,
                                        status,
                                        ..
                                    } = &mut menu.kind
                                    && path == remote_path
                                    && request_id.as_deref() == Some(id.as_str())
                                    && (!snapshot.entries.is_empty() || snapshot.complete)
                                {
                                    *status = TransferBrowserChildrenMenuStatus::Ready(
                                        snapshot
                                            .entries
                                            .iter()
                                            .filter(|entry| entry.is_directory())
                                            .cloned()
                                            .collect(),
                                    );
                                }
                            }
                            _ => {
                                if app.session.active_id() == Some(session.as_str()) {
                                    if snapshot.complete
                                        || snapshot.cached
                                        || !snapshot.entries.is_empty()
                                    {
                                        app.transfer.browser.entries = snapshot.entries.clone();
                                        app.transfer.directory_pending_links =
                                            snapshot.pending_links.clone();
                                    }
                                    app.transfer.browser.loading =
                                        (!snapshot.complete || snapshot.cached) && !finished;
                                    app.transfer.browser.status =
                                        if let Some(error) = &snapshot.error {
                                            error.clone()
                                        } else if app.transfer.browser.loading {
                                            format!(
                                                "{} · {}",
                                                t!("fileManager.loading"),
                                                snapshot.entries.len()
                                            )
                                        } else {
                                            format!("{} item(s)", snapshot.entries.len())
                                        };
                                    app.transfer.browser.error = snapshot.error.clone();
                                    if snapshot.error.is_some() && !snapshot.entries.is_empty() {
                                        app.transfer.browser.pending_navigations.remove(&id);
                                    }
                                }
                            }
                        }
                        app.defer_transfer_panel_snapshot_flush(cx);
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
                if finished {
                    let result = if let Some(error) = snapshot.error {
                        Err(error)
                    } else {
                        let entries = snapshot.entries.as_ref().clone();
                        Ok(match &kind {
                            TransferJobKind::ListTree { .. } => {
                                TransferJobOutput::TreeEntries(entries)
                            }
                            TransferJobKind::ListChildren { remote_path } => {
                                TransferJobOutput::ChildEntries {
                                    remote_path: remote_path.clone(),
                                    entries,
                                }
                            }
                            TransferJobKind::SyncCwd { .. } => TransferJobOutput::CwdSynced {
                                remote_path: path.display_path.clone(),
                                entries,
                            },
                            TransferJobKind::InitialDirectory => {
                                TransferJobOutput::InitialDirectory {
                                    path: path.display_path.clone(),
                                    entries,
                                }
                            }
                            _ => TransferJobOutput::Entries(entries),
                        })
                    };
                    let _ = tx.unbounded_send(TransferJobResult {
                        id,
                        event: TransferJobEvent::Finished(result),
                    });
                    return;
                }
                if !subscription.changed().await {
                    break;
                }
            }
            let _ = tx.unbounded_send(TransferJobResult {
                id,
                event: TransferJobEvent::Finished(Err(SFTP_TRANSFER_CANCELLED.into())),
            });
        })
        .detach();
        cx.notify();
    }
}
