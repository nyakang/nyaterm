use super::state::Progress;
use crate::features::capability_runtime::background_targets::PreparedFileService;
use nyaterm_files::sftp::{SftpTransferControl, SftpUploadDestinationExists};
use nyaterm_files::sftp_transfer_types::SftpTransferOptions;
use nyaterm_mcp_protocol::transfers::SftpUploadArgs;
use std::path::Path;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

pub(super) fn upload(
    prepared: PreparedFileService,
    args: SftpUploadArgs,
    options: SftpTransferOptions,
    control: SftpTransferControl,
    cancellation: CancellationToken,
    progress: watch::Sender<Option<Progress>>,
) -> Result<u64, &'static str> {
    if cancellation.is_cancelled() {
        return Err("cancelled");
    }
    let path = Path::new(&args.local_path);
    if !path.is_absolute() {
        return Err("invalid_local_path");
    }
    // Never open directories, devices, named pipes, or a symlink supplied as the source.
    let metadata = std::fs::symlink_metadata(path).map_err(|_| "local_file_unavailable")?;
    if !metadata.is_file() {
        return Err("invalid_local_file");
    }
    let source = std::fs::canonicalize(path).map_err(|_| "local_file_unavailable")?;
    progress.send_replace(Some(Progress {
        bytes: 0,
        total: Some(metadata.len()),
    }));
    let (service, _lease) = prepared
        .open(&cancellation)
        .map_err(|_| "connection_failed")?;
    control.check_cancelled().map_err(|_| "cancelled")?;
    let result = service
        .upload_sftp_file_with_overwrite_policy(
            source,
            &args.remote_path,
            control,
            options,
            args.overwrite,
            move |event| {
                progress.send_replace(Some(Progress {
                    bytes: event.bytes_transferred,
                    total: event.total_bytes,
                }));
            },
        )
        .map_err(|error| {
            if error.is::<SftpUploadDestinationExists>() {
                "destination_exists"
            } else {
                // Do not return backend diagnostics, which can contain local paths or server data.
                "transfer_failed"
            }
        })?;
    if result.bytes != metadata.len() {
        return Err("source_changed");
    }
    Ok(result.bytes)
}
