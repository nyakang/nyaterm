use crate::models::{TransferJobKind, TransferJobState, TransferJobStatus};

pub(in crate::features::pages::transfers) fn transfer_job_has_local_target(
    job: &TransferJobState,
) -> bool {
    if matches!(job.kind, TransferJobKind::SendTo { .. }) {
        return job.status == TransferJobStatus::Completed
            && job.summary.as_ref().is_some_and(|summary| {
                !summary.skipped && !summary.local_path.as_os_str().is_empty()
            });
    }
    let download_like = matches!(
        job.kind,
        TransferJobKind::Download { .. }
            | TransferJobKind::OpenExternal { .. }
            | TransferJobKind::ZmodemDownload { .. }
            | TransferJobKind::TrzszDownload { .. }
    );

    download_like
        && (job.summary.is_some()
            || job.progress.is_some()
            || matches!(
                job.kind,
                TransferJobKind::Download { .. } | TransferJobKind::OpenExternal { .. }
            ))
}

pub(in crate::features::pages::transfers) fn transfer_job_can_retry(
    job: &TransferJobState,
) -> bool {
    matches!(
        job.status,
        TransferJobStatus::Failed | TransferJobStatus::Cancelled
    ) && matches!(
        job.kind,
        TransferJobKind::Download { .. } | TransferJobKind::Upload { .. }
    )
}

#[cfg(test)]
mod tests {

    #[test]
    fn drag_export_never_offers_an_invented_local_target_or_retry() {
        let mut job = crate::models::TransferJobState {
            source_type: None,
            id: "export".into(),
            session_id: Some("session".into()),
            kind: crate::models::TransferJobKind::DragExport {
                remote_path: "/remote/file".into(),
            },
            status: crate::models::TransferJobStatus::Failed,
            detail: String::new(),
            created_at_ms: 0,
            display_name: String::new(),
            entries: Vec::new(),
            summary: None,
            progress: Some(nyaterm_files::sftp_transfer_types::SftpTransferProgress {
                phase: None,
                remote_path: "/remote".into(),
                local_path: "/local".into(),
                bytes_transferred: 4,
                total_bytes: Some(8),
                item_count_completed: None,
                item_count_total: None,
            }),
            control: Some(nyaterm_files::sftp::SftpTransferControl::new()),
            speed: Default::default(),
        };
        assert!(job.is_user_transfer());
        assert!(!super::transfer_job_has_local_target(&job));
        assert!(!super::transfer_job_can_retry(&job));
        job.status = crate::models::TransferJobStatus::Completed;
        assert!(!super::transfer_job_has_local_target(&job));
    }
}
