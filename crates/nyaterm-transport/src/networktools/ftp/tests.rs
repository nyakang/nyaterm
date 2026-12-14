//! Loopback tests for the FTP listener.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::{Duration, Instant};

use nyaterm_core::models::networktools::FtpSettings;

use super::server::FtpServer;
use crate::networktools::event::{NetworkToolEvent, TransferOutcome};
use crate::networktools::status::TransferSnapshot;

fn config(root: &std::path::Path) -> FtpSettings {
    FtpSettings {
        bind_address: "127.0.0.1".into(),
        port: 0,
        root_dir: root.to_string_lossy().into_owned(),
        io_timeout_secs: 2,
        idle_timeout_secs: 10,
        max_connections: 4,
        ..FtpSettings::default()
    }
}

fn start(settings: FtpSettings) -> (FtpServer, SocketAddr, Receiver<NetworkToolEvent>) {
    let (events, receiver) = sync_channel(256);
    let transfers = std::sync::Arc::new(std::sync::Mutex::new(Vec::<TransferSnapshot>::new()));
    let server = FtpServer::start(settings, events, transfers, 1).expect("bind loopback");
    let addr = server.local_addr();
    assert!(matches!(
        receiver.recv_timeout(Duration::from_secs(2)),
        Ok(NetworkToolEvent::Started { .. })
    ));
    (server, addr, receiver)
}

fn wait_for_finish(events: &Receiver<NetworkToolEvent>) -> TransferOutcome {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Ok(NetworkToolEvent::TransferFinished { outcome, .. }) =
            events.recv_timeout(Duration::from_millis(200))
        {
            return outcome;
        }
    }
    panic!("transfer did not finish");
}

/// Minimal FTP client: one control connection plus passive data channels.
struct Client {
    writer: TcpStream,
    reader: BufReader<TcpStream>,
}

impl Client {
    /// Connect and read the greeting. The greeting is asserted separately so
    /// tests can also observe a rejection reply.
    fn open(addr: SocketAddr) -> Self {
        let stream = TcpStream::connect(addr).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let reader = BufReader::new(stream.try_clone().unwrap());
        Self {
            writer: stream,
            reader,
        }
    }

    fn connect(addr: SocketAddr) -> Self {
        let mut client = Self::open(addr);
        assert_eq!(client.reply_code(), 220);
        client
    }

    /// One reply, including every line of a multi-line reply.
    fn reply(&mut self) -> String {
        let mut reply = String::new();
        loop {
            let mut line = String::new();
            let read = self.reader.read_line(&mut line).expect("read reply");
            assert!(read > 0, "control connection closed: {reply}");
            reply.push_str(&line);
            let multi_line = line.as_bytes().get(3) == Some(&b'-');
            if !multi_line {
                return reply;
            }
        }
    }

    fn reply_code(&mut self) -> u16 {
        let reply = self.reply();
        reply[..3].parse().expect("reply code")
    }

    fn command(&mut self, line: &str) -> u16 {
        self.writer
            .write_all(format!("{line}\r\n").as_bytes())
            .unwrap();
        self.reply_code()
    }

    /// One command with its complete reply text, for tests that assert on the
    /// message a client reports to the user.
    fn command_reply(&mut self, line: &str) -> (u16, String) {
        self.writer
            .write_all(format!("{line}\r\n").as_bytes())
            .unwrap();
        let reply = self.reply();
        (reply[..3].parse().expect("reply code"), reply)
    }

    fn login_anonymous(&mut self) {
        assert_eq!(self.command("USER anonymous"), 331);
        assert_eq!(self.command("PASS guest@example.com"), 230);
    }

    fn login(&mut self, user: &str, password: &str) -> u16 {
        assert!(matches!(self.command(&format!("USER {user}")), 331));
        self.command(&format!("PASS {password}"))
    }

