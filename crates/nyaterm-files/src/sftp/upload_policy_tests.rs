use super::filename_tests::service;
use super::{SftpTransferControl, SftpUploadDestinationExists};
use crate::sftp_transfer_types::SftpTransferOptions;

#[test]
fn binary_upload_streams_more_than_mcp_text_limit_and_explicitly_controls_overwrite()
-> anyhow::Result<()> {
    let (service, files) = service("UTF-8");
    let directory = tempfile::tempdir()?;
    let source = directory.path().join("binary upload.jar");
    let bytes = (0..(2 * 1024 * 1024 + 13))
        .map(|i| (i % 256) as u8)
        .collect::<Vec<_>>();
    std::fs::write(&source, &bytes)?;
    let result = service.upload_file_with_overwrite_policy(
        &source,
        "/binary.jar",
        SftpTransferControl::new(),
        SftpTransferOptions::default(),
        false,
        |_| {},
    )?;
    assert_eq!(result.bytes, bytes.len() as u64);
    assert_eq!(
        files.lock().unwrap().contents[b"/binary.jar".as_slice()],
        bytes
    );
    std::fs::write(&source, b"replacement")?;
    let error = service
        .upload_file_with_overwrite_policy(
            &source,
            "/binary.jar",
            SftpTransferControl::new(),
            SftpTransferOptions::default().with_max_retries(1),
            false,
            |_| {},
        )
        .unwrap_err();
    assert!(error.is::<SftpUploadDestinationExists>());
    assert_eq!(
        files.lock().unwrap().contents[b"/binary.jar".as_slice()],
        bytes
    );
    service.upload_file_with_overwrite_policy(
        &source,
        "/binary.jar",
        SftpTransferControl::new(),
        SftpTransferOptions::default(),
        true,
        |_| {},
    )?;
    assert_eq!(
        files.lock().unwrap().contents[b"/binary.jar".as_slice()],
        b"replacement"
    );
    Ok(())
}

#[test]
fn destination_appearing_at_exclusive_open_is_never_overwritten_or_retried_as_owned()
-> anyhow::Result<()> {
    let (service, files) = service("UTF-8");
    let directory = tempfile::tempdir()?;
    let source = directory.path().join("source");
    std::fs::write(&source, b"new")?;
    files.lock().unwrap().replace_on_open = Some(b"other writer".to_vec());
    let error = service
        .upload_file_with_overwrite_policy(
            &source,
            "/raced",
            SftpTransferControl::new(),
            SftpTransferOptions::default().with_max_retries(3),
            false,
            |_| {},
        )
        .unwrap_err();
    assert!(error.is::<SftpUploadDestinationExists>());
    let peer = files.lock().unwrap();
    assert_eq!(peer.contents[b"/raced".as_slice()], b"other writer");
    assert_eq!(peer.open_flags.len(), 1);
    assert!(peer.open_flags[0].1 & 32 != 0);
    assert!(peer.writes.is_empty());
    Ok(())
}

#[test]
fn cancelled_upload_and_directory_source_do_not_create_remote_files() -> anyhow::Result<()> {
    let (service, files) = service("UTF-8");
    let directory = tempfile::tempdir()?;
    let source = directory.path().join("source");
    std::fs::write(&source, b"contents")?;
    let control = SftpTransferControl::new();
    control.cancel();
    assert!(
        service
            .upload_file_with_overwrite_policy(
                &source,
                "/cancelled",
                control,
                SftpTransferOptions::default(),
                false,
                |_| {}
            )
            .is_err()
    );
    assert!(
        service
            .upload_file_with_overwrite_policy(
                directory.path(),
                "/directory",
                SftpTransferControl::new(),
                SftpTransferOptions::default(),
                false,
                |_| {}
            )
            .is_err()
    );
    assert!(files.lock().unwrap().open_flags.is_empty());
    Ok(())
}

