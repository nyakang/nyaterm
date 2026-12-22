//! Loopback regression tests for the SSH/SFTP listener.
//!
//! These drive the real `russh` client and `russh-sftp` client against the real
//! listener, which is the only way to see how a shell channel and an SFTP
//! subsystem channel share one connection.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use nyaterm_core::models::networktools::SshSettings;
use russh::client;
use russh_sftp::client::SftpSession;

use super::server::SshServer;
use crate::networktools::event::NetworkToolEvent;

struct Client;

impl client::Handler for Client {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        _: &russh::keys::PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        Ok(true)
    }
}

struct Listener {
    _server: SshServer,
    port: u16,
    _directory: tempfile::TempDir,
}

fn start_listener(allow_shell: bool) -> Listener {
    configured_listener(allow_shell, false, false)
}

fn configured_listener(allow_shell: bool, allow_upload: bool, allow_overwrite: bool) -> Listener {
    let directory = tempfile::tempdir().expect("temp dir");
    std::fs::write(directory.path().join("hello.txt"), b"hi").expect("seed file");
    std::fs::create_dir(directory.path().join("docs")).expect("seed directory");
    std::fs::write(directory.path().join("docs").join("readme.txt"), b"docs").expect("seed file");
    let mut settings = SshSettings {
        bind_address: "127.0.0.1".into(),
        port: 0,
        root_dir: directory.path().display().to_string(),
        username: "nyaterm".into(),
        allow_shell,
        allow_upload,
        allow_overwrite,
        allow_sftp: true,
        host_key_path: directory
            .path()
            .join("ssh_host_ed25519")
            .display()
            .to_string(),
        ..SshSettings::default()
    };
    settings.set_password("secret");
    let (events, received) = std::sync::mpsc::sync_channel(16);
    let server = SshServer::start(settings, events, Arc::new(Mutex::new(Vec::new())), 1)
        .expect("listener starts");
    let port = server.local_addr().port();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        match received.recv_timeout(Duration::from_millis(100)) {
            Ok(NetworkToolEvent::Started { .. }) => break,
            Ok(_) => continue,
            Err(_) if std::time::Instant::now() < deadline => continue,
            Err(error) => panic!("listener never started: {error}"),
        }
    }
    Listener {
        _server: server,
        port,
        _directory: directory,
    }
}

async fn connect(port: u16) -> client::Handle<Client> {
    let mut handle = client::connect(
        Arc::new(client::Config::default()),
        ("127.0.0.1", port),
        Client,
    )
    .await
    .expect("client connects");
    assert!(
        handle
            .authenticate_password("nyaterm", "secret")
            .await
            .expect("password auth")
            .success()
    );
    handle
}

/// Open a shell channel and wait until the server has accepted it.
async fn open_shell(handle: &client::Handle<Client>) -> russh::Channel<client::Msg> {
    let mut channel = handle.channel_open_session().await.expect("shell channel");
    // The PTY request asks for no reply, so the only verdict on the wire is the
    // one for the shell request itself.
    channel
        .request_pty(false, "xterm", 80, 24, 0, 0, &[])
        .await
        .expect("pty request sent");
    channel
        .request_shell(true)
        .await
        .expect("shell request sent");
    // A request reports its verdict as a channel message: anything other than a
    // failure or a closed channel means the shell is being served.
    match tokio::time::timeout(Duration::from_secs(5), channel.wait()).await {
        Ok(Some(russh::ChannelMsg::Failure)) => panic!("the server rejected the shell request"),
        Ok(Some(russh::ChannelMsg::Close)) | Ok(Some(russh::ChannelMsg::Eof)) => {
            panic!("the server closed the shell channel instead of serving it")
        }
        Ok(None) => panic!("the shell channel ended immediately"),
        _ => channel,
    }
}

/// Assert that a shell channel is still being served rather than closed.
async fn assert_shell_alive(channel: &mut russh::Channel<client::Msg>) {
    match tokio::time::timeout(Duration::from_millis(300), channel.wait()).await {
        Ok(Some(russh::ChannelMsg::Close)) | Ok(Some(russh::ChannelMsg::Eof)) | Ok(None) => {
            panic!("the shell channel must stay open")
        }
        _ => {}
    }
}

