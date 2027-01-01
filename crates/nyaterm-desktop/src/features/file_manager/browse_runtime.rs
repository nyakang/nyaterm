use super::pane::{PaneEndpoint, PaneId, PaneNavigationSnapshot};
use super::workspace::{FileManagerListResult, FileManagerWorkspace};
use crate::features::NyaTermApp;
use crate::features::transfers::directory_browser::DirectoryKey;
use gpui::{Context, Entity};
use nyaterm_files::file_browser::FileBrowserService;
use nyaterm_files::sftp::RemoteFilePath;
use nyaterm_i18n::t;

pub(super) struct PaneBrowseRequest {
    pub pane: PaneId,
    pub endpoint: PaneEndpoint,
    pub generation: u64,
    pub path: RemoteFilePath,
    pub baseline: PaneNavigationSnapshot,
}

/// What one subscription step changed, so the app can drive recovery outside
/// the workspace borrow.
struct BrowseStep {
    manager_id: String,
    /// The listing failed before anything was shown: worth a backstage retry.
    retry: bool,
    /// The directory is gone, so landing on the pane's home is better than an
    /// error that only the refresh button clears.
    missing: bool,
    /// This step committed the pane's first successful listing.
    committed: bool,
}

/// Whether a remote listing failure means the directory itself is gone.
fn directory_missing(message: &str) -> bool {
    message.contains("No such file") || message.contains("no such file")
}

impl NyaTermApp {
    pub(super) fn browse_file_manager_pane(
        &mut self,
        workspace: Entity<FileManagerWorkspace>,
        request: PaneBrowseRequest,
        service: FileBrowserService,
        cx: &mut Context<Self>,
    ) {
        let PaneBrowseRequest {
            pane: pane_id,
            endpoint,
            generation,
            path,
            baseline,
        } = request;
        let access = endpoint
            .session_id()
            .and_then(|id| self.file_access_generation(id));
        let key = DirectoryKey::new(endpoint.clone(), access, &service, &path);
        let mut subscription = self.transfer.directory_browser.request(
            key,
            path.clone(),
            service,
            &self.blocking_jobs,
        );
        workspace.update(cx, |workspace, _| {
            workspace.pane_mut(pane_id).directory_cancellation = Some(subscription.cancellation());
        });
        let workspace = workspace.downgrade();
        cx.spawn(async move |app, cx| {
            let mut committed = false;
            let mut displayed = false;
            loop {
                let snapshot = subscription.snapshot();
                let finished = snapshot.finished;
                let step = app
                    .update(cx, |app, cx| {
                        let workspace = workspace.upgrade()?;
                        let manager_id = workspace.read(cx).id.clone();
                        if endpoint
                            .session_id()
                            .and_then(|id| app.file_access_generation(id))
                            != access
                        {
                            return None;
                        }
                        let show_hidden = app.settings.summary().ui_file_explorer_show_hidden_files;
                        let mut retry = false;
                        let mut missing = false;
                        let committed_now = workspace.update(cx, |workspace, cx| {
                            let pane = workspace.pane_mut(pane_id);
                            if pane.generation != generation
                                || pane.endpoint != endpoint
                                || pane.path != path
                            {
                                return false;
                            }
                            if snapshot.error.is_some() && !displayed && snapshot.entries.is_empty()
                            {
                                let error = snapshot.error.clone().unwrap_or_default();
                                let go_home =
                                    directory_missing(&error) && pane.home_dir != path.display_path;
                                workspace.apply_list_result(
                                    FileManagerListResult {
                                        pane: pane_id,
                                        generation,
                                        endpoint: endpoint.clone(),
                                        path: path.clone(),
                                        snapshot: baseline.clone(),
                                        result: Err(error),
                                    },
                                    show_hidden,
                                );
                                if go_home {
                                    missing = true;
                                } else {
                                    // The first listing of a file-only session can
                                    // land before its backend is usable; retry it
                                    // backstage instead of leaving the pane empty
                                    // until the user refreshes.
                                    retry = true;
                                }
                                cx.notify();
                                false
                            } else {
                                let mut committed_now = false;
                                if snapshot.complete && !snapshot.cached && !committed {
                                    pane.apply_listing(
                                        generation,
                                        &endpoint,
                                        &path,
                                        snapshot.entries.as_ref().clone(),
                                        show_hidden,
                                    );
                                    committed = true;
                                    committed_now = true;
                                }
                                if snapshot.complete
                                    || snapshot.cached
                                    || !snapshot.entries.is_empty()
                                {
                                    pane.entries = snapshot.entries.clone();
                                    pane.pending_links = snapshot.pending_links.clone();
                                    displayed = true;
                                }
                                pane.loading =
                                    !snapshot.complete && !finished || snapshot.cached && !finished;
                                pane.error = snapshot.error.clone();
                                cx.notify();
                                committed_now
                            }
                        });
                        Some(BrowseStep {
                            manager_id,
                            retry,
                            missing,
                            committed: committed_now,
                        })
                    })
                    .ok()
                    .flatten();
                let Some(step) = step else {
                    break;
                };
                let BrowseStep {
                    manager_id,
                    retry,
                    missing,
                    committed: committed_now,
                } = step;
                if committed_now {
                    let key = format!("{manager_id}/{}", pane_id.as_str());
                    let _ = app.update(cx, |app, _| {
                        let retries = app.file_manager.initial_reloads.remove(&key).unwrap_or(0);
                        // How long a first listing actually took is the only way
                        // to tell a slow backend from a slow recovery path; the
                        // retry count says which of the two it was.
                        if let Some(started) = app.file_manager.initial_listing_started.remove(&key)
                        {
                            tracing::info!(
                                stage = "file_manager_first_listing",
                                manager_id = manager_id.as_str(),
                                pane = pane_id.as_str(),
                                elapsed_ms = started.elapsed().as_millis() as u64,
                                retries,
                                "the first listing is on screen"
                            );
                        }
                    });
                }
                if missing {
                    let _ = app.update(cx, |app, cx| {
                        app.shell
                            .set_status(t!("fileManager.directoryMissing").to_string());
                        app.navigate_file_manager_home(manager_id.clone(), pane_id, cx);
                    });
                } else if retry {
                    let _ = app.update(cx, |app, cx| {
                        app.retry_file_manager_initial_listing(manager_id.clone(), pane_id, cx);
                    });
                }
                if finished || !subscription.changed().await {
                    break;
                }
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::directory_missing;

    #[test]
    fn directory_missing_matches_remote_not_found_messages_only() {
        assert!(directory_missing("SFTP error: No such file or directory"));
        assert!(directory_missing("remote: no such file"));
        assert!(!directory_missing("Permission denied"));
        assert!(!directory_missing("Connection timed out"));
    }
}
