use super::operations::FileManagerSelection;
use super::pane::{PaneEndpoint, PaneId};
use super::view::FileManagerNameKind;
use super::workspace::{FileManagerListResult, FileManagerWorkspace};
use crate::features::NyaTermApp;
use crate::features::runtime_jobs::await_blocking_job;
use crate::features::text_inputs::TextInputSetup;
use crate::features::transfers::file_operations::{
    FileMutation, FileMutationIntent, FileTransferOperation,
};
use crate::features::view_widgets::dialogs::ConfirmationOptions;
use gpui::{Context, Window, prelude::*};
use nyaterm_files::file_browser::{FileBrowserBackendKind, FileBrowserService};
use nyaterm_files::sftp::RemoteFilePath;
use nyaterm_i18n::t;
use std::time::Duration;

/// Whether a listing failure is one a retry cannot fix.
///
/// Refused credentials and missing permissions fail the same way every time, so
/// the retry budget is better spent on a backend that is still coming up.
fn listing_failure_is_permanent(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    [
        "permission denied",
        "authentication failed",
        "authentication failures",
        "no supported authentication",
        "host key verification failed",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
}

impl NyaTermApp {
    pub(in crate::features) fn file_browser_backend_for_endpoint(
        &self,
        endpoint: &PaneEndpoint,
    ) -> FileBrowserBackendKind {
        match endpoint {
            PaneEndpoint::Session(id) => self
                .session
                .file_browser_backend_support_for_session(id)
                .unwrap_or(FileBrowserBackendKind::Remote),
            _ => endpoint.kind(),
        }
    }

    pub(in crate::features) fn file_browser_service_for_endpoint(
        &mut self,
        endpoint: &PaneEndpoint,
    ) -> anyhow::Result<FileBrowserService> {
        match endpoint {
            PaneEndpoint::Local => Ok(FileBrowserService::local()),
            PaneEndpoint::Adb(key) => self.android.file_service(key).map(FileBrowserService::Adb),
            PaneEndpoint::Mtp(key) => self.mtp_file_service(key).map(FileBrowserService::Mtp),
            PaneEndpoint::Session(id) => self.file_browser_service_for_session(id),
            PaneEndpoint::OfflineConnection(_) => {
                anyhow::bail!("reconnect the source before browsing files")
            }
        }
    }

    pub(in crate::features) fn navigate_file_manager_pane(
        &mut self,
        manager_id: String,
        pane_id: PaneId,
        path: RemoteFilePath,
        cx: &mut Context<Self>,
    ) {
        let Some(workspace) = self.file_manager.workspace(&manager_id) else {
            return;
        };
        let (endpoint, generation, snapshot) = workspace.update(cx, |workspace, cx| {
            let pane = workspace.pane_mut(pane_id);
            let snapshot = pane.capture_navigation();
            let generation = pane.begin_load(path.clone());
            cx.notify();
            (pane.endpoint.clone(), generation, snapshot)
        });
        let request_id = nyaterm_core::uuid();
        let backend = self.file_browser_backend_for_endpoint(&endpoint);
        let service = match self.file_browser_service_for_endpoint(&endpoint) {
            Ok(service) => service,
            Err(error) => {
                crate::features::android::labels::log_file_error(
                    "list-directory",
                    backend,
                    &request_id,
                    &error,
                );
                let show_hidden = self.settings.summary().ui_file_explorer_show_hidden_files;
                workspace.update(cx, |workspace, cx| {
                    workspace.apply_list_result(
                        FileManagerListResult {
                            pane: pane_id,
                            generation,
                            endpoint,
                            path,
                            snapshot,
                            result: Err(crate::features::android::labels::file_error_message(
                                &error,
                            )),
                        },
                        show_hidden,
                    );
                    let pane = workspace.pane_mut(pane_id);
                    pane.disconnected = true;
                    cx.notify();
                });
                self.retry_file_manager_initial_listing(manager_id, pane_id, cx);
                return;
            }
        };
        if matches!(service, FileBrowserService::Remote(_)) {
            self.browse_file_manager_pane(
                workspace,
                super::browse_runtime::PaneBrowseRequest {
                    pane: pane_id,
                    endpoint,
                    generation,
                    path,
                    baseline: snapshot,
                },
                service,
                cx,
            );
            return;
        }
        let task = self.blocking_jobs.submit_task("file-manager-list", {
            let path = path.clone();
            move |_| {
                service.list_dir_path(&path).map_err(|error| {
                    crate::features::android::labels::log_file_error(
                        "list-directory",
                        service.kind(),
                        &request_id,
                        &error,
                    );
                    let missing = error.chain().any(|cause| {
                        if matches!(
                            cause.downcast_ref::<nyaterm_android::mtp::ErrorCode>(),
                            Some(nyaterm_android::mtp::ErrorCode::NotFound)
                        ) {
                            return true;
                        }
                        matches!(
                            cause.downcast_ref::<nyaterm_android::error::AdbError>(),
                            Some(nyaterm_android::error::AdbError::FileMissing)
                        ) || cause
                            .downcast_ref::<std::io::Error>()
                            .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound)
                    }) || (!matches!(service, FileBrowserService::Adb(_))
                        && (error.to_string().contains("No such file")
                            || error.to_string().contains("no such file")));
                    (missing, error)
                })
            }
        });
        cx.spawn(async move |this, cx| {
            let result = match await_blocking_job(task).await {
                Ok(result) => result,
                Err(error) => Err((
                    false,
                    if backend == FileBrowserBackendKind::Adb {
                        anyhow::Error::new(nyaterm_files::adb::AdbFileError)
                    } else {
                        anyhow::Error::msg(error)
                    },
                )),
            };
            let missing = result.as_ref().err().is_some_and(|(missing, _)| *missing);
            let success = result.is_ok();
            let retry_manager_id = manager_id.clone();
            let _ = this.update(cx, |app, cx| {
                let show_hidden = app.settings.summary().ui_file_explorer_show_hidden_files;
                let changed = workspace.update(cx, |workspace, cx| {
                    let changed = workspace.apply_list_result(
                        FileManagerListResult {
                            pane: pane_id,
                            generation,
                            endpoint: endpoint.clone(),
                            path: path.clone(),
                            snapshot,
                            result: result.map_err(|(_, error)| {
                                crate::features::android::labels::file_error_message(&error)
                            }),
                        },
                        show_hidden,
                    );
                    if changed {
                        cx.notify();
                    }
                    changed
                });
                if changed && success {
                    app.file_manager
                        .finish_initial_listing(&manager_id, pane_id);
                    app.persist_file_manager_settings(cx);
                }
                if !success {
                    app.retry_file_manager_initial_listing(retry_manager_id, pane_id, cx);
                }
                if changed
                    && missing
                    && workspace.read(cx).pane(pane_id).home_dir != path.display_path
                {
                    app.shell
                        .set_status(t!("fileManager.directoryMissing").to_string());
                    app.navigate_file_manager_home(manager_id, pane_id, cx);
                }
            });
        })
        .detach();
    }

    pub(in crate::features) fn navigate_file_manager_home(
        &mut self,
        manager_id: String,
        pane_id: PaneId,
        cx: &mut Context<Self>,
    ) {
        let Some(workspace) = self.file_manager.workspace(&manager_id) else {
            return;
        };
        let endpoint = workspace.read(cx).pane(pane_id).endpoint.clone();
        let request_id = nyaterm_core::uuid();
        let backend = self.file_browser_backend_for_endpoint(&endpoint);
        let service = match self.file_browser_service_for_endpoint(&endpoint) {
            Ok(service) => service,
            Err(error) => {
                crate::features::android::labels::log_file_error(
                    "resolve-home",
                    backend,
                    &request_id,
                    &error,
                );
                workspace.update(cx, |workspace, cx| {
                    let pane = workspace.pane_mut(pane_id);
                    pane.disconnected = true;
                    pane.loading = false;
                    pane.home_dir_pending = false;
                    pane.error = Some(crate::features::android::labels::file_error_message(&error));
                    cx.notify();
                });
                self.retry_file_manager_initial_listing(manager_id, pane_id, cx);
                return;
            }
        };
        let generation = workspace.update(cx, |workspace, cx| {
            let pane = workspace.pane_mut(pane_id);
            pane.generation = pane.generation.wrapping_add(1);
            pane.path_menu = None;
            pane.path_editing = false;
            pane.loading = true;
            pane.error = None;
            cx.notify();
            pane.generation
        });
        let task = self
            .blocking_jobs
            .submit_task("file-manager-home", move |_| {
                service.home_dir().inspect_err(|error| {
                    crate::features::android::labels::log_file_error(
                        "resolve-home",
                        service.kind(),
                        &request_id,
                        error,
                    )
                })
            });
        cx.spawn(async move |this, cx| {
            let result = await_blocking_job(task)
                .await
                .map_err(|error| {
                    if backend == FileBrowserBackendKind::Adb {
                        anyhow::Error::new(nyaterm_files::adb::AdbFileError)
                    } else {
                        anyhow::Error::msg(error)
                    }
                })
                .and_then(|result| result);
            let _ = this.update(cx, |app, cx| {
                if workspace.read(cx).pane(pane_id).generation != generation
                    || workspace.read(cx).pane(pane_id).endpoint != endpoint
                {
                    return;
                }
                match result {
                    Ok(home) => {
                        workspace.update(cx, |workspace, _| {
                            let pane = workspace.pane_mut(pane_id);
                            pane.home_dir = home.clone();
                            pane.home_dir_pending = false;
                        });
                        app.navigate_file_manager_pane(
                            manager_id,
                            pane_id,
                            RemoteFilePath::new(home),
                            cx,
                        );
                    }
                    Err(error) => {
                        workspace.update(cx, |workspace, cx| {
                            let pane = workspace.pane_mut(pane_id);
                            pane.loading = false;
                            pane.home_dir_pending = false;
                            pane.error =
                                Some(crate::features::android::labels::file_error_message(&error));
                            cx.notify();
                        });
                        app.retry_file_manager_initial_listing(manager_id, pane_id, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// Give a pane whose first listing never completed one more attempt.
    ///
    /// A file-only session can lose its first navigation to a backend that is
    /// still settling, and it has no shell output that would retrigger the
    /// load. Settled panes are never retried and the per-pane budget keeps a
    /// permanently broken endpoint from looping. The waits span the seconds a
    /// connection handshake can take, so a retry that a frame-deferred one
    /// would waste is still able to land after the backend comes up.
    pub(in crate::features) fn retry_file_manager_initial_listing(
        &mut self,
        manager_id: String,
        pane_id: PaneId,
        cx: &mut Context<Self>,
    ) {
        const MAX_INITIAL_RELOADS: u8 = 6;
        let Some(workspace) = self.file_manager.workspace(&manager_id) else {
            return;
        };
        let endpoint = workspace.read(cx).pane(pane_id).endpoint.clone();
        if let PaneEndpoint::Session(id) = &endpoint
            && !self.sftp_session_ready(id)
        {
            // Waiting for a backend is not a failed listing: spend no budget
            // and let the readiness confirmation start the load.
            return;
        }
        if !workspace.read(cx).pane(pane_id).needs_initial_listing() {
            return;
        }
        let permanent = workspace
            .read(cx)
            .pane(pane_id)
            .error
            .as_deref()
            .is_some_and(listing_failure_is_permanent);
        if permanent {
            // Wrong credentials or permissions repeat identically; the pane
            // already says why, so retrying would only delay the message.
            return;
        }
        let key = format!("{manager_id}/{}", pane_id.as_str());
        let attempts = self.file_manager.initial_reloads.entry(key).or_default();
        if *attempts >= MAX_INITIAL_RELOADS {
            return;
        }
        *attempts += 1;
        // Recover short readiness races quickly, while retaining later attempts
        // for backends that need several seconds to recover.
        let delay = match *attempts {
            1 => Duration::from_millis(100),
            2 => Duration::from_millis(200),
            3 => Duration::from_millis(400),
            4 => Duration::from_millis(800),
            5 => Duration::from_secs(3),
            _ => Duration::from_secs(5),
        };
        let workspace_id = workspace.entity_id();
        let generation = workspace.read(cx).pane(pane_id).generation;
        let app = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(delay).await;
            let _ = app.update(cx, |app, cx| {
                let Some(workspace) = app.file_manager.workspace(&manager_id) else {
                    return;
                };
                let pane = workspace.read(cx).pane(pane_id);
                if workspace.entity_id() != workspace_id
                    || pane.generation != generation
                    || pane.endpoint != endpoint
                    || !pane.needs_initial_listing()
                    || pane
                        .error
                        .as_deref()
                        .is_some_and(listing_failure_is_permanent)
                {
                    return;
                }
                if let PaneEndpoint::Session(id) = &endpoint
                    && (app.session.is_disconnected(id) || !app.sftp_session_ready(id))
                {
                    return;
                }
                app.refresh_file_manager_pane(manager_id, pane_id, cx);
            });
        })
        .detach();
    }

    /// Keep re-checking a file-only session that is still waiting for its backend.
    ///
    /// A standalone SFTP pane lists its directory once the backend reports ready,
    /// and that readiness is one event per session. The event can be missed — or
    /// arrive before the view exists — and a file-only session has no shell output
    /// that would retrigger the load, so the pane stays empty until the user
    /// presses refresh. This re-checks readiness on a slow schedule instead, using
    /// the same path a tab ensure uses.
    pub(in crate::features) fn watch_file_manager_initial_listing(
        &mut self,
        session_id: &str,
        cx: &mut Context<Self>,
    ) {
        const CHECK: Duration = Duration::from_millis(250);
        /// Enough ticks to cover a connection that needs half a minute, without
        /// asking a backend that never becomes usable forever.
        const MAX_CHECKS: u16 = 120;

        let manager_id = format!("sftp-{session_id}");
        let Some(workspace) = self.file_manager.workspace(&manager_id) else {
            self.file_manager.forget_initial_listing(session_id);
            return;
        };
        // A pane is only worth watching while it waits for its backend: a listing
        // already requested must keep exactly the timing it would have without
        // this watch, and a failed one stays with the retry ladder.
        let waiting = [PaneId::Left, PaneId::Right]
            .into_iter()
            .any(|pane| workspace.read(cx).pane(pane).waiting_for_backend);
        if !waiting || self.session.is_disconnected(session_id) {
            self.file_manager.forget_initial_listing(session_id);
            return;
        }
        let watch = self
            .file_manager
            .initial_listing_watches
            .entry(session_id.to_string())
            .or_default();
        if watch.checks >= MAX_CHECKS || watch.task.is_some() {
            // One check per session at a time; a burst of asks is still one check.
            return;
        }
        let session_id = session_id.to_string();
        let app = cx.entity().downgrade();
        watch.task = Some(cx.spawn(async move |_, cx| {
            cx.background_executor().timer(CHECK).await;
            let _ = app.update(cx, |app, cx| {
                let Some(watch) = app
                    .file_manager
                    .initial_listing_watches
                    .get_mut(&session_id)
                else {
                    return;
                };
                watch.task.take();
                watch.checks += 1;
                let waiting = app
                    .file_manager
                    .workspace(&manager_id)
                    .is_some_and(|workspace| {
                        [PaneId::Left, PaneId::Right].into_iter().any(|pane| {
                            let pane = workspace.read(cx).pane(pane);
                            pane.endpoint.session_id() == Some(session_id.as_str())
                                && pane.waiting_for_backend
                        })
                    });
                if !waiting || app.session.is_disconnected(&session_id) {
                    app.file_manager.forget_initial_listing(&session_id);
                    return;
                }
                app.poll_sftp_session_readiness(&session_id, cx);
            });
        }));
    }

    pub(in crate::features) fn refresh_file_manager_pane(
        &mut self,
        manager_id: String,
        pane_id: PaneId,
        cx: &mut Context<Self>,
    ) {
        let Some(workspace) = self.file_manager.workspace(&manager_id) else {
            return;
        };
        let endpoint = workspace.read(cx).pane(pane_id).endpoint.clone();
        let path = workspace.read(cx).pane(pane_id).path.clone();
        // A listing that lands while the user types a path must not close the
        // editor or move the pane: the field stays until submit or escape.
        if workspace.read(cx).pane(pane_id).path_editing {
            return;
        }
        self.transfer
            .directory_browser
            .invalidate_path(&endpoint, &path);
        self.file_manager.start_initial_listing(
            &manager_id,
            pane_id,
            workspace
                .read(cx)
                .pane(pane_id)
                .last_successful_path
                .is_none(),
        );
        if path.display_path.is_empty() {
            self.navigate_file_manager_home(manager_id, pane_id, cx);
        } else {
            self.navigate_file_manager_pane(manager_id, pane_id, path, cx);
        }
    }

    pub(in crate::features) fn refresh_file_manager_directory(
        &mut self,
        endpoint: &PaneEndpoint,
        path: &RemoteFilePath,
        cx: &mut Context<Self>,
    ) {
        self.transfer
            .directory_browser
            .invalidate_endpoint(endpoint);
        // A mutation can affect a completion's parent even when the pane is
        // currently displaying another directory. Invalidate editor caches too.
        for workspace in self.file_manager.all_workspaces() {
            workspace.update(cx, |workspace, cx| {
                for pane in [PaneId::Left, PaneId::Right] {
                    if workspace.pane(pane).endpoint == *endpoint {
                        workspace.pane_mut(pane).completion.hide();
                        workspace.pane_mut(pane).completion.suppressed = false;
                        workspace.refresh_path_completion(pane, cx);
                    }
                }
            });
        }
        if self
            .transfer
            .browser_view()
            .completion
            .source
            .as_ref()
            .is_some_and(|(source, _, _)| source == endpoint)
        {
            self.transfer.path_completion_mut().hide();
            self.transfer.path_completion_mut().suppressed = false;
            self.refresh_transfer_path_completion(cx);
        }
        let backend = self.file_browser_backend_for_endpoint(endpoint);
        let targets: Vec<_> = self
            .file_manager
            .all_workspaces()
            .flat_map(|workspace| {
                let id = workspace.read(cx).id.clone();
                [PaneId::Left, PaneId::Right]
                    .into_iter()
                    .filter_map(|pane_id| {
                        let pane = workspace.read(cx).pane(pane_id);
                        (pane.endpoint == *endpoint
                            && (pane.path.raw_path_token.is_none()
                                || path.raw_path_token.is_none()
                                || pane.path.raw_path_token == path.raw_path_token)
                            && nyaterm_files::file_browser::file_browser_path_eq(
                                backend,
                                &pane.path.display_path,
                                &path.display_path,
                            ))
                        .then(|| (id.clone(), pane_id))
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        for (id, pane) in targets {
            self.refresh_file_manager_pane(id, pane, cx);
        }
        let sessions: Vec<_> = self
            .session
            .session_ids()
            .filter(|session| match endpoint {
                PaneEndpoint::Local => {
                    self.session
                        .file_browser_backend_support_for_session(session)
                        == Some(nyaterm_files::file_browser::FileBrowserBackendKind::Local)
                }
                PaneEndpoint::Mtp(key) | PaneEndpoint::Adb(key) => self
                    .android_config_for_session(session)
                    .is_some_and(|config| config.device_key == *key),
                PaneEndpoint::Session(id) => *session == id,
                PaneEndpoint::OfflineConnection(_) => false,
            })
            .map(str::to_string)
            .collect();
        let active = self.session.active_id_owned();
        for session in sessions {
            self.transfer
                .invalidate_file_operation_directory(&session, path);
        }
        let browser = self.transfer.browser_remote_file_path();
        let matches_active = match endpoint {
            PaneEndpoint::Local => {
                self.session.active_file_browser_backend()
                    == Some(nyaterm_files::file_browser::FileBrowserBackendKind::Local)
            }
            PaneEndpoint::Mtp(key) | PaneEndpoint::Adb(key) => active
                .as_deref()
                .and_then(|id| self.android_config_for_session(id))
                .is_some_and(|config| config.device_key == *key),
            PaneEndpoint::Session(id) => active.as_ref() == Some(id),
            PaneEndpoint::OfflineConnection(_) => false,
        };
        if matches_active
            && !self.transfer.browser_view().loading
            && browser.display_path == path.display_path
            && (browser.raw_path_token.is_none()
                || path.raw_path_token.is_none()
                || browser.raw_path_token == path.raw_path_token)
        {
            if let Some(active) = active {
                self.transfer.take_delete_refresh_pending(&active);
            }
            self.open_transfer_browser_directory_path(browser, cx);
        }
    }

    pub(in crate::features) fn mark_file_manager_session_disconnected(
        &mut self,
        session_id: &str,
        disconnected: bool,
        cx: &mut Context<Self>,
    ) {
        let workspaces: Vec<_> = self.file_manager.all_workspaces().collect();
        for workspace in workspaces {
            workspace.update(cx, |workspace, cx| {
                workspace.mark_disconnected(session_id, disconnected);
                cx.notify();
            });
        }
        if !disconnected {
            self.refresh_file_manager_session_panes(session_id, cx);
        } else {
            self.clear_file_manager_initial_reloads(session_id, cx);
        }
    }

    /// Forget everything the initial-listing driver knows about a session's panes.
    ///
    /// A reconnect reuses the session id and starts a new backend, so both the
    /// retries spent on the previous connection and the bookkeeping of the driver
    /// must go with it. Bookkeeping left behind would make the pane believe a
    /// check is already scheduled and never list the new connection at all.
    fn clear_file_manager_initial_reloads(&mut self, session_id: &str, cx: &mut Context<Self>) {
        let keys: Vec<String> = self
            .file_manager
            .all_workspaces()
            .flat_map(|workspace| {
                let manager_id = workspace.read(cx).id.clone();
                workspace
                    .read(cx)
                    .pane_ids_for_session(session_id)
                    .into_iter()
                    .map(move |pane| format!("{manager_id}/{}", pane.as_str()))
            })
            .collect();
        for key in keys {
            self.file_manager.initial_reloads.remove(&key);
            self.file_manager.initial_listing_started.remove(&key);
        }
        // A reconnect reuses the session id, so the watch that counted checks for
        // the previous connection must start over with the new one.
        self.file_manager.forget_initial_listing(session_id);
    }

    pub(in crate::features) fn refresh_file_manager_session_panes(
        &mut self,
        session_id: &str,
        cx: &mut Context<Self>,
    ) {
        let workspaces: Vec<_> = self
            .file_manager
            .all_workspaces()
            .map(|entity| (entity.read(cx).id.clone(), entity.clone()))
            .collect();
        for (manager_id, workspace) in workspaces {
            let panes = workspace.read(cx).pane_ids_for_session(session_id);
            for pane in panes {
                self.refresh_file_manager_pane(manager_id.clone(), pane, cx);
            }
        }
    }

    pub(in crate::features) fn confirm_file_manager_delete_selection(
        &mut self,
        origin: String,
        selection: FileManagerSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if selection.entries.is_empty() {
            return;
        }
        let count = selection.entries.len();
        self.open_confirm_dialog(
            (
                t!("fileExplorer.delete").to_string(),
                t!("fileManager.deleteConfirm", count = count).to_string(),
                t!("fileExplorer.delete").to_string(),
                ConfirmationOptions::default_action(true),
                move |app, _, cx| {
                    for entry in &selection.entries {
                        app.submit_file_mutation(
                            origin.clone(),
                            FileMutationIntent {
                                endpoint: selection.endpoint.clone(),
                                directory: selection.directory.clone(),
                                mutation: FileMutation::Delete(entry.remote_path()),
                            },
                            cx,
                        );
                    }
                    true
                },
            ),
            window,
            cx,
        );
    }

    pub(in crate::features) fn open_file_manager_name_target(
        &mut self,
        origin: String,
        selection: FileManagerSelection,
        kind: FileManagerNameKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(kind, FileManagerNameKind::Rename) && selection.entries.len() != 1 {
            return;
        }
        self.forget_text_inputs("file-manager.name");
        let initial = if matches!(kind, FileManagerNameKind::Rename) {
            selection
                .entries
                .first()
                .map(|entry| entry.name.clone())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let title = match kind {
            FileManagerNameKind::Folder => t!("fileExplorer.newFolder"),
            FileManagerNameKind::File => t!("fileExplorer.newFile"),
            FileManagerNameKind::Rename => t!("fileExplorer.cmRename"),
        }
        .to_string();
        self.open_form_dialog(
            (
                title,
                420.,
                t!("common.confirm").to_string(),
                move |app, _, cx| {
                    app.text_input_box(
                        "file-manager.name",
                        &initial,
                        TextInputSetup::placeholder(t!("fileExplorer.name")),
                        cx,
                    )
                    .into_any_element()
                },
                move |app, _, cx| {
                    let name = app
                        .existing_text_input("file-manager.name")
                        .map(|field| field.read(cx).value(cx))
                        .unwrap_or_default();
                    if !nyaterm_files::file_browser::valid_file_browser_child_name(
                        selection.endpoint.kind(),
                        &name,
                    ) {
                        app.shell
                            .set_status(t!("fileManager.invalidName").to_string());
                        return false;
                    }
                    let mutation = match kind {
                        FileManagerNameKind::Folder => FileMutation::CreateDirectory(name),
                        FileManagerNameKind::File => FileMutation::CreateFile(name),
                        FileManagerNameKind::Rename => {
                            let Some(entry) = selection.entries.first() else {
                                return true;
                            };
                            FileMutation::Rename {
                                source: entry.remote_path(),
                                name,
                            }
                        }
                    };
                    app.submit_file_mutation(
                        origin.clone(),
                        FileMutationIntent {
                            endpoint: selection.endpoint.clone(),
                            directory: selection.directory.clone(),
                            mutation,
                        },
                        cx,
                    );
                    true
                },
                |app, cx| {
                    app.forget_text_inputs("file-manager.name");
                    cx.notify();
                },
            ),
            window,
            cx,
        );
    }

    pub(in crate::features) fn workspace_references_session(
        &self,
        session_id: &str,
        cx: &gpui::App,
    ) -> bool {
        self.transfer.editor_references_session(session_id)
            || self.file_manager.references_session(session_id, cx)
            || self.transfer.file_operation_references_session(session_id)
    }
}

impl FileManagerWorkspace {
    pub(super) fn can_send_to_peer(&self, pane: PaneId) -> bool {
        let source = self.pane(pane);
        let target = self.pane(pane.other());
        if source.disconnected
            || target.disconnected
            || source.loading
            || target.loading
            || target.path.display_path.is_empty()
            || matches!(source.endpoint, PaneEndpoint::OfflineConnection(_))
            || matches!(target.endpoint, PaneEndpoint::OfflineConnection(_))
        {
            return false;
        }
        !matches!(
            (&source.endpoint, &target.endpoint),
            (PaneEndpoint::Mtp(_), _) | (_, PaneEndpoint::Mtp(_))
        ) || matches!(
            (&source.endpoint, &target.endpoint),
            (PaneEndpoint::Mtp(_), PaneEndpoint::Local)
                | (PaneEndpoint::Local, PaneEndpoint::Mtp(_))
        )
    }

    pub(super) fn peer_transfer_intent(
        &self,
        pane: PaneId,
        key: &str,
    ) -> Option<crate::features::transfers::file_operations::FileTransferIntent> {
        if !self.can_send_to_peer(pane) {
            return None;
        }
        let source = self.pane(pane);
        let target = self.pane(pane.other());
        let entry = source
            .entries
            .iter()
            .find(|entry| entry.matches_identity(key))?;
        Some(
            crate::features::transfers::file_operations::FileTransferIntent {
                source: source.endpoint.clone(),
                // Match context-menu and drag semantics without changing selection.
                entries: source.drag_entries(entry),
                target: target.endpoint.clone(),
                target_directory: target.path.clone(),
                operation: FileTransferOperation::Copy,
            },
        )
    }

    pub(in crate::features) fn transfer_intent(
        &self,
        operation: FileTransferOperation,
    ) -> crate::features::transfers::file_operations::FileTransferIntent {
        let source = self.active_pane();
        let target = self.pane(self.active.other());
        crate::features::transfers::file_operations::FileTransferIntent {
            source: source.endpoint.clone(),
            entries: source.selected_entries(),
            target: target.endpoint.clone(),
            target_directory: target.path.clone(),
            operation,
        }
    }

    pub(in crate::features) fn selection(&self, pane: PaneId) -> FileManagerSelection {
        let pane = self.pane(pane);
        FileManagerSelection {
            endpoint: pane.endpoint.clone(),
            directory: pane.path.clone(),
            entries: pane.selected_entries(),
        }
    }
}
