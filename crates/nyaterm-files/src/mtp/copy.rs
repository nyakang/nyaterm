use crate::download_path::{self, DownloadTargetAccess, TransferDownload};
use crate::mtp::MtpFileService;
use crate::remote_file::{FileCopyRequest, FileCopySummary, FileTransferEndpoint};
use crate::sftp::SftpTransferControl;
use crate::sftp_transfer_types::{
    SftpDuplicateDecision, SftpDuplicatePolicy, SftpDuplicateRequest, SftpPathTransferOptions,
    SftpTransferDirection, SftpTransferProgress,
};
use nyaterm_android::mtp::{Cancellation, ErrorCode, ObjectId};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn decision(
    options: &SftpPathTransferOptions,
    control: &SftpTransferControl,
    source: &str,
    target: &str,
    directory: bool,
) -> anyhow::Result<SftpDuplicateDecision> {
    Ok(match options.duplicate_policy() {
        SftpDuplicatePolicy::Skip => SftpDuplicateDecision::Skip,
        SftpDuplicatePolicy::Rename => SftpDuplicateDecision::Rename,
        _ => options
            .duplicate_resolver()
            .ok_or(ErrorCode::AlreadyExists)?
            .resolve_duplicate_cancellable(
                &SftpDuplicateRequest {
                    allow_overwrite: false,
                    direction: SftpTransferDirection::Copy,
                    source_path: source.into(),
                    target_path: target.into(),
                    is_directory: directory,
                },
                control,
            )
            .map_err(|_| {
                control
                    .check_cancelled()
                    .err()
                    .unwrap_or_else(|| ErrorCode::AlreadyExists.into())
            })?,
    })
}
fn unique_name(
    name: &str,
    occupied: &HashSet<String>,
    key: impl Fn(&str) -> String,
) -> anyhow::Result<String> {
    for n in 1..=100_000 {
        let candidate = format!("{name} ({n})");
        if !occupied.contains(&key(&candidate)) {
            return Ok(candidate);
        }
    }
    Err(ErrorCode::LimitExceeded.into())
}
struct CopyContext<'a, F> {
    service: &'a MtpFileService,
    control: SftpTransferControl,
    options: SftpPathTransferOptions,
    progress: F,
    bytes: u64,
    items: u64,
    seen: HashSet<ObjectId>,
}
impl<F: FnMut(SftpTransferProgress)> CopyContext<'_, F> {
    fn cancel(&self) -> Cancellation {
        let control = self.control.clone();
        Arc::new(move || control.is_cancelled())
    }
    fn guard(&mut self, depth: usize) -> anyhow::Result<()> {
        self.control.check_cancelled()?;
        self.items += 1;
        anyhow::ensure!(
            depth <= 256 && self.items <= 100_000,
            ErrorCode::LimitExceeded
        );
        Ok(())
    }
    fn download(
        &mut self,
        id: ObjectId,
        target: PathBuf,
        root: &Path,
        depth: usize,
    ) -> anyhow::Result<()> {
        self.guard(depth)?;
        anyhow::ensure!(self.seen.insert(id.clone()), ErrorCode::InvalidData);
        download_path::ensure_no_symlink(root, &target)?;
        let entry = self.service.client.stat(&id)?;
        if entry.directory {
            std::fs::create_dir(&target)?;
            let entries = self.service.client.list(Some(&id))?;
            let mut names = HashSet::new();
            for child in &entries {
                download_path::validate_name(&child.name)?;
                anyhow::ensure!(
                    names.insert(download_path::target_key(&child.name)),
                    ErrorCode::InvalidData
                );
            }
            for child in entries {
                self.download(child.id, target.join(child.name), root, depth + 1)?;
            }
        } else {
            let (staged, mut file) =
                TransferDownload::prepare(root, &target, 0, DownloadTargetAccess::CreateNew)?;
            let start = self.bytes;
            let cancel = self.cancel();
            let progress = &mut self.progress;
            let local = target.clone();
            let name = entry.name.clone();
            let bytes = self
                .service
                .client
                .download(&id, &mut file, cancel, |bytes| {
                    progress(SftpTransferProgress {
                        phase: None,
                        remote_path: name.clone(),
                        local_path: local.clone(),
                        bytes_transferred: start + bytes,
                        total_bytes: None,
                        item_count_completed: None,
                        item_count_total: None,
                    })
                })?;
            anyhow::ensure!(entry.size == Some(bytes), ErrorCode::TransferFailed);
            let after = self.service.client.stat(&id)?;
            anyhow::ensure!(
                after.size == entry.size && after.modified == entry.modified,
                ErrorCode::TransferFailed
            );
            self.control.check_cancelled()?;
            file.sync_all()?;
            drop(file);
            staged.commit(root, &target)?;
            self.bytes += bytes;
        }
        Ok(())
    }
    fn upload(
        &mut self,
        source: &Path,
        parent: &ObjectId,
        name: &str,
        depth: usize,
    ) -> anyhow::Result<()> {
        self.guard(depth)?;
        anyhow::ensure!(crate::mtp::valid_name(name), ErrorCode::InvalidData);
        let metadata = std::fs::symlink_metadata(source)?;
        anyhow::ensure!(!metadata.file_type().is_symlink(), ErrorCode::Unsupported);
        if metadata.is_dir() {
            // Opening without following also rejects Windows reparse points.
            download_path::open_without_following(source, false, true)?;
            let directory = self.service.client.mkdir(parent, name)?;
            for child in std::fs::read_dir(source)? {
                let child = child?;
                let name = child
                    .file_name()
                    .into_string()
                    .map_err(|_| ErrorCode::InvalidData)?;
                self.upload(&child.path(), &directory.id, &name, depth + 1)?;
            }
        } else {
            anyhow::ensure!(metadata.is_file(), ErrorCode::Unsupported);
            let mut file = download_path::open_without_following(source, false, false)?;
            let before = file.metadata()?;
            let start = self.bytes;
            let cancel = self.cancel();
            let progress = &mut self.progress;
            let local = source.to_path_buf();
            self.service
                .client
                .upload(parent, name, before.len(), &mut file, cancel, |bytes| {
                    progress(SftpTransferProgress {
                        phase: None,
                        remote_path: name.into(),
                        local_path: local.clone(),
                        bytes_transferred: start + bytes,
                        total_bytes: None,
                        item_count_completed: None,
                        item_count_total: None,
                    })
                })?;
            let after = file.metadata()?;
            anyhow::ensure!(
                before.len() == after.len() && before.modified()? == after.modified()?,
                ErrorCode::TransferFailed
            );
            self.bytes += before.len();
        }
        Ok(())
    }
}
pub fn execute(
    request: FileCopyRequest,
    progress: impl FnMut(SftpTransferProgress),
) -> anyhow::Result<FileCopySummary> {
    let FileCopyRequest {
        source,
        destination,
        control,
        options,
    } = request;
    control.check_cancelled()?;
    let (service, remote, local, upload) = match (source, destination) {
        (FileTransferEndpoint::Local(local), FileTransferEndpoint::Mtp { service, path }) => {
            (service, path, local, true)
        }
        (FileTransferEndpoint::Mtp { service, path }, FileTransferEndpoint::Local(local)) => {
            (service, path, local, false)
        }
        _ => anyhow::bail!(ErrorCode::Unsupported),
    };
    let mut context = CopyContext {
        service: &service,
        control,
        options,
        progress,
        bytes: 0,
        items: 0,
        seen: HashSet::new(),
    };
    let mut copied = true;
    let destination_path;
    if upload {
        let (parent, mut name) = service.destination(&remote)?;
        let occupied: HashSet<_> = service
            .client
            .list(Some(&parent))?
            .into_iter()
            .map(|e| e.name)
            .collect();
        if occupied.contains(&name) {
            match decision(
                &context.options,
                &context.control,
                &local.to_string_lossy(),
                &remote.display_path,
                std::fs::symlink_metadata(&local)?.is_dir(),
            )? {
                SftpDuplicateDecision::Skip => copied = false,
                SftpDuplicateDecision::Rename => {
                    name = unique_name(&name, &occupied, str::to_owned)?
                }
                SftpDuplicateDecision::Overwrite => anyhow::bail!(ErrorCode::Unsupported),
            }
        }
        destination_path = format!(
            "{}/{}",
            remote.display_path.rsplit_once('/').map_or("", |(p, _)| p),
            name
        );
        if copied {
            context.upload(&local, &parent, &name, 0)?;
        }
    } else {
        let id = service.resolve(&remote)?.ok_or(ErrorCode::Unsupported)?;
        let local = std::path::absolute(local)?;
        let parent = local
            .parent()
            .ok_or(ErrorCode::InvalidData)?
            .canonicalize()?;
        let mut name = local
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or(ErrorCode::InvalidData)?
            .to_string();
        download_path::validate_name(&name)?;
        let occupied: HashSet<_> = std::fs::read_dir(&parent)?
            .map(|e| e.map(|e| download_path::target_key(&e.file_name().to_string_lossy())))
            .collect::<std::io::Result<_>>()?;
        if occupied.contains(&download_path::target_key(&name)) {
            match decision(
                &context.options,
                &context.control,
                &remote.display_path,
                &local.to_string_lossy(),
                service.client.stat(&id)?.directory,
            )? {
                SftpDuplicateDecision::Skip => copied = false,
                SftpDuplicateDecision::Rename => {
                    name = unique_name(&name, &occupied, download_path::target_key)?
                }
                SftpDuplicateDecision::Overwrite => anyhow::bail!(ErrorCode::Unsupported),
            }
        }
        let target = parent.join(name);
        destination_path = target.to_string_lossy().into_owned();
        if copied {
            context.download(id, target, &parent, 0)?;
        }
    }
    Ok(FileCopySummary {
        retained_backups: Vec::new(),
        bytes: context.bytes,
        used_local_staging: false,
        destination_path,
        copied,
    })
}
#[cfg(test)]
mod tests {
    use crate::mtp::copy::unique_name;
    use std::collections::HashSet;
    #[test]
    fn renamed_copy_never_selects_an_occupied_name() {
        let names = HashSet::from(["file".to_string(), "file (1)".into()]);
        assert_eq!(
            unique_name("file", &names, str::to_owned).unwrap(),
            "file (2)"
        );
    }
}
