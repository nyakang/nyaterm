//! Destination probes and directory listing request windows, raw paths and reply ordering.
//!
//! The byte-level fake SFTP server in `filename_tests` records every
//! request kind, so these tests can observe *how* a rename talks to the
//! server, not just what it returns.
//!
//! Request kind codes (SFTP v3): 7 = LSTAT, 11 = OPENDIR, 12 = READDIR,
//! 18 = RENAME.

use super::filename_tests::{Files, StatRequest, service};
use crate::file_browser::FileBrowserService;
use crate::operations::{
    FileMutation, FileOperationRequest, FileOperationResult, FileTransferOperation,
    FileTransferRequest, execute_file_operation,
};
use crate::remote_file::RemoteFileService;
use crate::sftp::{RemoteFilePath, SftpFileEntry, SftpService, SftpTransferControl};
use crate::sftp_transfer_types::{SftpDuplicatePolicy, SftpPathTransferOptions};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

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

// These waits only prevent a broken implementation from hanging the test.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

fn controlled_listing(
    service: SftpService,
    files: &Arc<Mutex<Files>>,
    drive: impl FnOnce(&mpsc::Receiver<StatRequest>) -> anyhow::Result<()>,
) -> anyhow::Result<Vec<SftpFileEntry>> {
    let (started, requests) = mpsc::channel();
    files.lock().unwrap().stat_started = Some(started);
    std::thread::scope(move |scope| {
        let pending_requests = requests;
        let worker = scope.spawn(move || service.list_dir_path(&RemoteFilePath::new("/dir")));
        let driven = drive(&pending_requests);
        // Dropping queued tickets and disconnecting future notifications opens
        // every reply gate before joining, including when the driver fails.
        drop(pending_requests);
        let entries = worker.join().expect("directory listing thread panicked")?;
        driven?;
        Ok(entries)
    })
}

#[test]
fn symlink_targets_resolve_concurrently() -> anyhow::Result<()> {
    let (mut service, files) = service("UTF-8");
    service.config.sftp.compatibility_mode = false;
    {
        let mut files = files.lock().unwrap();
        files
            .directories
            .extend(["/dir", "/dir/target0", "/dir/target1"].map(|path| path.as_bytes().to_vec()));
        files
            .contents
            .insert(b"/dir/file2".to_vec(), b"data".to_vec());
        for index in 0..8 {
            let target = if index % 2 == 0 {
                format!("/dir/target{}", index % 2)
            } else {
                "/dir/file2".to_string()
            };
            files.links.insert(
                format!("/dir/link{index}").into_bytes(),
                target.into_bytes(),
            );
        }
    }
    let entries = controlled_listing(service, &files, |requests| {
        let pending = (0..8)
            .map(|_| requests.recv_timeout(REQUEST_TIMEOUT))
            .collect::<Result<Vec<_>, _>>()?;
        for request in pending {
            request.reply()?;
        }
        Ok(())
    })?;
    assert_eq!(entries.len(), 11);
    for index in 0..8 {
        let entry = entries
            .iter()
            .find(|entry| entry.name == format!("link{index}"))
            .expect("symlink entry missing");
        assert_eq!(
            entry.symlink_target_is_directory,
            index % 2 == 0,
            "link{index} target kind is wrong"
        );
    }
    let max_active = files.lock().unwrap().max_active_stats;
    assert_eq!(max_active, 8);
    Ok(())
}

#[test]
fn symlink_stat_failure_does_not_affect_other_links() -> anyhow::Result<()> {
    let (mut service, files) = service("UTF-8");
    service.config.sftp.compatibility_mode = false;
    {
        let mut files = files.lock().unwrap();
        files
            .directories
            .extend(["/dir", "/dir/target0"].map(|path| path.as_bytes().to_vec()));
        files
            .contents
            .insert(b"/dir/file".to_vec(), b"data".to_vec());
        for index in 0..4 {
            files.links.insert(
                format!("/dir/link{index}").into_bytes(),
                b"/dir/target0".to_vec(),
            );
        }
        // Only link1's STAT fails: it must degrade to "not a
        // directory" while the other links still resolve.
        files.fail_stat_paths.insert(b"/dir/link1".to_vec());
    }
    let entries = service.list_dir_path(&RemoteFilePath::new("/dir"))?;
    assert_eq!(entries.len(), 6);
    for index in 0..4 {
        let entry = entries
            .iter()
            .find(|entry| entry.name == format!("link{index}"))
            .expect("symlink entry missing");
        assert_eq!(
            entry.symlink_target_is_directory,
            index != 1,
            "link{index} target kind is wrong"
        );
    }
    Ok(())
}

#[test]
fn symlink_stats_are_bounded_with_many_links() -> anyhow::Result<()> {
    let (mut service, files) = service("UTF-8");
    service.config.sftp.compatibility_mode = false;
    {
        let mut files = files.lock().unwrap();
        files
            .directories
            .extend(["/dir", "/dir/target0", "/dir/target1"].map(|path| path.as_bytes().to_vec()));
        files
            .contents
            .insert(b"/dir/file".to_vec(), b"data".to_vec());
        for index in 0..40 {
            let target = if index % 2 == 0 {
                "/dir/target0"
            } else {
                "/dir/target1"
            };
            files.links.insert(
                format!("/dir/link{index}").into_bytes(),
                target.as_bytes().to_vec(),
            );
        }
    }
    let entries = controlled_listing(service, &files, |requests| {
        // Fill the whole window before releasing any reply. Continue driving
        // subsequent requests so the bound is checked across multiple windows.
        let pending = (0..16)
            .map(|_| requests.recv_timeout(REQUEST_TIMEOUT))
            .collect::<Result<Vec<_>, _>>()?;
        for request in pending {
            request.reply()?;
        }
        for _ in 16..40 {
            requests.recv_timeout(REQUEST_TIMEOUT)?.reply()?;
        }
        Ok(())
    })?;
    assert_eq!(entries.len(), 43);
    for index in 0..40 {
        let entry = entries
            .iter()
            .find(|entry| entry.name == format!("link{index}"))
            .expect("symlink entry missing");
        assert!(
            entry.symlink_target_is_directory,
            "link{index} target should be a directory"
        );
    }
    let files = files.lock().unwrap();
    assert_eq!(files.max_active_stats, 16);
    assert_eq!(files.active_stats, 0);
    Ok(())
}