    fn pasv_addr(&mut self) -> SocketAddr {
        self.writer.write_all(b"PASV\r\n").unwrap();
        let reply = self.reply();
        assert!(reply.starts_with("227"), "{reply}");
        let (numbers, _) = reply
            .split_once('(')
            .and_then(|(_, rest)| rest.split_once(')'))
            .expect("PASV payload");
        let parts = numbers
            .split(',')
            .map(|part| part.parse::<u16>().expect("PASV octet"))
            .collect::<Vec<_>>();
        assert_eq!(parts.len(), 6);
        SocketAddr::from((
            [
                parts[0] as u8,
                parts[1] as u8,
                parts[2] as u8,
                parts[3] as u8,
            ],
            parts[4] * 256 + parts[5],
        ))
    }

    fn epsv_addr(&mut self, control: SocketAddr) -> SocketAddr {
        self.writer.write_all(b"EPSV\r\n").unwrap();
        let reply = self.reply();
        assert!(reply.starts_with("229"), "{reply}");
        let port = reply
            .split_once("(|||")
            .and_then(|(_, rest)| rest.split_once('|'))
            .and_then(|(port, _)| port.parse::<u16>().ok())
            .expect("EPSV port");
        SocketAddr::new(control.ip(), port)
    }

    fn open_data(&mut self, control: SocketAddr) -> TcpStream {
        let addr = self.pasv_addr();
        assert_eq!(addr.ip(), control.ip());
        TcpStream::connect(addr).expect("connect data")
    }

    /// Send a command and compare the start of its reply, for replies whose
    /// text matters (PWD, NOOP).
    fn reply_is(&mut self, command: &str, prefix: &str) -> bool {
        self.writer
            .write_all(format!("{command}\r\n").as_bytes())
            .unwrap();
        self.reply().starts_with(prefix)
    }
}

#[test]
fn anonymous_login_retrieves_a_file_and_reports_completion() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("readme.txt"), b"hello ftp").unwrap();
    let (mut server, addr, events) = start(config(dir.path()));

    let mut client = Client::connect(addr);
    client.login_anonymous();
    assert_eq!(client.command("TYPE I"), 200);
    assert!(client.reply_is("PWD", "257"));

    let mut data = client.open_data(addr);
    client.writer.write_all(b"RETR readme.txt\r\n").unwrap();
    assert_eq!(client.reply_code(), 150);
    let mut body = Vec::new();
    data.read_to_end(&mut body).unwrap();
    assert_eq!(body, b"hello ftp");
    assert_eq!(client.reply_code(), 226);

    assert_eq!(
        wait_for_finish(&events),
        TransferOutcome::Completed { bytes: 9 }
    );
    server.stop();
}

#[test]
fn listing_and_navigation_stay_inside_the_service_directory() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("docs")).unwrap();
    fs::write(dir.path().join("docs/notes.txt"), b"notes").unwrap();
    fs::write(dir.path().join("top.txt"), b"top").unwrap();
    let (mut server, addr, _events) = start(config(dir.path()));

    let mut client = Client::connect(addr);
    client.login_anonymous();

    let mut data = client.open_data(addr);
    client.writer.write_all(b"LIST\r\n").unwrap();
    assert_eq!(client.reply_code(), 150);
    let mut listing = String::new();
    data.read_to_string(&mut listing).unwrap();
    assert_eq!(client.reply_code(), 226);
    assert!(listing.contains("docs"));
    assert!(listing.contains("top.txt"));
    assert!(listing.contains("drwxr-xr-x"));

    let mut data = client.open_data(addr);
    client.writer.write_all(b"NLST\r\n").unwrap();
    assert_eq!(client.reply_code(), 150);
    let mut names = String::new();
    data.read_to_string(&mut names).unwrap();
    assert_eq!(client.reply_code(), 226);
    assert_eq!(names, "docs\r\ntop.txt\r\n");

    assert_eq!(client.command("CWD docs"), 250);
    assert!(client.reply_is("PWD", "257 \"/docs\""));
    assert_eq!(client.command("CWD .."), 250);
    assert!(client.reply_is("PWD", "257 \"/\""));
    assert_eq!(client.command("CWD missing"), 550);

    server.stop();
}

