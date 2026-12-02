//! UI-independent file operation execution and verified move policy.
//!
//! Callers resolve logical endpoints to services before submitting work. The
//! `same_endpoint` flag preserves rename eligibility without exposing application
//! session identifiers. Queue ownership, retries and presentation stay with callers.

use crate::file_browser::{
    FileBrowserBackendKind, FileBrowserService, file_browser_copy_destination_invalid,
    file_browser_name, valid_file_browser_child_name,
};
use crate::sftp::{RemoteFilePath, SftpFileEntry, SftpTransferControl};
use crate::sftp_transfer_types::{
    SftpPathTransferOptions, SftpTransferProgress, SftpTransferSummary,
};

mod verified_copy;
pub use verified_copy::{VerifiedCopyRequest, copy_verified};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileTransferOperation {
    Copy,
    Move,
}

#[derive(Clone)]
pub struct FileTransferRequest {
    pub entry: SftpFileEntry,
    pub target_directory: RemoteFilePath,
    pub operation: FileTransferOperation,
    pub same_endpoint: bool,
}

#[derive(Clone)]
pub enum FileMutation {
    Delete(RemoteFilePath),
    CreateDirectory(String),
    CreateFile(String),
    Rename {
        source: RemoteFilePath,
        name: String,
    },
}

#[derive(Clone)]
pub enum FileOperationRequest {
    Transfer(FileTransferRequest),
    Mutation {
        directory: RemoteFilePath,
        mutation: FileMutation,
    },
}

pub struct FileOperationSummary {
    pub retained_backups: Vec<String>,
    pub source_path: String,
    pub target_path: String,
    pub source_parent_path: Option<String>,
    pub source_entries: Option<Vec<SftpFileEntry>>,
    pub target_parent_path: String,
    pub bytes: u64,
    pub used_local_staging: bool,
    pub entries: Vec<SftpFileEntry>,
}

pub enum FileOperationResult {
    Completed(FileOperationSummary),
    Skipped(SftpTransferSummary),
    Applied {
        source_path: String,
        target_path: String,
    },
}

impl std::fmt::Debug for FileOperationResult {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Completed(summary) => formatter
                .debug_struct("Completed")
                .field("bytes", &summary.bytes)
                .field("used_local_staging", &summary.used_local_staging)
                .finish_non_exhaustive(),
            Self::Skipped(_) => formatter.write_str("Skipped { .. }"),
            Self::Applied { .. } => formatter.write_str("Applied { .. }"),
        }
    }
}

