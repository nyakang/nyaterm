use super::copy_remote_path_between_sftp;
use super::editor_save_tests::seeded_service;
use crate::remote_file::copy_progress::CopyProgress;
use crate::remote_file::{FileTransferEndpoint, RemoteCopyTarget};
use crate::sftp::{SFTP_TRANSFER_CANCELLED, SftpTransferControl};
use crate::sftp_transfer_types::SftpTransferOptions;
use std::sync::{Arc, Mutex};

#[test]
fn sftp_copy_reports_partial_writes_and_cleans_temporary_file_on_cancellation() {
    for cancel_midway in [false, true] {
        let (service, files) = seeded_service(false);
        let payload = vec![7_u8; 512 * 1024];
        files
            .lock()
            .unwrap()
            .files
            .insert("/file.txt".into(), payload.clone());
        let root = tempfile::tempdir().unwrap();
        let local = root.path().join("source");
        std::fs::write(&local, &payload).unwrap();
        let source = FileTransferEndpoint::Local(local);
        let target = FileTransferEndpoint::Local(root.path().join("target"));
        let values = Arc::new(Mutex::new(Vec::new()));
        let record = values.clone();
        let control = SftpTransferControl::new();
        let cancel = control.clone();
        let reporter = CopyProgress::new(&source, &target, 1, move |p| {
            if cancel_midway && p.bytes_transferred > 0 {
                cancel.cancel();
            }
            record.lock().unwrap().push(p);
        });
        reporter.scan(&source, &control).unwrap();
        let compatibility = service.compatibility.as_ref().unwrap();
        let sftp = compatibility
            .cache
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .sftp
            .clone();
        let finished = reporter.clone();
        let result = compatibility.block_on(async move {
            let bytes = copy_remote_path_between_sftp(
                &sftp,
                b"/file.txt".to_vec(),
                &sftp,
                RemoteCopyTarget {
                    path: b"/copy.txt".to_vec(),
                    overwrite: false,
                },
                &control,
                &SftpTransferOptions::default(),
                &reporter,
            )
            .await?;
            finished.finish(bytes);
            Ok(bytes)
        });
        let files = files.lock().unwrap();
        assert_eq!(files.files["/file.txt"], payload);
        assert!(
            !files
                .files
                .keys()
                .any(|path| path.contains(".nyaterm-copy-"))
        );
        let values = values.lock().unwrap();
        assert!(
            values
                .iter()
                .any(|p| p.bytes_transferred > 0 && p.bytes_transferred < payload.len() as u64)
        );
        if cancel_midway {
            assert_eq!(result.unwrap_err().to_string(), SFTP_TRANSFER_CANCELLED);
            assert!(!files.files.contains_key("/copy.txt"));
            assert!(values.iter().all(|p| p.item_count_completed != Some(1)));
        } else {
            assert_eq!(result.unwrap(), payload.len() as u64);
            assert_eq!(files.files["/copy.txt"], payload);
            assert_eq!(
                values.last().unwrap().bytes_transferred,
                payload.len() as u64
            );
            assert_eq!(values.last().unwrap().item_count_completed, Some(1));
        }
    }
}

#[test]
fn ftp_and_sftp_copy_both_directions_through_public_file_requests() {
    let (sftp, _) = super::filename_tests::service("utf8");
    crate::ftp::tests::assert_remote_roundtrip(
        Arc::new(crate::remote_file::RemoteFileService::with_test_sftp(sftp)),
        "/copy.txt",
    );
}

#[test]
fn sftp_copy_respects_duplicate_policy_and_restores_failed_replacements() {
    use crate::remote_file::{FileCopyRequest, RemoteFileService};
    use crate::sftp::RemoteFilePath;
    use crate::sftp_transfer_types::{SftpDuplicatePolicy, SftpPathTransferOptions};

    for (posix, fail_replace) in [(true, false), (false, false), (false, true)] {
        let (source, source_files) = seeded_service(false);
        let (destination, files) = seeded_service(posix);
        source.rename_path("/file.txt", "/source.txt").unwrap();
        *source_files
            .lock()
            .unwrap()
            .files
            .get_mut("/source.txt")
            .unwrap() = b"new".to_vec();
        let source = Arc::new(RemoteFileService::with_test_sftp(source));
        let destination = Arc::new(RemoteFileService::with_test_sftp(destination));
        let send = |policy| {
            FileCopyRequest {
                source: FileTransferEndpoint::Remote {
                    service: source.clone(),
                    path: RemoteFilePath::new("/source.txt"),
                },
                destination: FileTransferEndpoint::Remote {
                    service: destination.clone(),
                    path: RemoteFilePath::new("/file.txt"),
                },
                control: SftpTransferControl::new(),
                options: SftpPathTransferOptions::new(policy, None, SftpTransferOptions::default()),
            }
            .execute()
        };

        assert!(!send(SftpDuplicatePolicy::Skip).unwrap().copied);
        let renamed = send(SftpDuplicatePolicy::Rename).unwrap();
        assert_ne!(renamed.destination_path, "/file.txt");
        {
            let mut state = files.lock().unwrap();
            assert_eq!(state.files["/file.txt"], b"old");
            assert_eq!(state.files[&renamed.destination_path], b"new");
            state.fail_replace = fail_replace;
        }
        let result = send(SftpDuplicatePolicy::Overwrite);
        let state = files.lock().unwrap();
        if fail_replace {
            assert!(result.is_err());
            assert_eq!(state.files["/file.txt"], b"old");
        } else {
            assert_eq!(result.unwrap().bytes, 3);
            assert_eq!(state.files["/file.txt"], b"new");
        }
        assert_eq!(state.atomic_replace, posix);
        assert_eq!(state.files.len(), 2);
        assert_eq!(source_files.lock().unwrap().files["/source.txt"], b"new");
    }
}
