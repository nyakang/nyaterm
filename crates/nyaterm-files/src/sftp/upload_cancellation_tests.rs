use super::filename_tests::service;
use super::upload_source::SftpUploadSource;
use super::{SftpTransferControl, is_sftp_transfer_cancelled};
use crate::remote_file::RemoteFileService;
use crate::sftp_transfer_types::SftpTransferOptions;
use nyaterm_transport::SshSessionConfig;
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::Duration;

#[test]
fn cancelling_upload_waiting_for_compatibility_gate_leaves_next_upload_usable() -> anyhow::Result<()>
{
    for opened_source in [false, true] {
        let (service, files) = service("UTF-8");
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("source");
        std::fs::write(&path, b"next upload")?;
        let state = service.compatibility.as_ref().unwrap();
        let held_gate = state.gate.try_lock().unwrap();
        let control = SftpTransferControl::new();
        let cancel = control.clone();
        let worker_service = service.clone();
        let worker_path = path.clone();
        let (started, ready) = mpsc::channel();
        let (finished, done) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let source = SftpUploadSource::open(&worker_path).unwrap();
            started.send(()).unwrap();
            let result = if opened_source {
                worker_service.upload_source_with_overwrite_policy(
                    source,
                    "/cancelled",
                    control,
                    SftpTransferOptions::default(),
                    false,
                    |_| {},
                )
            } else {
                worker_service.upload_file_with_overwrite_policy(
                    worker_path,
                    "/cancelled",
                    control,
                    SftpTransferOptions::default(),
                    false,
                    |_| {},
                )
            };
            finished.send(result).unwrap();
        });
        ready.recv_timeout(Duration::from_secs(5))?;
        cancel.cancel();
        let cancelled_while_gate_held = done.recv_timeout(Duration::from_secs(5));
        // Release even on failure so a regression cannot hang the test process.
        drop(held_gate);
        worker.join().unwrap();
        assert!(is_sftp_transfer_cancelled(
            &cancelled_while_gate_held?.unwrap_err()
        ));
        assert!(
            !files
                .lock()
                .unwrap()
                .contents
                .contains_key(b"/cancelled".as_slice())
        );
        let result = service.upload_source_with_overwrite_policy(
            SftpUploadSource::open(&path)?,
            "/next",
            SftpTransferControl::new(),
            SftpTransferOptions::default(),
            false,
            |_| {},
        )?;
        assert_eq!(result.bytes, 11);
        assert_eq!(
            files.lock().unwrap().contents[b"/next".as_slice()],
            b"next upload"
        );
    }
    Ok(())
}

#[test]
fn cancelling_upload_interrupts_a_silent_ssh_initialization() -> anyhow::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = listener.local_addr()?;
    let (accepted, connected) = mpsc::channel();
    let (release, hold) = mpsc::channel();
    let peer = std::thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        accepted.send(()).unwrap();
        let _ = hold.recv_timeout(Duration::from_secs(10));
        drop(socket);
    });
    let service = RemoteFileService::new(SshSessionConfig {
        host: address.ip().to_string(),
        port: address.port(),
        username: "fixture".into(),
        allow_none_auth: true,
        ..Default::default()
    });
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("source");
    std::fs::write(&path, b"data")?;
    let source = SftpUploadSource::open(&path)?;
    let control = SftpTransferControl::new();
    let cancel = control.clone();
    let (finished, done) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        let result = service.upload_sftp_source_with_overwrite_policy(
            source,
            "/never-opened",
            control,
            SftpTransferOptions::default(),
            false,
            |_| {},
        );
        finished.send(result).unwrap();
    });
    connected.recv_timeout(Duration::from_secs(5))?;
    cancel.cancel();
    let cancelled_before_peer_closed = done.recv_timeout(Duration::from_secs(5));
    let _ = release.send(());
    peer.join().unwrap();
    worker.join().unwrap();
    assert!(is_sftp_transfer_cancelled(
        &cancelled_before_peer_closed?.unwrap_err()
    ));
    Ok(())
}

#[test]
fn cancelled_explicit_sftp_upload_does_not_probe_backends() -> anyhow::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let service = RemoteFileService::new(SshSessionConfig {
        host: "127.0.0.1".into(),
        port: listener.local_addr()?.port(),
        ..Default::default()
    });
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("source");
    std::fs::write(&path, b"data")?;
    let control = SftpTransferControl::new();
    control.cancel();
    for opened_source in [false, true] {
        let result = if opened_source {
            service.upload_sftp_source_with_overwrite_policy(
                SftpUploadSource::open(&path)?,
                "/target",
                control.clone(),
                SftpTransferOptions::default(),
                false,
                |_| {},
            )
        } else {
            service.upload_sftp_file_with_overwrite_policy(
                &path,
                "/target",
                control.clone(),
                SftpTransferOptions::default(),
                false,
                |_| {},
            )
        };
        assert!(is_sftp_transfer_cancelled(&result.unwrap_err()));
    }
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert!(service.selected_backend().is_none());
    Ok(())
}

#[test]
fn cancelling_a_write_releases_gate_and_evicts_session_before_next_upload() -> anyhow::Result<()> {
    let (sftp, _) = service("UTF-8");
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("source");
    std::fs::write(&path, vec![42; 256 * 1024])?;
    let control = SftpTransferControl::new();
    let cancel = control.clone();
    let error = sftp
        .upload_source_with_overwrite_policy(
            SftpUploadSource::open(&path)?,
            "/cancelled",
            control,
            SftpTransferOptions::default(),
            false,
            move |progress| {
                if progress.bytes_transferred > 0 {
                    cancel.cancel();
                }
            },
        )
        .unwrap_err();
    assert!(is_sftp_transfer_cancelled(&error));
    let state = sftp.compatibility.as_ref().unwrap();
    assert!(state.gate.try_lock().is_ok());
    assert!(state.cache.lock().unwrap().is_none());

    // The in-memory wire fixture supplies the fresh channel that a subsequent
    // real operation would open after the uncertain WRITE evicted its session.
    let (reconnected, files) = service("UTF-8");
    *state.cache.lock().unwrap() = reconnected
        .compatibility
        .as_ref()
        .unwrap()
        .cache
        .lock()
        .unwrap()
        .take();
    std::fs::write(&path, b"after cancellation")?;
    let result = sftp.upload_source_with_overwrite_policy(
        SftpUploadSource::open(&path)?,
        "/next",
        SftpTransferControl::new(),
        SftpTransferOptions::default(),
        false,
        |_| {},
    )?;
    assert_eq!(result.bytes, 18);
    assert_eq!(
        files.lock().unwrap().contents[b"/next".as_slice()],
        b"after cancellation"
    );
    Ok(())
}
