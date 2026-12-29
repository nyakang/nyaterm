use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use nyaterm_core::character_encoding::CharacterEncoding;

use crate::file_browser::FileBrowserService;
use crate::ftp::config::{FtpConfig, FtpFilenameEncodingMode, FtpLogin};
use crate::ftp::error::FtpError;
use crate::ftp::service::FtpFileService;
use crate::remote_file::{FileCopyRequest, FileTransferEndpoint};
use crate::sftp::{RemoteFilePath, SFTP_TRANSFER_CANCELLED, SftpTransferControl};
use crate::sftp_transfer_types::{
    SftpDuplicateDecision, SftpDuplicatePolicy, SftpDuplicateRequest, SftpDuplicateResolver,
    SftpPathTransferOptions, SftpTransferOptions,
};

/// How the fake server answers the login dialogue.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FakeLogin {
    /// `331` then `230`: the usual two-step exchange.
    PasswordRequired,
    /// `230` straight after `USER`, for servers with nothing left to verify.
    Direct,
    /// `331` then `530`: the credentials were refused.
    Reject,
}

struct FakeServer {
    port: u16,
    commands: Arc<Mutex<Vec<String>>>,
}

impl FakeServer {
    fn start(
        utf8: bool,
        mlsd_supported: bool,
        login: FakeLogin,
        data_encoding: CharacterEncoding,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fake FTP server");
        let port = listener.local_addr().expect("fake FTP address").port();
        let commands = Arc::new(Mutex::new(Vec::new()));
        let command_log = Arc::clone(&commands);
        thread::spawn(move || {
            let Ok((control, _)) = listener.accept() else {
                return;
            };
            serve(
                control,
                utf8,
                mlsd_supported,
                login,
                data_encoding,
                command_log,
            );
        });
        Self { port, commands }
    }

    fn config(&self, mode: FtpFilenameEncodingMode) -> FtpConfig {
        let mut config = FtpConfig::new("127.0.0.1");
        config.port = self.port;
        config.filename_encoding_mode = mode;
        config
    }

    fn commands(&self) -> Vec<String> {
        self.commands.lock().expect("command log").clone()
    }
}

fn serve(
    mut control: TcpStream,
    utf8: bool,
    mlsd_supported: bool,
    login: FakeLogin,
    data_encoding: CharacterEncoding,
    commands: Arc<Mutex<Vec<String>>>,
) {
    let _ = control.write_all(b"220 fake FTP ready\r\n");
    let reader_stream = match control.try_clone() {
        Ok(stream) => stream,
        Err(_) => return,
    };
    let mut reader = BufReader::new(reader_stream);
    let mut data_listener: Option<TcpListener> = None;
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let command = line.trim_end_matches(['\r', '\n']).to_string();
        commands
            .lock()
            .expect("record command")
            .push(command.clone());
        let upper = command.to_ascii_uppercase();
        let (verb, _) = upper.split_once(' ').unwrap_or((upper.as_str(), ""));
        match verb {
            "USER" => {
                let response: &[u8] = match login {
                    FakeLogin::Direct => b"230 logged in without a password\r\n",
                    FakeLogin::PasswordRequired | FakeLogin::Reject => b"331 password required\r\n",
                };
                let _ = control.write_all(response);
            }
            "PASS" => {
                let response: &[u8] = if login == FakeLogin::Reject {
                    b"530 login incorrect\r\n"
                } else {
                    b"230 logged in\r\n"
                };
                let _ = control.write_all(response);
            }
            "FEAT" => {
                let response: &[u8] = if utf8 {
                    b"211-Features:\r\n UTF8\r\n211 End\r\n"
                } else {
                    b"211-Features:\r\n211 End\r\n"
                };
                let _ = control.write_all(response);
            }
            "OPTS" | "TYPE" => {
                let _ = control.write_all(b"200 ok\r\n");
            }
            "PWD" => {
                let _ = control.write_all(b"257 \"/\" is the current directory\r\n");
            }
            "PASV" => match TcpListener::bind("127.0.0.1:0") {
                Ok(listener) => {
                    let port = listener.local_addr().expect("data listener address").port();
                    data_listener = Some(listener);
                    // Deliberately advertise an address the client must ignore; the
                    // passive stream builder is expected to use the control peer.
                    let response = format!(
                        "227 Entering Passive Mode (10,0,0,1,{},{}).\r\n",
                        port / 256,
                        port % 256
                    );
                    let _ = control.write_all(response.as_bytes());
                }
                Err(_) => {
                    let _ = control.write_all(b"425 cannot open data connection\r\n");
                }
            },
            "EPSV" => match TcpListener::bind("127.0.0.1:0") {
                Ok(listener) => {
                    let port = listener.local_addr().expect("data listener address").port();
                    data_listener = Some(listener);
                    let response = format!("229 Entering Extended Passive Mode (|||{port}|)\r\n");
                    let _ = control.write_all(response.as_bytes());
                }
                Err(_) => {
                    let _ = control.write_all(b"425 cannot open data connection\r\n");
                }
            },
            "MLSD" => {
                if !mlsd_supported {
                    let _ = control.write_all(b"500 MLSD not supported\r\n");
                    continue;
                }
                send_listing(
                    &mut control,
                    &mut data_listener,
                    data_encoding,
                    &[
                        "type=dir;modify=20260101120000; sub",
                        "type=file;size=4; café.txt",
                    ],
                );
            }
            "LIST" => {
                send_listing(
                    &mut control,
                    &mut data_listener,
                    data_encoding,
                    &[
                        "drwxr-xr-x 2 user group 0 Jan 1 2026 sub",
                        "-rw-r--r-- 1 user group 4 Jan 1 2026 café.txt",
                    ],
                );
            }
            "RETR" => {
                send_listing_bytes(&mut control, &mut data_listener, b"test");
            }
            "STOR" => {
                receive_data(&mut control, &mut data_listener);
            }
            "RNFR" => {
                let _ = control.write_all(b"350 ready\r\n");
            }
            "RNTO" | "DELE" | "RMD" => {
                let _ = control.write_all(b"250 ok\r\n");
            }
            "MKD" => {
                let _ = control.write_all(b"257 \"/created\" created\r\n");
            }
            "MLST" => {
                let _ = control.write_all(b"500 MLST not supported\r\n");
            }
            "QUIT" => {
                let _ = control.write_all(b"221 bye\r\n");
                return;
            }
            _ => {
                let _ = control.write_all(b"502 not implemented\r\n");
            }
        }
    }
}

fn send_listing(
    control: &mut TcpStream,
    data_listener: &mut Option<TcpListener>,
    encoding: CharacterEncoding,
    lines: &[&str],
) {
    let _ = control.write_all(b"150 opening data connection\r\n");
    let Some(listener) = data_listener.take() else {
        let _ = control.write_all(b"425 data connection missing\r\n");
        return;
    };
    match listener.accept() {
        Ok((mut data, _)) => {
            for line in lines {
                let bytes = encoding.encode(line).expect("encode listing line");
                let _ = data.write_all(&bytes);
                let _ = data.write_all(b"\r\n");
            }
            let _ = data.flush();
            drop(data);
            let _ = control.write_all(b"226 transfer complete\r\n");
        }
        Err(_) => {
            let _ = control.write_all(b"425 data connection failed\r\n");
        }
    }
}

fn send_listing_bytes(
    control: &mut TcpStream,
    data_listener: &mut Option<TcpListener>,
    bytes: &[u8],
) {
    let _ = control.write_all(b"150 opening data connection\r\n");
    let Some(listener) = data_listener.take() else {
        let _ = control.write_all(b"425 data connection missing\r\n");
        return;
    };
    match listener.accept() {
        Ok((mut data, _)) => {
            let _ = data.write_all(bytes);
            let _ = data.flush();
            drop(data);
            let _ = control.write_all(b"226 transfer complete\r\n");
        }
        Err(_) => {
            let _ = control.write_all(b"425 data connection failed\r\n");
        }
    }
}

fn receive_data(control: &mut TcpStream, data_listener: &mut Option<TcpListener>) {
    let _ = control.write_all(b"150 opening data connection\r\n");
    let Some(listener) = data_listener.take() else {
        let _ = control.write_all(b"425 data connection missing\r\n");
        return;
    };
    match listener.accept() {
        Ok((mut data, _)) => {
            let mut buffer = Vec::new();
            let _ = std::io::Read::read_to_end(&mut data, &mut buffer);
            let _ = control.write_all(b"226 transfer complete\r\n");
        }
        Err(_) => {
            let _ = control.write_all(b"425 data connection failed\r\n");
        }
    }
}

