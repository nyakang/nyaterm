use crate::queue::QueueStatus;
use nyaterm_files::sftp_transfer_types::SftpTransferProgress;
use nyaterm_ui::presentation::format_file_size;
#[derive(Clone)]
pub struct TransferJobRowLabels {
    pub queued: String,
    pub transferring: String,
    pub paused: String,
    pub cancelling: String,
    pub cancelled: String,
    pub completed: String,
    pub failed: String,
    pub unknown_size: String,
}

pub fn transfer_progress_ratio(progress: &SftpTransferProgress) -> Option<f32> {
    if let Some(total) = progress.total_bytes.filter(|total| *total > 0) {
        return Some((progress.bytes_transferred as f32 / total as f32).clamp(0., 1.));
    }
    progress
        .item_count_total
        .filter(|total| *total > 0)
        .zip(progress.item_count_completed)
        .map(|(total, completed)| (completed as f32 / total as f32).clamp(0., 1.))
}

pub fn transfer_job_detail(
    status: QueueStatus,
    created_at_ms: u128,
    progress: Option<&SftpTransferProgress>,
    summary_bytes: Option<u64>,
    detail: &str,
    directory_progress: Option<String>,
    labels: &TransferJobRowLabels,
) -> String {
    let time = format_transfer_row_time(created_at_ms);
    let size_detail = progress.and_then(|progress| {
        if let Some(total) = progress.total_bytes.filter(|total| *total > 0) {
            return Some(format!(
                "{} / {}",
                format_file_size(Some(progress.bytes_transferred)),
                format_file_size(Some(total))
            ));
        }
        (progress.bytes_transferred > 0).then(|| {
            format!(
                "{} / {}",
                format_file_size(Some(progress.bytes_transferred)),
                labels.unknown_size
            )
        })
    });
    let completed_size = summary_bytes.and_then(|summary| {
        (summary > 0).then(|| {
            format!(
                "{} / {}",
                format_file_size(Some(summary)),
                format_file_size(Some(summary))
            )
        })
    });
    let size = if status == QueueStatus::Completed {
        completed_size.or(size_detail)
    } else {
        size_detail.or(completed_size)
    };
    let text = match (directory_progress, size) {
        (Some(items), Some(size)) => Some(format!("{items} · {size}")),
        (items, size) => items.or(size),
    }
    .or_else(|| (status == QueueStatus::Failed).then(|| detail.to_owned()))
    .filter(|value| !value.trim().is_empty());
    match text {
        Some(text) => format!("{time} · {text}"),
        None => time,
    }
}

pub fn transfer_job_progress_percent(
    status: QueueStatus,
    staged: bool,
    progress: Option<&SftpTransferProgress>,
) -> Option<f32> {
    matches!(
        status,
        QueueStatus::Queued | QueueStatus::Running | QueueStatus::Paused
    )
    .then(|| {
        progress.and_then(|progress| {
            if staged && progress.total_bytes.is_none() {
                None
            } else {
                transfer_progress_ratio(progress)
            }
        })
    })
    .flatten()
}

pub fn transfer_job_status_label(status: QueueStatus, labels: &TransferJobRowLabels) -> &str {
    match status {
        QueueStatus::Queued => &labels.queued,
        QueueStatus::Running => &labels.transferring,
        QueueStatus::Paused => &labels.paused,
        QueueStatus::Cancelling => &labels.cancelling,
        QueueStatus::Cancelled => &labels.cancelled,
        QueueStatus::Completed => &labels.completed,
        QueueStatus::Failed => &labels.failed,
    }
}

pub fn format_transfer_row_time(created_at_ms: u128) -> String {
    let timestamp = i64::try_from(created_at_ms / 1000).unwrap_or(i64::MAX);
    let Ok(datetime) = time::OffsetDateTime::from_unix_timestamp(timestamp) else {
        return "--:--:--".to_string();
    };
    let offset = time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC);
    let format = time::macros::format_description!("[hour]:[minute]:[second]");
    datetime
        .to_offset(offset)
        .format(&format)
        .unwrap_or_else(|_| "--:--:--".to_string())
}

#[cfg(test)]
mod tests {
    use super::transfer_progress_ratio;
    use nyaterm_files::sftp_transfer_types::SftpTransferProgress;

    fn progress(
        bytes_transferred: u64,
        total_bytes: Option<u64>,
        item_count_completed: Option<u64>,
        item_count_total: Option<u64>,
    ) -> SftpTransferProgress {
        SftpTransferProgress {
            phase: None,
            remote_path: "/remote".to_string(),
            local_path: std::path::PathBuf::from("/local"),
            bytes_transferred,
            total_bytes,
            item_count_completed,
            item_count_total,
        }
    }

    #[test]
    fn progress_ratio_prefers_bytes_and_falls_back_to_items() {
        assert_eq!(
            transfer_progress_ratio(&progress(50, Some(200), Some(3), Some(4))),
            Some(0.25)
        );
        assert_eq!(
            transfer_progress_ratio(&progress(0, None, Some(3), Some(4))),
            Some(0.75)
        );
        assert_eq!(
            transfer_progress_ratio(&progress(0, None, Some(5), Some(4))),
            Some(1.0)
        );
        assert_eq!(
            transfer_progress_ratio(&progress(0, None, None, None)),
            None
        );
    }
}