#[test]
fn passive_and_extended_passive_both_yield_a_usable_data_channel() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.txt"), b"a").unwrap();
    let (mut server, addr, _events) = start(config(dir.path()));

    let mut client = Client::connect(addr);
    client.login_anonymous();

    let data_addr = client.pasv_addr();
    assert_eq!(data_addr.ip(), addr.ip());
    assert_ne!(data_addr.port(), addr.port());

    let epsv_addr = client.epsv_addr(addr);
    assert_eq!(epsv_addr.ip(), addr.ip());
    let mut data = TcpStream::connect(epsv_addr).expect("connect EPSV data");
    client.writer.write_all(b"NLST\r\n").unwrap();
    assert_eq!(client.reply_code(), 150);
    let mut names = String::new();
    data.read_to_string(&mut names).unwrap();
    assert_eq!(client.reply_code(), 226);
    assert_eq!(names, "a.txt\r\n");

    server.stop();
}

#[test]
fn a_configured_passive_range_is_preferred() {
    let dir = tempfile::tempdir().unwrap();
    let probe = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = probe.local_addr().unwrap().port();
    drop(probe);
    let mut settings = config(dir.path());
    settings.passive_port_min = port;
    settings.passive_port_max = port;
    let (mut server, addr, _events) = start(settings);

    let mut client = Client::connect(addr);
    client.login_anonymous();
    assert_eq!(client.pasv_addr().port(), port);

    server.stop();
}

#[test]
fn uploaded_files_appear_only_after_the_transfer_completes() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = config(dir.path());
    settings.allow_upload = true;
    let (mut server, addr, events) = start(settings);

    let mut client = Client::connect(addr);
    client.login_anonymous();
    let mut data = client.open_data(addr);
    client.writer.write_all(b"STOR upload.bin\r\n").unwrap();
    assert_eq!(client.reply_code(), 150);
    // Bytes go to a temporary file; the target name only appears on commit.
    assert!(!dir.path().join("upload.bin").exists());
    data.write_all(b"payload").unwrap();
    data.shutdown(Shutdown::Write).unwrap();
    drop(data);
    assert_eq!(client.reply_code(), 226);
    assert_eq!(fs::read(dir.path().join("upload.bin")).unwrap(), b"payload");
    assert_eq!(
        wait_for_finish(&events),
        TransferOutcome::Completed { bytes: 7 }
    );

    // The same name is refused unless overwriting was enabled.
    let data = client.open_data(addr);
    client.writer.write_all(b"STOR upload.bin\r\n").unwrap();
    assert_eq!(client.reply_code(), 550);
    drop(data);
    assert_eq!(fs::read(dir.path().join("upload.bin")).unwrap(), b"payload");

    server.stop();
}

#[test]
fn uploads_are_refused_when_the_setting_is_off() {
    let dir = tempfile::tempdir().unwrap();
    let (mut server, addr, _events) = start(config(dir.path()));

    let mut client = Client::connect(addr);
    client.login_anonymous();
    assert_eq!(client.command("STOR blocked.bin"), 550);
    assert!(!dir.path().join("blocked.bin").exists());

    server.stop();
}

#[test]
fn names_and_commands_cannot_escape_the_root() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("secret.txt"), b"secret").unwrap();
    let (mut server, addr, _events) = start(config(dir.path()));

    let mut client = Client::connect(addr);
    client.login_anonymous();
    assert_eq!(client.command("RETR ../../../secret.txt"), 550);
    assert_eq!(client.command("RETR C:\\Windows\\win.ini"), 550);
    assert_eq!(client.command("CWD ../.."), 250);
    assert!(client.reply_is("PWD", "257 \"/\""));
    assert_eq!(client.command("CWD /etc"), 550);

    server.stop();
}

fn entries(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// The sequence NyaTerm's own FTP client uses to replace a file: upload to a
/// part name, then `RNFR`/`RNTO` onto the target.
#[test]
fn a_part_file_is_renamed_over_the_target_when_overwriting_is_allowed() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("target.bin"), b"old").unwrap();
    let mut settings = config(dir.path());
    settings.allow_upload = true;
    settings.allow_overwrite = true;
    let (mut server, addr, _events) = start(settings);

    let mut client = Client::connect(addr);
    client.login_anonymous();
    let mut data = client.open_data(addr);
    client
        .writer
        .write_all(b"STOR target.bin.nyaterm-part-1\r\n")
        .unwrap();
    assert_eq!(client.reply_code(), 150);
    data.write_all(b"new content").unwrap();
    data.shutdown(Shutdown::Write).unwrap();
    drop(data);
    assert_eq!(client.reply_code(), 226);

    assert_eq!(client.command("RNFR target.bin.nyaterm-part-1"), 350);
    assert_eq!(client.command("RNTO target.bin"), 250);
    assert_eq!(
        fs::read(dir.path().join("target.bin")).unwrap(),
        b"new content"
    );
    assert_eq!(entries(dir.path()), vec!["target.bin".to_string()]);

    server.stop();
}