#[test]
fn auto_detection_uses_feat_before_paths_and_rewrites_pasv_ip() {
    let server = FakeServer::start(
        true,
        true,
        FakeLogin::PasswordRequired,
        CharacterEncoding::Utf8,
    );
    let service = FtpFileService::connect_with_local_encoding(
        server.config(FtpFilenameEncodingMode::Auto),
        FtpLogin::anonymous(""),
        CharacterEncoding::Gbk,
    )
    .expect("connect to fake FTP server");

    assert_eq!(service.encoding(), CharacterEncoding::Utf8);
    let entries = service.list_dir("/").expect("list root");
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>(),
        vec!["sub", "café.txt"]
    );

    let commands = server.commands();
    let feat = commands
        .iter()
        .position(|command| command.eq_ignore_ascii_case("FEAT"))
        .expect("FEAT was sent");
    let pwd = commands
        .iter()
        .position(|command| command.eq_ignore_ascii_case("PWD"))
        .expect("PWD was sent");
    assert!(feat < pwd, "FEAT must precede path commands: {commands:?}");
    assert!(
        commands[..feat]
            .iter()
            .all(|command| !command.to_ascii_uppercase().starts_with("OPTS")),
        "OPTS must not be used for auto detection: {commands:?}"
    );
}

#[test]
fn ascii_mode_sets_the_ascii_transfer_type() {
    let server = FakeServer::start(
        true,
        true,
        FakeLogin::PasswordRequired,
        CharacterEncoding::Utf8,
    );
    let mut config = server.config(FtpFilenameEncodingMode::Auto);
    config.ascii_mode = true;
    FtpFileService::connect_with_local_encoding(
        config,
        FtpLogin::anonymous(""),
        CharacterEncoding::Utf8,
    )
    .expect("connect to fake FTP server");
    assert!(
        server
            .commands()
            .iter()
            .any(|command| command.eq_ignore_ascii_case("TYPE A")
                || command.eq_ignore_ascii_case("TYPE A N")),
        "ASCII mode must ask for the ASCII transfer type: {:?}",
        server.commands()
    );
}

#[test]
fn binary_mode_is_the_default_transfer_type() {
    let server = FakeServer::start(
        true,
        true,
        FakeLogin::PasswordRequired,
        CharacterEncoding::Utf8,
    );
    FtpFileService::connect_with_local_encoding(
        server.config(FtpFilenameEncodingMode::Auto),
        FtpLogin::anonymous(""),
        CharacterEncoding::Utf8,
    )
    .expect("connect to fake FTP server");
    assert!(
        server
            .commands()
            .iter()
            .any(|command| command.eq_ignore_ascii_case("TYPE I")),
        "binary mode must remain the default: {:?}",
        server.commands()
    );
}

#[test]
fn auto_without_utf8_uses_the_host_encoding() {
    let server = FakeServer::start(
        false,
        true,
        FakeLogin::PasswordRequired,
        CharacterEncoding::Gbk,
    );
    let service = FtpFileService::connect_with_local_encoding(
        server.config(FtpFilenameEncodingMode::Auto),
        FtpLogin::anonymous("anonymous"),
        CharacterEncoding::Gbk,
    )
    .expect("connect to fake FTP server");

    assert_eq!(service.encoding(), CharacterEncoding::Gbk);
    let entries = service.list_dir("/").expect("list root");
    assert!(entries.iter().any(|entry| entry.name == "café.txt"));
}

#[test]
fn custom_windows_1252_decodes_western_names() {
    let server = FakeServer::start(
        false,
        true,
        FakeLogin::PasswordRequired,
        CharacterEncoding::Windows1252,
    );
    let mut config = server.config(FtpFilenameEncodingMode::Custom);
    config.filename_encoding = "Windows-1252".to_string();
    let service = FtpFileService::connect_with_local_encoding(
        config,
        FtpLogin::anonymous(""),
        CharacterEncoding::Utf8,
    )
    .expect("connect to fake FTP server");

    assert_eq!(service.encoding(), CharacterEncoding::Windows1252);
    let entries = service.list_dir("/").expect("list root");
    assert!(entries.iter().any(|entry| entry.name == "café.txt"));
}

#[test]
fn a_utf8_feat_that_lies_about_the_names_is_decoded_and_adopted() {
    // The server advertises UTF-8 in FEAT but sends the host code page, which is
    // what a legacy Windows or NAS FTP service does.
    let server = FakeServer::start(
        true,
        true,
        FakeLogin::PasswordRequired,
        CharacterEncoding::Gbk,
    );
    let service = FtpFileService::connect_with_local_encoding(
        server.config(FtpFilenameEncodingMode::Auto),
        FtpLogin::anonymous(""),
        CharacterEncoding::Utf8,
    )
    .expect("connect to fake FTP server");

    assert_eq!(
        service.encoding(),
        CharacterEncoding::Utf8,
        "FEAT still decides the first guess"
    );
    let entries = service.list_dir("/").expect("list root despite the guess");
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>(),
        vec!["sub", "café.txt"]
    );
    assert_eq!(
        service.encoding(),
        CharacterEncoding::Gbk,
        "the listing proves the real encoding and it governs commands afterwards"
    );
    assert!(
        server
            .commands()
            .iter()
            .any(|command| command.eq_ignore_ascii_case("OPTS UTF8 OFF")),
        "the connection is told to stop sending UTF-8: {:?}",
        server.commands()
    );
}

#[test]
fn a_forced_encoding_is_never_second_guessed() {
    let server = FakeServer::start(
        false,
        true,
        FakeLogin::PasswordRequired,
        CharacterEncoding::Gbk,
    );
    let mut config = server.config(FtpFilenameEncodingMode::Custom);
    config.filename_encoding = "UTF-8".to_string();
    let service = FtpFileService::connect_with_local_encoding(
        config,
        FtpLogin::anonymous(""),
        CharacterEncoding::Utf8,
    )
    .expect("connect to fake FTP server");

    assert_eq!(service.encoding(), CharacterEncoding::Utf8);
    assert_eq!(
        service.list_dir("/").unwrap_err(),
        FtpError::UnsupportedEncoding,
        "an explicit choice has to keep failing loudly"
    );
    assert_eq!(service.encoding(), CharacterEncoding::Utf8);
}

#[test]
fn list_falls_back_when_mlsd_is_rejected() {
    let server = FakeServer::start(
        false,
        false,
        FakeLogin::PasswordRequired,
        CharacterEncoding::Utf8,
    );
    let service = FtpFileService::connect_with_local_encoding(
        server.config(FtpFilenameEncodingMode::Auto),
        FtpLogin::anonymous(""),
        CharacterEncoding::Utf8,
    )
    .expect("connect to fake FTP server");

    let entries = service.list_dir("/").expect("fallback listing");
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>(),
        vec!["sub", "café.txt"]
    );
}

#[test]
fn password_login_sends_empty_and_whitespace_secrets_without_becoming_anonymous() {
    for password in ["", "   ", " \t "] {
        let server = FakeServer::start(
            true,
            true,
            FakeLogin::PasswordRequired,
            CharacterEncoding::Utf8,
        );
        let _service = FtpFileService::connect_with_local_encoding(
            server.config(FtpFilenameEncodingMode::Auto),
            FtpLogin::password("ftp-user", password),
            CharacterEncoding::Utf8,
        )
        .expect("the server accepts the fixture password");
        let commands = server.commands();
        assert_eq!(
            &commands[..2],
            &["USER ftp-user".to_string(), format!("PASS {password}")]
        );
    }
}

#[test]
fn empty_password_rejection_is_a_password_authentication_failure() {
    let server = FakeServer::start(true, true, FakeLogin::Reject, CharacterEncoding::Utf8);
    let error = FtpFileService::connect_with_local_encoding(
        server.config(FtpFilenameEncodingMode::Auto),
        FtpLogin::password("ftp-user", ""),
        CharacterEncoding::Utf8,
    )
    .expect_err("the server rejects the empty password");
    assert_eq!(error, FtpError::AuthenticationFailed);
    assert_eq!(server.commands(), ["USER ftp-user", "PASS "]);
}

#[test]
fn anonymous_login_rejection_is_distinct_from_password_failure() {
    let server = FakeServer::start(true, true, FakeLogin::Reject, CharacterEncoding::Utf8);
    let error = FtpFileService::connect_with_local_encoding(
        server.config(FtpFilenameEncodingMode::Auto),
        FtpLogin::anonymous(""),
        CharacterEncoding::Utf8,
    )
    .expect_err("anonymous login should be rejected");
    assert_eq!(error, FtpError::AnonymousLoginRejected);

    let server = FakeServer::start(true, true, FakeLogin::Reject, CharacterEncoding::Utf8);
    let error = FtpFileService::connect_with_local_encoding(
        server.config(FtpFilenameEncodingMode::Auto),
        FtpLogin::password("user", "secret"),
        CharacterEncoding::Utf8,
    )
    .expect_err("password login should be rejected");
    assert_eq!(error, FtpError::AuthenticationFailed);
}

