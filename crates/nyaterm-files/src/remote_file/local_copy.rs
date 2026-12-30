//! Plan local copies before writing: Linux/WSL names may collide on the target filesystem.
use super::copy_inventory::{MAX_DEPTH, MAX_ENTRIES};
use super::copy_progress::CopyProgress;
use super::{FileCopyRequest, FileCopySummary, FileTransferEndpoint, resolve_copy_local_target};
use crate::file_browser::{FileBrowserService, FileTransferEntryError, wsl_unc_identity};
use crate::sftp::{RemoteFilePath, SftpTransferControl};
use crate::sftp_transfer_types::{
    SftpTransferDirection, SftpTransferOptions, SftpTransferProgress,
};
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs::{self, Metadata};
use std::io::{Read as _, Write as _};
use std::path::Path;
use std::time::SystemTime;
use unicode_normalization::UnicodeNormalization as _;

#[derive(Clone, Copy)]
struct NamePolicy {
    case_insensitive: bool,
    windows_names: bool,
}

impl NamePolicy {
    fn for_destination(path: &Path) -> Self {
        let wsl =
            cfg!(windows) && wsl_unc_identity(&path.to_string_lossy().replace('/', "\\")).is_some();
        Self {
            case_insensitive: (cfg!(windows) || cfg!(target_os = "macos")) && !wsl,
            windows_names: cfg!(windows) && !wsl,
        }
    }

    fn key(self, name: &OsStr) -> anyhow::Result<OsString> {
        if self.windows_names {
            crate::download_path::validate_name(
                name.to_str()
                    .ok_or(FileTransferEntryError::InvalidDestination)?,
            )
            .map_err(|_| FileTransferEntryError::InvalidDestination)?;
        }
        Ok(if self.case_insensitive {
            name.to_str()
                .ok_or(FileTransferEntryError::InvalidDestination)?
                .nfc()
                .collect::<String>()
                .to_lowercase()
                .into()
        } else {
            name.to_owned()
        })
    }
}

struct PlannedEntry {
    source: std::path::PathBuf,
    metadata: Metadata,
    children: Vec<(OsString, PlannedEntry)>,
}

impl PlannedEntry {
    fn scan(
        source: &Path,
        names: NamePolicy,
        control: &SftpTransferControl,
        depth: usize,
        items: &mut u64,
        bytes: &mut u64,
    ) -> anyhow::Result<Self> {
        control.wait_if_paused_blocking()?;
        anyhow::ensure!(
            depth <= MAX_DEPTH && *items < MAX_ENTRIES as u64,
            FileTransferEntryError::LimitExceeded
        );
        let metadata = fs::symlink_metadata(source)?;
        anyhow::ensure!(
            metadata.is_file() || metadata.is_dir(),
            FileTransferEntryError::UnsupportedFileType
        );
        *items += 1;
        let mut children = Vec::new();
        if metadata.is_dir() {
            let mut keys = HashSet::new();
            for child in fs::read_dir(source)? {
                control.wait_if_paused_blocking()?;
                let child = child?;
                let name = child.file_name();
                anyhow::ensure!(
                    keys.insert(names.key(&name)?),
                    FileTransferEntryError::InvalidDestination
                );
                let entry = Self::scan(&child.path(), names, control, depth + 1, items, bytes)?;
                children.push((name, entry));
            }
        } else {
            *bytes = bytes
                .checked_add(metadata.len())
                .ok_or(FileTransferEntryError::LimitExceeded)?;
        }
        Ok(Self {
            source: source.to_path_buf(),
            metadata,
            children,
        })
    }