#[test]
fn a_part_upload_is_reported_by_its_target_name() {
    const PART: &str = "release.bin.nyaterm-part-78583992-7b01-4bd4-adea-30f1bbd5025d";
    let dir = tempfile::tempdir().unwrap();
    let mut settings = config(dir.path());
    settings.allow_upload = true;
    let (mut server, addr, events) = start(settings);

    let mut client = Client::connect(addr);
    client.login_anonymous();
    let mut data = client.open_data(addr);
    client
        .writer
        .write_all(format!("STOR {PART}\r\n").as_bytes())
        .unwrap();
    assert_eq!(client.reply_code(), 150);
    data.write_all(b"payload").unwrap();
    data.shutdown(Shutdown::Write).unwrap();
    drop(data);
    assert_eq!(client.reply_code(), 226);
    assert_eq!(client.command(&format!("RNFR {PART}")), 350);
    assert_eq!(client.command("RNTO release.bin"), 250);

    let deadline = Instant::now() + Duration::from_secs(5);
    let (mut started, mut finished) = (None, None);
    while (started.is_none() || finished.is_none()) && Instant::now() < deadline {
        match events.recv_timeout(Duration::from_millis(200)) {
            Ok(NetworkToolEvent::TransferStarted { file, .. }) => started = Some(file),
            Ok(NetworkToolEvent::TransferFinished { file, outcome, .. }) => {
                assert_eq!(outcome, TransferOutcome::Completed { bytes: 7 });
                finished = Some(file);
            }
            Ok(_) => {}
            Err(_) => {}
        }
    }
    // Both the notice and the live row name the target, not the part file that
    // only exists between STOR and RNTO.
    assert_eq!(started.as_deref(), Some("/release.bin"));
    assert_eq!(finished.as_deref(), Some("/release.bin"));
    assert_eq!(
        fs::read(dir.path().join("release.bin")).unwrap(),
        b"payload"
    );

    server.stop();
}

#[test]
fn renaming_over_an_existing_file_is_refused_without_the_overwrite_setting() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("target.bin"), b"old").unwrap();
    let mut settings = config(dir.path());
    settings.allow_upload = true;
    settings.allow_overwrite = false;
    let (mut server, addr, _events) = start(settings);

    let mut client = Client::connect(addr);
    client.login_anonymous();
    // A real upload first: the part file belongs to this session.
    let mut data = client.open_data(addr);
    client.writer.write_all(b"STOR part.bin\r\n").unwrap();
    assert_eq!(client.reply_code(), 150);
    data.write_all(b"new").unwrap();
    data.shutdown(Shutdown::Write).unwrap();
    drop(data);
    assert_eq!(client.reply_code(), 226);

    // Replacing the existing name is refused and leaves both files alone.
    assert_eq!(client.command("RNFR part.bin"), 350);
    assert_eq!(client.command("RNTO target.bin"), 550);
    assert_eq!(fs::read(dir.path().join("target.bin")).unwrap(), b"old");
    assert_eq!(fs::read(dir.path().join("part.bin")).unwrap(), b"new");

    // Moving the protected file aside is not a way around the setting.
    assert_eq!(client.command("RNFR target.bin"), 350);
    assert_eq!(client.command("RNTO target.bin.nyaterm-backup-1"), 553);
    assert_eq!(client.command("DELE target.bin"), 550);
    assert_eq!(fs::read(dir.path().join("target.bin")).unwrap(), b"old");

    // The session still owns what it uploaded, so cleanup keeps working.
    assert_eq!(client.command("RNFR part.bin"), 350);
    assert_eq!(client.command("RNTO saved.bin"), 250);
    fs::write(dir.path().join("part.bin"), "other").unwrap();
    assert_eq!(client.command("DELE part.bin"), 550);
    assert_eq!(client.command("DELE saved.bin"), 250);
    assert_eq!(
        entries(dir.path()),
        vec!["part.bin".to_string(), "target.bin".to_string()]
    );

    server.stop();
}

