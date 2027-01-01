use crate::features::NyaTermApp;
use crate::features::pages::transfers::confirmations::file_delete_body;
use crate::features::view_widgets::dialogs::ConfirmationOptions;
use crate::models::{
    TransferJobEvent, TransferJobKind, TransferJobOutput, TransferJobResult, TransferJobState,
    TransferJobStatus,
};
use gpui::{Context, Window};
use nyaterm_files::file_browser::{
    FileBrowserBackendKind, file_browser_parent, move_plan::is_child,
};
use nyaterm_files::sftp::RemoteFilePath;
use nyaterm_i18n::t;

impl NyaTermApp {
    pub(in crate::features) fn start_sftp_move_job(
        &mut self,
        old_path: RemoteFilePath,
        new_path: String,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let service = match self.active_file_browser_service() {
            Ok(service) => service,
            Err(error) => {
                self.shell.set_status(error.to_string());
                cx.notify();
                return;
            }
        };
        let backend = service.kind();
        let old_display_path = old_path.display_path.clone();
        let parent_path = file_browser_parent(backend, &old_display_path);
        let id = self.transfer.next_transfer_job_id("sftp-move");
        self.transfer.enqueue_transfer_job(TransferJobState {
            source_type: None,
            id: id.clone(),
            session_id: self.session.active_id_owned(),
            kind: TransferJobKind::Move {
                old_path: old_display_path.clone(),
                new_path: new_path.clone(),
                parent_path: parent_path.clone(),
            },
            status: TransferJobStatus::Running,
            detail: t!("fileTransfer.detailMoving", path = old_display_path.clone()).to_string(),
            created_at_ms: TransferJobState::now_ms(),
            display_name: String::new(),
            entries: Vec::new(),
            summary: None,
            progress: None,
            control: None,
            speed: Default::default(),
        });
        self.shell.set_status(
            t!(
                "fileTransfer.statusMoveStarted",
                from = old_display_path.clone(),
                to = new_path.clone()
            )
            .to_string(),
        );
        let transfer_tx = self.transfer.transfer_event_sender();
        self.submit_transfer_blocking_job(
            "sftp-move",
            id.clone(),
            transfer_tx.clone(),
            move || {
                let result = service
                    .rename_remote_paths(&old_path, &RemoteFilePath::new(&new_path))
                    .and_then(|_| service.list_dir(&parent_path))
                    .map(|entries| TransferJobOutput::Moved {
                        old_path: old_display_path,
                        new_path,
                        parent_path,
                        entries,
                    })
                    .map_err(|error| error.to_string());
                let _ = transfer_tx.unbounded_send(TransferJobResult {
                    id,
                    event: TransferJobEvent::Finished(result),
                });
            },
        );
        cx.notify();
    }

    pub(in crate::features) fn open_selected_transfer_delete_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let backend = self
            .session
            .active_file_browser_backend()
            .unwrap_or(FileBrowserBackendKind::Remote);
        let entries = self.selected_transfer_entries();
        let paths = entries
            .iter()
            .map(|entry| entry.remote_path())
            .filter(|path| is_child(backend, &path.display_path))
            .collect::<Vec<_>>();
        if paths.is_empty() {
            self.shell
                .set_status(t!("fileTransfer.statusMarkBeforeDeleting").to_string());
            cx.notify();
            return;
        }
        let delete_count = paths.len();
        let is_directory = delete_count == 1
            && entries.iter().any(|entry| {
                entry.path == paths[0].display_path
                    && entry.file_type == nyaterm_files::sftp::SftpFileType::Directory
            });
        let action = if delete_count > 1 {
            t!("fileExplorer.delete").to_string()
        } else if is_directory {
            t!("fileExplorer.deleteFolderAction").to_string()
        } else {
            t!("fileExplorer.deleteFileAction").to_string()
        };
        let title = if delete_count > 1 {
            t!("fileExplorer.sureDeleteMultiple", count = delete_count).to_string()
        } else if is_directory {
            t!("fileExplorer.deleteFolderTitle").to_string()
        } else {
            t!("fileExplorer.deleteFileTitle").to_string()
        };
        let detail = file_delete_body(backend, &paths);
        self.shell
            .set_status(t!("fileTransfer.statusDeleteConfirmOpened").to_string());
        self.open_structured_confirm_dialog(
            (
                title,
                detail,
                action,
                ConfirmationOptions::default_action(true),
                move |app, window, cx| {
                    app.start_sftp_delete_batch(paths.clone(), window, cx);
                    true
                },
            ),
            window,
            cx,
        );
        cx.notify();
    }

    fn start_sftp_delete_batch(
        &mut self,
        paths: Vec<RemoteFilePath>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let service = match self.active_file_browser_service() {
            Ok(service) => service,
            Err(error) => {
                self.shell.set_status(error.to_string());
                cx.notify();
                return;
            }
        };
        let backend = service.kind();
        let batch_id = self.transfer.next_transfer_job_id("sftp-delete-batch");
        let jobs = paths
            .into_iter()
            .map(|path| (self.transfer.next_transfer_job_id("sftp-delete"), path))
            .collect::<Vec<_>>();
        self.transfer
            .begin_delete_batch(batch_id.clone(), backend, jobs.clone());
        self.shell
            .set_status(t!("fileTransfer.statusDeleteJobsStarted", count = jobs.len()).to_string());
        for (id, remote_path) in jobs {
            let service = service.clone();
            let remote_display_path = remote_path.display_path.clone();
            self.transfer.enqueue_transfer_job(TransferJobState {
                source_type: None,
                id: id.clone(),
                session_id: self.session.active_id_owned(),
                kind: TransferJobKind::Delete {
                    remote_path: remote_display_path.clone(),
                    batch_id: batch_id.clone(),
                },
                status: TransferJobStatus::Running,
                detail: t!(
                    "fileTransfer.detailDeleting",
                    path = remote_display_path.clone()
                )
                .to_string(),
                created_at_ms: TransferJobState::now_ms(),
                display_name: String::new(),
                entries: Vec::new(),
                summary: None,
                progress: None,
                control: Some(nyaterm_files::sftp::SftpTransferControl::new()),
                speed: Default::default(),
            });
            let transfer_tx = self.transfer.transfer_event_sender();
            self.submit_bulk_transfer_job(
                "sftp-delete",
                id.clone(),
                transfer_tx.clone(),
                move || {
                    let result = service
                        .delete_remote_path(&remote_path)
                        .map(|_| TransferJobOutput::Deleted)
                        .map_err(|error| error.to_string());
                    let _ = transfer_tx.unbounded_send(TransferJobResult {
                        id,
                        event: TransferJobEvent::Finished(result),
                    });
                },
            );
        }
        cx.notify();
    }
}