    fn copy(
        &self,
        destination: &Path,
        control: &SftpTransferControl,
        options: &SftpTransferOptions,
        progress: &CopyProgress,
    ) -> anyhow::Result<()> {
        control.wait_if_paused_blocking()?;
        let current = fs::symlink_metadata(&self.source)?;
        anyhow::ensure!(
            current.file_type() == self.metadata.file_type()
                && current.len() == self.metadata.len()
                && current.modified()? == self.metadata.modified()?,
            FileTransferEntryError::SourceChanged
        );
        let modified = options
            .preserve_timestamps
            .then(|| self.metadata.modified())
            .transpose()?;
        if self.metadata.is_dir() {
            fs::create_dir_all(destination)?;
            for (name, child) in &self.children {
                child.copy(&destination.join(name), control, options, progress)?;
            }
            // Creating children changes the parent time, so restore directories last.
            if let Some(modified) = modified {
                set_directory_modified(destination, modified)?;
            }
        } else {
            if let Some(parent) = destination.parent() {
                fs::create_dir_all(parent)?;
            }
            if destination.exists() {
                anyhow::ensure!(
                    !same_file::is_same_file(&self.source, destination)?,
                    "cannot copy a local file onto itself"
                );
            }
            let mut input =
                crate::download_path::open_without_following(&self.source, false, false)?;
            let root = crate::download_path::root_for_target(destination);
            let (temporary, mut output) =
                crate::download_path::DownloadTemporary::create(root, destination)?;
            let mut buffer = vec![0_u8; options.buffer_size_bytes()];
            let mut copied = 0_u64;
            loop {
                control.wait_if_paused_blocking()?;
                let read = input.read(&mut buffer)?;
                if read == 0 {
                    break;
                }
                output.write_all(&buffer[..read])?;
                copied = copied
                    .checked_add(read as u64)
                    .ok_or(FileTransferEntryError::LimitExceeded)?;
                progress.add_bytes(read as u64);
            }
            let current = input.metadata()?;
            anyhow::ensure!(
                copied == self.metadata.len()
                    && current.len() == self.metadata.len()
                    && current.modified()? == self.metadata.modified()?,
                FileTransferEntryError::SourceChanged
            );
            output.sync_all()?;
            drop(output);
            control.wait_if_paused_blocking()?;
            if let Some(modified) = modified {
                temporary.commit_with_modified(root, destination, Some(modified))?;
            } else {
                temporary.commit(root, destination)?;
            }
            fs::set_permissions(destination, self.metadata.permissions())?;
        }
        progress.finish_item();
        Ok(())
    }
}

pub(super) fn execute(
    request: FileCopyRequest,
    callback: impl FnMut(SftpTransferProgress) + Send + 'static,
) -> anyhow::Result<FileCopySummary> {
    let FileTransferEndpoint::Local(destination) = &request.destination else {
        unreachable!("local copies require a local destination")
    };
    let names = NamePolicy::for_destination(destination);
    execute_with_policy(request, callback, names)
}

fn execute_with_policy(
    request: FileCopyRequest,
    callback: impl FnMut(SftpTransferProgress) + Send + 'static,
    names: NamePolicy,
) -> anyhow::Result<FileCopySummary> {
    let (FileTransferEndpoint::Local(source), FileTransferEndpoint::Local(destination)) =
        (&request.source, &request.destination)
    else {
        unreachable!("local copies require two local endpoints")
    };
    request.control.wait_if_paused_blocking()?;
    let service = FileBrowserService::local();
    service.validate_copy_destination(
        &RemoteFilePath::new(source.to_string_lossy()),
        &service,
        &RemoteFilePath::new(destination.to_string_lossy()),
        fs::symlink_metadata(source)?.is_dir(),
    )?;
    let progress = CopyProgress::new(&request.source, &request.destination, 1, callback);
    let (mut items, mut bytes) = (0, 0);
    // Retain this inventory for execution as well as progress. No target is touched
    // until every directory's names have been checked, including nested collisions.
    let plan = PlannedEntry::scan(source, names, &request.control, 0, &mut items, &mut bytes)?;
    progress.set_inventory(Some(bytes), items);
    let Some(destination) = resolve_copy_local_target(
        source,
        destination,
        &request.options,
        SftpTransferDirection::Copy,
    )?
    else {
        return Ok(FileCopySummary {
            retained_backups: Vec::new(),
            bytes: 0,
            used_local_staging: false,
            destination_path: destination.to_string_lossy().into_owned(),
            copied: false,
        });
    };
    plan.copy(
        &destination,
        &request.control,
        request.options.transfer_options(),
        &progress,
    )?;
    progress.finish(bytes);
    Ok(FileCopySummary {
        retained_backups: Vec::new(),
        bytes,
        used_local_staging: false,
        destination_path: destination.to_string_lossy().into_owned(),
        copied: true,
    })
}

fn set_directory_modified(path: &Path, modified: SystemTime) -> anyhow::Result<()> {
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::OpenOptionsExt as _;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_WRITE_ATTRIBUTES,
        };
        fs::OpenOptions::new()
            .access_mode(FILE_WRITE_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?
    };
    #[cfg(not(windows))]
    let file = fs::File::open(path)?;
    anyhow::ensure!(
        file.metadata()?.is_dir(),
        FileTransferEntryError::SourceChanged
    );
    file.set_modified(modified)?;
    Ok(())
}

#[cfg(test)]
mod tests;