#[test]
fn deleting_removes_a_file_when_overwriting_is_allowed() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("old.bin"), b"old").unwrap();
    let mut settings = config(dir.path());
    settings.allow_upload = true;
    settings.allow_overwrite = true;
    let (mut server, addr, _events) = start(settings);

    let mut client = Client::connect(addr);
    client.login_anonymous();
    assert_eq!(client.command("DELE old.bin"), 250);
    assert!(!dir.path().join("old.bin").exists());
    assert_eq!(client.command("DELE old.bin"), 550);
    // Deleting needs the upload permission even when overwriting is on.
    server.stop();

    fs::write(dir.path().join("other.bin"), b"other").unwrap();
    let mut settings = config(dir.path());
    settings.allow_upload = false;
    settings.allow_overwrite = true;
    let (mut server, addr, _events) = start(settings);
    let mut client = Client::connect(addr);
    client.login_anonymous();
    assert_eq!(client.command("RNFR other.bin"), 550);
    assert_eq!(client.command("DELE other.bin"), 550);
    assert!(dir.path().join("other.bin").exists());
    server.stop();
}

#[test]
fn rename_requests_are_ordered_and_cannot_leave_the_service_directory() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("secret.txt"), b"secret").unwrap();
    fs::create_dir(dir.path().join("docs")).unwrap();
    fs::write(dir.path().join("source.txt"), b"data").unwrap();
    let mut settings = config(dir.path());
    settings.allow_upload = true;
    settings.allow_overwrite = true;
    let (mut server, addr, _events) = start(settings);

    let mut client = Client::connect(addr);
    client.login_anonymous();
    // RNTO is meaningless without a staged source.
    assert_eq!(client.command("RNTO anywhere.txt"), 503);
    // Working directories cannot be renamed, and unknown sources are refused.
    assert_eq!(client.command("RNFR docs"), 550);
    assert_eq!(client.command("RNFR missing.txt"), 550);
    assert_eq!(client.command("RNFR ../secret.txt"), 550);
    assert_eq!(client.command("RNFR C:\\Windows\\win.ini"), 550);
    // A destination outside the virtual tree is unreachable by construction:
    // `..` at the root stays at the root, so the file lands inside the share.
    assert_eq!(client.command("RNFR source.txt"), 350);
    assert_eq!(client.command("RNTO ../outside.txt"), 250);
    assert_eq!(fs::read(dir.path().join("outside.txt")).unwrap(), b"data");
    assert!(outside.path().join("secret.txt").exists());
    // A missing destination directory is reported, not created silently.
    assert_eq!(client.command("RNFR outside.txt"), 350);
    assert_eq!(client.command("RNTO docs/deeper/outside.txt"), 550);
    assert!(dir.path().join("outside.txt").exists());
    // A successful rename inside the tree moves the file.
    assert_eq!(client.command("RNFR outside.txt"), 350);
    assert_eq!(client.command("RNTO docs/outside.txt"), 250);
    assert!(!dir.path().join("outside.txt").exists());
    assert_eq!(
        fs::read(dir.path().join("docs/outside.txt")).unwrap(),
        b"data"
    );

    server.stop();
}

#[test]
fn anonymous_login_accepts_every_username_spelling_and_password() {
    let dir = tempfile::tempdir().unwrap();
    let (mut server, addr, _events) = start(config(dir.path()));

    // The default configuration allows anonymous access. Both conventional
    // spellings must work, and the server must not require a password: clients
    // that send an empty PASS or a mail address are both correct.
    for (user, password) in [
        ("anonymous", ""),
        ("anonymous", "guest@example.com"),
        ("ftp", ""),
        ("FTP", "anything"),
    ] {
        let mut client = Client::connect(addr);
        assert_eq!(client.command(&format!("USER {user}")), 331, "{user}");
        assert_eq!(
            client.command(&format!("PASS {password}")),
            230,
            "{user}/{password}"
        );
        assert!(client.reply_is("PWD", "257"), "{user}/{password}");
        assert_eq!(client.command("QUIT"), 221);
    }

    server.stop();
}