#[test]
fn anonymous_login_sends_the_anonymous_account_and_an_empty_password() {
    for (configured, sent) in [
        ("", "anonymous"),
        ("  ", "anonymous"),
        ("anonymous", "anonymous"),
        ("Anonymous", "Anonymous"),
        (" anonymous ", "anonymous"),
        ("ftp", "ftp"),
        ("FTP", "FTP"),
    ] {
        let server = FakeServer::start(
            true,
            true,
            FakeLogin::PasswordRequired,
            CharacterEncoding::Utf8,
        );
        let _service = FtpFileService::connect_with_local_encoding(
            server.config(FtpFilenameEncodingMode::Auto),
            FtpLogin::anonymous(configured),
            CharacterEncoding::Utf8,
        )
        .unwrap_or_else(|error| panic!("anonymous login failed for {configured:?}: {error}"));
        assert_eq!(
            &server.commands()[..2],
            &[format!("USER {sent}"), "PASS ".to_string()],
            "{configured:?}"
        );
    }
}

#[test]
fn anonymous_login_ignores_a_named_account_left_in_the_connection() {
    // Switching a saved connection to anonymous login keeps its old username;
    // sending that name makes servers answer 530 instead of the anonymous
    // account, which is what users saw as "FTP authentication failed".
    let server = FakeServer::start(
        true,
        true,
        FakeLogin::PasswordRequired,
        CharacterEncoding::Utf8,
    );
    let _service = FtpFileService::connect_with_local_encoding(
        server.config(FtpFilenameEncodingMode::Auto),
        FtpLogin::anonymous("deploy"),
        CharacterEncoding::Utf8,
    )
    .expect("anonymous login with a stale named account");
    assert_eq!(
        &server.commands()[..2],
        &["USER anonymous".to_string(), "PASS ".to_string()]
    );
}

#[test]
fn anonymous_login_accepts_a_server_that_logs_in_after_user() {
    let server = FakeServer::start(true, true, FakeLogin::Direct, CharacterEncoding::Utf8);
    let _service = FtpFileService::connect_with_local_encoding(
        server.config(FtpFilenameEncodingMode::Auto),
        FtpLogin::anonymous(""),
        CharacterEncoding::Utf8,
    )
    .expect("a 230 reply to USER completes the login");
    assert_eq!(server.commands()[0], "USER anonymous");
    assert!(
        !server
            .commands()
            .iter()
            .any(|command| command.starts_with("PASS")),
        "no password step is sent to a server that already logged in: {:?}",
        server.commands()
    );
}

#[test]
fn password_login_without_a_username_never_falls_back_to_anonymous() {
    for username in ["", "  "] {
        let error = FtpFileService::connect_with_local_encoding(
            FtpConfig::new("127.0.0.1"),
            FtpLogin::password(username, "fixture"),
            CharacterEncoding::Utf8,
        )
        .expect_err("a named login requires a username");
        assert_eq!(error, FtpError::UnsupportedSettings);
    }
    assert!(!FtpLogin::password("ftp", "fixture").is_anonymous());
}

#[test]
fn custom_encoding_is_validated_and_aliases_are_normalized() {
    let mut config = FtpConfig::new("127.0.0.1");
    config.filename_encoding_mode = FtpFilenameEncodingMode::Custom;
    config.filename_encoding = "cp1252".to_string();
    assert_eq!(
        config.resolve_filename_encoding(CharacterEncoding::Utf8, false),
        Ok(CharacterEncoding::Windows1252)
    );
    config.filename_encoding = "KOI8-R".to_string();
    assert_eq!(
        config.resolve_filename_encoding(CharacterEncoding::Utf8, false),
        Err(FtpError::UnsupportedEncoding)
    );
}

#[test]
fn download_and_upload_copy_bytes_through_the_file_copy_contract() {
    let server = FakeServer::start(
        false,
        true,
        FakeLogin::PasswordRequired,
        CharacterEncoding::Utf8,
    );
    let service = Arc::new(
        FtpFileService::connect_with_local_encoding(
            server.config(FtpFilenameEncodingMode::Auto),
            FtpLogin::anonymous(""),
            CharacterEncoding::Utf8,
        )
        .expect("connect to fake FTP server"),
    );
    let temp_dir =
        std::env::temp_dir().join(format!("nyaterm-ftp-transfer-{}", nyaterm_core::uuid()));
    std::fs::create_dir_all(&temp_dir).expect("create transfer directory");
    let options = SftpPathTransferOptions::new(
        SftpDuplicatePolicy::Overwrite,
        None,
        SftpTransferOptions::default(),
    );

    let local = temp_dir.join("café.txt");
    let progress = Arc::new(Mutex::new(Vec::new()));
    let download_progress = Arc::clone(&progress);
    let summary = FileCopyRequest {
        source: FileTransferEndpoint::Ftp {
            service: Arc::clone(&service),
            path: RemoteFilePath::new("/café.txt"),
        },
        destination: FileTransferEndpoint::Local(local.clone()),
        control: SftpTransferControl::new(),
        options: options.clone(),
    }
    .execute_with_progress(move |event| download_progress.lock().expect("progress").push(event))
    .expect("download through the FTP copy contract");
    assert_eq!(summary.bytes, 4);
    assert_eq!(std::fs::read(&local).expect("download body"), b"test");
    {
        let events = progress.lock().expect("progress");
        assert!(
            events
                .iter()
                .any(|event| event.total_bytes == Some(4) && event.item_count_total == Some(1)),
            "downloads must report totals for percentage progress: {events:?}"
        );
    }

    let upload_local = temp_dir.join("upload.txt");
    std::fs::write(&upload_local, b"hello").expect("write upload fixture");
    progress.lock().expect("progress").clear();
    let upload_progress = Arc::clone(&progress);
    let summary = FileCopyRequest {
        source: FileTransferEndpoint::Local(upload_local),
        destination: FileTransferEndpoint::Ftp {
            service,
            path: RemoteFilePath::new("/upload.txt"),
        },
        control: SftpTransferControl::new(),
        options,
    }
    .execute_with_progress(move |event| upload_progress.lock().expect("progress").push(event))
    .expect("upload through the FTP copy contract");
    assert_eq!(summary.bytes, 5);
    {
        let events = progress.lock().expect("progress");
        assert!(
            events
                .iter()
                .any(|event| event.total_bytes == Some(5) && event.item_count_total == Some(1)),
            "uploads must report totals for percentage progress: {events:?}"
        );
    }

    let commands = server.commands();
    assert!(
        commands.iter().any(|command| {
            command
                .to_ascii_uppercase()
                .starts_with("STOR /UPLOAD.TXT.NYATERM-PART-")
        }),
        "uploads must write a temporary sibling first: {commands:?}"
    );
    assert!(commands.iter().any(|command| command.starts_with("RNFR ")));
    assert!(
        commands
            .iter()
            .any(|command| command.starts_with("RNTO /upload.txt"))
    );

    let _ = std::fs::remove_dir_all(temp_dir);
}

#[derive(Clone)]
enum FakeNode {
    File(Vec<u8>),
    Directory,
    Symlink,
}

/// Stateful fake FTP server used by the recursive and cancellation tests.
#[derive(Default)]
struct TreeFaults {
    omit_modified: AtomicBool,
    reject_rest: AtomicBool,
    drop_download: AtomicUsize,
    drop_upload: AtomicUsize,
}
struct TreeServer {
    port: u16,
    commands: Arc<Mutex<Vec<String>>>,
    tree: Arc<Mutex<HashMap<String, FakeNode>>>,
    faults: Arc<TreeFaults>,
}

impl TreeServer {
    fn start(entries: Vec<(&str, FakeNode)>) -> Self {
        Self::start_connections(entries, 1)
    }
    fn start_connections(entries: Vec<(&str, FakeNode)>, count: usize) -> Self {
        Self::start_options(entries, count, false, false)
    }
    fn start_options(
        entries: Vec<(&str, FakeNode)>,
        count: usize,
        refuse_overwrite: bool,
        fail_cleanup: bool,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind tree FTP server");
        let port = listener.local_addr().expect("tree FTP address").port();
        let commands = Arc::new(Mutex::new(Vec::new()));
        let tree = Arc::new(Mutex::new(HashMap::new()));
        {
            let mut nodes = tree.lock().expect("tree state");
            nodes.insert("/".to_string(), FakeNode::Directory);
            for (path, node) in entries {
                nodes.insert(path.to_string(), node);
            }
        }
        let command_log = Arc::clone(&commands);
        let server_tree = Arc::clone(&tree);
        let faults = Arc::new(TreeFaults::default());
        let server_faults = faults.clone();
        thread::spawn(move || {
            for _ in 0..count {
                let Ok((control, _)) = listener.accept() else {
                    return;
                };
                let commands = command_log.clone();
                let tree = server_tree.clone();
                let faults = server_faults.clone();
                thread::spawn(move || {
                    serve_tree(
                        control,
                        commands,
                        tree,
                        refuse_overwrite,
                        fail_cleanup,
                        faults,
                    )
                });
            }
        });
        Self {
            port,
            commands,
            tree,
            faults,
        }
    }

