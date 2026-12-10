use super::state::Progress;
use crate::features::capability_runtime::background_targets::PreparedFileService;
use nyaterm_files::sftp::upload_source::{SftpUploadSource, UploadSourceError};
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
    let source =
        SftpUploadSource::open(Path::new(&args.local_path)).map_err(|error| match error {
            UploadSourceError::InvalidPath => "invalid_local_path",
            UploadSourceError::InvalidFile => "invalid_local_file",
            UploadSourceError::Unavailable(_) => "local_file_unavailable",
        })?;
    let total_bytes = source.size();
    progress.send_replace(Some(Progress {
        bytes: 0,
        total: Some(total_bytes),
    }));
    tracing::info!(
        stage = "connecting",
        total_bytes,
        "MCP upload source opened"
    );
    let (service, _lease) = prepared
        .open(&cancellation)
        .map_err(|_| "connection_failed")?;
    control.check_cancelled().map_err(|_| "cancelled")?;
    tracing::info!(stage = "uploading", "MCP upload connection acquired");
    let result = service
        .upload_sftp_source_with_overwrite_policy(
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
    if result.bytes != total_bytes {
        return Err("source_changed");
    }
    Ok(result.bytes)
}

pub(super) fn download(
    prepared: PreparedFileService,
    args: nyaterm_mcp_protocol::transfers::SftpDownloadArgs,
    options: SftpTransferOptions,
    control: SftpTransferControl,
    cancellation: CancellationToken,
    progress: watch::Sender<Option<Progress>>,
) -> Result<u64, &'static str> {
    use nyaterm_files::sftp::download_destination::{
        DownloadDestinationError, SftpDownloadDestination,
    };
    fn destination_code(error: &DownloadDestinationError) -> &'static str {
        match error {
            DownloadDestinationError::InvalidPath => "invalid_local_path",
            DownloadDestinationError::InvalidFile => "invalid_local_file",
            DownloadDestinationError::DestinationExists => "destination_exists",
            DownloadDestinationError::DestinationChanged => "destination_changed",
            DownloadDestinationError::Unavailable(_) => "local_file_unavailable",
        }
    }
    if cancellation.is_cancelled() {
        return Err("cancelled");
    }
    let destination = SftpDownloadDestination::prepare(Path::new(&args.local_path), args.overwrite)
        .map_err(|error| destination_code(&error))?;
    progress.send_replace(Some(Progress {
        bytes: 0,
        total: None,
    }));
    let (service, _lease) = prepared
        .open(&cancellation)
        .map_err(|_| "connection_failed")?;
    control.check_cancelled().map_err(|_| "cancelled")?;
    let result = service
        .download_sftp_to_destination(
            &args.remote_path,
            destination,
            control,
            options,
            move |event| {
                progress.send_replace(Some(Progress {
                    bytes: event.bytes_transferred,
                    total: event.total_bytes,
                }));
            },
        )
        .map_err(|error| {
            error
                .downcast_ref::<DownloadDestinationError>()
                .map(destination_code)
                .unwrap_or("transfer_failed")
        })?;
    Ok(result.bytes)
}
