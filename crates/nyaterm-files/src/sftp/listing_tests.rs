//! Tests for the rename existence probe.
//!
//! The byte-level fake SFTP server in `filename_tests` records every
//! request kind, so these tests can observe *how* a rename talks to the
//! server, not just what it returns.
//!
//! Request kind codes (SFTP v3): 7 = LSTAT, 11 = OPENDIR, 12 = READDIR,
//! 18 = RENAME.

use super::filename_tests::{Files, service};
use crate::file_browser::FileBrowserService;
use crate::operations::{
    FileMutation, FileOperationRequest, FileOperationResult, FileTransferOperation,
    FileTransferRequest, execute_file_operation,
};
use crate::remote_file::RemoteFileService;
use crate::sftp::{RemoteFilePath, SftpTransferControl};
use crate::sftp_transfer_types::{SftpDuplicatePolicy, SftpPathTransferOptions};
use std::sync::{Arc, Mutex};

const LSTAT: u8 = 7;
const OPENDIR: u8 = 11;
const READDIR: u8 = 12;
const RENAME: u8 = 18;

fn remote_service() -> (FileBrowserService, Arc<Mutex<Files>>) {
    let (sftp, files) = service("UTF-8");
    let remote = Arc::new(RemoteFileService::with_test_sftp(sftp));
    (FileBrowserService::Remote(remote), files)
}

fn rename(
    service: &FileBrowserService,
    source: &str,
    name: &str,
) -> anyhow::Result<crate::operations::FileOperationResult> {
    execute_file_operation(
        FileOperationRequest::Mutation {
            directory: RemoteFilePath::new("/dir"),
            mutation: FileMutation::Rename {
                source: RemoteFilePath::new(source),
                name: name.to_string(),
            },
        },
        service.clone(),
        service.clone(),
        SftpTransferControl::new(),
        SftpPathTransferOptions::new(SftpDuplicatePolicy::Skip, None, Default::default()),
        |_| {},
    )
}

#[test]
fn rename_probes_target_with_single_stat() -> anyhow::Result<()> {
    let (service, files) = remote_service();
    files.lock().unwrap().directories.insert(b"/dir".to_vec());
    files
        .lock()
        .unwrap()
        .contents
        .insert(b"/dir/old.txt".to_vec(), b"old".to_vec());
    rename(&service, "/dir/old.txt", "new.txt")?;
    let files = files.lock().unwrap();
    assert!(
        !files.request_kinds.contains(&OPENDIR) && !files.request_kinds.contains(&READDIR),
        "rename listed the directory: {:?}",
        files.request_kinds
    );
    assert_eq!(
        files
            .request_kinds
            .iter()
            .filter(|kind| **kind == LSTAT)
            .count(),
        1,
        "expected one LSTAT probe for the target, got {:?}",
        files.request_kinds
    );
    assert_eq!(
        files
            .request_kinds
            .iter()
            .filter(|kind| **kind == RENAME)
            .count(),
        1,
        "expected exactly one RENAME, got {:?}",
        files.request_kinds
    );
    assert!(
        files
            .request_kinds
            .iter()
            .position(|kind| *kind == LSTAT)
            .is_some_and(|lstat| files
                .request_kinds
                .iter()
                .position(|kind| *kind == RENAME)
                .is_some_and(|rename| lstat < rename)),
        "LSTAT probe must precede RENAME, got {:?}",
        files.request_kinds
    );
    assert!(files.contents.contains_key(b"/dir/new.txt".as_slice()));
    assert!(!files.contents.contains_key(b"/dir/old.txt".as_slice()));
    Ok(())
}

#[test]
fn rename_rejects_existing_target_without_renaming() -> anyhow::Result<()> {
    let (service, files) = remote_service();
    files.lock().unwrap().directories.insert(b"/dir".to_vec());
    files
        .lock()
        .unwrap()
        .contents
        .insert(b"/dir/old.txt".to_vec(), b"old".to_vec());
    files
        .lock()
        .unwrap()
        .contents
        .insert(b"/dir/new.txt".to_vec(), b"kept".to_vec());
    let error = rename(&service, "/dir/old.txt", "new.txt").unwrap_err();
    assert!(
        error.to_string().contains("destination already exists"),
        "unexpected error: {error:#}"
    );
    let files = files.lock().unwrap();
    assert_eq!(
        files
            .request_kinds
            .iter()
            .filter(|kind| **kind == RENAME)
            .count(),
        0,
        "rename must not be attempted when the target exists: {:?}",
        files.request_kinds
    );
    assert_eq!(
        files
            .contents
            .get(b"/dir/old.txt".as_slice())
            .map(Vec::as_slice),
        Some(b"old".as_slice()),
        "source must be kept"
    );
    assert_eq!(
        files
            .contents
            .get(b"/dir/new.txt".as_slice())
            .map(Vec::as_slice),
        Some(b"kept".as_slice()),
        "existing target must be kept"
    );
    Ok(())
}