    fn config(&self) -> FtpConfig {
        let mut config = FtpConfig::new("127.0.0.1");
        config.port = self.port;
        config
    }

    fn commands(&self) -> Vec<String> {
        self.commands.lock().expect("command log").clone()
    }

    fn contains(&self, path: &str) -> bool {
        self.tree.lock().expect("tree state").contains_key(path)
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        match self.tree.lock().expect("tree state").get(path) {
            Some(FakeNode::File(bytes)) => Some(bytes.clone()),
            _ => None,
        }
    }

    fn temporary_paths(&self) -> Vec<String> {
        self.tree
            .lock()
            .expect("tree state")
            .keys()
            .filter(|path| path.contains(".nyaterm-part-"))
            .cloned()
            .collect()
    }
}

fn connect_tree(server: &TreeServer) -> FtpFileService {
    FtpFileService::connect_with_local_encoding(
        server.config(),
        FtpLogin::anonymous(""),
        CharacterEncoding::Utf8,
    )
    .expect("connect to tree FTP server")
}

fn overwrite_options() -> SftpPathTransferOptions {
    SftpPathTransferOptions::new(
        SftpDuplicatePolicy::Overwrite,
        None,
        SftpTransferOptions::default(),
    )
    .with_staging_permissions(|_| Ok(()))
}

fn test_directory(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("nyaterm-ftp-{label}-{}", nyaterm_core::uuid()));
    std::fs::create_dir_all(&path).expect("create test directory");
    path
}

fn serve_tree(
    mut control: TcpStream,
    commands: Arc<Mutex<Vec<String>>>,
    tree: Arc<Mutex<HashMap<String, FakeNode>>>,
    refuse_overwrite: bool,
    fail_cleanup: bool,
    faults: Arc<TreeFaults>,
) {
    let _ = control.write_all(b"220 fake FTP ready\r\n");
    let reader_stream = match control.try_clone() {
        Ok(stream) => stream,
        Err(_) => return,
    };
    let mut reader = BufReader::new(reader_stream);
    let mut data_listener: Option<TcpListener> = None;
    let mut rename_from: Option<String> = None;
    let mut cwd = "/".to_string();
    let mut restart = 0usize;
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let command = line.trim_end_matches(['\r', '\n']).to_string();
        commands
            .lock()
            .expect("record command")
            .push(command.clone());
        let upper = command.to_ascii_uppercase();
        let (verb, _) = upper.split_once(' ').unwrap_or((upper.as_str(), ""));
        let argument = command
            .split_once(' ')
            .map(|(_, value)| value)
            .unwrap_or("");
        if !matches!(verb, "REST" | "RETR" | "STOR") {
            restart = 0;
        }
        match verb {
            "REST" => {
                if faults.reject_rest.load(Ordering::Acquire) {
                    let _ = control.write_all(b"502 REST unsupported\r\n");
                } else {
                    restart = argument.parse().unwrap();
                    let _ = control.write_all(b"350 restart accepted\r\n");
                }
            }
            "USER" => {
                let _ = control.write_all(b"331 password required\r\n");
            }
            "PASS" => {
                let _ = control.write_all(b"230 logged in\r\n");
            }
            "FEAT" => {
                let _ = control.write_all(b"211-Features:\r\n UTF8\r\n211 End\r\n");
            }
            "OPTS" | "TYPE" => {
                let _ = control.write_all(b"200 ok\r\n");
            }
            "PWD" => {
                let _ = control
                    .write_all(format!("257 \"{cwd}\" is the current directory\r\n").as_bytes());
            }
            "CWD" => {
                let path = normalize_tree_path(argument);
                if matches!(tree.lock().unwrap().get(&path), Some(FakeNode::Directory)) {
                    cwd = path;
                    let _ = control.write_all(b"250 directory changed\r\n");
                } else {
                    let _ = control.write_all(b"550 directory missing\r\n");
                }
            }
            "ABOR" => {
                let _ = control.write_all(b"226 aborted\r\n");
            }
            "NOOP" => {
                let _ = control.write_all(b"200 alive\r\n");
            }
            "PASV" => match TcpListener::bind("127.0.0.1:0") {
                Ok(listener) => {
                    let port = listener.local_addr().expect("data listener address").port();
                    data_listener = Some(listener);
                    let response = format!(
                        "227 Entering Passive Mode (10,0,0,1,{},{}).\r\n",
                        port / 256,
                        port % 256
                    );
                    let _ = control.write_all(response.as_bytes());
                }
                Err(_) => {
                    let _ = control.write_all(b"425 cannot open data connection\r\n");
                }
            },
            "EPSV" => match TcpListener::bind("127.0.0.1:0") {
                Ok(listener) => {
                    let port = listener.local_addr().expect("data listener address").port();
                    data_listener = Some(listener);
                    let response = format!("229 Entering Extended Passive Mode (|||{port}|)\r\n");
                    let _ = control.write_all(response.as_bytes());
                }
                Err(_) => {
                    let _ = control.write_all(b"425 cannot open data connection\r\n");
                }
            },
            "MLSD" | "LIST" => {
                let path = normalize_tree_path(argument);
                let machine = verb == "MLSD";
                let lines = tree_listing(&tree, &path, machine)
                    .into_iter()
                    .map(|line| {
                        if faults.omit_modified.load(Ordering::Acquire) {
                            line.replace("modify=20260101000000;", "")
                        } else {
                            line
                        }
                    })
                    .collect::<Vec<_>>();
                let references: Vec<&str> = lines.iter().map(String::as_str).collect();
                send_listing(
                    &mut control,
                    &mut data_listener,
                    CharacterEncoding::Utf8,
                    &references,
                );
            }
            "RETR" => {
                let path = normalize_tree_path(argument);
                let bytes = match tree.lock().expect("tree state").get(&path) {
                    Some(FakeNode::File(bytes)) => bytes.clone(),
                    _ => {
                        let _ = control.write_all(b"550 not found\r\n");
                        continue;
                    }
                };
                let offset = std::mem::take(&mut restart).min(bytes.len());
                let drop_after = faults.drop_download.swap(0, Ordering::AcqRel);
                if drop_after > 0 {
                    let _ = control.write_all(b"150 opening data\r\n");
                    if let Some(listener) = data_listener.take()
                        && let Ok((mut data, _)) = listener.accept()
                    {
                        let _ =
                            data.write_all(&bytes[offset..(offset + drop_after).min(bytes.len())]);
                    }
                    return;
                }
                if path == "/stalled" {
                    let _ = control.write_all(b"150 stalled data\r\n");
                    if let Some(listener) = data_listener.take()
                        && let Ok((mut socket, _)) = listener.accept()
                    {
                        let _ = socket.set_read_timeout(Some(Duration::from_secs(3)));
                        let _ = socket.read(&mut [0]);
                    }
                    let _ = control.write_all(b"226 finished\r\n");
                } else {
                    send_tree_body(&mut control, &mut data_listener, &bytes[offset..]);
                }
            }
            "STOR" => {
                let path = normalize_tree_path(argument);
                let drop_after = faults.drop_upload.swap(0, Ordering::AcqRel);
                let bytes = if drop_after > 0 {
                    let _ = control.write_all(b"150 opening data\r\n");
                    let mut bytes = vec![0; drop_after];
                    if let Some(listener) = data_listener.take()
                        && let Ok((mut data, _)) = listener.accept()
                    {
                        let _ = data.read_exact(&mut bytes);
                    }
                    bytes
                } else {
                    receive_tree_body(&mut control, &mut data_listener)
                };
                let offset = std::mem::take(&mut restart);
                let mut combined = match tree.lock().unwrap().get(&path) {
                    Some(FakeNode::File(old)) if offset <= old.len() => old[..offset].to_vec(),
                    _ => Vec::new(),
                };
                combined.extend_from_slice(&bytes);
                tree.lock()
                    .expect("tree state")
                    .insert(path, FakeNode::File(combined));
                if drop_after > 0 {
                    return;
                }
                let _ = control.write_all(b"226 transfer complete\r\n");
            }
            "RNFR" => {
                rename_from = Some(normalize_tree_path(argument));
                let _ = control.write_all(b"350 ready\r\n");
            }
            "RNTO" => {
                let target = normalize_tree_path(argument);
                if let Some(from) = rename_from.take() {
                    let mut nodes = tree.lock().expect("tree state");
                    if refuse_overwrite && nodes.contains_key(&target) {
                        let _ = control.write_all(b"550 overwrite denied\r\n");
                        continue;
                    }
                    if let Some(node) = nodes.remove(&from) {
                        nodes.insert(target.clone(), node);
                    }
                    let prefix = format!("{from}/");
                    let moved: Vec<(String, FakeNode)> = nodes
                        .iter()
                        .filter(|(path, _)| path.starts_with(&prefix))
                        .map(|(path, node)| (path.clone(), node.clone()))
                        .collect();
                    for (path, node) in moved {
                        nodes.remove(&path);
                        let suffix = &path[prefix.len()..];
                        nodes.insert(format!("{target}/{suffix}"), node);
                    }
                }
                let _ = control.write_all(b"250 ok\r\n");
            }
            "MKD" => {
                let path = normalize_tree_path(argument);
                tree.lock()
                    .expect("tree state")
                    .insert(path, FakeNode::Directory);
                let _ = control.write_all(b"257 \"/created\" created\r\n");
            }
            "RMD" | "DELE" => {
                let path = normalize_tree_path(argument);
                if fail_cleanup && path.contains(".nyaterm-backup-") {
                    let _ = control.write_all(b"550 cleanup denied\r\n");
                    continue;
                }
                tree.lock().expect("tree state").remove(&path);
                let _ = control.write_all(b"250 ok\r\n");
            }
            "MLST" => {
                let _ = control.write_all(b"500 MLST not supported\r\n");
            }
            "QUIT" => {
                let _ = control.write_all(b"221 bye\r\n");
                return;
            }
            _ => {
                let _ = control.write_all(b"502 not implemented\r\n");
            }
        }
    }
}

