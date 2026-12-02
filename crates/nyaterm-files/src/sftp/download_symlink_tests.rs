use super::filename_tests::service;
use super::{RemoteFilePath, SftpFileEntry, SftpFileType, SftpTransferControl};
use crate::sftp_transfer_types::{SftpPathTransferOptions, SftpTransferOptions};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

fn entry(path: &str, file_type: SftpFileType) -> SftpFileEntry {
    SftpFileEntry {
        mtp_object: None,
        name: path.rsplit('/').next().unwrap().into(),
        path: path.into(),
        file_type,
        size: Some(999),
        permissions: None,
        owner: String::new(),
        group: String::new(),
        modified_at: Some(1),
        raw_path_token: None,
        symlink_target_is_directory: false,
    }
}

#[test]
fn file_links_download_referent_bytes_and_metadata_under_the_selected_name() -> anyhow::Result<()> {
    for link_target in [b"/archive/cert".as_slice(), b"../archive/cert", b"../chain"] {
        let (remote, files) = service("UTF-8");
        {
            let mut files = files.lock().unwrap();
            files
                .contents
                .insert(b"/archive/cert".to_vec(), b"test certificate".to_vec());
            files
                .links
                .insert(b"/live/cert.pem".to_vec(), link_target.to_vec());
            files
                .links
                .insert(b"/chain".to_vec(), b"archive/cert".to_vec());
            files.modified = Some(1234567890);
        }
        for direct in [false, true] {
            let root = tempfile::tempdir()?;
            let target = root.path().join("cert.pem");
            let progress = Arc::new(Mutex::new(Vec::new()));
            let observed = progress.clone();
            let report = move |p| observed.lock().unwrap().push(p);
            if direct {
                remote.download_file_with_progress_and_control_options(
                    "/live/cert.pem",
                    &target,
                    SftpTransferControl::new(),
                    SftpTransferOptions::default().with_preserve_timestamps(true),
                    report,
                )?;
            } else {
                remote.download_path_with_progress_and_path_options(
                    "/live/cert.pem",
                    &target,
                    SftpTransferControl::new(),
                    SftpPathTransferOptions::default().with_transfer_options(
                        SftpTransferOptions::default().with_preserve_timestamps(true),
                    ),
                    report,
                )?;
            }
            assert_eq!(std::fs::read(&target)?, b"test certificate");
            assert!(std::fs::symlink_metadata(&target)?.is_file());
            assert_eq!(
                std::fs::metadata(&target)?.modified()?,
                UNIX_EPOCH + Duration::from_secs(1234567890)
            );
            let progress = progress.lock().unwrap();
            assert_eq!(progress.last().unwrap().total_bytes, Some(16));
            assert_eq!(progress.last().unwrap().bytes_transferred, 16);
        }
    }
    Ok(())
}

#[test]
fn directory_download_and_drag_include_file_links_but_never_recurse_directory_links()
-> anyhow::Result<()> {
    let (remote, files) = service("UTF-8");
    {
        let mut files = files.lock().unwrap();
        files.directories.insert(b"/live".to_vec());
        files
            .contents
            .insert(b"/live/ordinary".to_vec(), b"plain".to_vec());
        files
            .contents
            .insert(b"/archive/cert".to_vec(), b"certificate".to_vec());
        files
            .links
            .insert(b"/live/cert.pem".to_vec(), b"../archive/cert".to_vec());
        files
            .links
            .insert(b"/live/loop".to_vec(), b"/live".to_vec());
        files.modified = Some(42);
    }
    let root = tempfile::tempdir()?;
    let target = root.path().join("live");
    let progress = Arc::new(Mutex::new(Vec::new()));
    let observed = progress.clone();
    remote.download_path_with_progress_and_path_options(
        "/live",
        &target,
        SftpTransferControl::new(),
        SftpPathTransferOptions::default(),
        move |p| observed.lock().unwrap().push(p),
    )?;
    assert_eq!(std::fs::read(target.join("cert.pem"))?, b"certificate");
    assert_eq!(std::fs::read(target.join("ordinary"))?, b"plain");
    assert!(!target.join("loop").exists());
    let progress = progress.lock().unwrap();
    let last = progress.last().unwrap();
    assert_eq!(last.total_bytes, Some(16));
    assert_eq!(last.item_count_total, Some(2));
    assert_eq!(last.item_count_completed, Some(2));
    files.lock().unwrap().reads.clear();
    let entries = remote.enumerate_drag(
        vec![entry("/live", SftpFileType::Directory)],
        &SftpTransferControl::new(),
    )?;
    assert_eq!(entries.len(), 3);
    let cert = entries
        .iter()
        .find(|entry| entry.relative_path.ends_with("cert.pem"))
        .unwrap();
    assert_eq!(cert.file.size, Some(11));
    assert_eq!(
        cert.file.modified_at,
        Some(UNIX_EPOCH + Duration::from_secs(42))
    );
    assert!(!cert.is_directory);
    assert!(files.lock().unwrap().reads.is_empty());
    let entries = remote.enumerate_drag(
        vec![entry("/live/cert.pem", SftpFileType::Symlink)],
        &SftpTransferControl::new(),
    )?;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].file.size, Some(11));
    Ok(())
}