pub fn execute_file_operation(
    request: FileOperationRequest,
    source_service: FileBrowserService,
    target_service: FileBrowserService,
    control: SftpTransferControl,
    options: SftpPathTransferOptions,
    progress: impl FnMut(SftpTransferProgress) + Send + 'static,
) -> anyhow::Result<FileOperationResult> {
    let restricted = source_service.capabilities().restricted_copy
        || target_service.capabilities().restricted_copy;
    if restricted {
        match &request {
            FileOperationRequest::Transfer(intent) => {
                anyhow::ensure!(
                    intent.operation == FileTransferOperation::Copy,
                    nyaterm_android::mtp::ErrorCode::Unsupported
                );
                anyhow::ensure!(
                    matches!(
                        (&source_service, &target_service),
                        (FileBrowserService::Mtp(_), FileBrowserService::Local(_))
                            | (FileBrowserService::Local(_), FileBrowserService::Mtp(_))
                    ),
                    nyaterm_android::mtp::ErrorCode::Unsupported
                );
            }
            FileOperationRequest::Mutation {
                mutation: FileMutation::CreateDirectory(_),
                ..
            } => {}
            _ => anyhow::bail!(nyaterm_android::mtp::ErrorCode::Unsupported),
        }
        control.check_cancelled()?;
    } else {
        control.wait_if_paused_blocking()?;
    }
    match request {
        FileOperationRequest::Transfer(intent) => {
            let entry = &intent.entry;
            let name = file_browser_name(source_service.kind(), &entry.path);
            if !valid_file_browser_child_name(target_service.kind(), &name) {
                return Err(anyhow::anyhow!("invalid destination name"));
            }
            let target_path = target_service.copy_child_path(
                &intent.target_directory,
                &source_service,
                &entry.remote_path(),
                &name,
            )?;
            let target = target_path.display_path.clone();
            if intent.same_endpoint
                && file_browser_copy_destination_invalid(
                    source_service.kind(),
                    &entry.path,
                    &target,
                    entry.is_directory(),
                )
            {
                return Err(anyhow::anyhow!("source and destination overlap"));
            }
            let source_properties = source_service.remote_file_properties(&entry.remote_path())?;
            if !matches!(
                source_properties.file_type,
                crate::sftp::SftpFileType::File | crate::sftp::SftpFileType::Directory
            ) {
                return Err(anyhow::anyhow!(
                    "copy and move do not support symbolic links or special files"
                ));
            }
            if entry.is_symlink()
                || !matches!(
                    entry.file_type,
                    crate::sftp::SftpFileType::File | crate::sftp::SftpFileType::Directory
                )
            {
                return Err(anyhow::anyhow!(
                    "copy and move do not support symbolic links or special files"
                ));
            }
            source_service.validate_copy_destination(
                &entry.remote_path(),
                &target_service,
                &target_path,
                source_properties.is_directory(),
            )?;
            let properties = target_service.remote_file_properties(&intent.target_directory)?;
            if !properties.is_directory() {
                return Err(anyhow::anyhow!("destination is not a directory"));
            }
            if !target_service.is_sudo()
                && properties.permissions.is_some_and(|mode| mode & 0o222 == 0)
            {
                return Err(anyhow::anyhow!("destination is read-only"));
            }
            let moving = intent.operation == FileTransferOperation::Move;
            if moving
                && intent.same_endpoint
                && source_service.same_execution_identity(&target_service)
            {
                if target_service
                    .list_dir_path(&intent.target_directory)?
                    .iter()
                    .any(|e| {
                        crate::file_browser::file_browser_path_eq(
                            target_service.kind(),
                            &e.path,
                            &target,
                        )
                    })
                {
                    return Err(anyhow::anyhow!(
                        "destination already exists; source was kept"
                    ));
                }
                control.check_cancelled()?;
                match source_service
                    .rename_remote_paths_no_replace(&entry.remote_path(), &target_path)
                {
                    Ok(()) => return Ok(completed_output(entry.path.clone(), target)),
                    Err(error) => {
                        // SFTP v3 may report a generic Failure for EXDEV. Fall
                        // back only after confirming the source still exists and
                        // the destination remains absent; copy verifies before delete.
                        if source_service
                            .remote_file_properties(&entry.remote_path())
                            .is_err()
                        {
                            return Err(error);
                        }
                        reject_existing(&target_service, &target)?;
                    }
                }
            }
            copy_verified(
                VerifiedCopyRequest {
                    source_service,
                    target_service,
                    source: entry.remote_path(),
                    target_path,
                    cut: moving,
                    control,
                    options,
                },
                progress,
            )
        }
        FileOperationRequest::Mutation {
            directory,
            mutation,
        } => {
            let parent = &directory.display_path;
            let result = match mutation {
                FileMutation::Delete(path) => {
                    if crate::file_browser::file_browser_path_is_root(
                        source_service.kind(),
                        &path.display_path,
                    ) {
                        return Err(anyhow::anyhow!("cannot delete a filesystem root"));
                    }
                    source_service.delete_remote_path(&path)
                }
                FileMutation::CreateDirectory(name) => {
                    validate_name(source_service.kind(), &name)?;
                    source_service.create_dir_remote_path(
                        &source_service.child_path(&directory, &name)?,
                        Some(0o755),
                    )
                }
                FileMutation::CreateFile(name) => {
                    validate_name(source_service.kind(), &name)?;
                    let target = source_service.child_path(&directory, &name)?;
                    reject_existing(&source_service, &target.display_path)?;
                    source_service.create_file_remote_path(&target, Some(0o644))
                }
                FileMutation::Rename { source, name } => {
                    validate_name(source_service.kind(), &name)?;
                    let target = source_service.child_path(&directory, &name)?;
                    reject_existing(&source_service, &target.display_path)?;
                    source_service.rename_remote_paths_no_replace(&source, &target)
                }
            };
            result?;
            Ok(completed_output(parent.clone(), parent.clone()))
        }
    }
}

