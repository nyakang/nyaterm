use super::{SftpTransferControl, await_sftp_request, is_sftp_transfer_cancelled};
use russh_sftp::client::fs::File;
use russh_sftp::protocol::FileAttributes;

pub(super) fn upload_file_mode(existing: Option<u32>, default: Option<u32>) -> Option<u32> {
    existing.map(|mode| mode & 0o7777).or(default)
}

pub(super) async fn finish_upload_metadata(
    file: &File,
    original: Option<&FileAttributes>,
    default_mode: Option<u32>,
    control: &SftpTransferControl,
) -> anyhow::Result<()> {
    let result = async {
        let mut current = await_sftp_request(control, file.metadata()).await?;
        if let Some(original) = original {
            let owner_changed = original
                .uid
                .zip(original.gid)
                .is_some_and(|(uid, gid)| current.uid != Some(uid) || current.gid != Some(gid));
            if owner_changed {
                await_sftp_request(
                    control,
                    file.set_metadata(FileAttributes {
                        uid: original.uid,
                        gid: original.gid,
                        ..FileAttributes::empty()
                    }),
                )
                .await?;
                current = await_sftp_request(control, file.metadata()).await?;
            }
        }
        let mode = upload_file_mode(original.and_then(|attrs| attrs.permissions), default_mode);
        let verified = if let Some(mode) = mode
            && current.permissions.map(|value| value & 0o7777) != Some(mode)
        {
            await_sftp_request(
                control,
                file.set_metadata(FileAttributes {
                    permissions: Some(mode),
                    ..FileAttributes::empty()
                }),
            )
            .await?;
            await_sftp_request(control, file.metadata()).await?
        } else {
            current
        };
        if let Some(mode) = mode {
            anyhow::ensure!(
                verified.permissions.map(|value| value & 0o7777) == Some(mode),
                "remote permissions verification failed"
            );
        }
        if let Some(original) = original {
            anyhow::ensure!(
                original.uid.is_none_or(|uid| verified.uid == Some(uid))
                    && original.gid.is_none_or(|gid| verified.gid == Some(gid)),
                "remote ownership verification failed"
            );
        }
        Ok::<_, anyhow::Error>(())
    }
    .await;
    result.map_err(|error| {
        if is_sftp_transfer_cancelled(&error) {
            return error;
        }
        error.context("Upload attributes could not be restored or verified; remote contents may already have changed")
    })
}