#[test]
fn exclusive_upload_retries_only_its_confirmed_partial_file_and_honors_midstream_cancel()
-> anyhow::Result<()> {
    for cancel in [false, true] {
        let (service, files) = service("UTF-8");
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("source");
        let bytes = vec![0xa5; 256 * 1024];
        std::fs::write(&source, &bytes)?;
        files.lock().unwrap().fail_write_once_at = (!cancel).then_some(32768);
        let control = SftpTransferControl::new();
        let cancel_progress = control.clone();
        let result = service.upload_file_with_overwrite_policy(
            &source,
            "/partial",
            control,
            SftpTransferOptions::default().with_max_retries(1),
            false,
            move |event| {
                if cancel && event.bytes_transferred > 0 {
                    cancel_progress.cancel();
                }
            },
        );
        let peer = files.lock().unwrap();
        if cancel {
            assert!(result.is_err());
            assert!(peer.contents[b"/partial".as_slice()].len() < bytes.len());
        } else {
            assert_eq!(result?.bytes, bytes.len() as u64);
            assert_eq!(peer.contents[b"/partial".as_slice()], bytes);
            assert_eq!(peer.open_flags.len(), 2);
            assert_ne!(peer.open_flags[0].1 & 32, 0);
            assert_eq!(peer.open_flags[1].1 & (8 | 16 | 32), 0);
        }
    }
    Ok(())
}