#[test]
fn invalid_link_targets_fail_without_overwriting_existing_files() -> anyhow::Result<()> {
    for case in ["missing", "cycle", "directory", "fifo", "opened_directory"] {
        let (remote, files) = service("UTF-8");
        {
            let mut files = files.lock().unwrap();
            files.links.insert(b"/cert".to_vec(), b"/target".to_vec());
            match case {
                "missing" => {}
                "cycle" => {
                    files.links.insert(b"/target".to_vec(), b"/cert".to_vec());
                }
                "directory" => {
                    files.directories.insert(b"/target".to_vec());
                }
                _ => {
                    files
                        .contents
                        .insert(b"/target".to_vec(), b"test certificate".to_vec());
                    if case == "fifo" {
                        let mut attrs = russh_sftp::protocol::FileAttributes::empty();
                        attrs.permissions = Some(0o010600);
                        files.attributes.insert(b"/target".to_vec(), attrs);
                    } else {
                        files.fstat_permissions = Some(0o040700);
                    }
                }
            }
        }
        let root = tempfile::tempdir()?;
        let target = root.path().join("cert");
        std::fs::write(&target, b"existing")?;
        assert!(remote.download_file("/cert", &target).is_err(), "{case}");
        assert_eq!(std::fs::read(&target)?, b"existing", "{case}");
        assert_eq!(std::fs::read_dir(root.path())?.count(), 1);
        assert!(files.lock().unwrap().reads.is_empty());
    }
    Ok(())
}

#[test]
fn failed_link_in_directory_is_reported_instead_of_silently_omitted() -> anyhow::Result<()> {
    let (remote, files) = service("UTF-8");
    {
        let mut files = files.lock().unwrap();
        files.directories.insert(b"/live".to_vec());
        files
            .links
            .insert(b"/live/cert".to_vec(), b"/missing".to_vec());
    }
    let root = tempfile::tempdir()?;
    assert!(
        remote
            .download_path_with_progress_and_path_options(
                "/live",
                root.path().join("live"),
                SftpTransferControl::new(),
                SftpPathTransferOptions::default(),
                |_| {},
            )
            .is_err()
    );
    assert!(
        remote
            .enumerate_drag(
                vec![entry("/live", SftpFileType::Directory)],
                &SftpTransferControl::new()
            )
            .is_err()
    );
    Ok(())
}

#[test]
fn link_retries_restart_without_publishing_a_partial_file() -> anyhow::Result<()> {
    let (remote, files) = service("UTF-8");
    let content = vec![7; 3 * 63 * 1024];
    {
        let mut files = files.lock().unwrap();
        files.contents.insert(b"/target".to_vec(), content.clone());
        files.links.insert(b"/cert".to_vec(), b"/target".to_vec());
        files.fail_read_once_at = Some(63 * 1024);
    }
    let root = tempfile::tempdir()?;
    let target = root.path().join("cert");
    std::fs::write(&target, b"existing")?;
    remote.download_file_with_progress_and_control_options(
        "/cert",
        &target,
        SftpTransferControl::new(),
        SftpTransferOptions::default()
            .with_resume_broken_transfer(true)
            .with_max_retries(1),
        |_| {},
    )?;
    assert_eq!(std::fs::read(&target)?, content);
    assert_eq!(
        files
            .lock()
            .unwrap()
            .reads
            .iter()
            .filter(|(offset, _)| *offset == 0)
            .count(),
        2
    );
    Ok(())
}

