use super::SftpTransferControl;
use super::download_destination::{DownloadDestinationError, SftpDownloadDestination};
use super::filename_tests::service;
use crate::sftp_transfer_types::SftpTransferOptions;

const CHUNK: usize = 63 * 1024;

#[test]
fn explicit_download_publishes_complete_binary_files_and_preserves_existing_until_commit()
-> anyhow::Result<()> {
    for size in [0, 17, CHUNK * 32] {
        for overwrite in [false, true] {
            let (remote, peer) = service("UTF-8");
            let content: Vec<u8> = (0..size).map(|n| (n % 256) as u8).collect();
            peer.lock()
                .unwrap()
                .contents
                .insert("/文件.bin".as_bytes().to_vec(), content.clone());
            let root = tempfile::tempdir()?;
            let path = root.path().join("下载.bin");
            if overwrite {
                std::fs::write(&path, b"original")?;
            }
            let destination = SftpDownloadDestination::prepare(&path, overwrite)?;
            let observed = path.clone();
            let summary = crate::remote_file::RemoteFileService::with_test_sftp(remote)
                .download_sftp_to_destination(
                    "/文件.bin",
                    destination,
                    SftpTransferControl::new(),
                    SftpTransferOptions::default(),
                    move |_| {
                        if overwrite {
                            assert_eq!(std::fs::read(&observed).unwrap(), b"original");
                        } else {
                            assert!(!observed.exists());
                        }
                    },
                )?;
            assert_eq!(summary.bytes, size as u64);
            assert_eq!(std::fs::read(&path)?, content);
            assert_eq!(std::fs::read_dir(root.path())?.count(), 1);
        }
    }
    Ok(())
}

#[test]
fn explicit_download_failure_and_cancellation_never_publish_partials_even_when_resume_is_enabled()
-> anyhow::Result<()> {
    for overwrite in [false, true] {
        for failure in ["cancel", "read", "close_cancel", "disconnect", "shrink"] {
            let (remote, peer) = service("UTF-8");
            {
                let mut files = peer.lock().unwrap();
                files.contents.insert(b"/file".to_vec(), vec![7; CHUNK * 3]);
                if failure == "read" {
                    files.fail_read_once_at = Some(CHUNK as u64);
                }
                if failure == "disconnect" {
                    files.disconnect_on_request = Some(4); // SSH_FXP_CLOSE
                }
            }
            let root = tempfile::tempdir()?;
            let path = root.path().join("file");
            if overwrite {
                std::fs::write(&path, b"original")?;
            }
            let destination = SftpDownloadDestination::prepare(&path, overwrite)?;
            let control = SftpTransferControl::new();
            let cancel = control.clone();
            let changed = peer.clone();
            let result = remote.download_to_destination(
                "/file",
                destination,
                control,
                SftpTransferOptions::default().with_resume_broken_transfer(true),
                move |progress| {
                    if failure == "cancel" && progress.bytes_transferred >= CHUNK as u64 {
                        cancel.cancel();
                    }
                    if failure == "shrink" && progress.bytes_transferred == 0 {
                        changed
                            .lock()
                            .unwrap()
                            .contents
                            .insert(b"/file".to_vec(), Vec::new());
                    }
                    // Cancellation after the last byte still precedes publication.
                    if failure == "close_cancel" && progress.bytes_transferred == (CHUNK * 3) as u64
                    {
                        cancel.cancel();
                    }
                },
            );
            assert!(result.is_err(), "{failure}");
            if overwrite {
                assert_eq!(std::fs::read(&path)?, b"original");
            } else {
                assert!(!path.exists());
            }
            assert_eq!(
                std::fs::read_dir(root.path())?.count(),
                usize::from(overwrite)
            );
        }
    }
    Ok(())
}