#[test]
fn named_credentials_are_required_when_anonymous_login_is_off() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = config(dir.path());
    settings.allow_anonymous = false;
    settings.username = "nyaterm".into();
    settings.set_password("fixture-password");
    let (mut server, addr, _events) = start(settings);

    let mut client = Client::connect(addr);
    // The refusal names the setting that caused it, so a client can report
    // "anonymous login is disabled" instead of a wrong-password failure.
    let (code, reply) = client.command_reply("USER anonymous");
    assert_eq!(code, 530);
    assert!(
        reply.contains("Anonymous login is disabled"),
        "anonymous refusal must be explicit: {reply}"
    );
    assert_eq!(
        client.command_reply("USER ftp").0,
        530,
        "every anonymous spelling is refused"
    );
    assert_eq!(client.login("nyaterm", "wrong"), 530);
    assert_eq!(client.command("PWD"), 530);
    assert_eq!(client.login("nyaterm", "fixture-password"), 230);
    assert!(client.reply_is("PWD", "257"));

    server.stop();
}

#[test]
fn file_commands_need_a_login() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("readme.txt"), b"hello").unwrap();
    let (mut server, addr, _events) = start(config(dir.path()));

    let mut client = Client::connect(addr);
    assert_eq!(client.command("LIST"), 530);
    assert_eq!(client.command("RETR readme.txt"), 530);
    assert_eq!(client.command("PASV"), 530);

    server.stop();
}

#[test]
fn the_connection_cap_rejects_extra_clients_without_dropping_the_listener() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = config(dir.path());
    settings.max_connections = 1;
    let (mut server, addr, _events) = start(settings);

    let mut first = Client::connect(addr);
    first.login_anonymous();
    let mut second = Client::open(addr);
    assert_eq!(second.reply_code(), 421);

    // The first client still works, and the slot frees when it disconnects.
    assert!(first.reply_is("PWD", "257"));
    assert_eq!(first.command("QUIT"), 221);
    drop(first);
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut third = loop {
        let mut client = Client::open(addr);
        if client.reply_code() == 220 {
            break client;
        }
        assert!(Instant::now() < deadline, "the freed slot was never reused");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(third.reply_is("NOOP", "200"));

    server.stop();
}

#[test]
fn an_idle_control_connection_is_closed_after_its_timeout() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = config(dir.path());
    settings.idle_timeout_secs = 1;
    let (mut server, addr, _events) = start(settings);

    let mut client = Client::connect(addr);
    let before = Instant::now();
    assert_eq!(client.reply_code(), 421);
    assert!(before.elapsed() >= Duration::from_millis(700));

    server.stop();
}

#[test]
fn stopping_interrupts_a_stalled_upload_and_discards_partial_data() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = config(dir.path());
    settings.allow_upload = true;
    settings.io_timeout_secs = 30;
    let (mut server, addr, _events) = start(settings);
    let mut client = Client::connect(addr);
    client.login_anonymous();
    let mut data = client.open_data(addr);
    assert_eq!(client.command("STOR part"), 150);
    data.write_all(b"partial").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let before = Instant::now();
    server.stop();
    assert!(before.elapsed() < Duration::from_secs(2));
    assert!(entries(dir.path()).is_empty());
}

#[test]
fn stopping_closes_connections_and_announces_it_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = config(dir.path());
    settings.idle_timeout_secs = 60;
    let (mut server, addr, events) = start(settings);

    let mut client = Client::connect(addr);
    let before = Instant::now();
    server.stop();
    assert!(before.elapsed() < Duration::from_secs(2));
    let reply = client.reply();
    assert!(reply.starts_with("421"), "{reply}");

    let collected = events.try_iter().collect::<Vec<_>>();
    assert_eq!(
        collected
            .iter()
            .filter(|event| matches!(event, NetworkToolEvent::Stopped { .. }))
            .count(),
        1
    );
}

