use crate::file_browser::FileBrowserService;
use crate::mtp::MtpFileService;
use crate::operations::{FileMutation, FileOperationRequest, execute_file_operation};
use crate::remote_file::{FileCopyRequest, FileTransferEndpoint};
use crate::sftp::{RemoteFilePath, SftpTransferControl};
use crate::sftp_transfer_types::{SftpDuplicatePolicy, SftpPathTransferOptions};
use nyaterm_android::mtp::{Client, test_support::peer};
use std::sync::Arc;

fn service() -> Arc<MtpFileService> {
    Arc::new(MtpFileService::new(
        Client::open(peer(), "fixture").unwrap(),
    ))
}
fn request(
    source: FileTransferEndpoint,
    destination: FileTransferEndpoint,
    policy: SftpDuplicatePolicy,
) -> FileCopyRequest {
    FileCopyRequest {
        source,
        destination,
        control: SftpTransferControl::new(),
        options: SftpPathTransferOptions::new(policy, None, Default::default()),
    }
}
fn remote(service: &Arc<MtpFileService>, path: &str) -> FileTransferEndpoint {
    FileTransferEndpoint::Mtp {
        service: service.clone(),
        path: RemoteFilePath::new(path),
    }
}
#[test]
fn nested_local_directory_round_trips_with_empty_files_and_progress() {
    let service = service();
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    std::fs::create_dir_all(source.join("nested")).unwrap();
    std::fs::write(source.join("empty"), b"").unwrap();
    std::fs::write(source.join("nested/data"), vec![7; 140_000]).unwrap();
    let progress = Arc::new(std::sync::Mutex::new(Vec::new()));
    let observed = progress.clone();
    let result = request(
        FileTransferEndpoint::Local(source),
        remote(&service, "/Storage/copied"),
        SftpDuplicatePolicy::Skip,
    )
    .execute_with_progress(move |event| observed.lock().unwrap().push(event.bytes_transferred))
    .unwrap();
    assert_eq!(result.bytes, 140_000);
    assert_eq!(progress.lock().unwrap().last(), Some(&140_000));
    let target = root.path().join("download");
    request(
        remote(&service, "/Storage/copied"),
        FileTransferEndpoint::Local(target.clone()),
        SftpDuplicatePolicy::Skip,
    )
    .execute()
    .unwrap();
    assert_eq!(
        std::fs::read(target.join("nested/data")).unwrap(),
        vec![7; 140_000]
    );
    assert_eq!(std::fs::metadata(target.join("empty")).unwrap().len(), 0);
}
#[test]
fn download_conflicts_skip_or_create_a_new_name_without_overwriting() {
    let service = service();
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("existing");
    std::fs::write(&target, b"keep").unwrap();
    let result = request(
        remote(&service, "/Storage/original"),
        FileTransferEndpoint::Local(target.clone()),
        SftpDuplicatePolicy::Skip,
    )
    .execute()
    .unwrap();
    assert!(!result.copied);
    let result = request(
        remote(&service, "/Storage/original"),
        FileTransferEndpoint::Local(target.clone()),
        SftpDuplicatePolicy::Rename,
    )
    .execute()
    .unwrap();
    assert_eq!(std::fs::read(result.destination_path).unwrap(), b"abc");
    assert_eq!(std::fs::read(&target).unwrap(), b"keep");
    assert!(
        request(
            remote(&service, "/Storage/original"),
            FileTransferEndpoint::Local(target.clone()),
            SftpDuplicatePolicy::Overwrite
        )
        .execute()
        .is_err()
    );
    assert_eq!(std::fs::read(target).unwrap(), b"keep");
}
#[test]
fn stale_object_references_cannot_address_a_new_session() {
    let first = service();
    let path = first
        .list(&RemoteFilePath::new("/Storage"))
        .unwrap()
        .remove(0)
        .remote_path();
    let second = service();
    assert!(second.resolve(&path).is_err());
}
#[test]
fn mutation_and_remote_to_remote_copy_are_rejected_before_device_writes() {
    let service = service();
    let browser = FileBrowserService::Mtp(service.clone());
    let path = RemoteFilePath::new("/Storage/original");
    for mutation in [
        FileMutation::Delete(path.clone()),
        FileMutation::CreateFile("new".into()),
        FileMutation::Rename {
            source: path,
            name: "renamed".into(),
        },
    ] {
        let result = execute_file_operation(
            FileOperationRequest::Mutation {
                directory: RemoteFilePath::new("/Storage"),
                mutation,
            },
            browser.clone(),
            browser.clone(),
            SftpTransferControl::new(),
            Default::default(),
            |_| {},
        );
        assert!(result.is_err());
    }
    assert!(
        request(
            remote(&service, "/Storage/original"),
            remote(&service, "/Storage/new"),
            SftpDuplicatePolicy::Skip
        )
        .execute()
        .is_err()
    );
    assert_eq!(
        service
            .list(&RemoteFilePath::new("/Storage"))
            .unwrap()
            .len(),
        2
    );
}
#[test]
fn cancelled_download_does_not_commit_partial_local_file() {
    let service = service();
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("partial");
    let job = request(
        remote(&service, "/Storage/large"),
        FileTransferEndpoint::Local(target.clone()),
        SftpDuplicatePolicy::Skip,
    );
    let control = job.control.clone();
    assert!(
        job.execute_with_progress(move |_| control.cancel())
            .is_err()
    );
    assert!(!target.exists());
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
}
#[test]
fn upload_refuses_symlinks() {
    let service = service();
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("link");
    std::os::unix::fs::symlink("/etc/passwd", &target).unwrap();
    assert!(
        request(
            FileTransferEndpoint::Local(target),
            remote(&service, "/Storage/link"),
            SftpDuplicatePolicy::Skip
        )
        .execute()
        .is_err()
    );
    assert_eq!(
        service
            .list(&RemoteFilePath::new("/Storage"))
            .unwrap()
            .len(),
        2
    );
}