#[test]
fn promised_link_download_refetches_after_same_metadata_target_rotation() -> anyhow::Result<()> {
    let (remote, files) = service("UTF-8");
    {
        let mut files = files.lock().unwrap();
        files.contents.insert(b"/old".to_vec(), b"old!".to_vec());
        files.contents.insert(b"/new".to_vec(), b"new!".to_vec());
        files.links.insert(b"/cert".to_vec(), b"/old".to_vec());
        files.modified = Some(42);
    }
    let root = tempfile::tempdir()?;
    let target = root.path().join("cert");
    let options = SftpPathTransferOptions::for_promised_download(
        SftpTransferOptions::default(),
        SftpFileType::Symlink,
    );
    for (referent, expected) in [(b"/old", b"old!"), (b"/new", b"new!")] {
        files
            .lock()
            .unwrap()
            .links
            .insert(b"/cert".to_vec(), referent.to_vec());
        remote.download_path_with_progress_and_path_options(
            "/cert",
            &target,
            SftpTransferControl::new(),
            options.with_transfer_options(options.transfer_options().clone()),
            |_| {},
        )?;
        assert_eq!(std::fs::read(&target)?, expected);
    }
    // Promises still validate the original type, not the dereferenced type.
    files.lock().unwrap().links.remove(b"/cert".as_slice());
    files
        .lock()
        .unwrap()
        .contents
        .insert(b"/cert".to_vec(), b"bad!".to_vec());
    assert!(
        remote
            .download_path_with_progress_and_path_options(
                "/cert",
                &target,
                SftpTransferControl::new(),
                options,
                |_| {},
            )
            .is_err()
    );
    assert_eq!(std::fs::read(&target)?, b"new!");
    Ok(())
}

#[test]
fn raw_link_paths_are_not_reencoded_from_display_names() -> anyhow::Result<()> {
    let (remote, files) = service("UTF-8");
    {
        let mut files = files.lock().unwrap();
        files
            .links
            .insert(b"/raw-\xff".to_vec(), b"/target-\xfe".to_vec());
        files
            .contents
            .insert(b"/target-\xfe".to_vec(), b"certificate".to_vec());
    }
    let root = tempfile::tempdir()?;
    let target = root.path().join("cert");
    remote.download_remote_path_with_progress_and_path_options(
        &RemoteFilePath::from_raw("/display-only", b"/raw-\xff"),
        &target,
        SftpTransferControl::new(),
        SftpPathTransferOptions::default(),
        |_| {},
    )?;
    assert_eq!(std::fs::read(target)?, b"certificate");
    Ok(())
}

#[cfg(unix)]
#[test]
fn remote_link_support_does_not_allow_local_destination_links() -> anyhow::Result<()> {
    let (remote, files) = service("UTF-8");
    {
        let mut files = files.lock().unwrap();
        files.links.insert(b"/cert".to_vec(), b"/target".to_vec());
        files
            .contents
            .insert(b"/target".to_vec(), b"certificate".to_vec());
    }
    let root = tempfile::tempdir()?;
    let outside = root.path().join("outside");
    std::fs::write(&outside, b"existing")?;
    let target = root.path().join("cert");
    std::os::unix::fs::symlink(&outside, &target)?;
    assert!(remote.download_file("/cert", &target).is_err());
    assert_eq!(std::fs::read(outside)?, b"existing");
    Ok(())
}

