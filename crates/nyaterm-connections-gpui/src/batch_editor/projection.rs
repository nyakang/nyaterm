use super::fields::{BatchFieldKey, BatchFieldSection as _};
use crate::models::ConnectionEditorSection;
use gpui::SharedString;
use nyaterm_core::models::connection_batch::{
    ConnectionBatchKind, ConnectionBatchSkipCounts, ConnectionBatchSkipReason,
};
use nyaterm_i18n::t;
pub fn batch_field_in_kind(kind: ConnectionBatchKind, field: BatchFieldKey) -> bool {
    let sftp_section = kind == ConnectionBatchKind::Sftp
        && matches!(
            field.section(),
            ConnectionEditorSection::Basic
                | ConnectionEditorSection::Network
                | ConnectionEditorSection::Algorithms
                | ConnectionEditorSection::Sftp
        );
    nyaterm_core::models::connection_batch::fields::batch_field_in_kind(kind, field, sftp_section)
}
/// Renders the counts with the editor's own protocol labels, never raw
/// identifiers, and joins them with the locale's list separator.
pub fn asset_batch_kind_counts_label(counts: &[(ConnectionBatchKind, usize)]) -> String {
    let separator = t!("assets.batch.mixedProtocolsSeparator").to_string();
    counts
        .iter()
        .map(|(kind, count)| {
            t!(
                "assets.batch.mixedProtocolsItem",
                kind = batch_kind_label(*kind),
                count = count
            )
            .to_string()
        })
        .collect::<Vec<_>>()
        .join(&separator)
}

pub fn batch_skip_reasons_label(counts: ConnectionBatchSkipCounts) -> String {
    ConnectionBatchSkipReason::ALL
        .into_iter()
        .filter(|reason| counts.count(*reason) > 0)
        .map(|reason| {
            let count = counts.count(reason);
            t!(
                match reason {
                    ConnectionBatchSkipReason::UnsupportedProtocol => "assets.batch.skipProtocol",
                    ConnectionBatchSkipReason::MstscBackend => "assets.batch.skipMstsc",
                    ConnectionBatchSkipReason::NonFixedRdpDisplay => "assets.batch.skipNonFixed",
                    ConnectionBatchSkipReason::GlobalRecording =>
                        "assets.batch.skipGlobalRecording",
                },
                count = count
            )
            .to_string()
        })
        .collect::<Vec<_>>()
        .join(&t!("assets.batch.mixedProtocolsSeparator"))
}

pub fn batch_kind_label(kind: ConnectionBatchKind) -> SharedString {
    match kind {
        ConnectionBatchKind::Ssh => "SSH".into(),
        ConnectionBatchKind::Sftp => "SFTP".into(),
        ConnectionBatchKind::Et => "ET".into(),
        ConnectionBatchKind::Mosh => "Mosh".into(),
        ConnectionBatchKind::Telnet => "Telnet".into(),
        ConnectionBatchKind::Rdp => "RDP".into(),
        ConnectionBatchKind::Vnc => "VNC".into(),
        ConnectionBatchKind::Spice => "SPICE".into(),
        ConnectionBatchKind::Adb => "Android".into(),
        ConnectionBatchKind::LocalTerminal => t!("dialog.localTerminal").into(),
        ConnectionBatchKind::Serial => t!("dialog.serial").into(),
        ConnectionBatchKind::Ftp => "FTP".into(),
        ConnectionBatchKind::Browser => "Browser".into(),
    }
}
