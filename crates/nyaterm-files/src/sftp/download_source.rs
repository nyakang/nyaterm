//! Remote links are dereferenced for content, never recreated at the local destination.
use super::{SftpTransferControl, await_sftp_request};
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::{FileAttributes, FileType};

pub(super) struct DownloadMetadata {
    pub(super) attributes: FileAttributes,
    pub(super) is_symlink: bool,
}

impl DownloadMetadata {
    pub(super) fn is_directory_link(&self) -> bool {
        self.is_symlink && self.attributes.file_type() == FileType::Dir
    }

    pub(super) fn ensure_downloadable(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self.is_directory_link(),
            "directory symbolic links are not supported in downloads"
        );
        Ok(())
    }
}

pub(super) async fn read(
    sftp: &SftpSession,
    path: &[u8],
    control: &SftpTransferControl,
) -> anyhow::Result<DownloadMetadata> {
    let attributes =
        await_sftp_request(control, sftp.symlink_metadata_bytes(path.to_vec())).await?;
    resolve(sftp, path, attributes, control).await
}

/// Listings already supply lstat attributes. Only links need an extra request;
/// the server resolves relative targets and bounds link chains/cycles.
pub(super) async fn resolve(
    sftp: &SftpSession,
    path: &[u8],
    attributes: FileAttributes,
    control: &SftpTransferControl,
) -> anyhow::Result<DownloadMetadata> {
    if attributes.file_type() == FileType::Symlink {
        follow_link(sftp, path, control).await
    } else {
        checked_metadata(attributes, false)
    }
}

pub(super) async fn follow_link(
    sftp: &SftpSession,
    path: &[u8],
    control: &SftpTransferControl,
) -> anyhow::Result<DownloadMetadata> {
    let attributes = await_sftp_request(control, sftp.metadata_bytes(path.to_vec()))
        .await
        .map_err(|error| error.context("cannot read symbolic link target for download"))?;
    checked_metadata(attributes, true)
}

fn checked_metadata(
    attributes: FileAttributes,
    is_symlink: bool,
) -> anyhow::Result<DownloadMetadata> {
    anyhow::ensure!(
        matches!(attributes.file_type(), FileType::File | FileType::Dir),
        "remote download target is not a regular file or directory"
    );
    Ok(DownloadMetadata {
        attributes,
        is_symlink,
    })
}
