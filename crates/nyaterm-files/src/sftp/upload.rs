//! Direct uploads retain one verified handle through writing and metadata restoration.

use super::upload_metadata::finish_upload_metadata;
use super::upload_runtime::{
    UploadRetryUnsafe, UploadRuntime, classify_create_failure, confirmed_failure,
};
use super::upload_source::UploadReader;
use super::{
    SftpPathCodec, SftpTransferControl, await_sftp_request, sftp_timestamp_secs,
    sftp_upload_buffer_size,
};
use crate::sftp_transfer_types::{SftpTransferOptions, SftpTransferProgress};
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::{FileAttributes, OpenFlags, StatusCode};
use std::path::Path;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

#[expect(clippy::too_many_arguments)]
pub(super) async fn upload_local_file<F>(
    sftp: &SftpSession,
    codec: &SftpPathCodec,
    local_path: &Path,
    remote_path: &str,
    control: &SftpTransferControl,
    options: &SftpTransferOptions,
    runtime: &UploadRuntime,
    progress: &mut F,
) -> anyhow::Result<u64>
where
    F: FnMut(SftpTransferProgress) + Send,
{
    upload_local_file_bytes(
        sftp,
        codec.encode_path(remote_path)?,
        local_path,
        remote_path,
        control,
        options,
        runtime,
        progress,
    )
    .await
}

#[expect(clippy::too_many_arguments)]
pub(super) async fn upload_local_file_bytes<F>(
    sftp: &SftpSession,
    raw_path: Vec<u8>,
    local_path: &Path,
    remote_path: &str,
    control: &SftpTransferControl,
    options: &SftpTransferOptions,
    runtime: &UploadRuntime,
    progress: &mut F,
) -> anyhow::Result<u64>
where
    F: FnMut(SftpTransferProgress) + Send,
{
    control.wait_if_paused().await?;
    let local = tokio::fs::File::open(local_path).await?;
    let metadata = local.metadata().await.ok();
    let mut reader = UploadReader {
        file: local,
        metadata,
    };
    upload_reader_bytes(
        sftp,
        raw_path,
        local_path,
        remote_path,
        control,
        options,
        runtime,
        &mut reader,
        progress,
    )
    .await
}