#[test]
fn opened_source_survives_path_replacement_before_upload_and_during_retry() -> anyhow::Result<()> {
    use super::upload_source::SftpUploadSource;
    for retry in [false, true] {
        let (service, files) = service("UTF-8");
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("source");
        let original = vec![0xa5; 256 * 1024];
        std::fs::write(&path, &original)?;
        let source = SftpUploadSource::open(&path)?;
        assert_eq!(source.size(), original.len() as u64);
        let moved = directory.path().join("original");
        let replace = move || {
            std::fs::rename(&path, &moved).unwrap();
            std::fs::write(&path, vec![0x5a; 256 * 1024]).unwrap();
        };
        let mut replace = Some(replace);
        if retry {
            files.lock().unwrap().fail_write_once_at = Some(32768);
        } else {
            replace.take().unwrap()();
        }
        let result = service.upload_source_with_overwrite_policy(
            source,
            "/pinned",
            SftpTransferControl::new(),
            SftpTransferOptions::default().with_max_retries(1),
            false,
            move |event| {
                if event.bytes_transferred > 0
                    && let Some(replace) = replace.take()
                {
                    replace();
                }
            },
        )?;
        let peer = files.lock().unwrap();
        assert_eq!(result.bytes, original.len() as u64);
        assert_eq!(peer.contents[b"/pinned".as_slice()], original);
        assert_eq!(peer.open_flags.len(), if retry { 2 } else { 1 });
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn opened_source_does_not_follow_a_substituted_symlink() -> anyhow::Result<()> {
    use super::upload_source::SftpUploadSource;
    let (service, files) = service("UTF-8");
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("approved");
    let replacement = directory.path().join("other");
    std::fs::write(&path, b"approved")?;
    std::fs::write(&replacement, b"secret!!")?;
    let source = SftpUploadSource::open(&path)?;
    std::fs::remove_file(&path)?;
    std::os::unix::fs::symlink(&replacement, &path)?;
    service.upload_source_with_overwrite_policy(
        source,
        "/pinned",
        SftpTransferControl::new(),
        SftpTransferOptions::default(),
        false,
        |_| {},
    )?;
    assert_eq!(
        files.lock().unwrap().contents[b"/pinned".as_slice()],
        b"approved"
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn legacy_path_upload_still_accepts_source_symlinks() -> anyhow::Result<()> {
    let (service, files) = service("UTF-8");
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("source");
    let link = directory.path().join("link");
    std::fs::write(&path, b"contents")?;
    std::os::unix::fs::symlink(&path, &link)?;
    service.upload_file_with_progress_and_control_options(
        link,
        "/legacy",
        SftpTransferControl::new(),
        SftpTransferOptions::default(),
        |_| {},
    )?;
    assert_eq!(
        files.lock().unwrap().contents[b"/legacy".as_slice()],
        b"contents"
    );
    Ok(())
}

#[test]
fn create_failure_requires_confirmed_existence_and_preserves_other_errors() -> anyhow::Result<()> {
    // generic failure + absence; permission failure + occupied target;
    // generic failure + failed existence probe; lost OPEN reply + occupied target.
    for (open_error, occupied, probe_error, disconnect) in [
        (Some(4), false, None, false),
        (Some(3), true, None, false),
        (Some(4), true, Some(3), false),
        (None, true, None, true),
    ] {
        let (service, files) = service("UTF-8");
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("source");
        std::fs::write(&source, b"new")?;
        {
            let mut peer = files.lock().unwrap();
            peer.open_error = open_error;
            peer.replace_on_open = occupied.then(|| b"other writer".to_vec());
            peer.stat_error_after_open = probe_error;
            peer.disconnect_on_request = disconnect.then_some(3);
        }
        let error = service
            .upload_file_with_overwrite_policy(
                source,
                "/target",
                SftpTransferControl::new(),
                SftpTransferOptions::default().with_max_retries(3),
                false,
                |_| {},
            )
            .unwrap_err();
        assert!(!error.is::<SftpUploadDestinationExists>());
        let peer = files.lock().unwrap();
        assert_eq!(
            peer.open_flags.len(),
            if occupied || probe_error.is_some() || disconnect {
                1
            } else {
                4
            },
        );
        assert!(peer.writes.is_empty());
        if occupied {
            assert_eq!(peer.contents[b"/target".as_slice()], b"other writer");
        }
    }
    Ok(())
}

#[test]
fn existing_dangling_symlinks_are_destination_conflicts_without_opening() -> anyhow::Result<()> {
    let (service, files) = service("UTF-8");
    let directory = tempfile::tempdir()?;
    let source = directory.path().join("source");
    std::fs::write(&source, b"new")?;
    files
        .lock()
        .unwrap()
        .links
        .insert(b"/target".to_vec(), b"/missing".to_vec());
    let error = service
        .upload_file_with_overwrite_policy(
            source,
            "/target",
            SftpTransferControl::new(),
            SftpTransferOptions::default().with_max_retries(3),
            false,
            |_| {},
        )
        .unwrap_err();
    assert!(error.is::<SftpUploadDestinationExists>());
    let peer = files.lock().unwrap();
    assert!(peer.open_flags.is_empty());
    assert!(peer.contents.is_empty());
    assert_eq!(peer.links[b"/target".as_slice()], b"/missing");
    Ok(())
}

#[test]
fn an_unacknowledged_create_is_not_reclassified_as_a_destination_conflict() -> anyhow::Result<()> {
    let (service, files) = service("UTF-8");
    service
        .compatibility
        .as_ref()
        .unwrap()
        .cache
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .sftp
        .set_timeout(1);
    {
        let mut peer = files.lock().unwrap();
        peer.replace_on_open = Some(b"other writer".to_vec());
        peer.request_delay
            .insert(3, std::time::Duration::from_secs(2));
    }
    let directory = tempfile::tempdir()?;
    let source = directory.path().join("source");
    std::fs::write(&source, b"new")?;
    let error = service
        .upload_file_with_overwrite_policy(
            source,
            "/target",
            SftpTransferControl::new(),
            SftpTransferOptions::default().with_max_retries(3),
            false,
            |_| {},
        )
        .unwrap_err();
    assert!(!error.is::<SftpUploadDestinationExists>());
    let peer = files.lock().unwrap();
    assert_eq!(peer.open_flags.len(), 1);
    assert!(peer.writes.is_empty());
    assert_eq!(peer.contents[b"/target".as_slice()], b"other writer");
    // An uncertain OPEN is not followed by a probe that could bless its effects.
    let open = peer
        .request_kinds
        .iter()
        .position(|kind| *kind == 3)
        .unwrap();
    assert!(!peer.request_kinds[open + 1..].contains(&7));
    Ok(())
}

#[test]
fn clipboard_upload_renames_conflicts_and_refuses_directories_and_cancellation()
-> anyhow::Result<()> {
    let (sftp, files) = service("UTF-8");
    let service = crate::remote_file::RemoteFileService::with_test_sftp(sftp);
    let root = tempfile::tempdir()?;
    let path = root.path().join("file.png");
    std::fs::write(&path, b"first")?;
    let upload = |path, control| {
        service.upload_sftp_file_renaming_duplicates(
            path,
            "/file.png",
            control,
            SftpTransferOptions::default(),
            |_| {},
        )
    };
    let first = upload(path.clone(), SftpTransferControl::new())?;
    assert_eq!(first.remote_path, "/file.png");
    std::fs::write(&path, b"second")?;
    let second = upload(path.clone(), SftpTransferControl::new())?;
    assert_ne!(second.remote_path, first.remote_path);
    assert!(second.remote_path.ends_with(".png"));
    assert!(upload(root.path().to_owned(), SftpTransferControl::new()).is_err());
    let cancelled = SftpTransferControl::new();
    cancelled.cancel();
    assert!(upload(path, cancelled).is_err());
    let files = files.lock().unwrap();
    assert_eq!(files.contents[first.remote_path.as_bytes()], b"first");
    assert_eq!(files.contents[second.remote_path.as_bytes()], b"second");
    Ok(())
}