fn normalize_tree_path(argument: &str) -> String {
    let trimmed = argument.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        "/".to_string()
    } else if trimmed.starts_with('/') {
        trimmed.to_string()
    } else {
        format!("/{trimmed}")
    }
}

fn tree_listing(
    tree: &Arc<Mutex<HashMap<String, FakeNode>>>,
    path: &str,
    machine: bool,
) -> Vec<String> {
    let nodes = tree.lock().expect("tree state");
    let mut entries: Vec<(String, FakeNode)> = nodes
        .iter()
        .filter(|(candidate, _)| *candidate != "/" && tree_parent(candidate) == path)
        .map(|(candidate, node)| {
            let name = candidate
                .rsplit('/')
                .next()
                .unwrap_or(candidate)
                .to_string();
            (name, node.clone())
        })
        .collect();
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    entries
        .into_iter()
        .map(|(name, node)| match node {
            FakeNode::Directory => {
                if machine {
                    format!("type=dir; {name}")
                } else {
                    format!("drwxr-xr-x 2 user group 0 Jan 1 2026 {name}")
                }
            }
            FakeNode::File(bytes) => {
                if machine {
                    format!(
                        "type=file;size={};modify=20260101000000; {name}",
                        bytes.len()
                    )
                } else {
                    format!("-rw-r--r-- 1 user group {} Jan 1 2026 {name}", bytes.len())
                }
            }
            FakeNode::Symlink => {
                if machine {
                    format!("type=OS.unix=symlink; {name}")
                } else {
                    format!("lrwxrwxrwx 1 user group 0 Jan 1 2026 {name}")
                }
            }
        })
        .collect()
}

fn tree_parent(path: &str) -> String {
    match path.rsplit_once('/') {
        Some(("", _)) | None => "/".to_string(),
        Some((parent, _)) => parent.to_string(),
    }
}

fn send_tree_body(control: &mut TcpStream, data_listener: &mut Option<TcpListener>, bytes: &[u8]) {
    let _ = control.write_all(b"150 opening data connection\r\n");
    let Some(listener) = data_listener.take() else {
        let _ = control.write_all(b"425 data connection missing\r\n");
        return;
    };
    match listener.accept() {
        Ok((mut data, _)) => {
            // A cancelled transfer stops reading, so bound each write.
            let _ = data.set_write_timeout(Some(Duration::from_millis(250)));
            for chunk in bytes.chunks(8 * 1024) {
                if data.write_all(chunk).is_err() {
                    break;
                }
            }
            let _ = data.flush();
            drop(data);
            let _ = control.write_all(b"226 transfer complete\r\n");
        }
        Err(_) => {
            let _ = control.write_all(b"425 data connection failed\r\n");
        }
    }
}

fn receive_tree_body(control: &mut TcpStream, data_listener: &mut Option<TcpListener>) -> Vec<u8> {
    let _ = control.write_all(b"150 opening data connection\r\n");
    let Some(listener) = data_listener.take() else {
        let _ = control.write_all(b"425 data connection missing\r\n");
        return Vec::new();
    };
    match listener.accept() {
        Ok((mut data, _)) => {
            let mut buffer = Vec::new();
            let _ = data.read_to_end(&mut buffer);
            buffer
        }
        Err(_) => Vec::new(),
    }
}