fn completed_output(source_path: String, target_path: String) -> FileOperationResult {
    FileOperationResult::Applied {
        source_path,
        target_path,
    }
}

fn validate_name(kind: FileBrowserBackendKind, name: &str) -> anyhow::Result<()> {
    if valid_file_browser_child_name(kind, name) {
        Ok(())
    } else {
        Err(anyhow::anyhow!("invalid file name"))
    }
}

fn reject_existing(service: &FileBrowserService, target: &str) -> anyhow::Result<()> {
    // A single stat of the destination is enough. The previous full
    // directory listing cost a round trip per symlink plus identity
    // lookups on SFTP, and any transient listing failure aborted an
    // otherwise valid rename, copy or create. The probe uses lstat
    // semantics (see `remote_file_properties`), so even a dangling
    // link at the destination is still detected as existing.
    // The probe is only a fast preflight: the rename itself must not
    // replace a concurrently created destination. That guarantee comes
    // from the backend (SFTP v3 RENAME, renameat2 RENAME_NOREPLACE,
    // MoveFileExW with no replace flag, `mv -n`); FTP has no atomic
    // rename and keeps its documented stat-check fallback.
    match service.remote_file_properties(&RemoteFilePath::new(target)) {
        Ok(_) => Err(anyhow::anyhow!(
            "destination already exists; source was kept"
        )),
        Err(error) if file_error_is_not_found(&error) => Ok(()),
        Err(error) => Err(error),
    }
}

/// True when the error means "no such file": the destination is absent
/// and the operation may proceed. Any other probe failure is reported
/// instead of being mistaken for an absent destination.
///
/// Typed matches cover every backend whose probe error is typed:
/// SFTP (russh status), local (io), ADB, MTP and FTP. The string
/// fallback exists only for shell backends, whose probe runs
/// `LC_ALL=C stat`/`ls` through `exec_ok` and surfaces the failure as
/// a plain "remote file operation failed with status …" message
/// carrying the command's stderr. It is checked against the deepest
/// cause only, so an outer context that merely mentions a missing file
/// cannot misclassify a permission or connection failure.
fn file_error_is_not_found(error: &anyhow::Error) -> bool {
    if error.chain().any(|cause| {
        matches!(
            cause.downcast_ref::<russh_sftp::client::error::Error>(),
            Some(russh_sftp::client::error::Error::Status(status))
                if status.status_code == russh_sftp::protocol::StatusCode::NoSuchFile
        ) || matches!(
            cause
                .downcast_ref::<std::io::Error>()
                .map(std::io::Error::kind),
            Some(std::io::ErrorKind::NotFound)
        ) || matches!(
            cause.downcast_ref::<nyaterm_android::error::AdbError>(),
            Some(nyaterm_android::error::AdbError::FileMissing)
        ) || matches!(
            cause.downcast_ref::<nyaterm_android::mtp::ErrorCode>(),
            Some(nyaterm_android::mtp::ErrorCode::NotFound)
        ) || matches!(
            cause.downcast_ref::<crate::ftp::FtpError>(),
            Some(crate::ftp::FtpError::NotFound)
        )
    }) {
        return true;
    }
    error.chain().last().is_some_and(|cause| {
        cause
            .to_string()
            .to_ascii_lowercase()
            .contains("no such file or directory")
    })
}

#[cfg(test)]
mod tests;
