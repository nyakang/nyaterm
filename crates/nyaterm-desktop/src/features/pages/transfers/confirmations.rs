use nyaterm_files::file_browser::{FileBrowserBackendKind, file_browser_name, file_browser_parent};
use nyaterm_files::sftp::RemoteFilePath;
use nyaterm_i18n::t;
use nyaterm_ui::dialog::confirmation::{ConfirmationBody, ConfirmationItem};

use crate::models::{TransferJobKind, TransferJobState};

pub(in crate::features) fn file_delete_body(
    backend: FileBrowserBackendKind,
    paths: &[RemoteFilePath],
) -> ConfirmationBody {
    let mut body = ConfirmationBody::new(t!("fileExplorer.deletePermanentDesc").to_string());
    for path in paths.iter().take(6) {
        body = body.item(
            ConfirmationItem::new(file_browser_name(backend, &path.display_path)).detail(
                t!("fileExplorer.location").to_string(),
                file_browser_parent(backend, &path.display_path),
            ),
        );
    }
    if paths.len() > 6 {
        body = body.note(t!("fileExplorer.moreItems", count = paths.len() - 6).to_string());
    }
    body
}

pub(in crate::features) fn transfer_record_body(job: &TransferJobState) -> ConfirmationBody {
    let name = if job.display_name.trim().is_empty() {
        TransferJobState::display_name_for_kind(&job.kind)
    } else {
        job.display_name.clone()
    };
    let mut item = ConfirmationItem::new(name);
    let direction = match &job.kind {
        TransferJobKind::Upload { .. }
        | TransferJobKind::ZmodemUpload { .. }
        | TransferJobKind::XmodemUpload { .. }
        | TransferJobKind::YmodemUpload { .. }
        | TransferJobKind::TrzszUpload { .. } => Some(t!("fileTransfer.directionUpload")),
        TransferJobKind::Download { .. }
        | TransferJobKind::DragExport { .. }
        | TransferJobKind::OpenExternal { .. }
        | TransferJobKind::ZmodemDownload { .. }
        | TransferJobKind::TrzszDownload { .. } => Some(t!("fileTransfer.directionDownload")),
        _ => None,
    };
    if let Some(direction) = direction {
        item = item.detail(
            t!("fileTransfer.direction").to_string(),
            direction.to_string(),
        );
    }
    // Keep the complete endpoint paths: upload conflict handling can rename
    // the destination, so source and target names must not be assumed equal.
    let endpoints = match &job.kind {
        TransferJobKind::Upload {
            local_path,
            remote_path,
        } => Some((local_path.display().to_string(), remote_path.clone())),
        TransferJobKind::Download {
            local_path,
            remote_path,
            ..
        } => Some((remote_path.clone(), local_path.display().to_string())),
        TransferJobKind::SendTo {
            source_path,
            target_path,
            ..
        } => Some((source_path.clone(), target_path.clone())),
        TransferJobKind::OpenExternal {
            remote_path,
            local_path: Some(local_path),
        } => Some((remote_path.clone(), local_path.display().to_string())),
        _ => None,
    };
    if let Some((source, target)) = endpoints {
        item = item
            .detail(t!("fileTransfer.sourcePath").to_string(), source)
            .detail(t!("fileTransfer.targetPath").to_string(), target);
    }
    ConfirmationBody::new(t!("fileTransfer.deleteConfirmDesc").to_string()).item(item)
}