#[expect(clippy::too_many_arguments)]
pub(super) async fn upload_reader_bytes<F>(
    sftp: &SftpSession,
    raw_path: Vec<u8>,
    local_path: &Path,
    remote_path: &str,
    control: &SftpTransferControl,
    options: &SftpTransferOptions,
    runtime: &UploadRuntime,
    reader: &mut UploadReader,
    progress: &mut F,
) -> anyhow::Result<u64>
where
    F: FnMut(SftpTransferProgress) + Send,
{
    control.wait_if_paused().await?;
    let local = &mut reader.file;
    let local_metadata = &reader.metadata;
    let total_bytes = local_metadata.as_ref().map(|metadata| metadata.len());
    let before = runtime.begin_file(sftp, &raw_path, control).await?;
    // A new-file retry has a snapshot too, because the confirmed partial file
    // is owned by this task. It must continue writing that inode directly.
    // Only an originally existing destination uses staged replacement.
    let replacing = before.is_some() && runtime.replaces_existing_target(&raw_path);
    if before
        .as_ref()
        .is_some_and(|snapshot| snapshot.is_symlink())
    {
        runtime.rejected_open(&raw_path, before.as_ref());
        anyhow::bail!("Upload replacement refuses symbolic-link destinations")
    }
    let staged_path = if replacing {
        let staged = runtime.staged_path(&raw_path).unwrap_or_else(|| {
            let mut path = raw_path.clone();
            path.extend_from_slice(
                format!(".nyaterm-upload-{}", uuid::Uuid::new_v4().simple()).as_bytes(),
            );
            runtime.remember_staged_path(&raw_path, path.clone());
            path
        });
        Some(staged)
    } else {
        None
    };
    let write_path = staged_path.as_ref().unwrap_or(&raw_path);
    let replacement_original = replacing
        .then(|| runtime.original_attributes(&raw_path))
        .flatten();
    let offset = if let Some(staged) = staged_path.as_ref() {
        if await_sftp_request(control, sftp.try_exists_bytes(staged.clone())).await? {
            let size = await_sftp_request(control, sftp.metadata_bytes(staged.clone()))
                .await?
                .size
                .unwrap_or(0);
            size
        } else {
            0
        }
    } else {
        0
    };
    if let Some(total) = total_bytes {
        anyhow::ensure!(
            offset <= total,
            "staged upload is larger than the source file"
        );
    }
    if replacing {
        local.seek(std::io::SeekFrom::Start(offset)).await?;
    } else {
        local.rewind().await?;
    }
    let create = before.is_none() && !replacing;
    let flags = if create || (replacing && offset == 0) {
        OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE
    } else {
        OpenFlags::WRITE
    };
    let mut remote = match await_sftp_request(
        control,
        sftp.open_with_flags_and_attributes_bytes(
            write_path.clone(),
            flags,
            FileAttributes {
                // Windows OpenSSH can map creation modes to ACLs, but its
                // subsequent chmod only toggles the read-only attribute.
                permissions: before
                    .is_none()
                    .then_some(options.default_file_mode)
                    .flatten()
                    .or_else(|| {
                        (replacing && offset == 0)
                            .then(|| {
                                replacement_original
                                    .as_ref()
                                    .and_then(|attrs| attrs.permissions)
                                    .map(|mode| mode & 0o7777)
                            })
                            .flatten()
                    }),
                ..FileAttributes::empty()
            },
        ),
    )
    .await
    {
        Ok(remote) => remote,
        Err(error) => {
            if confirmed_failure(&error) {
                let staged_conflict = replacing
                    && offset == 0
                    && matches!(
                        error.downcast_ref::<russh_sftp::client::error::Error>(),
                        Some(russh_sftp::client::error::Error::Status(status))
                            if status.status_code == StatusCode::Failure
                    );
                if staged_conflict
                    && await_sftp_request(control, sftp.try_exists_bytes(write_path.clone()))
                        .await
                        .unwrap_or(false)
                {
                    // A failed exclusive create followed by an existing inode
                    // means another writer won the staging name. Its contents
                    // are not owned by this task, so never resume or publish it.
                    runtime.block();
                } else {
                    runtime.rejected_open(&raw_path, before.as_ref());
                }
            }
            return Err(if before.is_none() {
                classify_create_failure(sftp, &raw_path, control, error).await
            } else {
                error
            });
        }
    };
    let (opened, original, staged_handle_attributes) = if replacing {
        let attrs = await_sftp_request(control, remote.metadata()).await?;
        anyhow::ensure!(
            attrs.file_type().is_file(),
            "staged upload is not a regular file"
        );
        if offset > 0 {
            await_sftp_request(control, remote.seek(std::io::SeekFrom::Start(offset))).await?;
        }
        (None, replacement_original, Some(attrs))
    } else {
        let (opened, original) = runtime
            .verify_handle(sftp, &remote, &raw_path, before.as_ref(), control)
            .await?;
        (Some(opened), original, None)
    };
    let mut uncertain = false;
    let mut drained = false;
    let result = async {
        let mut buffer = vec![0_u8; sftp_upload_buffer_size(options)];
        let mut bytes = offset;
        progress(SftpTransferProgress {
            phase: None,
            remote_path: remote_path.to_string(),
            local_path: local_path.to_path_buf(),
            bytes_transferred: bytes,
            total_bytes,
            item_count_completed: None,
            item_count_total: None,
        });
        loop {
            control.wait_if_paused().await?;
            let read = local.read(&mut buffer).await?;
            if read == 0 {
                break;
            }
            if replacing {
                // `File::write_all` can queue several protocol WRITE packets
                // before reporting an earlier acknowledgement failure. Send
                // one packet at a time and confirm it before advancing the
                // staged resume point, while still handling servers whose
                // negotiated write limit is smaller than our local buffer.
                let mut pending = &buffer[..read];
                while !pending.is_empty() {
                    let written = await_sftp_request(control, remote.write(pending)).await;
                    uncertain = written
                        .as_ref()
                        .err()
                        .is_some_and(|error| !confirmed_failure(error));
                    let written = written?;
                    anyhow::ensure!(written > 0, "SFTP server wrote zero bytes");
                    let acknowledged = await_sftp_request(control, remote.drain_writes()).await;
                    uncertain = acknowledged
                        .as_ref()
                        .err()
                        .is_some_and(|error| !confirmed_failure(error));
                    acknowledged?;
                    pending = &pending[written..];
                    control.wait_if_paused().await?;
                    bytes += written as u64;
                    progress(SftpTransferProgress {
                        phase: None,
                        remote_path: remote_path.to_string(),
                        local_path: local_path.to_path_buf(),
                        bytes_transferred: bytes,
                        total_bytes,
                        item_count_completed: None,
                        item_count_total: None,
                    });
                }
            } else {
                let written = await_sftp_request(control, remote.write_all(&buffer[..read])).await;
                uncertain = written
                    .as_ref()
                    .err()
                    .is_some_and(|error| !confirmed_failure(error));
                written?;
                control.wait_if_paused().await?;
                bytes += read as u64;
                progress(SftpTransferProgress {
                    phase: None,
                    remote_path: remote_path.to_string(),
                    local_path: local_path.to_path_buf(),
                    bytes_transferred: bytes,
                    total_bytes,
                    item_count_completed: None,
                    item_count_total: None,
                });
            }
        }
        // Confirm every WRITE before inspecting or restoring attributes. Ordinary
        // uploads leave durable flushing to the server: File::flush also sends
        // fsync, which can time out on slow storage after all bytes were accepted.
        let acknowledged = await_sftp_request(control, remote.drain_writes()).await;
        uncertain = acknowledged
            .as_ref()
            .err()
            .is_some_and(|error| !confirmed_failure(error));
        acknowledged?;
        drained = true;
        let metadata_original = if replacing {
            if let Some(expected) = original.as_ref() {
                let staged_attributes =
                    await_sftp_request(control, sftp.metadata_bytes(write_path.clone())).await?;
                let path_mode_matches = expected
                    .permissions
                    .zip(staged_attributes.permissions)
                    .is_some_and(|(expected, actual)| expected & 0o7777 == actual & 0o7777);
                if path_mode_matches {
                    let mut adjusted = expected.clone();
                    adjusted.permissions =
                        staged_handle_attributes.and_then(|attrs| attrs.permissions);
                    Some(adjusted)
                } else {
                    Some(expected.clone())
                }
            } else {
                None
            }
        } else {
            original.clone()
        };
        let metadata = finish_upload_metadata(
            &remote,
            metadata_original.as_ref(),
            options.default_file_mode,
            control,
        )
        .await;
        uncertain = metadata
            .as_ref()
            .err()
            .is_some_and(|error| !confirmed_failure(error));
        metadata?;
        if replacing {
            if let Some(expected) = original.as_ref() {
                let staged_attributes =
                    await_sftp_request(control, sftp.metadata_bytes(write_path.clone())).await?;
                anyhow::ensure!(
                    expected.permissions.is_none_or(|permissions| {
                        staged_attributes
                            .permissions
                            .is_some_and(|actual| actual & 0o7777 == permissions & 0o7777)
                    }),
                    "staged upload permissions verification failed"
                );
                anyhow::ensure!(
                    expected
                        .uid
                        .is_none_or(|uid| staged_attributes.uid == Some(uid))
                        && expected
                            .gid
                            .is_none_or(|gid| staged_attributes.gid == Some(gid)),
                    "staged upload ownership verification failed"
                );
            }
        }
        if options.preserve_timestamps
            && let Some(metadata) = local_metadata.as_ref()
            && let Some(mtime) = metadata.modified().ok().and_then(sftp_timestamp_secs)
        {
            let atime = metadata
                .accessed()
                .ok()
                .and_then(sftp_timestamp_secs)
                .unwrap_or(mtime);
            // Preserve the existing best-effort timestamp behavior, but an
            // unconfirmed request may not produce a retry checkpoint.
            let preserved = await_sftp_request(
                control,
                remote.set_metadata(FileAttributes {
                    atime: Some(atime),
                    mtime: Some(mtime),
                    ..FileAttributes::empty()
                }),
            )
            .await;
            uncertain = preserved
                .as_ref()
                .err()
                .is_some_and(|error| !confirmed_failure(error));
        }
        Ok::<_, anyhow::Error>(bytes)
    }
    .await;

    if uncertain || control.is_cancelled() {
        runtime.block();
        return result.and_then(|_| Err(UploadRetryUnsafe.into()));
    }
    // A failed WRITE consumes one ACK. Drain the remaining bounded window; a
    // timeout is permanently unsafe even if a later request could succeed.
    if !drained {
        for _ in 0..=64 {
            match await_sftp_request(control, remote.drain_writes()).await {
                Ok(()) => {
                    drained = true;
                    break;
                }
                Err(error) if confirmed_failure(&error) => {}
                Err(_) => break,
            }
        }
    }
    if !drained {
        runtime.block();
        return result.and_then(|_| Err(UploadRetryUnsafe.into()));
    }
    if replacing {
        let closed = await_sftp_request(control, remote.shutdown()).await;
        if let Err(error) = closed {
            runtime.block();
            return result.and_then(|_| Err(error.context(UploadRetryUnsafe)));
        }
        match result {
            Ok(bytes) => {
                let staged = staged_path
                    .as_ref()
                    .expect("replacement upload has a staged path");
                if let Some(total) = total_bytes {
                    anyhow::ensure!(bytes == total, "staged upload size does not match source");
                }
                runtime
                    .validate_existing_target(
                        sftp,
                        &raw_path,
                        before.as_ref().expect("replacement has original target"),
                        control,
                    )
                    .await?;
                if let Err(error) = super::replace_with_temporary(sftp, staged, &raw_path).await {
                    runtime.rejected_open(&raw_path, before.as_ref());
                    return Err(error);
                }
                runtime.forget_staged_path(&raw_path);
                runtime.mark_published(&raw_path);
                Ok(bytes)
            }
            Err(error) => {
                runtime.rejected_open(&raw_path, before.as_ref());
                Err(error)
            }
        }
    } else {
        let opened = opened.expect("direct upload has an opened snapshot");
        let checkpoint = runtime
            .file_checkpoint(sftp, &remote, &raw_path, &opened, control)
            .await;
        let closed = await_sftp_request(control, remote.shutdown()).await;
        match (checkpoint, closed) {
            (Ok(checkpoint), Ok(())) => runtime.finish_file(&raw_path, checkpoint),
            (Err(error), _) | (_, Err(error)) => {
                runtime.block();
                return result.and_then(|_| Err(error.context(UploadRetryUnsafe)));
            }
        }
        result
    }
}