#[test]
fn explicit_download_retry_restarts_at_zero_without_publishing_the_failed_attempt()
-> anyhow::Result<()> {
    let (remote, peer) = service("UTF-8");
    let content = vec![3; CHUNK * 3];
    {
        let mut files = peer.lock().unwrap();
        files.contents.insert(b"/file".to_vec(), content.clone());
        files.fail_read_once_at = Some(CHUNK as u64);
    }
    let root = tempfile::tempdir()?;
    let path = root.path().join("file");
    std::fs::write(&path, b"original")?;
    let destination = SftpDownloadDestination::prepare(&path, true)?;
    let observed = path.clone();
    remote.download_to_destination(
        "/file",
        destination,
        SftpTransferControl::new(),
        SftpTransferOptions::default()
            .with_resume_broken_transfer(true)
            .with_max_retries(1),
        move |_| assert_eq!(std::fs::read(&observed).unwrap(), b"original"),
    )?;
    assert_eq!(std::fs::read(&path)?, content);
    assert_eq!(
        peer.lock()
            .unwrap()
            .reads
            .iter()
            .filter(|(offset, _)| *offset == 0)
            .count(),
        2
    );
    assert_eq!(std::fs::read_dir(root.path())?.count(), 1);
    Ok(())
}

#[test]
fn explicit_download_refuses_concurrent_creation_replacement_and_edit_without_adopting_on_retry()
-> anyhow::Result<()> {
    for change in ["create", "replace", "edit", "parent"] {
        // Windows can reject moving a directory with an open staging file.
        if change == "parent" && cfg!(windows) {
            continue;
        }
        let (remote, peer) = service("UTF-8");
        peer.lock()
            .unwrap()
            .contents
            .insert(b"/file".to_vec(), vec![7; CHUNK * 2]);
        let root = tempfile::tempdir()?;
        let parent = root.path().join("parent");
        std::fs::create_dir(&parent)?;
        let path = parent.join("file");
        if change != "create" {
            std::fs::write(&path, b"original")?;
        }
        let destination = SftpDownloadDestination::prepare(&path, change != "create")?;
        let observed = path.clone();
        let moved = root.path().join("previous");
        let moved_in_callback = moved.clone();
        let mut changed = false;
        let error = remote
            .download_to_destination(
                "/file",
                destination,
                SftpTransferControl::new(),
                SftpTransferOptions::default().with_max_retries(1),
                move |progress| {
                    if changed || progress.bytes_transferred == 0 {
                        return;
                    }
                    changed = true;
                    match change {
                        "replace" => {
                            std::fs::rename(&observed, observed.with_extension("old")).unwrap();
                        }
                        "parent" => {
                            std::fs::rename(observed.parent().unwrap(), &moved_in_callback)
                                .unwrap();
                            std::fs::create_dir(observed.parent().unwrap()).unwrap();
                        }
                        _ => {}
                    }
                    std::fs::write(&observed, b"external contents").unwrap();
                },
            )
            .unwrap_err();
        assert!(error.is::<DownloadDestinationError>(), "{error:?}");
        assert_eq!(std::fs::read(&path)?, b"external contents");
        if change == "replace" {
            assert_eq!(std::fs::read(path.with_extension("old"))?, b"original");
        }
        if change == "parent" {
            assert_eq!(std::fs::read(moved.join("file"))?, b"original");
            // An externally moved directory can retain a staging file under its
            // old inode; cleanup must never remove an unrelated replacement.
        }
    }
    Ok(())
}

#[test]
fn explicit_download_accepts_remote_file_links_but_rejects_directories_and_missing_sources()
-> anyhow::Result<()> {
    let (remote, peer) = service("UTF-8");
    {
        let mut files = peer.lock().unwrap();
        files.contents.insert(b"/file".to_vec(), b"bytes".to_vec());
        files.links.insert(b"/link".to_vec(), b"/file".to_vec());
        files.directories.insert(b"/dir".to_vec());
        files.links.insert(b"/dir-link".to_vec(), b"/dir".to_vec());
    }
    let root = tempfile::tempdir()?;
    let path = root.path().join("file");
    for source in ["/dir", "/dir-link", "/missing", "/link"] {
        let result = remote.download_to_destination(
            source,
            SftpDownloadDestination::prepare(&path, false)?,
            SftpTransferControl::new(),
            SftpTransferOptions::default(),
            |_| {},
        );
        if source == "/link" {
            assert_eq!(result?.bytes, 5);
        } else {
            assert!(result.is_err());
            assert!(!path.exists());
        }
    }
    assert_eq!(std::fs::read(&path)?, b"bytes");
    Ok(())
}

