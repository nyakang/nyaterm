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
    assert!(
        service
            .upload_file_with_overwrite_policy(
                &source,
                "/raced",
                SftpTransferControl::new(),
                SftpTransferOptions::default().with_max_retries(3),
                false,
                |_| {}
            )
            .is_err()
    );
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