#[test]
fn rename_probe_failure_is_not_mistaken_for_absent_target() -> anyhow::Result<()> {
    let (service, files) = remote_service();
    files.lock().unwrap().directories.insert(b"/dir".to_vec());
    files
        .lock()
        .unwrap()
        .contents
        .insert(b"/dir/old.txt".to_vec(), b"old".to_vec());
    // A generic SFTP failure (code 4) from the probe: the destination
    // state is unknown, so the rename must fail instead of assuming
    // the target is absent and renaming over it.
    files.lock().unwrap().stat_error = Some(4);
    let error = rename(&service, "/dir/old.txt", "new.txt").unwrap_err();
    assert!(
        !error.to_string().contains("destination already exists"),
        "probe failure must not be reported as an existing target: {error:#}"
    );
    let files = files.lock().unwrap();
    assert_eq!(
        files
            .request_kinds
            .iter()
            .filter(|kind| **kind == RENAME)
            .count(),
        0,
        "rename must not be attempted when the probe failed: {:?}",
        files.request_kinds
    );
    assert!(files.contents.contains_key(b"/dir/old.txt".as_slice()));
    Ok(())
}

fn create_file(
    service: &FileBrowserService,
    name: &str,
) -> anyhow::Result<crate::operations::FileOperationResult> {
    execute_file_operation(
        FileOperationRequest::Mutation {
            directory: RemoteFilePath::new("/dir"),
            mutation: FileMutation::CreateFile(name.to_string()),
        },
        service.clone(),
        service.clone(),
        SftpTransferControl::new(),
        SftpPathTransferOptions::new(SftpDuplicatePolicy::Skip, None, Default::default()),
        |_| {},
    )
}

#[test]
fn rename_rejects_dangling_symlink_target() -> anyhow::Result<()> {
    let (service, files) = remote_service();
    files.lock().unwrap().directories.insert(b"/dir".to_vec());
    files
        .lock()
        .unwrap()
        .contents
        .insert(b"/dir/old.txt".to_vec(), b"old".to_vec());
    // The target is a link whose target does not exist. LSTAT still
    // sees the link itself, so the rename must be rejected.
    files
        .lock()
        .unwrap()
        .links
        .insert(b"/dir/new.txt".to_vec(), b"/dir/gone".to_vec());
    let error = rename(&service, "/dir/old.txt", "new.txt").unwrap_err();
    assert!(
        error.to_string().contains("destination already exists"),
        "unexpected error: {error:#}"
    );
    let files = files.lock().unwrap();
    assert_eq!(
        files
            .request_kinds
            .iter()
            .filter(|kind| **kind == RENAME)
            .count(),
        0,
        "rename must not be attempted when the target is a dangling link: {:?}",
        files.request_kinds
    );
    assert!(files.contents.contains_key(b"/dir/old.txt".as_slice()));
    Ok(())
}

#[test]
fn rename_probe_permission_error_is_not_mistaken_for_absent() -> anyhow::Result<()> {
    let (service, files) = remote_service();
    files.lock().unwrap().directories.insert(b"/dir".to_vec());
    files
        .lock()
        .unwrap()
        .contents
        .insert(b"/dir/old.txt".to_vec(), b"old".to_vec());
    // SFTP status 3 is a permission failure from the probe: the
    // destination state is unknown, so the rename must fail instead
    // of assuming the target is absent and renaming over it.
    files.lock().unwrap().stat_error = Some(3);
    let error = rename(&service, "/dir/old.txt", "new.txt").unwrap_err();
    assert!(
        !error.to_string().contains("destination already exists"),
        "probe failure must not be reported as an existing target: {error:#}"
    );
    let files = files.lock().unwrap();
    assert_eq!(
        files
            .request_kinds
            .iter()
            .filter(|kind| **kind == RENAME)
            .count(),
        0,
        "rename must not be attempted when the probe failed: {:?}",
        files.request_kinds
    );
    assert!(files.contents.contains_key(b"/dir/old.txt".as_slice()));
    Ok(())
}