#[test]
fn destination_validation_requires_existing_parent_and_explicit_overwrite() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("file");
    assert!(matches!(
        SftpDownloadDestination::prepare(std::path::Path::new("relative"), false),
        Err(DownloadDestinationError::InvalidPath)
    ));
    assert!(SftpDownloadDestination::prepare(&root.path().join("missing/file"), false).is_err());
    assert!(!root.path().join("missing").exists());
    std::fs::write(&path, b"original")?;
    assert!(matches!(
        SftpDownloadDestination::prepare(&path, false),
        Err(DownloadDestinationError::DestinationExists)
    ));
    assert!(matches!(
        SftpDownloadDestination::prepare(root.path(), true),
        Err(DownloadDestinationError::InvalidFile)
    ));
    Ok(())
}

#[cfg(unix)]
#[test]
fn destination_rejects_symlinks_and_special_files_without_following_or_blocking()
-> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("link");
    let original = root.path().join("original");
    std::fs::write(&original, b"original")?;
    std::os::unix::fs::symlink(&original, &path)?;
    for overwrite in [false, true] {
        assert!(SftpDownloadDestination::prepare(&path, overwrite).is_err());
    }
    assert!(SftpDownloadDestination::prepare(std::path::Path::new("/dev/null"), true).is_err());
    let fifo = root.path().join("fifo");
    let raw = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes())?;
    // SAFETY: raw is a valid, terminated path within the test's private directory.
    assert_eq!(unsafe { libc::mkfifo(raw.as_ptr(), 0o600) }, 0);
    assert!(SftpDownloadDestination::prepare(&fifo, true).is_err());
    assert_eq!(std::fs::read(&original)?, b"original");
    Ok(())
}

#[cfg(windows)]
#[test]
fn destination_rejects_windows_namespaces_devices_and_alternate_streams() {
    for path in [
        r"\\.\pipe\test",
        r"\\.\NUL",
        r"C:\NUL.txt",
        r"C:\file:stream",
        r"C:\file.",
    ] {
        assert!(matches!(
            SftpDownloadDestination::prepare(std::path::Path::new(path), true),
            Err(DownloadDestinationError::InvalidPath)
        ));
    }
}

#[test]
fn cancelled_explicit_download_never_probes_or_falls_back_to_another_backend() -> anyhow::Result<()>
{
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let remote = crate::remote_file::RemoteFileService::new(nyaterm_transport::SshSessionConfig {
        host: "127.0.0.1".into(),
        port: listener.local_addr()?.port(),
        ..Default::default()
    });
    let root = tempfile::tempdir()?;
    let path = root.path().join("file");
    let destination = SftpDownloadDestination::prepare(&path, false)?;
    let control = SftpTransferControl::new();
    control.cancel();
    let error = remote
        .download_sftp_to_destination(
            "/file",
            destination,
            control,
            SftpTransferOptions::default(),
            |_| {},
        )
        .unwrap_err();
    assert!(super::is_sftp_transfer_cancelled(&error));
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert!(remote.selected_backend().is_none());
    assert_eq!(std::fs::read_dir(root.path())?.count(), 0);
    Ok(())
}

#[test]
fn explicit_download_never_recreates_a_parent_removed_while_reading_remote_metadata()
-> anyhow::Result<()> {
    let (remote, peer) = service("UTF-8");
    let (started, requests) = std::sync::mpsc::channel();
    {
        let mut files = peer.lock().unwrap();
        files
            .contents
            .insert(b"/actual".to_vec(), b"contents".to_vec());
        // Following a link issues STAT, whose response the fixture can gate.
        files.links.insert(b"/file".to_vec(), b"/actual".to_vec());
        files.stat_started = Some(started);
    }
    let root = tempfile::tempdir()?;
    let parent = root.path().join("parent");
    std::fs::create_dir(&parent)?;
    let destination = SftpDownloadDestination::prepare(&parent.join("file"), false)?;
    let worker = std::thread::spawn(move || {
        remote.download_to_destination(
            "/file",
            destination,
            SftpTransferControl::new(),
            SftpTransferOptions::default(),
            |_| {},
        )
    });
    let request = requests.recv_timeout(std::time::Duration::from_secs(5))?;
    peer.lock().unwrap().stat_started = None;
    std::fs::remove_dir(&parent)?;
    request.reply()?;
    let error = worker.join().unwrap().unwrap_err();
    assert!(matches!(
        error.downcast_ref::<DownloadDestinationError>(),
        Some(DownloadDestinationError::DestinationChanged)
    ));
    assert!(!parent.exists());
    Ok(())
}