#[test]
fn recursive_download_preserves_nested_structure() {
    let server = TreeServer::start(vec![
        ("/tree", FakeNode::Directory),
        ("/tree/a.txt", FakeNode::File(b"alpha".to_vec())),
        ("/tree/nested", FakeNode::Directory),
        ("/tree/nested/b.txt", FakeNode::File(b"beta!".to_vec())),
    ]);
    let service = Arc::new(connect_tree(&server));
    let root = test_directory("recursive-download");
    let destination = root.join("tree");

    let summary = FileCopyRequest {
        source: FileTransferEndpoint::Ftp {
            service,
            path: RemoteFilePath::new("/tree"),
        },
        destination: FileTransferEndpoint::Local(destination.clone()),
        control: SftpTransferControl::new(),
        options: overwrite_options(),
    }
    .execute()
    .expect("recursive download");

    assert_eq!(summary.bytes, 10);
    assert_eq!(
        std::fs::read(destination.join("a.txt")).expect("nested root file"),
        b"alpha"
    );
    assert_eq!(
        std::fs::read(destination.join("nested").join("b.txt")).expect("nested file"),
        b"beta!"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn recursive_upload_preserves_nested_structure() {
    let server = TreeServer::start(Vec::new());
    let service = Arc::new(connect_tree(&server));
    let root = test_directory("recursive-upload");
    std::fs::create_dir_all(root.join("tree").join("nested")).expect("local tree");
    std::fs::write(root.join("tree").join("a.txt"), b"alpha").expect("local file");
    std::fs::write(root.join("tree").join("nested").join("b.txt"), b"beta!")
        .expect("local nested file");

    let summary = FileCopyRequest {
        source: FileTransferEndpoint::Local(root.join("tree")),
        destination: FileTransferEndpoint::Ftp {
            service,
            path: RemoteFilePath::new("/tree"),
        },
        control: SftpTransferControl::new(),
        options: overwrite_options(),
    }
    .execute()
    .expect("recursive upload");

    assert_eq!(summary.bytes, 10);
    assert_eq!(server.read("/tree/a.txt").as_deref(), Some(&b"alpha"[..]));
    assert_eq!(
        server.read("/tree/nested/b.txt").as_deref(),
        Some(&b"beta!"[..])
    );
    assert!(
        server
            .commands()
            .iter()
            .any(|command| command.eq_ignore_ascii_case("MKD /tree/nested"))
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn recursive_remote_copy_preserves_nested_structure() {
    let server = TreeServer::start(vec![
        ("/tree", FakeNode::Directory),
        ("/tree/a.txt", FakeNode::File(b"alpha".to_vec())),
        ("/tree/nested", FakeNode::Directory),
        ("/tree/nested/b.txt", FakeNode::File(b"beta!".to_vec())),
    ]);
    let service = Arc::new(connect_tree(&server));

    let summary = FileCopyRequest {
        source: FileTransferEndpoint::Ftp {
            service: Arc::clone(&service),
            path: RemoteFilePath::new("/tree"),
        },
        destination: FileTransferEndpoint::Ftp {
            service,
            path: RemoteFilePath::new("/copy"),
        },
        control: SftpTransferControl::new(),
        options: overwrite_options(),
    }
    .execute()
    .expect("recursive remote copy");

    assert_eq!(summary.bytes, 10);
    assert_eq!(server.read("/copy/a.txt").as_deref(), Some(&b"alpha"[..]));
    assert_eq!(
        server.read("/copy/nested/b.txt").as_deref(),
        Some(&b"beta!"[..])
    );
}

struct PerChildResolver;

impl SftpDuplicateResolver for PerChildResolver {
    fn resolve_duplicate(
        &self,
        request: &SftpDuplicateRequest,
    ) -> Result<SftpDuplicateDecision, String> {
        if request.is_directory {
            return Ok(SftpDuplicateDecision::Overwrite);
        }
        let name = request
            .target_path
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(request.target_path.as_str());
        match name {
            "a.txt" => Ok(SftpDuplicateDecision::Skip),
            "b.txt" => Ok(SftpDuplicateDecision::Rename),
            _ => Ok(SftpDuplicateDecision::Overwrite),
        }
    }
}

#[test]
fn duplicate_policy_applies_to_each_recursive_child() {
    let server = TreeServer::start(vec![
        ("/tree", FakeNode::Directory),
        ("/tree/a.txt", FakeNode::File(b"new-a".to_vec())),
        ("/tree/b.txt", FakeNode::File(b"new-b".to_vec())),
    ]);
    let service = Arc::new(connect_tree(&server));
    let root = test_directory("recursive-policy");
    let destination = root.join("tree");
    std::fs::create_dir_all(&destination).expect("existing destination tree");
    std::fs::write(destination.join("a.txt"), b"old-a").expect("existing file");
    std::fs::write(destination.join("b.txt"), b"old-b").expect("existing file");

    let options = SftpPathTransferOptions::new(
        SftpDuplicatePolicy::Ask,
        Some(Arc::new(PerChildResolver)),
        SftpTransferOptions::default(),
    );
    FileCopyRequest {
        source: FileTransferEndpoint::Ftp {
            service,
            path: RemoteFilePath::new("/tree"),
        },
        destination: FileTransferEndpoint::Local(destination.clone()),
        control: SftpTransferControl::new(),
        options,
    }
    .execute()
    .expect("recursive download with per-child decisions");

    assert_eq!(
        std::fs::read(destination.join("a.txt")).expect("skipped file"),
        b"old-a"
    );
    assert_eq!(
        std::fs::read(destination.join("b.txt")).expect("renamed source"),
        b"old-b"
    );
    assert_eq!(
        std::fs::read(destination.join("b (1).txt")).expect("renamed copy"),
        b"new-b"
    );
    assert!(!destination.join("a (1).txt").exists());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn recursive_delete_removes_children_without_following_symlinks() {
    let server = TreeServer::start(vec![
        ("/dir", FakeNode::Directory),
        ("/dir/a.txt", FakeNode::File(b"a".to_vec())),
        ("/dir/nested", FakeNode::Directory),
        ("/dir/nested/b.txt", FakeNode::File(b"b".to_vec())),
        ("/dir/link", FakeNode::Symlink),
    ]);
    let service = Arc::new(connect_tree(&server));
    let browser = FileBrowserService::Ftp(Arc::clone(&service));

    browser
        .delete_remote_path(&RemoteFilePath::new("/dir"))
        .expect("recursive delete");

    assert!(!server.contains("/dir"));
    assert!(!server.contains("/dir/a.txt"));
    assert!(!server.contains("/dir/nested"));
    assert!(!server.contains("/dir/nested/b.txt"));
    let commands = server.commands();
    assert!(
        commands
            .iter()
            .any(|command| command.eq_ignore_ascii_case("DELE /dir/link")),
        "symlinks must be deleted, not traversed: {commands:?}"
    );
    assert!(
        !commands
            .iter()
            .any(|command| command.eq_ignore_ascii_case("MLSD /dir/link")),
        "symlinks must not be listed during deletion: {commands:?}"
    );
    assert!(
        commands
            .iter()
            .any(|command| command.eq_ignore_ascii_case("RMD /dir")),
        "the directory itself must be removed last: {commands:?}"
    );
}

#[test]
fn cancelled_download_removes_partial_file() {
    let server = TreeServer::start(vec![("/big.bin", FakeNode::File(vec![0x5a; 512 * 1024]))]);
    let service = Arc::new(connect_tree(&server));
    let root = test_directory("cancel-download");
    let destination = root.join("big.bin");
    let control = SftpTransferControl::new();
    let cancel = control.clone();
    let triggered = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&triggered);

    let error = FileCopyRequest {
        source: FileTransferEndpoint::Ftp {
            service,
            path: RemoteFilePath::new("/big.bin"),
        },
        destination: FileTransferEndpoint::Local(destination.clone()),
        control,
        options: overwrite_options(),
    }
    .execute_with_progress(move |_| {
        if !flag.swap(true, Ordering::SeqCst) {
            cancel.cancel();
        }
    })
    .expect_err("download must be cancelled");

    assert_eq!(error.to_string(), SFTP_TRANSFER_CANCELLED);
    assert!(
        !destination.exists(),
        "cancelled downloads must not publish a file"
    );
    assert!(
        !root.join(".big.bin.nyaterm-part").exists(),
        "cancelled downloads must clean their temporary file"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn cancelled_upload_removes_partial_remote_file() {
    let server = TreeServer::start(Vec::new());
    let service = Arc::new(connect_tree(&server));
    let root = test_directory("cancel-upload");
    let source = root.join("big.bin");
    std::fs::write(&source, vec![0x33; 512 * 1024]).expect("local upload fixture");
    let control = SftpTransferControl::new();
    let cancel = control.clone();
    let triggered = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&triggered);

    let error = FileCopyRequest {
        source: FileTransferEndpoint::Local(source),
        destination: FileTransferEndpoint::Ftp {
            service,
            path: RemoteFilePath::new("/big.bin"),
        },
        control,
        options: overwrite_options(),
    }
    .execute_with_progress(move |_| {
        if !flag.swap(true, Ordering::SeqCst) {
            cancel.cancel();
        }
    })
    .expect_err("upload must be cancelled");

    assert_eq!(error.to_string(), SFTP_TRANSFER_CANCELLED);
    assert!(
        !server.contains("/big.bin"),
        "cancelled uploads must not publish a destination"
    );
    assert!(
        server.temporary_paths().is_empty(),
        "cancelled uploads must delete their remote temporary file: {:?}",
        server.temporary_paths()
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn separate_connections_to_the_same_ftp_endpoint_reject_self_and_descendant_copies() {
    let server = TreeServer::start_connections(
        vec![
            ("/tree", FakeNode::Directory),
            ("/tree/file", FakeNode::File(b"old".to_vec())),
        ],
        2,
    );
    let first = Arc::new(connect_tree(&server));
    let second = Arc::new(connect_tree(&server));
    for (source, destination) in [("/tree", "/tree/new"), ("/tree/file", "/tree/../tree/file")] {
        assert!(
            FileCopyRequest {
                source: FileTransferEndpoint::Ftp {
                    service: first.clone(),
                    path: RemoteFilePath::new(source)
                },
                destination: FileTransferEndpoint::Ftp {
                    service: second.clone(),
                    path: RemoteFilePath::new(destination)
                },
                control: SftpTransferControl::new(),
                options: overwrite_options(),
            }
            .execute()
            .is_err()
        );
    }
    assert!(
        !server
            .commands()
            .iter()
            .any(|command| command.starts_with("STOR ") || command.starts_with("MKD "))
    );
    assert_eq!(server.read("/tree/file").unwrap(), b"old");
}

#[test]
fn ftp_and_adb_copy_both_directions_using_a_private_per_file_workspace() {
    let ftp = TreeServer::start(vec![("/file", FakeNode::File(vec![42; 256 * 1024]))]);
    let service = Arc::new(connect_tree(&ftp));
    let adb = crate::adb::test_support::AdbFixture::new();
    let workspaces = Arc::new(Mutex::new(Vec::new()));
    let record = workspaces.clone();
    let options = overwrite_options().with_staging_permissions(move |path| {
        record.lock().unwrap().push(path.to_path_buf());
        Ok(())
    });
    let source = FileTransferEndpoint::Ftp {
        service: service.clone(),
        path: RemoteFilePath::new("/file"),
    };
    let destination = FileTransferEndpoint::Adb {
        service: adb.service.clone(),
        path: RemoteFilePath::new("/device/file"),
    };
    let events = Arc::new(Mutex::new(Vec::new()));
    let log = events.clone();
    let summary = FileCopyRequest {
        source: source.clone(),
        destination: destination.clone(),
        control: SftpTransferControl::new(),
        options: options.clone(),
    }
    .execute_with_progress(move |value| log.lock().unwrap().push(value))
    .unwrap();
    assert_eq!(summary.bytes, 256 * 1024);
    assert!(summary.used_local_staging);
    let events = events.lock().unwrap();
    assert!(
        events
            .windows(2)
            .all(|pair| pair[0].bytes_transferred <= pair[1].bytes_transferred)
    );
    assert_eq!(events.last().unwrap().bytes_transferred, 512 * 1024);
    assert_eq!(
        events.last().unwrap().item_count_completed,
        events.last().unwrap().item_count_total
    );
    drop(events);
    FileCopyRequest {
        source: destination,
        destination: FileTransferEndpoint::Ftp {
            service,
            path: RemoteFilePath::new("/back"),
        },
        control: SftpTransferControl::new(),
        options,
    }
    .execute()
    .unwrap();
    assert_eq!(ftp.read("/back").unwrap(), vec![42; 256 * 1024]);
    let workspaces = workspaces.lock().unwrap();
    assert_eq!(workspaces.len(), 2);
    assert!(workspaces.iter().all(|path| !path.exists()));
}

#[test]
fn rejected_private_staging_permissions_prevent_reading_remote_contents() {
    let ftp = TreeServer::start(vec![("/file", FakeNode::File(b"private".to_vec()))]);
    let service = Arc::new(connect_tree(&ftp));
    let adb = crate::adb::test_support::AdbFixture::new();
    assert!(
        FileCopyRequest {
            source: FileTransferEndpoint::Ftp {
                service,
                path: RemoteFilePath::new("/file")
            },
            destination: FileTransferEndpoint::Adb {
                service: adb.service.clone(),
                path: RemoteFilePath::new("/device/file")
            },
            control: SftpTransferControl::new(),
            options: overwrite_options()
                .with_staging_permissions(|_| anyhow::bail!("fixture ACL denial")),
        }
        .execute()
        .is_err()
    );
    assert!(
        !ftp.commands()
            .iter()
            .any(|command| command.starts_with("RETR "))
    );
    assert_eq!(adb.device.lock().unwrap().sends, 0);
}

#[test]
fn ftp_probe_returns_only_the_prefix_and_preserves_the_total_size() {
    let ftp = TreeServer::start(vec![("/file", FakeNode::File(vec![42; 32000]))]);
    let browser = FileBrowserService::Ftp(Arc::new(connect_tree(&ftp)));
    let sample = browser
        .read_file_prefix_path(&RemoteFilePath::new("/file"), &SftpTransferControl::new())
        .unwrap();
    assert_eq!(sample.size, 32000);
    assert_eq!(sample.prefix, vec![42; 8192]);
}

#[test]
fn bounded_preview_stops_before_publishing_excess_bytes() {
    struct Counter(usize);
    impl Write for Counter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 += bytes.len();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let ftp = TreeServer::start(vec![("/file", FakeNode::File(vec![42; 2 * 1024 * 1024]))]);
    let service = connect_tree(&ftp);
    let mut counter = Counter(0);
    assert_eq!(
        service.retrieve(
            "/file",
            &mut counter,
            Some(1024),
            &SftpTransferControl::new(),
            |_| Ok(())
        ),
        Err(FtpError::LimitExceeded)
    );
    assert!(counter.0 <= 1024);
}

#[test]
fn ftp_editor_detects_same_length_content_changes_before_safe_save() {
    let ftp = TreeServer::start(vec![("/file", FakeNode::File(b"old".to_vec()))]);
    let service = Arc::new(connect_tree(&ftp));
    let browser = FileBrowserService::Ftp(service);
    let path = RemoteFilePath::new("/file");
    let document = browser.read_text_document_path(&path, 100).unwrap();
    ftp.tree
        .lock()
        .unwrap()
        .insert("/file".into(), FakeNode::File(b"new".to_vec()));
    assert!(matches!(
        browser
            .write_text_document_path(&path, "edit", Some(&document.revision), false)
            .unwrap(),
        crate::remote_file::RemoteTextWriteResult::Conflict
    ));
    assert_eq!(ftp.read("/file").unwrap(), b"new");
    assert!(matches!(
        browser
            .write_text_document_path(&path, "edit", None, true)
            .unwrap(),
        crate::remote_file::RemoteTextWriteResult::Saved { .. }
    ));
    assert_eq!(ftp.read("/file").unwrap(), b"edit");
    assert!(ftp.temporary_paths().is_empty());
}

#[test]
fn unknown_security_settings_are_rejected_without_downgrading_to_plain_ftp() {
    use crate::ftp::{FtpSecurityMode, FtpTlsVersion};
    assert!(FtpSecurityMode::parse("future-secure-mode").is_err());
    assert!(FtpTlsVersion::parse("tls99").is_err());
    assert_eq!(FtpSecurityMode::parse("").unwrap(), FtpSecurityMode::None);
    assert_eq!(FtpTlsVersion::parse("").unwrap(), FtpTlsVersion::Auto);
}

#[test]
fn cancelling_a_stalled_greeting_interrupts_the_connect_attempt() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut config = FtpConfig::new("127.0.0.1");
    config.port = listener.local_addr().unwrap().port();
    let cancel = Arc::new(AtomicBool::new(false));
    let check = cancel.clone();
    let (ready, accepted) = std::sync::mpsc::channel();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        ready.send(()).unwrap();
        let mut byte = [0];
        let _ = stream.read(&mut byte);
    });
    let worker = thread::spawn(move || {
        FtpFileService::connect_with_cancel(config, FtpLogin::anonymous(""), move || {
            check.load(Ordering::Acquire)
        })
    });
    accepted.recv_timeout(Duration::from_secs(3)).unwrap();
    let start = std::time::Instant::now();
    cancel.store(true, Ordering::Release);
    assert!(matches!(
        worker.join().unwrap(),
        Err(FtpError::Cancelled) | Err(FtpError::Connection)
    ));
    assert!(start.elapsed() < Duration::from_secs(2));
    server.join().unwrap();
}

pub(crate) fn assert_remote_roundtrip(
    remote: Arc<crate::remote_file::RemoteFileService>,
    target: &str,
) {
    let payload = vec![91; 256 * 1024];
    let ftp = TreeServer::start(vec![("/file", FakeNode::File(payload.clone()))]);
    let service = Arc::new(connect_tree(&ftp));
    let destination = FileTransferEndpoint::Remote {
        service: remote,
        path: RemoteFilePath::new(target),
    };
    let uploaded = FileCopyRequest {
        source: FileTransferEndpoint::Ftp {
            service: service.clone(),
            path: RemoteFilePath::new("/file"),
        },
        destination: destination.clone(),
        control: SftpTransferControl::new(),
        options: overwrite_options(),
    }
    .execute()
    .unwrap();
    assert_eq!(uploaded.bytes, payload.len() as u64);
    assert!(uploaded.used_local_staging);
    let downloaded = FileCopyRequest {
        source: destination,
        destination: FileTransferEndpoint::Ftp {
            service,
            path: RemoteFilePath::new("/back"),
        },
        control: SftpTransferControl::new(),
        options: overwrite_options(),
    }
    .execute()
    .unwrap();
    assert_eq!(downloaded.bytes, payload.len() as u64);
    assert_eq!(ftp.read("/back").unwrap(), payload);
}

#[test]
fn configured_connect_timeout_also_bounds_a_stalled_greeting() {
    for security_mode in [
        crate::ftp::FtpSecurityMode::None,
        crate::ftp::FtpSecurityMode::Implicit,
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut config = FtpConfig::new("127.0.0.1");
        config.port = listener.local_addr().unwrap().port();
        config.security_mode = security_mode;
        config.connect_timeout = Duration::from_millis(80);
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0; 4096];
            while matches!(stream.read(&mut buffer), Ok(n) if n > 0) {}
        });
        let start = std::time::Instant::now();
        assert!(matches!(
            FtpFileService::connect(config, FtpLogin::anonymous("")),
            Err(FtpError::Timeout)
        ));
        assert!(start.elapsed() < Duration::from_secs(2));
        server.join().unwrap();
    }
}

fn wait_for_retrieve(server: &TreeServer) {
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while !server
        .commands()
        .iter()
        .any(|command| command == "RETR /stalled")
    {
        assert!(std::time::Instant::now() < deadline);
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn cancellation_interrupts_a_stalled_data_read_and_preserves_the_original() {
    let server = TreeServer::start(vec![("/stalled", FakeNode::File(b"server".to_vec()))]);
    let service = Arc::new(connect_tree(&server));
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("file");
    std::fs::write(&target, b"original").unwrap();
    let request = FileCopyRequest {
        source: FileTransferEndpoint::Ftp {
            service: service.clone(),
            path: RemoteFilePath::new("/stalled"),
        },
        destination: FileTransferEndpoint::Local(target.clone()),
        control: SftpTransferControl::new(),
        options: overwrite_options(),
    };
    let cancel = request.control.clone();
    let (send, receive) = std::sync::mpsc::channel();
    let worker = thread::spawn(move || {
        let _ = send.send(request.execute());
    });
    wait_for_retrieve(&server);
    cancel.cancel();
    let result = receive.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(result.unwrap_err().to_string(), SFTP_TRANSFER_CANCELLED);
    assert_eq!(std::fs::read(target).unwrap(), b"original");
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    worker.join().unwrap();
}

#[test]
fn waiting_for_the_control_mutex_can_be_cancelled_and_disconnect_wakes_the_owner() {
    let server = TreeServer::start(vec![("/stalled", FakeNode::File(b"server".to_vec()))]);
    let service = Arc::new(connect_tree(&server));
    let owner = service.clone();
    let (send, receive) = std::sync::mpsc::channel();
    let worker = thread::spawn(move || {
        let result = owner.read_file_bytes_limited("/stalled", 10);
        let _ = send.send(result);
    });
    wait_for_retrieve(&server);
    let control = SftpTransferControl::new();
    control.cancel();
    assert_eq!(
        service.retrieve("/stalled", &mut Vec::new(), None, &control, |_| Ok(())),
        Err(FtpError::Cancelled)
    );
    // The public copy path must also cancel while its initial metadata probe
    // waits behind another transfer, before it creates any local output.
    let root = tempfile::tempdir().unwrap();
    let request = FileCopyRequest {
        source: FileTransferEndpoint::Ftp {
            service: service.clone(),
            path: RemoteFilePath::new("/stalled"),
        },
        destination: FileTransferEndpoint::Local(root.path().join("file")),
        control: SftpTransferControl::new(),
        options: overwrite_options(),
    };
    let cancel = request.control.clone();
    let (copy_send, copy_receive) = std::sync::mpsc::channel();
    let copy_worker = thread::spawn(move || {
        let _ = copy_send.send(request.execute());
    });
    assert!(
        copy_receive
            .recv_timeout(Duration::from_millis(50))
            .is_err()
    );
    cancel.cancel();
    assert!(
        copy_receive
            .recv_timeout(Duration::from_secs(2))
            .unwrap()
            .is_err()
    );
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
    copy_worker.join().unwrap();
    service.disconnect();
    assert!(
        receive
            .recv_timeout(Duration::from_secs(2))
            .unwrap()
            .is_err()
    );
    assert!(!service.is_available());
    worker.join().unwrap();
}

#[test]
fn ftp_upload_returns_success_with_a_retained_backup_after_cleanup_refusal() {
    let server = TreeServer::start_options(
        vec![("/file", FakeNode::File(b"old".to_vec()))],
        1,
        true,
        true,
    );
    let service = Arc::new(connect_tree(&server));
    let browser = FileBrowserService::Ftp(service);
    let local = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(local.path(), b"new").unwrap();
    let summary = browser
        .upload_path_with_progress_and_path_options(
            local.path().to_path_buf(),
            "/file",
            SftpTransferControl::new(),
            overwrite_options(),
            |_| {},
        )
        .unwrap();
    assert!(!summary.skipped);
    assert_eq!(summary.bytes, 3);
    assert_eq!(summary.retained_backups.len(), 1);
    assert_eq!(server.read("/file").unwrap(), b"new");
    assert_eq!(server.read(&summary.retained_backups[0]).unwrap(), b"old");
    assert!(server.temporary_paths().is_empty());
}

#[test]
fn cancelling_after_uploading_a_chunk_keeps_the_old_destination() {
    let server = TreeServer::start(vec![("/file", FakeNode::File(b"original".to_vec()))]);
    let service = Arc::new(connect_tree(&server));
    let local = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(local.path(), vec![42; 256 * 1024]).unwrap();
    let control = SftpTransferControl::new();
    let cancel = control.clone();
    let result = FileCopyRequest {
        source: FileTransferEndpoint::Local(local.path().to_path_buf()),
        destination: FileTransferEndpoint::Ftp {
            service,
            path: RemoteFilePath::new("/file"),
        },
        control,
        options: overwrite_options(),
    }
    .execute_with_progress(move |value| {
        if value.bytes_transferred > 0 {
            cancel.cancel();
        }
    });
    assert_eq!(result.unwrap_err().to_string(), SFTP_TRANSFER_CANCELLED);
    assert_eq!(server.read("/file").unwrap(), b"original");
}

#[test]
fn path_completion_budget_aborts_and_fences_before_the_next_listing() {
    use crate::file_browser::completion::CompletionLimits;
    let server = TreeServer::start(vec![
        ("/alpha", FakeNode::Directory),
        ("/beta", FakeNode::Directory),
        ("/file", FakeNode::File(vec![])),
    ]);
    let service = FtpFileService::connect(
        server.config(),
        FtpLogin::Anonymous {
            username: "anonymous".into(),
        },
    )
    .unwrap();
    let listing = service
        .list_completion_directory(
            &RemoteFilePath::new("/"),
            CompletionLimits {
                entries: 1,
                name_bytes: 1024,
            },
            &SftpTransferControl::new(),
            std::time::Instant::now() + Duration::from_secs(5),
        )
        .unwrap();
    assert!(!listing.complete);
    assert_eq!(listing.entries.len(), 1);
    assert_eq!(service.list_dir("/").unwrap().len(), 3);
    let commands = server.commands();
    assert!(commands.iter().any(|c| c.starts_with("ABOR")));
    assert!(commands.iter().any(|c| c.starts_with("NOOP")));
}

#[test]
fn encoded_ftp_document_round_trips_and_refuses_unrepresentable_output() {
    use crate::file_browser::text_document::EncodedDocumentWrite;
    use nyaterm_core::file_encoding::{FileEncoding, FileReadEncoding, FileTextFormat};
    let format = FileTextFormat {
        encoding: FileEncoding::Gbk,
        bom: false,
    };
    let original = format.encode("中文\r\n", 1024).unwrap();
    let ftp = TreeServer::start(vec![("/file", FakeNode::File(original.clone()))]);
    let browser = FileBrowserService::Ftp(Arc::new(connect_tree(&ftp)));
    let path = RemoteFilePath::new("/file");
    let file = browser
        .read_encoded_document_path(&path, 1024, FileReadEncoding::Explicit(FileEncoding::Gbk))
        .unwrap();
    assert!(
        browser
            .write_encoded_document_path(
                &path,
                EncodedDocumentWrite {
                    content: "😀",
                    format,
                    expected_revision: None,
                    force: true,
                    max_bytes: 1024
                }
            )
            .is_err()
    );
    assert_eq!(ftp.read("/file").unwrap(), original);
    browser
        .write_encoded_document_path(
            &path,
            EncodedDocumentWrite {
                content: "修改\r\n",
                format,
                expected_revision: Some(&file.document.revision),
                force: false,
                max_bytes: 1024,
            },
        )
        .unwrap();
    assert_eq!(
        ftp.read("/file").unwrap(),
        format.encode("修改\r\n", 1024).unwrap()
    );
    assert!(ftp.temporary_paths().is_empty());
}

mod runtime;

#[test]
fn builtin_server_accepts_nested_batch_uploads_with_a_space_prefixed_password() {
    use nyaterm_core::models::networktools::NetworkToolsSettings;
    use nyaterm_transport::networktools::{NetworkToolKind, NetworkToolRegistry};
    use std::sync::mpsc::sync_channel;

    let dir = tempfile::tempdir().unwrap();
    let mut settings = NetworkToolsSettings::default();
    settings.ftp.bind_address = "127.0.0.1".into();
    settings.ftp.port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    settings.ftp.root_dir = dir.path().display().to_string();
    settings.ftp.allow_upload = true;
    settings.ftp.allow_anonymous = false;
    settings.ftp.username = "test".into();
    let password = "  fixture password ";
    settings.ftp.set_password(password);
    // Two events per upload plus listener and download events.
    let (events, _receiver) = sync_channel(1024);
    let mut registry = NetworkToolRegistry::new(events);
    registry.start(NetworkToolKind::Ftp, &settings).unwrap();

    let mut config = FtpConfig::new("127.0.0.1");
    config.port = settings.ftp.port;
    let client = FtpFileService::connect(config, FtpLogin::password("test", password)).unwrap();
    client.create_dir_all("/batch/sub dir").unwrap();
    for index in 1..=260 {
        let path = format!("/batch/sub dir/{index}.txt");
        client
            .write_file(&path, b"sample")
            .unwrap_or_else(|err| panic!("upload {index}: {err}"));
    }
    assert_eq!(
        client.read_file_bytes("/batch/sub dir/260.txt").unwrap(),
        b"sample"
    );
    assert_eq!(client.list_dir("/batch/sub dir").unwrap().len(), 260);
    client.remove("/batch/sub dir/260.txt").unwrap();
    assert!(client.remove("/batch/sub dir/1.txt").is_err());
    client.create_dir("/batch/empty").unwrap();
    client.remove("/batch/empty").unwrap();
    assert!(!dir.path().join("batch/empty").exists());
    client.disconnect();
    registry.stop_all();
}