#[test]
fn listing_returns_entries_when_all_symlink_stats_fail() -> anyhow::Result<()> {
    let (mut service, files) = service("UTF-8");
    service.config.sftp.compatibility_mode = false;
    {
        let mut files = files.lock().unwrap();
        files
            .directories
            .extend(["/dir", "/dir/target0"].map(|path| path.as_bytes().to_vec()));
        files
            .contents
            .insert(b"/dir/file".to_vec(), b"data".to_vec());
        for index in 0..4 {
            files.links.insert(
                format!("/dir/link{index}").into_bytes(),
                b"/dir/target0".to_vec(),
            );
            files
                .fail_stat_paths
                .insert(format!("/dir/link{index}").into_bytes());
        }
    }
    let entries = service.list_dir_path(&RemoteFilePath::new("/dir"))?;
    assert_eq!(entries.len(), 6);
    for index in 0..4 {
        let entry = entries
            .iter()
            .find(|entry| entry.name == format!("link{index}"))
            .expect("symlink entry missing");
        assert!(
            !entry.symlink_target_is_directory,
            "link{index} must degrade to not-a-directory when its STAT fails"
        );
    }
    // The plain file and the target directory are unaffected.
    assert!(
        entries
            .iter()
            .any(|entry| entry.name == "file" && !entry.symlink_target_is_directory)
    );
    assert!(
        entries
            .iter()
            .any(|entry| entry.name == "target0" && entry.is_directory())
    );
    Ok(())
}

#[test]
fn compatibility_mode_keeps_directory_links_on_servers_rejecting_parallel_stats()
-> anyhow::Result<()> {
    let (service, files) = service("UTF-8");
    assert!(service.config.sftp.compatibility_mode);
    {
        let mut files = files.lock().unwrap();
        files
            .directories
            .extend(["/dir", "/dir/target"].map(|path| path.as_bytes().to_vec()));
        for index in 0..8 {
            files.links.insert(
                format!("/dir/link{index}").into_bytes(),
                b"/dir/target".to_vec(),
            );
        }
        files.reject_parallel_stats = true;
    }
    let entries = controlled_listing(service, &files, |requests| {
        for _ in 0..8 {
            requests.recv_timeout(REQUEST_TIMEOUT)?.reply()?;
        }
        Ok(())
    })?;
    assert_eq!(entries.len(), 9);
    assert!(entries.iter().all(SftpFileEntry::is_directory));
    assert_eq!(files.lock().unwrap().max_active_stats, 1);
    Ok(())
}

#[test]
fn reversed_stat_replies_preserve_raw_paths_target_kinds_and_directory_order() -> anyhow::Result<()>
{
    let (mut service, files) = service("UTF-8");
    service.config.sftp.compatibility_mode = false;
    let directory_link = b"/dir/z-dir-\x80".to_vec();
    let file_link = b"/dir/a-file-\x81".to_vec();
    let failed_link = b"/dir/m-fail-\x82".to_vec();
    {
        let mut files = files.lock().unwrap();
        files
            .directories
            .extend(["/dir", "/dir/directory"].map(|path| path.as_bytes().to_vec()));
        files.contents.insert(b"/dir/file".to_vec(), Vec::new());
        files.links.extend([
            (directory_link.clone(), b"/dir/directory".to_vec()),
            (file_link.clone(), b"/dir/file".to_vec()),
            (failed_link.clone(), b"/dir/directory".to_vec()),
        ]);
        files.fail_stat_paths.insert(failed_link.clone());
    }
    let entries = controlled_listing(service, &files, |requests| {
        let pending = (0..3)
            .map(|_| requests.recv_timeout(REQUEST_TIMEOUT))
            .collect::<Result<Vec<_>, _>>()?;
        let mut paths = pending
            .iter()
            .map(|request| request.path.clone())
            .collect::<Vec<_>>();
        paths.sort();
        let mut expected = vec![
            directory_link.clone(),
            file_link.clone(),
            failed_link.clone(),
        ];
        expected.sort();
        assert_eq!(paths, expected);
        // Each ticket waits until its response is written before the next
        // ticket opens, forcing wire replies into reverse request order.
        for request in pending.into_iter().rev() {
            request.reply()?;
        }
        Ok(())
    })?;
    for (path, is_directory) in [
        (directory_link, true),
        (file_link, false),
        (failed_link, false),
    ] {
        let token = URL_SAFE_NO_PAD.encode(path);
        let entry = entries
            .iter()
            .find(|entry| entry.raw_path_token.as_deref() == Some(token.as_str()))
            .expect("raw symlink path missing");
        assert_eq!(entry.symlink_target_is_directory, is_directory);
    }
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>(),
        ["directory", "z-dir-�", "a-file-�", "file", "m-fail-�"]
    );
    Ok(())
}