#[test]
fn rename_probe_disconnect_is_not_mistaken_for_absent() -> anyhow::Result<()> {
    let (service, files) = remote_service();
    files.lock().unwrap().directories.insert(b"/dir".to_vec());
    files
        .lock()
        .unwrap()
        .contents
        .insert(b"/dir/old.txt".to_vec(), b"old".to_vec());
    // The connection drops while the probe is in flight: the
    // destination state is unknown, so the rename must fail instead
    // of assuming the target is absent and renaming over it.
    files.lock().unwrap().disconnect_on_request = Some(LSTAT);
    let error = rename(&service, "/dir/old.txt", "new.txt").unwrap_err();
    assert!(
        !error.to_string().contains("destination already exists"),
        "probe failure must not be reported as an existing target: {error:#}"
    );
    assert!(
        files
            .lock()
            .unwrap()
            .contents
            .contains_key(b"/dir/old.txt".as_slice())
    );
    Ok(())
}

#[test]
fn create_file_uses_single_stat_probe() -> anyhow::Result<()> {
    let (service, files) = remote_service();
    files.lock().unwrap().directories.insert(b"/dir".to_vec());
    create_file(&service, "new.txt")?;
    let files = files.lock().unwrap();
    assert!(
        !files.request_kinds.contains(&OPENDIR) && !files.request_kinds.contains(&READDIR),
        "create listed the directory: {:?}",
        files.request_kinds
    );
    assert_eq!(
        files
            .request_kinds
            .iter()
            .filter(|kind| **kind == LSTAT)
            .count(),
        1,
        "expected one LSTAT probe for the target, got {:?}",
        files.request_kinds
    );
    assert!(files.contents.contains_key(b"/dir/new.txt".as_slice()));
    Ok(())
}

#[test]
fn create_file_rejects_existing_target() -> anyhow::Result<()> {
    let (service, files) = remote_service();
    files.lock().unwrap().directories.insert(b"/dir".to_vec());
    files
        .lock()
        .unwrap()
        .contents
        .insert(b"/dir/new.txt".to_vec(), b"kept".to_vec());
    let error = create_file(&service, "new.txt").unwrap_err();
    assert!(
        error.to_string().contains("destination already exists"),
        "unexpected error: {error:#}"
    );
    assert_eq!(
        files
            .lock()
            .unwrap()
            .contents
            .get(b"/dir/new.txt".as_slice())
            .map(Vec::as_slice),
        Some(b"kept".as_slice()),
        "existing target must be kept"
    );
    Ok(())
}

#[test]
fn rename_preserves_gbk_opaque_parent_path() -> anyhow::Result<()> {
    let (sftp, files) = service("GBK");
    let browser = FileBrowserService::Remote(Arc::new(RemoteFileService::with_test_sftp(sftp)));
    {
        let mut files = files.lock().unwrap();
        files.directories.insert(b"/dir/\xff".to_vec());
        files
            .contents
            .insert(b"/dir/\xff/old.txt".to_vec(), b"original".to_vec());
    }
    execute_file_operation(
        FileOperationRequest::Mutation {
            directory: RemoteFilePath::from_raw("/dir/�", b"/dir/\xff"),
            mutation: FileMutation::Rename {
                source: RemoteFilePath::from_raw("/dir/�/old.txt", b"/dir/\xff/old.txt"),
                name: "new.txt".to_string(),
            },
        },
        browser.clone(),
        browser,
        SftpTransferControl::new(),
        SftpPathTransferOptions::new(SftpDuplicatePolicy::Skip, None, Default::default()),
        |_| {},
    )?;
    let files = files.lock().unwrap();
    assert!(!files.contents.contains_key(b"/dir/\xff/old.txt".as_slice()));
    assert_eq!(
        files
            .contents
            .get(b"/dir/\xff/new.txt".as_slice())
            .map(Vec::as_slice),
        Some(b"original".as_slice())
    );
    Ok(())
}

