use crate::features::formatting::format_rate;
use crate::features::pages::transfers::panel::TransferPanel;
use crate::models::{TransferJobKind, TransferJobRowSnapshot, TransferJobStatus};
use crate::theme::ThemePalette;
use gpui::{Context, IntoElement};
use nyaterm_core::truncate_preview;
use nyaterm_file_browser_gpui::transfer_view::models::{TransferDirection, TransferQueueRow};
use nyaterm_file_browser_gpui::{queue::QueueStatus, transfer_view::progress};
pub(in crate::features::pages::transfers) use progress::TransferJobRowLabels;
#[cfg(test)]
use progress::format_transfer_row_time;

fn queue_status(status: TransferJobStatus) -> QueueStatus {
    match status {
        TransferJobStatus::Queued => QueueStatus::Queued,
        TransferJobStatus::Running => QueueStatus::Running,
        TransferJobStatus::Paused => QueueStatus::Paused,
        TransferJobStatus::Cancelling => QueueStatus::Cancelling,
        TransferJobStatus::Cancelled => QueueStatus::Cancelled,
        TransferJobStatus::Completed => QueueStatus::Completed,
        TransferJobStatus::Failed => QueueStatus::Failed,
    }
}
pub(in crate::features::pages::transfers) fn transfer_job_row(
    palette: ThemePalette,
    metrics: nyaterm_ui::sizing::UiMetrics,
    job: TransferJobRowSnapshot,
    directory_progress: Option<String>,
    labels: TransferJobRowLabels,
    selected_job_id: Option<String>,
    cx: &mut Context<TransferPanel>,
) -> impl IntoElement {
    let status = queue_status(job.status);
    let file_name = transfer_job_file_name(&job);
    let detail = transfer_job_detail(&job, directory_progress, &labels);
    let detail = job
        .operation_label
        .as_ref()
        .map(|operation| format!("{operation} · {detail}"))
        .unwrap_or(detail);
    let progress_label = transfer_job_right_label(&job, &labels);
    let progress_percent = transfer_job_progress_percent(&job);
    let indeterminate = matches!(
        job.status,
        TransferJobStatus::Queued | TransferJobStatus::Running | TransferJobStatus::Paused
    ) && job.progress.is_some()
        && progress_percent.is_none();
    let direction = transfer_job_direction(&job.kind);

    nyaterm_file_browser_gpui::transfer_view::queue::transfer_job_row(
        palette,
        metrics,
        TransferQueueRow {
            id: job.id,
            file_name,
            detail,
            right_label: progress_label,
            status,
            source_type: job.source_type,
            direction,
            progress_fraction: progress_percent,
            indeterminate,
        },
        selected_job_id.as_deref(),
        cx,
    )
}

fn transfer_job_right_label(job: &TransferJobRowSnapshot, labels: &TransferJobRowLabels) -> String {
    if job.status == TransferJobStatus::Running {
        format_rate(job.speed_bytes_per_sec)
    } else {
        transfer_job_status_label(job.status, labels).to_string()
    }
}

fn transfer_job_file_name(job: &TransferJobRowSnapshot) -> String {
    (!job.display_name.trim().is_empty())
        .then(|| job.display_name.clone())
        .or_else(|| {
            job.summary.as_ref().map(|summary| match &job.kind {
                TransferJobKind::Upload { .. } => local_file_name(&summary.local_path),
                _ => remote_file_name(&summary.remote_path),
            })
        })
        .unwrap_or_else(|| match &job.kind {
            TransferJobKind::DragExport { remote_path }
            | TransferJobKind::Download { remote_path, .. }
            | TransferJobKind::OpenExternal { remote_path, .. }
            | TransferJobKind::LoadEditor { remote_path, .. }
            | TransferJobKind::SaveEditor { remote_path, .. }
            | TransferJobKind::LoadProperties { remote_path }
            | TransferJobKind::UpdateProperties { remote_path, .. }
            | TransferJobKind::AiFileAction { remote_path, .. } => remote_file_name(remote_path),
            TransferJobKind::Upload { local_path, .. } => local_file_name(local_path),
            TransferJobKind::ZmodemUpload { file_name, .. }
            | TransferJobKind::XmodemUpload { file_name, .. }
            | TransferJobKind::YmodemUpload { file_name, .. }
            | TransferJobKind::ZmodemDownload { file_name, .. }
            | TransferJobKind::TrzszDownload { file_name, .. }
            | TransferJobKind::TrzszUpload { file_name, .. } => file_name.clone(),
            other => truncate_preview(&format!("{other:?}"), 48),
        })
}

