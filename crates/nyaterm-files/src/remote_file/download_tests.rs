//! Exercise both shell backends through SSH against real filesystem links.
#![cfg(unix)]
use super::upload_tests::{AcceptKey, ShellPeer};
use super::{RemoteFileBackendKind, RemoteFileService};
use crate::sftp::{SftpFileType, SftpTransferControl};
use crate::sftp_transfer_types::{SftpPathTransferOptions, SftpTransferOptions};
use nyaterm_transport::SshSessionConfig;
use russh::keys::ssh_key::private::{Ed25519Keypair, KeypairData};
use std::collections::HashMap;
use std::os::unix::fs::symlink;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[tokio::test]
#[cfg_attr(
    target_os = "macos",
    ignore = "Enhanced backend requires GNU stat/find"
)]
async fn shell_downloads_follow_only_regular_file_links_and_preserve_destinations_on_failure() {
    let root = tempfile::tempdir().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let directory = Arc::new(Mutex::new(root.path().to_str().unwrap().to_string()));
    let commands = Arc::new(Mutex::new(Vec::new()));
    let peer_commands = commands.clone();
    let config = Arc::new(russh::server::Config {
        keys: vec![
            russh::keys::PrivateKey::new(
                KeypairData::Ed25519(Ed25519Keypair::from_seed(&[12; 32])),
                "download-test",
            )
            .unwrap(),
        ],
        auth_rejection_time: Duration::ZERO,
        ..Default::default()
    });
    let server = tokio::spawn(async move {
        loop {
            let (socket, _) = listener.accept().await.unwrap();
            let peer = ShellPeer {
                channels: HashMap::new(),
                pending: HashMap::new(),
                directory: directory.clone(),
                prefix: Arc::default(),
                commands: peer_commands.clone(),
            };
            let config = config.clone();
            tokio::spawn(async move {
                let _ = russh::server::run_stream(config, socket, peer)
                    .await
                    .unwrap()
                    .await;
            });
        }
    });
    tokio::task::spawn_blocking(move || {
        let config = SshSessionConfig {
            ssh_compatibility_mode: true,
            host: "127.0.0.1".into(),
            port,
            username: "test".into(),
            allow_none_auth: true,
            host_key_verifier: Some(Arc::new(AcceptKey)),
            ..Default::default()
        };
        let multiplex = nyaterm_transport::open_ssh_multiplex_handle(config.clone()).unwrap();
        let service = RemoteFileService::with_multiplex(config, multiplex).unwrap();
        let local = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("live")).unwrap();
        std::fs::write(root.path().join("referent"), b"test certificate").unwrap();
        symlink("../referent", root.path().join("live/cert.pem")).unwrap();
        symlink(".", root.path().join("live/loop")).unwrap();
        symlink(root.path().join("referent"), root.path().join("absolute")).unwrap();
        symlink("absolute", root.path().join("-chain 'cert")).unwrap();
        symlink("missing", root.path().join("dangling")).unwrap();
        symlink("cycle", root.path().join("cycle")).unwrap();
        let fifo = std::ffi::CString::new(root.path().join("fifo").as_os_str().as_encoded_bytes())
            .unwrap();
        // SAFETY: the temporary path is NUL-terminated and remains alive for mkfifo.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        symlink("fifo", root.path().join("special")).unwrap();
        for backend in [
            RemoteFileBackendKind::ScpNormal,
            RemoteFileBackendKind::ScpEnhanced,
        ] {
            *service.selected.lock().unwrap() = Some(backend);
            commands.lock().unwrap().clear();
            for path in ["live/cert.pem", "absolute", "-chain 'cert"] {
                let target = local.path().join("cert.pem");
                service.download_file(path, &target).unwrap();
                assert_eq!(std::fs::read(&target).unwrap(), b"test certificate");
                let progress = Arc::new(Mutex::new(0));
                let observed = progress.clone();
                service
                    .download_file_with_progress_and_control_options(
                        path,
                        &target,
                        SftpTransferControl::new(),
                        SftpTransferOptions::default(),
                        move |p| *observed.lock().unwrap() = p.bytes_transferred,
                    )
                    .unwrap();
                assert_eq!(*progress.lock().unwrap(), 16);
                assert_eq!(std::fs::read(&target).unwrap(), b"test certificate");
            }
            let folder = local.path().join(format!("folder-{backend:?}"));
            service
                .download_path_with_progress_and_path_options(
                    "live",
                    &folder,
                    SftpTransferControl::new(),
                    SftpPathTransferOptions::default(),
                    |_| {},
                )
                .unwrap();
            assert_eq!(
                std::fs::read(folder.join("cert.pem")).unwrap(),
                b"test certificate"
            );
            assert!(!folder.join("loop").exists());
            for invalid in ["dangling", "cycle", "special", "live/loop"] {
                let target = local.path().join("cert.pem");
                std::fs::write(&target, b"existing").unwrap();
                assert!(
                    service
                        .download_path_with_progress_and_path_options(
                            invalid,
                            &target,
                            SftpTransferControl::new(),
                            SftpPathTransferOptions::default(),
                            |_| {},
                        )
                        .is_err(),
                    "{invalid}"
                );
                assert_eq!(std::fs::read(target).unwrap(), b"existing");
            }
            let promised = local.path().join(format!("promised-{backend:?}"));
            service
                .download_path_with_progress_and_path_options(
                    "live/cert.pem",
                    &promised,
                    SftpTransferControl::new(),
                    SftpPathTransferOptions::for_promised_download(
                        SftpTransferOptions::default(),
                        SftpFileType::Symlink,
                    ),
                    |_| {},
                )
                .unwrap();
            assert_eq!(std::fs::read(promised).unwrap(), b"test certificate");
            if backend == RemoteFileBackendKind::ScpNormal {
                assert!(
                    !commands
                        .lock()
                        .unwrap()
                        .iter()
                        .any(|command| command.contains("stat "))
                );
            }
        }
    })
    .await
    .unwrap();
    server.abort();
}