/// Request the SFTP subsystem, then prove it works by listing the jail.
async fn open_sftp(handle: &client::Handle<Client>) -> (SftpSession, Vec<String>) {
    let channel = handle.channel_open_session().await.expect("sftp channel");
    channel
        .request_subsystem(true, "sftp")
        .await
        .expect("subsystem request sent");
    let sftp = SftpSession::new(channel.into_stream())
        .await
        .expect("the SFTP subsystem must complete its handshake");
    let canonical = sftp
        .canonicalize(".")
        .await
        .expect("the SFTP subsystem must resolve the jail root")
        .to_string();
    assert!(
        canonical.starts_with('/'),
        "canonical root was {canonical:?}"
    );
    let names = sftp
        .read_dir(".")
        .await
        .expect("the SFTP subsystem must list the jail root")
        .map(|entry| entry.file_name().to_string())
        .collect();
    (sftp, names)
}

#[tokio::test]
async fn sftp_lists_the_jail_while_a_shell_channel_is_open() {
    let listener = start_listener(true);
    let handle = connect(listener.port).await;
    let shell = open_shell(&handle).await;
    tokio::time::sleep(Duration::from_millis(200)).await;

    let (_sftp, names) = open_sftp(&handle).await;
    assert!(names.iter().any(|name| name == "hello.txt"), "{names:?}");

    drop(shell);
    drop(handle);
    drop(listener);
}

#[tokio::test]
async fn sftp_works_first_and_a_shell_still_opens_afterwards() {
    let listener = start_listener(true);
    let handle = connect(listener.port).await;
    let (_sftp, names) = open_sftp(&handle).await;
    assert!(names.iter().any(|name| name == "hello.txt"), "{names:?}");

    let mut shell = open_shell(&handle).await;
    assert_shell_alive(&mut shell).await;
    drop(shell);
    drop(handle);
    drop(listener);
}

#[tokio::test]
async fn relative_paths_resolve_inside_the_jail() {
    // A fresh folder view asks for ".", ".." and plain relative names; all of
    // them have to be normalized before the jail checks see them.
    let listener = start_listener(true);
    let handle = connect(listener.port).await;
    let (sftp, _) = open_sftp(&handle).await;

    assert_eq!(sftp.canonicalize("docs").await.expect("docs"), "/docs");
    assert_eq!(sftp.canonicalize("../../..").await.expect("clamped"), "/");
    let names: Vec<String> = sftp
        .read_dir("docs")
        .await
        .expect("relative read_dir")
        .map(|entry| entry.file_name().to_string())
        .collect();
    assert!(names.iter().any(|name| name == "readme.txt"), "{names:?}");

    drop(sftp);
    drop(handle);
    drop(listener);
}

#[tokio::test]
async fn a_directory_larger_than_one_page_is_listed_completely() {
    // The walk is threaded across READDIR requests, so an exhausted listing must
    // end with EOF instead of starting a second pass over the directory.
    let listener = start_listener(true);
    let bulk = listener._directory.path().join("bulk");
    std::fs::create_dir(&bulk).expect("bulk directory");
    for index in 0..450 {
        std::fs::write(bulk.join(format!("f{index:03}.txt")), b"x").expect("seed file");
    }
    let handle = connect(listener.port).await;
    let (sftp, _) = open_sftp(&handle).await;

    let names: Vec<String> = sftp
        .read_dir("bulk")
        .await
        .expect("paged read_dir")
        .map(|entry| entry.file_name().to_string())
        .collect();
    assert_eq!(names.len(), 450);
    assert!(names.iter().any(|name| name == "f449.txt"), "{names:?}");

    drop(sftp);
    drop(handle);
    drop(listener);
}

#[tokio::test]
async fn a_second_sftp_channel_in_one_connection_is_served() {
    // Clients such as WinSCP and FileZilla open a fresh subsystem channel when
    // a panel reconnects without dropping the TCP connection.
    let listener = start_listener(false);
    let handle = connect(listener.port).await;
    let (first, _) = open_sftp(&handle).await;
    drop(first);
    let (_second, names) = open_sftp(&handle).await;
    assert!(names.iter().any(|name| name == "hello.txt"), "{names:?}");
    drop(handle);
    drop(listener);
}

#[tokio::test]
async fn a_shell_channel_can_be_reopened_after_the_first_one_exits() {
    let listener = start_listener(true);
    let handle = connect(listener.port).await;
    let shell = open_shell(&handle).await;
    shell.eof().await.expect("close the first shell");
    tokio::time::sleep(Duration::from_millis(200)).await;

    let mut second = open_shell(&handle).await;
    assert_shell_alive(&mut second).await;
    drop(second);
    drop(handle);
    drop(listener);
}