#[test]
fn unsupported_commands_are_rejected_without_closing_the_session() {
    let dir = tempfile::tempdir().unwrap();
    let (mut server, addr, _events) = start(config(dir.path()));

    let mut client = Client::connect(addr);
    client.login_anonymous();
    assert_eq!(client.command("PORT 127,0,0,1,4,1"), 502);
    assert_eq!(client.command("EPRT |1|127.0.0.1|1025|"), 502);
    assert_eq!(client.command("ALLO 1024"), 502);
    assert_eq!(client.command("TYPE E"), 504);
    assert_eq!(client.command("MODE B"), 504);
    assert_eq!(client.command("NOOP"), 200);
    assert_eq!(client.command("QUIT"), 221);

    server.stop();
}

#[test]
fn directory_changes_require_login_and_upload_permission() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("keep")).unwrap();
    let mut settings = config(dir.path());
    settings.allow_overwrite = true;
    let (mut server, addr, _events) = start(settings);
    let mut client = Client::connect(addr);
    for cmd in ["MKD new", "RMD keep"] {
        assert_eq!(client.command(cmd), 530);
    }
    client.login_anonymous();
    for cmd in ["MKD new", "RMD keep"] {
        assert_eq!(client.command(cmd), 550);
    }
    assert_eq!(entries(dir.path()), ["keep"]);
    server.stop();
}

#[test]
fn directory_changes_scope_cleanup_to_this_login_and_protect_existing_directories() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("keep")).unwrap();
    let mut settings = config(dir.path());
    settings.allow_upload = true;
    let (mut server, addr, _events) = start(settings);
    let mut client = Client::connect(addr);
    client.login_anonymous();
    assert_eq!(client.command("MKD"), 501);
    assert_eq!(client.command("RMD"), 501);
    assert_eq!(client.command("MKD missing/child"), 550);
    assert_eq!(client.command("RMD keep"), 550);
    assert_eq!(client.command("CWD keep"), 250);
    assert!(client.reply_is("XMKD new dir", "257 \"/keep/new dir\""));
    assert_eq!(client.command("MKD new dir"), 550);
    assert_eq!(client.command("MKD new dir/sub"), 257);
    assert_eq!(client.command("RMD new dir"), 550);
    assert_eq!(client.command("XRMD new dir/sub"), 250);
    assert_eq!(client.command("RMD /keep/new dir"), 250);
    assert_eq!(client.command("MKD previous"), 257);
    client.login_anonymous();
    assert_eq!(client.command("RMD /keep/previous"), 550);
    assert!(dir.path().join("keep/previous").is_dir());
    server.stop();
}

#[test]
fn overwrite_allows_empty_directories_but_not_the_root_or_working_directory() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("empty")).unwrap();
    let mut settings = config(dir.path());
    settings.allow_upload = true;
    settings.allow_overwrite = true;
    let (mut server, addr, _events) = start(settings);
    let mut client = Client::connect(addr);
    client.login_anonymous();
    assert_eq!(client.command("CWD empty"), 250);
    assert_eq!(client.command("RMD ."), 550);
    assert_eq!(client.command("RMD /empty"), 550);
    assert_eq!(client.command("CDUP"), 250);
    assert_eq!(client.command("RMD empty"), 250);
    assert_eq!(client.command("RMD /"), 550);
    assert_eq!(client.command("RMD .."), 550);
    assert!(dir.path().is_dir());
    server.stop();
}

#[cfg(unix)]
#[test]
fn directory_commands_do_not_follow_external_links_or_remove_a_link_target() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    fs::create_dir(outside.path().join("keep")).unwrap();
    symlink(outside.path(), dir.path().join("external")).unwrap();
    fs::create_dir(dir.path().join("inside")).unwrap();
    symlink(dir.path().join("inside"), dir.path().join("alias")).unwrap();
    let mut settings = config(dir.path());
    settings.allow_upload = true;
    settings.allow_overwrite = true;
    let (mut server, addr, _events) = start(settings);
    let mut client = Client::connect(addr);
    client.login_anonymous();
    for cmd in ["MKD external/sub", "RMD external/keep", "RMD alias"] {
        assert_eq!(client.command(cmd), 550);
    }
    assert!(dir.path().join("inside").is_dir());
    assert!(dir.path().join("alias").is_symlink());
    assert_eq!(entries(outside.path()), ["keep"]);
    server.stop();
}