fn transfer_job_detail(
    job: &TransferJobRowSnapshot,
    directory_progress: Option<String>,
    labels: &TransferJobRowLabels,
) -> String {
    progress::transfer_job_detail(
        queue_status(job.status),
        job.created_at_ms,
        job.progress.as_ref(),
        job.summary.as_ref().map(|s| s.bytes),
        &job.detail,
        directory_progress,
        labels,
    )
}
pub(in crate::features::pages::transfers) fn transfer_job_progress_percent(
    job: &TransferJobRowSnapshot,
) -> Option<f32> {
    progress::transfer_job_progress_percent(
        queue_status(job.status),
        matches!(job.kind, TransferJobKind::SendTo { .. }),
        job.progress.as_ref(),
    )
}
fn transfer_job_status_label(status: TransferJobStatus, labels: &TransferJobRowLabels) -> &str {
    progress::transfer_job_status_label(queue_status(status), labels)
}
fn transfer_job_direction(kind: &TransferJobKind) -> TransferDirection {
    match kind {
        TransferJobKind::Upload { .. }
        | TransferJobKind::ZmodemUpload { .. }
        | TransferJobKind::XmodemUpload { .. }
        | TransferJobKind::YmodemUpload { .. }
        | TransferJobKind::TrzszUpload { .. } => TransferDirection::Upload,
        TransferJobKind::SendTo { .. } => TransferDirection::SendTo,
        _ => TransferDirection::Download,
    }
}
#[cfg(test)]
fn transfer_job_icon_path(kind: &TransferJobKind, _job: &TransferJobRowSnapshot) -> &'static str {
    transfer_job_direction(kind).icon_path()
}
#[cfg(test)]
fn transfer_job_is_directory(job: &TransferJobRowSnapshot) -> bool {
    job.source_type == Some(nyaterm_files::sftp::SftpFileType::Directory)
}

fn remote_file_name(path: &str) -> String {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(path)
        .to_string()
}

