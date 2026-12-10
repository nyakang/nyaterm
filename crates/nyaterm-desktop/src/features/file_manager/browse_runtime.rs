use super::pane::{PaneEndpoint, PaneId, PaneNavigationSnapshot};
use super::workspace::{FileManagerListResult, FileManagerWorkspace};
use crate::features::NyaTermApp;
use crate::features::transfers::directory_browser::DirectoryKey;
use gpui::{Context, Entity};
use nyaterm_files::file_browser::FileBrowserService;
use nyaterm_files::sftp::RemoteFilePath;
use rust_i18n::t;

pub(super) struct PaneBrowseRequest {
    pub pane: PaneId,
    pub endpoint: PaneEndpoint,
    pub generation: u64,
    pub path: RemoteFilePath,
    pub baseline: PaneNavigationSnapshot,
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
                let keep = app
                    .update(cx, |app, cx| {
                        if endpoint
                            .session_id()
                            .and_then(|id| app.file_access_generation(id))
                            != access
                        {
                            return false;
                        }
                        let Some(workspace) = workspace.upgrade() else {
                            return false;
                        };
                        let show_hidden = app.settings.summary().ui_file_explorer_show_hidden_files;
                        workspace.update(cx, |workspace, cx| {
                            let pane = workspace.pane_mut(pane_id);
                            if pane.generation != generation
                                || pane.endpoint != endpoint
                                || pane.path != path
                            {
                                return false;
                            }
                            if snapshot.error.is_some() && !displayed && snapshot.entries.is_empty()
                            {
                                workspace.apply_list_result(
                                    FileManagerListResult {
                                        pane: pane_id,
                                        generation,
                                        endpoint: endpoint.clone(),
                                        path: path.clone(),
                                        snapshot: baseline.clone(),
                                        result: Err(snapshot.error.clone().unwrap()),
                                    },
                                    show_hidden,
                                );
                            } else {
                                if snapshot.complete && !snapshot.cached && !committed {
                                    pane.apply_listing(
                                        generation,
                                        &endpoint,
                                        &path,
                                        snapshot.entries.as_ref().clone(),
                                        show_hidden,
                                    );
                                    committed = true;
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
                                pane.status = if let Some(error) = &snapshot.error {
                                    error.clone()
                                } else if pane.loading {
                                    format!(
                                        "{} · {}",
                                        t!("fileManager.loading"),
                                        pane.entries.len()
                                    )
                                } else {
                                    format!("{} item(s)", pane.entries.len())
                                };
                            }
                            cx.notify();
                            true
                        })
                    })
                    .unwrap_or(false);
                if !keep || finished || !subscription.changed().await {
                    break;
                }
            }
        })
        .detach();
    }
}