#[test]
fn create_file_preserves_gbk_opaque_parent_path() -> anyhow::Result<()> {
    let (sftp, files) = service("GBK");
    let browser = FileBrowserService::Remote(Arc::new(RemoteFileService::with_test_sftp(sftp)));
    files
        .lock()
        .unwrap()
        .directories
        .insert(b"/dir/\xff".to_vec());
    execute_file_operation(
        FileOperationRequest::Mutation {
            directory: RemoteFilePath::from_raw("/dir/�", b"/dir/\xff"),
            mutation: FileMutation::CreateFile("new.txt".to_string()),
        },
        browser.clone(),
        browser,
        SftpTransferControl::new(),
        SftpPathTransferOptions::new(SftpDuplicatePolicy::Skip, None, Default::default()),
        |_| {},
    )?;
    assert_eq!(
        files
            .lock()
            .unwrap()
            .contents
            .get(b"/dir/\xff/new.txt".as_slice())
            .map(Vec::as_slice),
        Some(b"".as_slice())
    );
    Ok(())
}

#[test]
fn rename_does_not_confuse_opaque_parent_with_its_utf8_display_path() -> anyhow::Result<()> {
    let (browser, files) = remote_service();
    {
        let mut files = files.lock().unwrap();
        files.directories.insert(b"/dir/\xff".to_vec());
        files.directories.insert("/dir/�".as_bytes().to_vec());
        files
            .contents
            .insert(b"/dir/\xff/old.txt".to_vec(), b"original".to_vec());
        files
            .contents
            .insert("/dir/�/new.txt".as_bytes().to_vec(), b"unrelated".to_vec());
    }
    execute_file_operation(
        FileOperationRequest::Mutation {
            directory: RemoteFilePath::from_raw("/dir/�", b"/dir/\xff"),
            mutation: FileMutation::Rename {
                source: RemoteFilePath::from_raw("/dir/�/old.txt", b"/dir/\xff/old.txt"),
                name: "new.txt".to_string(),
            },
        },
        browser.clone(),
        browser,
        SftpTransferControl::new(),
        SftpPathTransferOptions::new(SftpDuplicatePolicy::Skip, None, Default::default()),
        |_| {},
    )?;
    let files = files.lock().unwrap();
    assert!(!files.contents.contains_key(b"/dir/\xff/old.txt".as_slice()));
    assert_eq!(files.contents[b"/dir/\xff/new.txt".as_slice()], b"original");
    assert_eq!(files.contents["/dir/�/new.txt".as_bytes()], b"unrelated");
    Ok(())
}

#[test]
fn move_fallback_preserves_gbk_opaque_target_parent_path() -> anyhow::Result<()> {
    let (sftp, files) = service("GBK");
    let browser = FileBrowserService::Remote(Arc::new(RemoteFileService::with_test_sftp(sftp)));
    {
        let mut files = files.lock().unwrap();
        for directory in [b"/source".as_slice(), b"/target", b"/target/\xff"] {
            files.directories.insert(directory.to_vec());
        }
        files
            .contents
            .insert(b"/source/old.txt".to_vec(), b"original".to_vec());
        // SFTP servers may report a cross-device rename as a generic Failure.
        files.rename_error_once = Some(4);
    }
    let entry = browser
        .list_dir_path(&RemoteFilePath::new("/source"))?
        .pop()
        .unwrap();
    let result = execute_file_operation(
        FileOperationRequest::Transfer(FileTransferRequest {
            entry,
            target_directory: RemoteFilePath::from_raw("/target/�", b"/target/\xff"),
            operation: FileTransferOperation::Move,
            same_endpoint: true,
        }),
        browser.clone(),
        browser,
        SftpTransferControl::new(),
        SftpPathTransferOptions::new(SftpDuplicatePolicy::Skip, None, Default::default()),
        |_| {},
    )?;
    let FileOperationResult::Completed(summary) = result else {
        panic!("failed rename must complete through verified copy/delete");
    };
    assert_eq!(summary.bytes, b"original".len() as u64);
    let files = files.lock().unwrap();
    assert!(files.rename_error_once.is_none());
    assert!(!files.contents.contains_key(b"/source/old.txt".as_slice()));
    assert_eq!(
        files.contents[b"/target/\xff/old.txt".as_slice()],
        b"original"
    );
    assert!(files.read_paths.contains(b"/source/old.txt".as_slice()));
    assert!(!files.writes.is_empty());
    Ok(())
}