fn local_file_name(path: &std::path::Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::{
        TransferJobRowLabels, format_transfer_row_time, transfer_job_detail,
        transfer_job_file_name, transfer_job_icon_path, transfer_job_progress_percent,
        transfer_job_right_label, transfer_job_status_label,
    };
    use crate::models::{TransferJobKind, TransferJobRowSnapshot, TransferJobStatus};
    use nyaterm_files::sftp_transfer_types::SftpTransferProgress;
    use std::path::PathBuf;

    fn labels() -> TransferJobRowLabels {
        TransferJobRowLabels {
            queued: nyaterm_i18n::t!("fileTransfer.queued").to_string(),
            transferring: "transferring-i18n".to_string(),
            paused: "paused-i18n".to_string(),
            cancelling: "cancelling-i18n".to_string(),
            cancelled: "cancelled-i18n".to_string(),
            completed: "completed-i18n".to_string(),
            failed: "failed-i18n".to_string(),
            unknown_size: "unknown-size-i18n".to_string(),
        }
    }

    fn progress(
        remote_path: &str,
        bytes_transferred: u64,
        total_bytes: Option<u64>,
        item_count_completed: Option<u64>,
        item_count_total: Option<u64>,
    ) -> SftpTransferProgress {
        SftpTransferProgress {
            phase: None,
            remote_path: remote_path.to_string(),
            local_path: PathBuf::from("/local/target"),
            bytes_transferred,
            total_bytes,
            item_count_completed,
            item_count_total,
        }
    }

    fn job(status: TransferJobStatus) -> TransferJobRowSnapshot {
        let kind = TransferJobKind::Download {
            remote_path: "/remote/file.bin".to_string(),
            raw_path_token: None,
            local_path: PathBuf::from("/local/file.bin"),
        };
        crate::models::TransferJobState {
            source_type: None,
            id: "job-1".to_string(),
            session_id: Some("session-a".to_string()),
            display_name: crate::models::TransferJobState::display_name_for_kind(&kind),
            kind,
            status,
            detail: String::new(),
            created_at_ms: 1_785_555_123_000,
            entries: Vec::new(),
            summary: None,
            progress: Some(progress("/remote/file.bin", 25, Some(100), None, None)),
            control: None,
            speed: Default::default(),
        }
        .row_snapshot()
    }

    #[test]
    fn completed_staged_copy_shows_content_size_instead_of_two_leg_work_size() {
        let mut job = job(TransferJobStatus::Completed);
        job.kind = TransferJobKind::SendTo {
            source_path: "/source".into(),
            target_session_id: "target".into(),
            target_path: "/target".into(),
            target_parent_path: "/".into(),
        };
        job.progress = Some(progress("/target", 2048, Some(2048), Some(2), Some(2)));
        job.summary = Some(nyaterm_files::sftp_transfer_types::SftpTransferSummary {
            retained_backups: Vec::new(),
            remote_path: "/target".into(),
            local_path: PathBuf::new(),
            bytes: 1024,
            skipped: false,
        });
        let detail = transfer_job_detail(&job, Some("2 / 2".into()), &labels());
        assert!(detail.contains("1.0 KiB / 1.0 KiB"));
        assert!(!detail.contains("2.0 KiB"));
    }

    #[test]
    fn unknown_copy_byte_total_is_indeterminate_but_zero_byte_copy_uses_items() {
        let mut job = job(TransferJobStatus::Running);
        job.kind = TransferJobKind::SendTo {
            source_path: "/source".into(),
            target_session_id: "target".into(),
            target_path: "/target".into(),
            target_parent_path: "/".into(),
        };
        job.progress = Some(progress("/target", 100, None, Some(1), Some(2)));
        assert!(transfer_job_progress_percent(&job).is_none());
        job.progress = Some(progress("/target", 0, Some(0), Some(1), Some(2)));
        assert_eq!(transfer_job_progress_percent(&job), Some(0.5));
    }

    #[test]
    fn running_transfers_show_speed_instead_of_percentage_even_without_known_size() {
        let labels = labels();
        let mut job = job(TransferJobStatus::Running);
        assert_eq!(transfer_job_right_label(&job, &labels), "0 B/s");
        job.speed_bytes_per_sec = 1024. * 1024. * 2.5;
        assert_eq!(transfer_job_right_label(&job, &labels), "2.5 MiB/s");
        job.progress.as_mut().expect("progress").total_bytes = None;
        job.speed_bytes_per_sec = 2048.;
        assert_eq!(transfer_job_right_label(&job, &labels), "2.0 KiB/s");
        job.progress = None;
        job.speed_bytes_per_sec = 128.;
        assert_eq!(transfer_job_right_label(&job, &labels), "128 B/s");
    }

    #[test]
    fn non_running_transfers_show_status_instead_of_last_speed() {
        let labels = labels();
        for status in [
            TransferJobStatus::Paused,
            TransferJobStatus::Cancelling,
            TransferJobStatus::Cancelled,
            TransferJobStatus::Completed,
            TransferJobStatus::Failed,
        ] {
            let mut job = job(status);
            job.speed_bytes_per_sec = 2048.;
            assert_eq!(
                transfer_job_right_label(&job, &labels),
                transfer_job_status_label(status, &labels)
            );
        }
    }

    #[test]
    fn completed_transfer_keeps_stable_timestamp_text() {
        let created_at_ms = 1_785_555_123_000;

        assert_eq!(
            format_transfer_row_time(created_at_ms),
            format_transfer_row_time(created_at_ms)
        );
    }

    #[test]
    fn progress_bar_is_only_visible_for_running_or_paused_jobs() {
        assert!(transfer_job_progress_percent(&job(TransferJobStatus::Running)).is_some());
        assert!(transfer_job_progress_percent(&job(TransferJobStatus::Paused)).is_some());
        assert!(transfer_job_progress_percent(&job(TransferJobStatus::Completed)).is_none());
        assert!(transfer_job_progress_percent(&job(TransferJobStatus::Failed)).is_none());
        assert!(transfer_job_progress_percent(&job(TransferJobStatus::Cancelled)).is_none());
    }

    #[test]
    fn directory_transfer_title_stays_on_root_item_name() {
        let kind = TransferJobKind::Download {
            remote_path: "/remote/project".to_string(),
            raw_path_token: None,
            local_path: PathBuf::from("/downloads/project"),
        };
        let job = crate::models::TransferJobState {
            source_type: Some(nyaterm_files::sftp::SftpFileType::Directory),
            id: "job-1".to_string(),
            session_id: Some("session-a".to_string()),
            display_name: crate::models::TransferJobState::display_name_for_kind(&kind),
            kind,
            status: TransferJobStatus::Running,
            detail: String::new(),
            created_at_ms: 1,
            entries: Vec::new(),
            summary: None,
            progress: Some(progress(
                "/remote/project/src/main.rs",
                10,
                Some(100),
                Some(1),
                Some(4),
            )),
            control: None,
            speed: Default::default(),
        }
        .row_snapshot();

        assert_eq!(transfer_job_file_name(&job), "project");
        assert_eq!(
            transfer_job_icon_path(&job.kind, &job),
            "icons/fe/download.svg"
        );
    }

    #[test]
    fn item_counts_do_not_change_file_type() {
        let mut row = job(TransferJobStatus::Running);
        row.source_type = Some(nyaterm_files::sftp::SftpFileType::File);
        row.progress = Some(progress("/file", 0, Some(0), Some(0), Some(1)));
        assert!(!super::transfer_job_is_directory(&row));
        row.source_type = None;
        assert!(!super::transfer_job_is_directory(&row));
        row.source_type = Some(nyaterm_files::sftp::SftpFileType::Directory);
        row.progress = None;
        assert!(super::transfer_job_is_directory(&row));
        row.status = TransferJobStatus::Completed;
        assert!(super::transfer_job_is_directory(&row));
    }

    #[test]
    fn status_labels_come_from_i18n_values() {
        let labels = labels();

        assert_eq!(
            transfer_job_status_label(TransferJobStatus::Completed, &labels),
            "completed-i18n"
        );
        assert_eq!(
            transfer_job_status_label(TransferJobStatus::Failed, &labels),
            "failed-i18n"
        );
    }
}