#[test]
fn cancelling_link_download_keeps_existing_target_even_with_resume_enabled() -> anyhow::Result<()> {
    let (remote, files) = service("UTF-8");
    {
        let mut files = files.lock().unwrap();
        files.links.insert(b"/cert".to_vec(), b"/target".to_vec());
        files
            .contents
            .insert(b"/target".to_vec(), vec![1; 3 * 63 * 1024]);
    }
    let root = tempfile::tempdir()?;
    let target = root.path().join("cert");
    std::fs::write(&target, b"existing")?;
    let control = SftpTransferControl::new();
    let cancel = control.clone();
    assert!(
        remote
            .download_file_with_progress_and_control_options(
                "/cert",
                &target,
                control,
                SftpTransferOptions::default().with_resume_broken_transfer(true),
                move |p| {
                    if p.bytes_transferred > 0 {
                        cancel.cancel();
                    }
                },
            )
            .is_err()
    );
    assert_eq!(std::fs::read(&target)?, b"existing");
    assert_eq!(std::fs::read_dir(root.path())?.count(), 1);
    Ok(())
}

#[test]
fn link_target_metadata_requests_are_cancellable() -> anyhow::Result<()> {
    let (remote, files) = service("UTF-8");
    let (started, delayed) = std::sync::mpsc::channel();
    {
        let mut files = files.lock().unwrap();
        files.links.insert(b"/cert".to_vec(), b"/target".to_vec());
        files
            .contents
            .insert(b"/target".to_vec(), b"certificate".to_vec());
        files.request_delay.insert(17, Duration::from_secs(60));
        files.request_delay_started = Some(started);
    }
    let root = tempfile::tempdir()?;
    let target = root.path().join("cert");
    let worker_target = target.clone();
    let control = SftpTransferControl::new();
    let cancel = control.clone();
    let worker = std::thread::spawn(move || {
        remote.download_file_with_progress_and_control_options(
            "/cert",
            worker_target,
            control,
            SftpTransferOptions::default(),
            |_| {},
        )
    });
    assert_eq!(delayed.recv_timeout(Duration::from_secs(5))?, 17);
    let started = std::time::Instant::now();
    cancel.cancel();
    assert!(worker.join().unwrap().is_err());
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(!target.exists());
    assert!(files.lock().unwrap().reads.is_empty());
    Ok(())
}

#[test]
fn paused_link_download_resumes_without_fetching_content_while_paused() -> anyhow::Result<()> {
    let (remote, files) = service("UTF-8");
    {
        let mut files = files.lock().unwrap();
        files.links.insert(b"/cert".to_vec(), b"/target".to_vec());
        files
            .contents
            .insert(b"/target".to_vec(), b"certificate".to_vec());
    }
    let root = tempfile::tempdir()?;
    let target = root.path().join("cert");
    let worker_target = target.clone();
    let control = SftpTransferControl::new();
    control.pause();
    let resume = control.clone();
    let (sender, receiver) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let result = remote.download_file_with_progress_and_control_options(
            "/cert",
            worker_target,
            control,
            SftpTransferOptions::default(),
            |_| {},
        );
        sender.send(result).unwrap();
    });
    assert!(receiver.recv_timeout(Duration::from_millis(50)).is_err());
    assert!(files.lock().unwrap().reads.is_empty());
    resume.resume();
    receiver.recv_timeout(Duration::from_secs(5))??;
    worker.join().unwrap();
    assert_eq!(std::fs::read(target)?, b"certificate");
    Ok(())
}

#[test]
fn directory_file_links_must_pass_local_name_validation() -> anyhow::Result<()> {
    let (remote, files) = service("UTF-8");
    {
        let mut files = files.lock().unwrap();
        files.directories.insert(b"/live".to_vec());
        files
            .links
            .insert(b"/live/bad\\link".to_vec(), b"/target".to_vec());
        files
            .contents
            .insert(b"/target".to_vec(), b"certificate".to_vec());
    }
    let root = tempfile::tempdir()?;
    assert!(
        remote
            .download_path_with_progress_and_path_options(
                "/live",
                root.path().join("live"),
                SftpTransferControl::new(),
                SftpPathTransferOptions::default(),
                |_| {},
            )
            .is_err()
    );
    assert!(
        remote
            .enumerate_drag(
                vec![entry("/live", SftpFileType::Directory)],
                &SftpTransferControl::new()
            )
            .is_err()
    );
    assert!(files.lock().unwrap().reads.is_empty());
    Ok(())
}
