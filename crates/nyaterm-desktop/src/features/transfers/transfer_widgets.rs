use nyaterm_files::sftp_transfer_types::{
    SftpDuplicateDecision, SftpDuplicatePolicy, SftpTransferProgress,
};
use nyaterm_i18n::t;
pub(in crate::features) use nyaterm_ui::presentation::format_file_size;

pub(in crate::features) fn duplicate_policy_label(policy: SftpDuplicatePolicy) -> &'static str {
    match policy {
        SftpDuplicatePolicy::Ask => "ask",
        SftpDuplicatePolicy::Overwrite => "overwrite",
        SftpDuplicatePolicy::Skip => "skip",
        SftpDuplicatePolicy::Rename => "rename",
    }
}

pub(in crate::features) fn format_transfer_progress(progress: &SftpTransferProgress) -> String {
    if let Some(phase) = progress.phase {
        use nyaterm_files::sftp_transfer_types::FileTransferPhase;
        match phase {
            FileTransferPhase::WaitingForConnection => {
                return t!("fileTransfer.ftpWaiting").into_owned();
            }
            FileTransferPhase::Reconnecting => {
                return t!("fileTransfer.ftpReconnecting").into_owned();
            }
            FileTransferPhase::Resuming => return t!("fileTransfer.ftpResuming").into_owned(),
            FileTransferPhase::Restarting => return t!("fileTransfer.ftpRestarting").into_owned(),
            FileTransferPhase::Scanning => return t!("fileTransfer.scanning").into_owned(),
            FileTransferPhase::Committing => return t!("fileTransfer.committing").into_owned(),
            FileTransferPhase::Transferring => {}
        }
    }

    let transferred = format_file_size(Some(progress.bytes_transferred));
    match progress.total_bytes.filter(|total| *total > 0) {
        Some(total) => {
            let percent = (progress.bytes_transferred as f64 / total as f64 * 100.).clamp(0., 100.);
            format!(
                "{transferred} / {} ({percent:.0}%)",
                format_file_size(Some(total))
            )
        }
        None => format!("{transferred} transferred"),
    }
}

pub(in crate::features) fn duplicate_decision_label(
    decision: SftpDuplicateDecision,
) -> &'static str {
    match decision {
        SftpDuplicateDecision::Overwrite => "overwrite",
        SftpDuplicateDecision::Skip => "skip",
        SftpDuplicateDecision::Rename => "rename",
    }
}