/// The `none` probe every OpenSSH-style client sends before it offers a real
/// credential is always rejected here, so it inherits the server's rejection
/// padding. A password-mode client opens one connection per SFTP directory, so
/// a one-second padding would turn every listing into a one-second stall.
#[tokio::test]
async fn a_rejected_probe_does_not_stall_the_connection() {
    let listener = start_listener(false);
    let mut handle = client::connect(
        Arc::new(client::Config::default()),
        ("127.0.0.1", listener.port),
        Client,
    )
    .await
    .expect("client connects");

    let started = std::time::Instant::now();
    let probe = handle
        .authenticate_none("nyaterm")
        .await
        .expect("none probe answered");
    let elapsed = started.elapsed();
    assert!(!probe.success(), "the listener must reject a probe");
    assert!(
        elapsed < Duration::from_millis(600),
        "rejected probe took {elapsed:?}"
    );
}

#[tokio::test]
async fn sftp_respects_exclusive_creation_and_overwrite_policy() {
    use russh_sftp::protocol::OpenFlags;
    for overwrite in [false, true] {
        let listener = configured_listener(false, true, overwrite);
        let handle = connect(listener.port).await;
        let (sftp, _) = open_sftp(&handle).await;
        let flags = OpenFlags::CREATE | OpenFlags::WRITE | OpenFlags::EXCLUDE;
        assert!(sftp.open_with_flags("hello.txt", flags).await.is_err());
        sftp.write("new.txt", b"new").await.unwrap();
        assert_eq!(sftp.rename("new.txt", "hello.txt").await.is_ok(), overwrite);
        let expected = if overwrite {
            b"new".as_slice()
        } else {
            b"hi".as_slice()
        };
        assert_eq!(sftp.read("hello.txt").await.unwrap(), expected);
        // Send the extension directly even when it is not advertised.
        let channel = handle.channel_open_session().await.unwrap();
        channel.request_subsystem(true, "sftp").await.unwrap();
        let raw = russh_sftp::client::RawSftpSession::new(channel.into_stream());
        raw.init().await.unwrap();
        sftp.write("another.txt", b"replacement").await.unwrap();
        assert_eq!(
            raw.posix_rename("another.txt", "hello.txt").await.is_ok(),
            overwrite
        );
        assert_eq!(
            sftp.read("hello.txt").await.unwrap(),
            if overwrite { b"replacement" } else { expected }
        );
        assert_eq!(sftp.write("hello.txt", b"x").await.is_ok(), overwrite);
        assert_eq!(
            sftp.read("hello.txt").await.unwrap(),
            if overwrite { b"x" } else { expected }
        );
    }
}

#[cfg(any(unix, windows))]
#[tokio::test]
async fn sftp_does_not_follow_external_links_for_data_or_attributes() {
    use russh_sftp::protocol::FileAttributes;
    let listener = configured_listener(false, true, true);
    let outside = tempfile::tempdir().unwrap();
    let file = outside.path().join("original");
    std::fs::write(&file, b"unchanged").unwrap();
    let link = listener._directory.path().join("link");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&file, &link).unwrap();
    #[cfg(windows)]
    if let Err(e) = std::os::windows::fs::symlink_file(&file, &link) {
        if e.raw_os_error() == Some(1314) {
            return;
        }
        panic!("creating test link: {e}");
    }
    let handle = connect(listener.port).await;
    let (sftp, _) = open_sftp(&handle).await;
    assert!(sftp.metadata("link").await.is_err());
    assert!(sftp.read("link").await.is_err());
    assert!(sftp.write("link", b"replace").await.is_err());
    assert!(
        sftp.set_metadata(
            "link",
            FileAttributes {
                size: Some(0),
                ..FileAttributes::empty()
            }
        )
        .await
        .is_err()
    );
    assert_eq!(std::fs::read(file).unwrap(), b"unchanged");
}

#[tokio::test]
async fn stopping_with_an_active_shell_releases_the_port() {
    let listener = start_listener(true);
    let handle = connect(listener.port).await;
    let mut shell = open_shell(&handle).await;
    assert_shell_alive(&mut shell).await;
    let port = listener.port;
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        drop(listener);
        let _ = tx.send(());
    });
    tokio::time::timeout(Duration::from_secs(4), rx)
        .await
        .unwrap()
        .unwrap();
    let _rebound = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
}
