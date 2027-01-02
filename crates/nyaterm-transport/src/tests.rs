use super::{
    DO, ForwardedTcpIpDispatch, IAC, LocalSessionConfig, OPT_SUPPRESS_GO_AHEAD, PrimarySessionGate,
    SESSION_EVENT_QUEUE_OUTPUT_EVENT_LIMIT, SESSION_EVENT_QUEUE_OUTPUT_LIMIT, SerialSessionConfig,
    SessionError, SessionEvent, SessionEventConsumerId, SessionEventQueue, SessionManager,
    SshAlgorithmListKind, SshAlgorithmMode, SshAlgorithmPreferences, SshAlgorithmRisk,
    SshAlgorithmValidationError, SshKeyAuthConfig, SshProxyConfig, SshPtyDimensions,
    SshSessionConfig, TelnetSessionConfig, WILL, cipher, defaults_from_preferred,
    drain_deferred_ssh_open_commands, expand_proxy_command, forwarded_tcpip_sender_for,
    has_password_prompt, has_username_prompt, kex, mac, register_x11_sender, remap_del_to_bs,
    ssh_client_config, ssh_host_identifier, supported_ssh_algorithms, unregister_x11_sender,
    validate_ssh_algorithm_preferences,
};
#[cfg(unix)]
use super::{EnvironmentSnapshot, EnvironmentValue};
use crate::session::local_pty_size;
use crate::ssh_algorithms::resolve_preferred_algorithms;
use crate::ssh_execution::run_local_command;
use crate::transport_io::QueuedTransportWriter;
use base64::Engine;
#[cfg(unix)]
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use tokio::sync::mpsc as tokio_mpsc;

fn wait_for_queue_state(mut predicate: impl FnMut() -> bool, description: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !predicate() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {description}"
        );
        std::thread::yield_now();
    }
}

#[test]
fn tmux_host_close_releases_full_pane_output_without_cancelling_other_hosts() {
    for detached in [false, true] {
        let manager = Arc::new(SessionManager::new());
        let (command_tx, _receiver) = crate::ssh_mailbox::channel();
        let (tmux_tx, _tmux_receiver) = crate::tmux::mailbox::channel();
        let info = crate::SessionInfo {
            id: "host".into(),
            name: "host".into(),
            kind: crate::SessionKind::Ssh,
            working_dir: None,
            cols: 80,
            rows: 24,
        };
        for (id, sender) in [
            ("projection", tmux_tx.clone()),
            ("host:unrelated", crate::tmux::mailbox::channel().0),
        ] {
            let mut pane_info = info.clone();
            pane_info.id = id.into();
            SessionManager::register_tmux_pane(
                &manager.sessions,
                &manager.event_queue,
                "host",
                pane_info,
                "%0".into(),
                sender,
            )
            .unwrap();
        }
        manager.event_queue.push(SessionEvent::Output {
            session_id: "projection".into(),
            data: vec![b'x'; SESSION_EVENT_QUEUE_OUTPUT_LIMIT],
        });
        let queue = manager.event_queue.clone();
        let (worker_done_tx, worker_done_rx) = mpsc::sync_channel(1);
        let worker = std::thread::spawn(move || {
            queue.push(SessionEvent::Output {
                session_id: "projection".into(),
                data: vec![b'y'; 1024],
            });
            worker_done_tx.send(()).unwrap();
        });
        wait_for_queue_state(
            || manager.event_queue.waiting_output_producers() == 1,
            "tmux pane output to block",
        );
        manager.sessions.lock().unwrap().insert(
            "host".into(),
            crate::ManagedSession::Ssh(crate::SshChannelTransport {
                info,
                shell_enabled: true,
                command_tx,
                tmux_tx,
                tmux_active: Arc::new(std::sync::atomic::AtomicBool::new(true)),
                backspace_as_bs: false,
                worker_thread: Some(worker),
            }),
        );
        let closer = manager.clone();
        let (done_tx, done_rx) = mpsc::sync_channel(1);
        let close_thread = std::thread::spawn(move || {
            let result = if detached {
                closer.close_detached("host")
            } else {
                closer.close("host")
            };
            done_tx.send(result).unwrap();
        });
        let result = done_rx.recv_timeout(Duration::from_secs(5));
        if result.is_err() {
            // Release a regressed join before failing, so the suite can finish.
            manager.event_queue.cancel_session("projection");
        }
        close_thread.join().unwrap();
        result
            .expect("closing host must wake its pane producer")
            .unwrap();
        worker_done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(manager.event_queue.session_cancelled("projection"));
        assert!(!manager.event_queue.session_cancelled("host:unrelated"));
        let (late_info, late_tx) = {
            let sessions = manager.sessions.lock().unwrap();
            let crate::ManagedSession::TmuxPane(pane) = &sessions["projection"] else {
                unreachable!()
            };
            (pane.info.clone(), pane.tmux_tx.clone())
        };
        assert!(matches!(
            SessionManager::register_tmux_pane(
                &manager.sessions,
                &manager.event_queue,
                "host",
                late_info,
                "%0".into(),
                late_tx,
            ),
            Err(SessionError::NotFound(_))
        ));
        assert!(
            manager.event_queue.session_cancelled("projection"),
            "a late layout must not reopen the cancelled output queue"
        );
    }
}

/// A push must hand the event straight to a parked consumer. Before the
/// queue carried a condvar the bridge could only poll, so every event paid
/// an arbitrary slice of the poll interval before anyone looked at it.
#[test]
fn blocking_drain_wakes_on_push_rather_than_timing_out() {
    let queue = SessionEventQueue::new();
    let producer = queue.clone();
    let (ready_tx, ready_rx) = mpsc::sync_channel(0);

    let waiter = std::thread::spawn(move || {
        let _ = ready_tx.send(());
        let started = Instant::now();
        let drain = producer.drain_blocking_with_output_budget(
            16,
            Some(64 * 1024),
            Duration::from_secs(30),
        );
        (drain, started.elapsed())
    });

    // Let the waiter reach its park before producing.
    ready_rx.recv().expect("waiter started");
    std::thread::sleep(Duration::from_millis(20));
    queue.push(SessionEvent::Output {
        session_id: "s1".to_string(),
        data: b"hi".to_vec(),
    });

    let (drain, waited) = waiter.join().expect("waiter finished");
    assert_eq!(drain.events.len(), 1);
    assert!(
        waited < Duration::from_secs(5),
        "the push should have woken the park, not the 30s timeout (waited {waited:?})"
    );
}

/// An event already queued must not cost a park at all.
#[test]
fn blocking_drain_returns_queued_events_immediately() {
    let queue = SessionEventQueue::new();
    queue.push(SessionEvent::Output {
        session_id: "s1".to_string(),
        data: b"hi".to_vec(),
    });

    let started = Instant::now();
    let drain =
        queue.drain_blocking_with_output_budget(16, Some(64 * 1024), Duration::from_secs(30));

    assert_eq!(drain.events.len(), 1);
    assert!(started.elapsed() < Duration::from_secs(5));
}

/// A fully idle queue still has to return so the consumer can re-check its
/// stop flag.
#[test]
fn blocking_drain_gives_up_at_the_timeout() {
    let queue = SessionEventQueue::new();
    let drain =
        queue.drain_blocking_with_output_budget(16, Some(64 * 1024), Duration::from_millis(20));
    assert!(drain.events.is_empty());
}

struct GatedWriter {
    started_tx: mpsc::SyncSender<()>,
    release_rx: mpsc::Receiver<()>,
    output: Arc<Mutex<Vec<u8>>>,
}

impl Write for GatedWriter {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let _ = self.started_tx.send(());
        let _ = self.release_rx.recv();
        self.output
            .lock()
            .expect("output lock")
            .extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct WriteCapture(Arc<Mutex<Vec<Vec<u8>>>>);

impl Write for WriteCapture {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .expect("write capture lock")
            .push(data.to_vec());
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn queued_transport_writer_returns_before_blocking_write_completes() {
    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::sync_channel(1);
    let output = Arc::new(Mutex::new(Vec::new()));
    let mut writer = QueuedTransportWriter::spawn(
        "queued".to_string(),
        GatedWriter {
            started_tx,
            release_rx,
            output: output.clone(),
        },
        crate::transport_io::WriterFlushPolicy::AfterWrite,
        SessionEventQueue::new(),
    )
    .unwrap();

    writer.write(b"input".to_vec()).expect("queue input");
    started_rx
        .recv_timeout(Duration::from_secs(1))
        .expect("background write should start");
    assert!(output.lock().expect("output lock").is_empty());

    release_tx.send(()).expect("release writer");
    writer.close();
    assert_eq!(*output.lock().expect("output lock"), b"input");
}

#[test]
fn queued_transport_writer_preserves_character_at_a_time_mode() {
    let writes = Arc::new(Mutex::new(Vec::new()));
    let mut writer = QueuedTransportWriter::spawn(
        "character-mode".to_string(),
        WriteCapture(writes.clone()),
        crate::transport_io::WriterFlushPolicy::EachByte,
        SessionEventQueue::new(),
    )
    .unwrap();

    writer.write(b"abc".to_vec()).expect("queue input");
    let deadline = Instant::now() + Duration::from_secs(1);
    while writes.lock().unwrap().len() != 3 {
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    writer.close();

    assert_eq!(
        *writes.lock().expect("write capture lock"),
        vec![vec![b'a'], vec![b'b'], vec![b'c']]
    );
}

struct FailingWriter;

impl Write for FailingWriter {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("port gone"))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A failed serial write means the device is gone: the worker reports the
/// session exited so the tab reaches its disconnected state.
#[test]
fn serial_writer_error_reports_the_session_exited() {
    let queue = SessionEventQueue::new();
    let writer = QueuedTransportWriter::spawn_serial(
        "serial-write".to_string(),
        FailingWriter,
        crate::transport_io::WriterFlushPolicy::AfterWrite,
        queue.clone(),
    )
    .unwrap();

    writer.write(b"x".to_vec()).expect("queued input");
    let mut events = Vec::new();
    wait_for_queue_state(
        || {
            events.extend(queue.drain(8).events);
            events.len() >= 2
        },
        "error and exit events",
    );
    assert!(matches!(&events[0], SessionEvent::Error { .. }));
    assert!(matches!(&events[1], SessionEvent::Exited { .. }));
}

/// Other transports keep the old behaviour: a write error is reported, but the
/// session's lifecycle stays where it was.
#[test]
fn other_transport_writer_error_does_not_exit_the_session() {
    let queue = SessionEventQueue::new();
    let writer = QueuedTransportWriter::spawn(
        "other-write".to_string(),
        FailingWriter,
        crate::transport_io::WriterFlushPolicy::AfterWrite,
        queue.clone(),
    )
    .unwrap();

    writer.write(b"x".to_vec()).expect("queued input");
    let mut events = Vec::new();
    wait_for_queue_state(
        || {
            events.extend(queue.drain(8).events);
            !events.is_empty()
        },
        "the error event",
    );
    std::thread::sleep(Duration::from_millis(50));
    events.extend(queue.drain(8).events);
    assert!(matches!(&events[0], SessionEvent::Error { .. }));
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, SessionEvent::Exited { .. }))
    );
}

/// A serial read error is an unplugged board, not EOF: it must also report the
/// exit, unless the session was closed on purpose.
#[test]
fn serial_reader_error_reports_the_session_exited() {
    struct FailingReader;

    impl Read for FailingReader {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("device gone"))
        }
    }

    let queue = SessionEventQueue::new();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    crate::transport_io::spawn_serial_reader_thread(
        "serial-read".to_string(),
        FailingReader,
        stop.clone(),
        queue.clone(),
    )
    .unwrap();
    let mut events = Vec::new();
    wait_for_queue_state(
        || {
            events.extend(queue.drain(8).events);
            events.len() >= 2
        },
        "error and exit events",
    );
    assert!(matches!(&events[0], SessionEvent::Error { .. }));
    assert!(matches!(&events[1], SessionEvent::Exited { .. }));

    // An intentional close owns the session's end: no exit event follows.
    let queue = SessionEventQueue::new();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(true));
    crate::transport_io::spawn_serial_reader_thread(
        "serial-read-closed".to_string(),
        FailingReader,
        stop,
        queue.clone(),
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(50));
    assert!(queue.drain(8).events.is_empty());
}

#[test]
fn local_session_echoes_output() {
    if cfg!(target_os = "windows") {
        return;
    }

    let manager = SessionManager::new();
    let info = manager
        .create_local_session(LocalSessionConfig {
            name: "test".to_string(),
            shell_path: Some("/bin/sh".to_string()),
            shell_args: Vec::new(),
            working_dir: None,
            cols: 80,
            rows: 24,
            pixel_width: 0,
            pixel_height: 0,
            ..Default::default()
        })
        .expect("local session");

    manager
        .write(&info.id, b"printf nyaterm-transport-ready\\n\n")
        .expect("write");

    let output = collect_output(&manager, &info.id, Duration::from_secs(3));
    manager.close(&info.id).expect("close");

    assert!(
        String::from_utf8_lossy(&output).contains("nyaterm-transport-ready"),
        "output was: {}",
        String::from_utf8_lossy(&output)
    );
}

#[cfg(unix)]
#[test]
fn local_command_receives_the_cached_shell_environment() {
    let snapshot = EnvironmentSnapshot::from_test(
        HashMap::from([(
            "NYATERM_TEST_LOCAL_ENV".to_string(),
            EnvironmentValue::new("from-shell-cache".to_string()),
        )]),
        false,
    );
    let mut command = CommandBuilder::new("/bin/sh");

    crate::session::configure_environment(&mut command, Some(&snapshot));

    assert_eq!(
        command
            .get_env("NYATERM_TEST_LOCAL_ENV")
            .and_then(|value| value.to_str()),
        Some("from-shell-cache")
    );
}

#[cfg(windows)]
#[test]
fn windows_local_session_close_releases_conpty_reader() {
    let manager = SessionManager::new();
    let info = manager
        .create_local_session(LocalSessionConfig {
            name: "windows-close-test".to_string(),
            shell_path: Some(super::default_local_shell_path()),
            cols: 80,
            rows: 24,
            ..Default::default()
        })
        .expect("windows local session");
    let session_id = info.id;
    let (closed_tx, closed_rx) = mpsc::sync_channel(1);
    let closer = std::thread::spawn(move || {
        let result = manager
            .close(&session_id)
            .map_err(|error| error.to_string());
        let _ = closed_tx.send(result);
    });

    closed_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("closing a Windows local session must not block on the ConPTY reader")
        .expect("close Windows local session");
    closer.join().expect("Windows local session closer");
}

#[test]
fn local_session_info_preserves_working_dir() {
    if cfg!(target_os = "windows") {
        return;
    }

    let dir_guard = nyaterm_core::test_support::TestTempDir::new("nyaterm-local");
    let dir = dir_guard.path().to_path_buf();
    std::fs::create_dir_all(&dir).expect("temp dir");
    let manager = SessionManager::new();
    let info = manager
        .create_local_session(LocalSessionConfig {
            name: "cwd-test".to_string(),
            shell_path: Some("/bin/sh".to_string()),
            shell_args: Vec::new(),
            working_dir: Some(dir.clone()),
            cols: 80,
            rows: 24,
            pixel_width: 0,
            pixel_height: 0,
            ..Default::default()
        })
        .expect("local session");
    let sessions = manager.list_sessions().expect("sessions");
    manager.close(&info.id).expect("close");
    std::fs::remove_dir_all(&dir).ok();

    assert_eq!(sessions[0].working_dir.as_ref(), Some(&dir));
}

#[test]
fn local_background_command_uses_working_dir_and_exit_code() {
    if cfg!(target_os = "windows") {
        return;
    }

    let dir_guard = nyaterm_core::test_support::TestTempDir::new("nyaterm-local-bg");
    let dir = dir_guard.path().to_path_buf();
    std::fs::create_dir_all(&dir).expect("temp dir");
    let output = run_local_command(
        "printf ready > marker.txt; printf output; exit 7",
        Some(dir.clone()),
        Duration::from_secs(3),
    )
    .expect("local command");
    let marker = std::fs::read_to_string(dir.join("marker.txt")).expect("marker");
    std::fs::remove_dir_all(&dir).ok();

    assert_eq!(marker, "ready");
    assert_eq!(output.stdout, "output");
    assert_eq!(output.exit_status, Some(7));
}

#[test]
fn resize_updates_session_info() {
    if cfg!(target_os = "windows") {
        return;
    }

    let manager = SessionManager::new();
    let info = manager
        .create_local_session(LocalSessionConfig {
            shell_path: Some("/bin/sh".to_string()),
            ..Default::default()
        })
        .expect("local session");
    manager.resize(&info.id, 120, 32).expect("resize");
    let sessions = manager.list_sessions().expect("sessions");
    manager.close(&info.id).expect("close");

    assert_eq!(sessions[0].cols, 120);
    assert_eq!(sessions[0].rows, 32);
}

#[test]
fn raw_tcp_session_echoes_output() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("listener");
    let port = listener.local_addr().expect("addr").port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .expect("timeout");
        let mut buffer = [0_u8; 64];
        let read = stream.read(&mut buffer).expect("read");
        stream.write_all(b"echo:").expect("prefix");
        stream.write_all(&buffer[..read]).expect("echo");
    });

    let manager = SessionManager::new();
    let info = manager
        .create_telnet_session(TelnetSessionConfig {
            name: "raw".to_string(),
            host: "127.0.0.1".to_string(),
            port,
            raw_tcp: true,
            ..Default::default()
        })
        .expect("raw tcp");

    manager.write(&info.id, b"hello").expect("write");
    let output = collect_output_until(&manager, &info.id, "echo:hello", Duration::from_secs(3));
    manager.close(&info.id).expect("close");
    server.join().expect("server");

    assert!(String::from_utf8_lossy(&output).contains("echo:hello"));
}

#[test]
fn raw_tcp_session_preserves_binary_payload_and_repeated_iac_bytes() {
    let mut payload: Vec<u8> = (0..4096).map(|index| (index % 256) as u8).collect();
    payload.extend_from_slice(&[0xff; 257]);
    let expected = payload.clone();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut received = vec![0; expected.len()];
        stream.read_exact(&mut received).unwrap();
        assert_eq!(received, expected);
        for chunk in received.chunks(137) {
            stream.write_all(chunk).unwrap();
        }
        stream.write_all(b"binary-finished").unwrap();
    });
    let manager = SessionManager::new();
    let info = manager
        .create_telnet_session(TelnetSessionConfig {
            host: "127.0.0.1".into(),
            port,
            raw_tcp: true,
            ..Default::default()
        })
        .unwrap();
    manager.write_raw(&info.id, &payload).unwrap();
    let output = collect_output_until(
        &manager,
        &info.id,
        "binary-finished",
        Duration::from_secs(5),
    );
    manager.close(&info.id).unwrap();
    server.join().unwrap();
    payload.extend_from_slice(b"binary-finished");
    assert_eq!(output, payload);
}

#[test]
fn telnet_session_negotiates_and_strips_iac() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("listener");
    let port = listener.local_addr().expect("addr").port();
    let (tx, rx) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .expect("timeout");
        stream
            .write_all(&[IAC, WILL, OPT_SUPPRESS_GO_AHEAD, b'o', b'k'])
            .expect("write greeting");

        let mut seen = Vec::new();
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(3) {
            let mut buffer = [0_u8; 64];
            match stream.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    seen.extend_from_slice(&buffer[..read]);
                    if seen
                        .windows(3)
                        .any(|window| window == [IAC, DO, OPT_SUPPRESS_GO_AHEAD])
                    {
                        break;
                    }
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    continue;
                }
                Err(error) => panic!("server read failed: {error}"),
            }
        }
        tx.send(seen).expect("send seen");
    });

    let manager = SessionManager::new();
    let info = manager
        .create_telnet_session(TelnetSessionConfig {
            name: "telnet".to_string(),
            host: "127.0.0.1".to_string(),
            port,
            raw_tcp: false,
            send_sga: true,
            ..Default::default()
        })
        .expect("telnet");

    let output = collect_output_until(&manager, &info.id, "ok", Duration::from_secs(3));
    manager.close(&info.id).expect("close");
    server.join().expect("server");
    let seen = rx.recv().expect("seen");

    assert_eq!(String::from_utf8_lossy(&output), "ok");
    assert!(
        seen.windows(3)
            .any(|window| { window == [IAC, DO, OPT_SUPPRESS_GO_AHEAD] })
    );
}

#[test]
fn serial_invalid_port_reports_open_error() {
    let manager = SessionManager::new();
    let port_name = if cfg!(target_os = "windows") {
        r"\\.\NyaTermMissingPort".to_string()
    } else {
        "/dev/nyaterm-missing-port".to_string()
    };

    let error = manager
        .create_serial_session(SerialSessionConfig {
            port_name: port_name.clone(),
            ..Default::default()
        })
        .expect_err("invalid port should not open");

    match error {
        SessionError::OpenSerial {
            port_name: actual, ..
        } => assert_eq!(actual, port_name),
        other => panic!("unexpected error: {other}"),
    }
}

#[test]
fn serial_backspace_mode_remaps_delete_to_ctrl_h() {
    assert_eq!(remap_del_to_bs(b"a\x7fb"), b"a\x08b");
}

#[test]
fn telnet_local_line_edit_buffers_until_enter_and_echoes_locally() {
    let config = TelnetSessionConfig {
        local_echo: true,
        local_line_edit: true,
        ..Default::default()
    };
    let mut input = crate::telnet_input::TelnetInputState::default();

    let (send, echo) = input.prepare(b"hel", &config);
    assert!(send.is_empty());
    assert_eq!(echo, b"hel");

    let (send, echo) = input.prepare(b"lo\x08p\r", &config);
    assert_eq!(send, b"hellp\r");
    assert_eq!(echo, b"lo\x08 \x08p\r\n");
    assert_eq!(
        input.prepare(b"\r", &config),
        (b"\r".to_vec(), b"\r\n".to_vec())
    );
}

#[test]
fn cancelling_telnet_auto_login_sends_nothing_and_ignores_later_prompts() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let manager = SessionManager::new();
    let info = manager
        .create_telnet_session(TelnetSessionConfig {
            host: "127.0.0.1".into(),
            port: listener.local_addr().unwrap().port(),
            username: "saved-user".into(),
            send_naws: false,
            send_sga: false,
            ..Default::default()
        })
        .unwrap();
    let (mut peer, _) = listener.accept().unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    manager.cancel_telnet_auto_login(&info.id).unwrap();
    peer.write_all(b"Press RETURN to get started\r\nUsername:")
        .unwrap();
    let mut visible = Vec::new();
    wait_for_queue_state(
        || {
            for event in manager.drain_events(64).unwrap().events {
                if let SessionEvent::Output { data, .. } = event {
                    visible.extend(data);
                }
            }
            visible.ends_with(b"Username:")
        },
        "delayed login prompt",
    );
    // The reader queues any automatic reply before publishing visible output.
    // This marker would therefore follow an incorrect wake or saved username.
    manager.write_raw(&info.id, b"owned").unwrap();
    let mut actual = [0; 5];
    peer.read_exact(&mut actual).unwrap();
    assert_eq!(&actual, b"owned");
    manager.close_detached(&info.id).unwrap();
}

#[test]
fn telnet_probe_reports_reachable_without_auto_login() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (_peer, _) = listener.accept().unwrap();
        std::thread::sleep(Duration::from_millis(200));
    });
    let config = TelnetSessionConfig {
        host: "127.0.0.1".into(),
        port,
        send_naws: false,
        send_sga: false,
        ..Default::default()
    };

    let attempt = crate::connection_attempt::ConnectionAttempt::default();
    let outcome = crate::probe_telnet_connection(&config, &attempt).unwrap();
    assert_eq!(outcome, crate::TelnetProbeOutcome::Reachable);
    server.join().unwrap();
}

#[test]
fn telnet_probe_completes_configured_auto_login() {
    fn read_cr_line(peer: &mut std::net::TcpStream) -> Vec<u8> {
        let mut line = Vec::new();
        let mut byte = [0_u8; 1];
        loop {
            peer.read_exact(&mut byte).unwrap();
            if byte[0] == b'\r' || byte[0] == b'\n' {
                return line;
            }
            line.push(byte[0]);
        }
    }

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut peer, _) = listener.accept().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        peer.write_all(b"login: ").unwrap();
        assert_eq!(read_cr_line(&mut peer), b"probe-user");
        peer.write_all(b"Password: ").unwrap();
        assert_eq!(read_cr_line(&mut peer), b"probe-secret");
        peer.write_all(b"$ ").unwrap();
        std::thread::sleep(Duration::from_millis(200));
    });
    let mut config = TelnetSessionConfig {
        host: "127.0.0.1".into(),
        port,
        username: "probe-user".into(),
        password: Some("probe-secret".into()),
        send_naws: false,
        send_sga: false,
        ..Default::default()
    };
    config.auto_login.enabled = true;
    config.auto_login.send_wake_enter = false;
    config.auto_login.timeout_ms = 5_000;

    let attempt = crate::connection_attempt::ConnectionAttempt::default();
    let outcome = crate::probe_telnet_connection(&config, &attempt).unwrap();
    assert_eq!(outcome, crate::TelnetProbeOutcome::Authenticated);
    server.join().unwrap();
}

fn telnet_input_loopback(
    mut config: TelnetSessionConfig,
) -> (SessionManager, super::SessionInfo, std::net::TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    config.host = "127.0.0.1".into();
    config.port = listener.local_addr().unwrap().port();
    config.send_naws = false;
    config.send_sga = false;
    config.keep_alive_interval_secs = 0;
    config.auto_login.enabled = false;
    let manager = SessionManager::new();
    let info = manager.create_telnet_session(config).unwrap();
    let (peer, _) = listener.accept().unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    (manager, info, peer)
}

#[test]
fn telnet_encoding_change_preserves_pending_input_and_updates_character_backspace() {
    use crate::terminal_encoding::TerminalEncodingChangeError;
    use nyaterm_core::character_encoding::CharacterEncoding;

    for raw_tcp in [false, true] {
        let (manager, info, mut peer) = telnet_input_loopback(TelnetSessionConfig {
            raw_tcp,
            encoding: "UTF-8".into(),
            local_line_edit: true,
            local_echo: true,
            enter_mode: crate::TelnetEnterMode::Cr,
            ..Default::default()
        });
        manager.write(&info.id, "旧".as_bytes()).unwrap();
        assert_eq!(
            manager.set_terminal_encoding(&info.id, CharacterEncoding::Gbk),
            Err(TerminalEncodingChangeError::PendingInput)
        );
        manager.write(&info.id, b"\r").unwrap();
        let mut old = [0; 4];
        peer.read_exact(&mut old).unwrap();
        assert_eq!(old, "旧\r".as_bytes());
        manager
            .set_terminal_encoding(&info.id, CharacterEncoding::Gbk)
            .unwrap();
        manager.write(&info.id, &[0xb2, 0xe2, 0xca, 0xd4]).unwrap();
        manager.write(&info.id, b"\x08\r").unwrap();
        let mut edited = [0; 3];
        peer.read_exact(&mut edited).unwrap();
        assert_eq!(edited, [0xb2, 0xe2, b'\r']);
        manager
            .set_terminal_encoding(&info.id, CharacterEncoding::Utf8)
            .unwrap();
        manager.write(&info.id, "新\r".as_bytes()).unwrap();
        let mut new = [0; 4];
        peer.read_exact(&mut new).unwrap();
        assert_eq!(new, "新\r".as_bytes());
        manager.close(&info.id).unwrap();
    }
}

#[test]
fn telnet_encoding_change_waits_for_auto_login_without_mutating_configuration() {
    use crate::session::ManagedSession;
    use crate::terminal_encoding::TerminalEncodingChangeError;
    use crate::transport_io::TelnetAutoLoginState;
    use nyaterm_core::character_encoding::CharacterEncoding;

    let (manager, info, _peer) = telnet_input_loopback(TelnetSessionConfig::default());
    {
        let mut sessions = manager.sessions.lock().unwrap();
        let ManagedSession::Tcp(tcp) = sessions.get_mut(&info.id).unwrap() else {
            panic!("telnet")
        };
        tcp.config.auto_login.enabled = true;
        tcp.config.username = "fixture".into();
        tcp.auto_login = Some(Arc::new(Mutex::new(
            TelnetAutoLoginState::new(&tcp.config).unwrap(),
        )));
    }
    assert_eq!(
        manager.set_terminal_encoding(&info.id, CharacterEncoding::Gbk),
        Err(TerminalEncodingChangeError::AutoLogin)
    );
    {
        let sessions = manager.sessions.lock().unwrap();
        let ManagedSession::Tcp(tcp) = &sessions[&info.id] else {
            panic!("telnet")
        };
        assert_eq!(tcp.config.encoding, "UTF-8");
    }
    // Manual input ends automatic login and makes a subsequent change safe.
    manager.write(&info.id, b"\r").unwrap();
    manager
        .set_terminal_encoding(&info.id, CharacterEncoding::Gbk)
        .unwrap();
    manager.close(&info.id).unwrap();
}

#[test]
fn encoding_change_rejects_contended_transports_without_waiting_for_source_drain() {
    use crate::terminal_encoding::TerminalEncodingChangeError;
    use nyaterm_core::character_encoding::CharacterEncoding;

    let manager = SessionManager::new();
    let _writer = manager.sessions.lock().unwrap();
    assert_eq!(
        manager.set_terminal_encoding("busy", CharacterEncoding::Gbk),
        Err(TerminalEncodingChangeError::Unavailable)
    );
}

#[test]
fn telnet_text_input_sends_configured_newlines_and_echoes_independently_in_both_transports() {
    for raw_tcp in [false, true] {
        for local_line_edit in [false, true] {
            for local_echo in [false, true] {
                for (enter_mode, newline) in [
                    (crate::TelnetEnterMode::Cr, b"\r".as_slice()),
                    (crate::TelnetEnterMode::Lf, b"\n".as_slice()),
                    (crate::TelnetEnterMode::Crlf, b"\r\n".as_slice()),
                ] {
                    let (manager, info, mut peer) = telnet_input_loopback(TelnetSessionConfig {
                        raw_tcp,
                        local_line_edit,
                        local_echo,
                        enter_mode,
                        ..Default::default()
                    });
                    for enter in [b"\r".as_slice(), b"\n".as_slice(), b"\r\n".as_slice()] {
                        manager.write(&info.id, b"abc").unwrap();
                        if local_line_edit {
                            peer.set_read_timeout(Some(Duration::from_millis(20)))
                                .unwrap();
                            let error = peer.read(&mut [0; 1]).unwrap_err();
                            assert!(matches!(
                                error.kind(),
                                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                            ));
                            peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                        } else {
                            let mut text = [0; 3];
                            peer.read_exact(&mut text).unwrap();
                            assert_eq!(&text, b"abc");
                        }
                        manager.write(&info.id, enter).unwrap();
                        let mut expected = if local_line_edit {
                            b"abc".to_vec()
                        } else {
                            vec![]
                        };
                        expected.extend_from_slice(newline);
                        let mut received = vec![0; expected.len()];
                        peer.read_exact(&mut received).unwrap();
                        assert_eq!(
                            received, expected,
                            "raw={raw_tcp}, edit={local_line_edit}, mode={enter_mode:?}"
                        );
                    }
                    peer.set_read_timeout(Some(Duration::from_millis(20)))
                        .unwrap();
                    assert!(
                        peer.read(&mut [0; 1]).is_err(),
                        "no duplicate newline or protocol bytes"
                    );
                    let echo: Vec<u8> = manager
                        .event_queue
                        .drain(100)
                        .events
                        .into_iter()
                        .flat_map(|event| {
                            if let SessionEvent::Output { data, .. } = event {
                                data
                            } else {
                                vec![]
                            }
                        })
                        .collect();
                    assert_eq!(
                        echo,
                        if local_echo {
                            b"abc\r\n".repeat(3)
                        } else {
                            vec![]
                        }
                    );
                    manager.close(&info.id).unwrap();
                }
            }
        }
    }
}

#[test]
fn telnet_rejected_submission_preserves_line_escape_state_and_echo_until_retry() {
    let (manager, info, _peer) = telnet_input_loopback(TelnetSessionConfig {
        local_echo: true,
        local_line_edit: true,
        enter_mode: crate::TelnetEnterMode::Crlf,
        ..Default::default()
    });
    manager.write(&info.id, b"abc").unwrap();
    manager.event_queue.drain(100);

    // An unconsumed mailbox makes backpressure deterministic. Leave room for
    // the original three bytes, but not for the edited and expanded payload.
    let mailbox = crate::writer_mailbox::WriterMailbox::default();
    mailbox
        .send(crate::TransportWriterCommand::Write(vec![
            0;
            crate::writer_mailbox::BYTE_LIMIT
                - 3
        ]))
        .unwrap();
    let original_mailbox = {
        let mut sessions = manager.sessions.lock().unwrap();
        let Some(crate::ManagedSession::Tcp(session)) = sessions.get_mut(&info.id) else {
            panic!("TCP session");
        };
        std::mem::replace(&mut session.writer.command_tx, mailbox.clone())
    };
    assert!(manager.write(&info.id, b"\r\x1b[").is_err());
    assert!(manager.event_queue.drain(100).events.is_empty());
    drop(mailbox.receive(None).unwrap().unwrap());

    manager.write(&info.id, b"\r").unwrap();
    let (command, permit) = mailbox.receive(None).unwrap().unwrap();
    assert!(matches!(command, crate::TransportWriterCommand::Write(data) if data == b"abc\r\n"));
    drop(permit);
    manager.write(&info.id, b"z\r").unwrap();
    let (command, permit) = mailbox.receive(None).unwrap().unwrap();
    assert!(matches!(command, crate::TransportWriterCommand::Write(data) if data == b"z\r\n"));
    drop(permit);
    let echo: Vec<u8> = manager
        .event_queue
        .drain(100)
        .events
        .into_iter()
        .flat_map(|event| {
            if let SessionEvent::Output { data, .. } = event {
                data
            } else {
                vec![]
            }
        })
        .collect();
    assert_eq!(echo, b"\r\nz\r\n");
    {
        let mut sessions = manager.sessions.lock().unwrap();
        let Some(crate::ManagedSession::Tcp(session)) = sessions.get_mut(&info.id) else {
            panic!("TCP session");
        };
        session.writer.command_tx = original_mailbox;
    }
    manager.close(&info.id).unwrap();
}

#[test]
fn telnet_prompt_detection_handles_credentials_and_avoids_last_login() {
    assert!(has_username_prompt("router login: "));
    assert!(has_username_prompt("Username:"));
    assert!(!has_username_prompt("Last login: Wed Jul 15"));
    assert!(has_password_prompt("Password: "));
    assert!(has_password_prompt("输入密码："));
}

#[test]
fn telnet_auto_login_sends_username_and_password_prompts() {
    let config = TelnetSessionConfig {
        username: "operator".to_string(),
        password: Some("secret".to_string().into()),
        ..Default::default()
    };
    let mut state =
        crate::transport_io::TelnetAutoLoginState::new(&config).expect("auto login state");

    let username_payload = state
        .handle_visible_output(b"router login: ", &config)
        .into_iter()
        .find_map(|action| match action {
            super::TelnetAutoLoginAction::Send(payload) => Some(payload),
            _ => None,
        })
        .expect("username payload");
    let password_payload = state
        .handle_visible_output(b"Password: ", &config)
        .into_iter()
        .find_map(|action| match action {
            super::TelnetAutoLoginAction::Send(payload) => Some(payload),
            _ => None,
        })
        .expect("password payload");

    assert_eq!(username_payload, b"operator\r");
    assert_eq!(password_payload, b"secret\r");
    assert!(
        state
            .handle_visible_output(b"Password: ", &config)
            .is_empty()
    );
}

fn telnet_send_payloads(actions: Vec<super::TelnetAutoLoginAction>) -> Vec<Vec<u8>> {
    actions
        .into_iter()
        .filter_map(|action| match action {
            super::TelnetAutoLoginAction::Send(payload) => Some(payload),
            _ => None,
        })
        .collect()
}

#[test]
fn telnet_auto_login_handles_split_and_chinese_prompts() {
    let config = TelnetSessionConfig {
        username: "admin".to_string(),
        password: Some("sekret".to_string().into()),
        ..Default::default()
    };
    let mut state =
        crate::transport_io::TelnetAutoLoginState::new(&config).expect("auto login state");

    assert!(telnet_send_payloads(state.handle_visible_output(b"User", &config)).is_empty());
    assert_eq!(
        telnet_send_payloads(state.handle_visible_output(b"name: ", &config)),
        vec![b"admin\r".to_vec()]
    );
    assert_eq!(
        telnet_send_payloads(state.handle_visible_output("请输入密码：".as_bytes(), &config)),
        vec![b"sekret\r".to_vec()]
    );
}

#[test]
fn telnet_auto_login_wakes_prompt_and_ignores_last_login() {
    let config = TelnetSessionConfig {
        username: "admin".to_string(),
        password: Some("sekret".to_string().into()),
        ..Default::default()
    };
    let mut state =
        crate::transport_io::TelnetAutoLoginState::new(&config).expect("auto login state");

    assert_eq!(
        telnet_send_payloads(state.handle_visible_output(b"Press Enter to continue", &config)),
        vec![b"\r".to_vec()]
    );
    assert!(
        telnet_send_payloads(
            state.handle_visible_output(b"Last login: Wed Jul 15 10:00:00\r\n", &config)
        )
        .is_empty()
    );
    assert_eq!(
        telnet_send_payloads(state.handle_visible_output(b"router login: ", &config)),
        vec![b"admin\r".to_vec()]
    );
}

#[test]
fn telnet_auto_login_retries_failure_and_disables_after_manual_input() {
    let config = TelnetSessionConfig {
        username: "admin".to_string(),
        password: Some("wrong".to_string().into()),
        auto_login: super::TelnetAutoLoginConfig {
            max_retries: 1,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut state =
        crate::transport_io::TelnetAutoLoginState::new(&config).expect("auto login state");

    assert_eq!(
        telnet_send_payloads(state.handle_visible_output(b"login: ", &config)),
        vec![b"admin\r".to_vec()]
    );
    assert_eq!(
        telnet_send_payloads(state.handle_visible_output(b"Password", &config)),
        vec![b"wrong\r".to_vec()]
    );
    assert!(
        state
            .handle_visible_output(b"Login incorrect\r\n", &config)
            .is_empty()
    );
    assert_eq!(
        telnet_send_payloads(state.handle_visible_output(b"login: ", &config)),
        vec![b"admin\r".to_vec()]
    );
    assert!(matches!(
        state.handle_user_input(false),
        Some(super::TelnetAutoLoginAction::Disable)
    ));
    assert!(
        state
            .handle_visible_output(b"Password: ", &config)
            .is_empty()
    );
}

#[test]
fn x11_registry_replaces_stale_sender_and_rejects_concurrent_owner() {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let registry = Arc::new(tokio::sync::Mutex::new(None));
        let (first_tx, first_rx) = tokio_mpsc::channel(64);

        register_x11_sender(&registry, "session-a", first_tx)
            .await
            .expect("first registration");
        let (same_owner_tx, _same_owner_rx) = tokio_mpsc::channel(64);
        let error = register_x11_sender(&registry, "session-a", same_owner_tx)
            .await
            .expect_err("same live owner should be rejected");
        assert!(error.to_string().contains("already active"));

        let (second_tx, _second_rx) = tokio_mpsc::channel(64);
        let error = register_x11_sender(&registry, "session-b", second_tx)
            .await
            .expect_err("second live owner should be rejected");
        assert!(error.to_string().contains("already active"));

        drop(first_rx);
        let (replacement_tx, replacement_rx) = tokio_mpsc::channel(64);
        register_x11_sender(&registry, "session-b", replacement_tx)
            .await
            .expect("stale sender should be replaced");

        unregister_x11_sender(&registry, "session-a").await;
        assert!(
            registry
                .lock()
                .await
                .as_ref()
                .is_some_and(|registration| registration.session_id == "session-b")
        );
        unregister_x11_sender(&registry, "session-b").await;
        assert!(registry.lock().await.is_none());
        drop(replacement_rx);
    });
}

/// `sshd` hands the PAM login banner to the first session channel on a
/// connection and clears its buffer right afterwards, so an auxiliary channel
/// that opens before the terminal's shell silently swallows the whole MOTD.
/// Session-scoped multiplexing put Stats/Docker/SFTP in that race -- with a
/// deferred PTY the shell channel is not opened until the first resize arrives
/// -- so the gate has to hold them until the shell has its channel.
#[test]
fn primary_session_gate_holds_auxiliary_channels_until_the_shell_claims_the_slot() {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let gate = Arc::new(PrimarySessionGate::new());
        tokio::time::timeout(Duration::from_millis(250), gate.wait())
            .await
            .expect("a gate no interactive session claimed must never block");

        let claim = PrimarySessionGate::claim(&gate).expect("first claim");
        assert!(
            PrimarySessionGate::claim(&gate).is_none(),
            "only the connection's first interactive session may own the slot"
        );
        assert!(
            tokio::time::timeout(Duration::from_millis(100), gate.wait())
                .await
                .is_err(),
            "auxiliary channels must wait while the shell still holds the claim"
        );

        drop(claim);
        tokio::time::timeout(Duration::from_millis(250), gate.wait())
            .await
            .expect("releasing the claim must let queued channels through");
        tokio::time::timeout(Duration::from_millis(250), gate.wait())
            .await
            .expect("a released gate stays open for later channels");
    });
}

/// A session abandoned during the deferred-PTY wait drops its claim without ever
/// opening a channel. Nothing else would release the gate in that case, so the
/// drop -- not the shell request -- has to be what opens it.
#[test]
fn primary_session_gate_opens_when_a_pending_session_is_abandoned() {
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    runtime.block_on(async {
        let gate = Arc::new(PrimarySessionGate::new());
        let claim = PrimarySessionGate::claim(&gate).expect("claim");
        let waiter = {
            let gate = gate.clone();
            tokio::spawn(async move { gate.wait().await })
        };
        drop(claim);
        tokio::time::timeout(Duration::from_secs(5), waiter)
            .await
            .expect("waiter must be released once the claim is dropped")
            .expect("waiter task");
    });
}

#[test]
fn ssh_refused_connection_reports_create_error() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("listener");
    let port = listener.local_addr().expect("addr").port();
    drop(listener);

    let manager = SessionManager::new();
    let error = manager
        .create_ssh_session(SshSessionConfig {
            name: "ssh".to_string(),
            host: "127.0.0.1".to_string(),
            port,
            username: "tester".to_string(),
            password: Some("secret".to_string().into()),
            ..Default::default()
        })
        .expect_err("closed port should not open");

    match error {
        SessionError::CreateSsh { addr, .. } => assert_eq!(addr, format!("127.0.0.1:{port}")),
        other => panic!("unexpected error: {other}"),
    }
}

#[test]
fn ssh_host_identifier_uses_openssh_port_format() {
    assert_eq!(ssh_host_identifier("example.com", 22), "example.com");
    assert_eq!(
        ssh_host_identifier("example.com", 2222),
        "[example.com]:2222"
    );
}

#[test]
fn ssh_session_host_key_alias_is_preserved_by_defaults_and_debug() {
    let config = SshSessionConfig {
        host: "real.example".into(),
        port: 2222,
        host_key_alias: Some("stable-alias".into()),
        ..Default::default()
    };
    assert_eq!(config.host_key_alias.as_deref(), Some("stable-alias"));
    assert!(format!("{config:?}").contains("stable-alias"));
}

#[test]
fn ssh_shell_integration_script_emits_osc7_and_ready_marker() {
    let ready = crate::ssh_shell_integration::build_ssh_ready_marker("session-1");
    let script = super::ssh_shell_injection_script(
        crate::ssh_shell_integration::ShellKind::Bash,
        &ready,
        super::ShellIntegrationMode::Full,
    )
    .expect("bash script");

    assert!(script.contains("printf '\\033]7;file://%s%s\\007'"));
    assert!(script.contains("NyaTermCommand"));
    assert!(script.contains("NyaTermReady:session-1"));
}

#[test]
fn ssh_shell_scripts_emit_complete_standard_osc133_lifecycle() {
    let ready = crate::ssh_shell_integration::build_ssh_ready_marker("session-lifecycle");
    for shell in [
        crate::ssh_shell_integration::ShellKind::Bash,
        crate::ssh_shell_integration::ShellKind::Zsh,
        crate::ssh_shell_integration::ShellKind::Fish,
    ] {
        let script = super::persistent_script(shell).expect("persistent integration script");
        assert!(script.contains("133;A"), "missing A for {shell:?}");
        assert!(script.contains("133;B"), "missing B for {shell:?}");
        assert!(script.contains("133;C"), "missing C for {shell:?}");
        assert!(script.contains("133;D"), "missing D for {shell:?}");
        let inline =
            super::ssh_shell_injection_script(shell, &ready, super::ShellIntegrationMode::Full)
                .expect("inline script");
        assert!(inline.contains("NyaTermReady:session-lifecycle"));
    }

    let bash = super::persistent_script(crate::ssh_shell_integration::ShellKind::Bash)
        .expect("bash script");
    assert!(bash.contains("NYATERM_BASH_HOOKS_READY:-"));
    let zsh =
        super::persistent_script(crate::ssh_shell_integration::ShellKind::Zsh).expect("zsh script");
    assert!(zsh.matches("NYATERM_ZSH_HOOKS_READY:-").count() >= 4);
    let fish = super::persistent_script(crate::ssh_shell_integration::ShellKind::Fish)
        .expect("fish script");
    assert!(fish.matches("NYATERM_FISH_HOOKS_READY").count() >= 4);
}

#[test]
fn cwd_only_shell_scripts_omit_semantic_markers_and_bash_debug_trap() {
    let ready = crate::ssh_shell_integration::build_ssh_ready_marker("session-cwd-only");
    for shell in [
        crate::ssh_shell_integration::ShellKind::Bash,
        crate::ssh_shell_integration::ShellKind::Zsh,
        crate::ssh_shell_integration::ShellKind::Fish,
    ] {
        let script =
            super::ssh_shell_injection_script(shell, &ready, super::ShellIntegrationMode::CwdOnly)
                .expect("cwd-only script");
        assert!(
            !script.contains("133;"),
            "unexpected semantic marker for {shell:?}"
        );
        assert!(script.contains("NyaTermCommand"));
        assert!(script.contains("NyaTermReady:session-cwd-only"));
        if shell == crate::ssh_shell_integration::ShellKind::Bash {
            assert!(!script.contains("DEBUG"));
        }
    }
}

/// Feeds a pty master in small whole-line batches instead of one large write.
///
/// Linux's line discipline applies back-pressure to a master write once its buffer
/// fills, so a multi-KiB burst is delivered intact. Darwin compares the raw plus
/// canonical queue against `TTYHOG` (about a kilobyte) and *discards* the excess
/// instead, silently truncating the tail. Batching by whole lines keeps canonical
/// mode's per-line assembly intact while leaving the reader time to drain.
fn write_pty_paced(writer: &mut impl Write, payload: &str) {
    const BATCH_LIMIT: usize = 256;

    let mut batch = String::new();
    let mut flush_batch = |batch: &mut String, pause: bool| {
        if batch.is_empty() {
            return;
        }
        writer
            .write_all(batch.as_bytes())
            .expect("write paced pty batch");
        writer.flush().expect("flush paced pty batch");
        batch.clear();
        if pause {
            std::thread::sleep(Duration::from_millis(5));
        }
    };

    for line in payload.split_inclusive('\n') {
        if !batch.is_empty() && batch.len() + line.len() > BATCH_LIMIT {
            flush_batch(&mut batch, true);
        }
        batch.push_str(line);
    }
    flush_batch(&mut batch, false);
}

/// The batching must be byte-for-byte transparent, or a probe failure would be the
/// harness losing input rather than the behaviour under test.
#[test]
fn paced_pty_writes_preserve_the_payload_exactly() {
    let mut payload = String::new();
    for index in 0..200 {
        payload.push_str(&format!("line-{index} {}\n", "x".repeat(index % 97)));
    }
    payload.push_str("trailing line without newline");

    let mut sink = Vec::new();
    write_pty_paced(&mut sink, &payload);

    assert_eq!(String::from_utf8(sink).expect("utf8 sink"), payload);
}

#[cfg(unix)]
fn run_bash_injection_history_probe(
    mode: super::ShellIntegrationMode,
    history_initially_enabled: bool,
) -> Option<String> {
    let ready = crate::ssh_shell_integration::build_ssh_ready_marker("history-probe");
    let script = super::ssh_shell_injection_script(
        crate::ssh_shell_integration::ShellKind::Bash,
        &ready,
        mode,
    )
    .expect("bash injection script");
    run_interactive_bash_probe(&script, history_initially_enabled)
}

#[cfg(unix)]
#[test]
fn docker_relay_first_pull_refreshes_before_bash_history_capture() {
    use crate::ssh_shell_integration::{
        ShellIntegrationMode, ShellKind, prepare_shell_integration,
    };
    let dir = tempfile::tempdir().unwrap();
    let route = dir.path().join("route");
    let route = route.to_str().unwrap();
    let mut integration =
        prepare_shell_integration(ShellKind::Bash, "probe", ShellIntegrationMode::Full).unwrap();
    integration.bind_docker_relay("/tmp/nyaterm-route-probe/route", false);
    let script = String::from_utf8(integration.inline_script())
        .unwrap()
        .replace(
            "/tmp/nyaterm-route-probe/route",
            &route.replace('\'', "'\\''"),
        );
    // Emulate the remote write after the prompt refresh and before the
    // next user command. Never invoke a real Docker executable.
    for mode in [
        "true",
        "HISTSIZE=0",
        "set +o history; history -c",
        "history -c; HISTCONTROL=ignorespace",
    ] {
        std::fs::write(route, "off\n").unwrap();
        let probe = format!(
            r#"{script}
{mode}
activate() {{ echo pending > '{}'; }}
precmd_functions+=(activate)
 PATH=/nonexistent docker pull alpine; printf "relay-result=%s\n" "$?"
"#,
            route.replace('\'', "'\\''")
        );
        let Some(output) = run_interactive_bash_probe(&probe, true) else {
            return;
        };
        assert!(
            output.contains("NyaTerm: Docker Relay unavailable"),
            "{mode}: {output}"
        );
        assert!(output.contains("relay-result=1"), "{mode}: {output}");
    }
}

#[cfg(unix)]
fn run_interactive_bash_probe(script: &str, history_initially_enabled: bool) -> Option<String> {
    if std::process::Command::new("bash")
        .arg("--version")
        .output()
        .is_err()
    {
        return None;
    }
    let pty = native_pty_system()
        .openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("open bash history probe pty");
    let mut command = CommandBuilder::new("bash");
    command.args(["--noprofile", "--norc", "-i"]);
    command.env("HISTFILE", "/dev/null");
    command.env("PS1", "");
    command.env("TERM", "xterm-256color");
    command.env_remove("PROMPT_COMMAND");
    command.env_remove("HISTCONTROL");

    let mut reader = pty
        .master
        .try_clone_reader()
        .expect("clone bash history probe reader");
    let mut writer = pty
        .master
        .take_writer()
        .expect("take bash history probe writer");
    let mut child = pty
        .slave
        .spawn_command(command)
        .expect("spawn bash history probe");
    drop(pty.slave);

    let output = Arc::new(Mutex::new(Vec::new()));
    let reader_output = output.clone();
    let reader_thread = std::thread::spawn(move || {
        let mut buffer = [0_u8; 4096];
        while let Ok(read) = reader.read(&mut buffer) {
            if read == 0 {
                break;
            }
            reader_output
                .lock()
                .expect("bash history probe output lock")
                .extend_from_slice(&buffer[..read]);
        }
    });

    writer
        .write_all(b"stty -echo\nprintf '__NYATERM_PTY_READY__\\n'\n")
        .expect("initialize bash history probe");
    writer.flush().expect("flush bash history probe setup");

    let setup_deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let ready = output
            .lock()
            .expect("bash history probe output lock")
            .windows(b"__NYATERM_PTY_READY__\r\n".len())
            .any(|window| window == b"__NYATERM_PTY_READY__\r\n");
        if ready {
            break;
        }
        if Instant::now() >= setup_deadline {
            let _ = child.kill();
            panic!("timed out preparing interactive bash");
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    let mut commands = String::from("history -c\nprintf '__NYATERM_USER_BEFORE__\\n'\n");
    if !history_initially_enabled {
        commands.push_str("set +o history\n");
    }
    commands.push_str(script);
    commands.push_str(
        "if [[ -o history ]]; then printf '__NYATERM_HISTORY_STATE__:enabled\\n'; else printf '__NYATERM_HISTORY_STATE__:disabled\\n'; fi\nprintf '__NYATERM_HISTORY_BEGIN__\\n'\nHISTTIMEFORMAT= builtin history\nprintf '__NYATERM_HISTORY_END__\\n'\nexit\n",
    );
    write_pty_paced(&mut writer, &commands);

    let child_deadline = Instant::now() + Duration::from_secs(30);
    let status = loop {
        if let Some(status) = child.try_wait().expect("poll bash history probe") {
            break status;
        }
        if Instant::now() >= child_deadline {
            let _ = child.kill();
            // Report what the shell actually produced. A truncated transcript means
            // the pty dropped input; a complete one that never exits means bash
            // stalled executing the script.
            let captured =
                String::from_utf8_lossy(&output.lock().expect("bash history probe output lock"))
                    .into_owned();
            panic!("interactive bash history probe timed out; captured: {captured:?}");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(status.success(), "bash history probe failed: {status:?}");
    drop(writer);
    drop(pty.master);
    reader_thread
        .join()
        .expect("join bash history probe reader");

    Some(
        String::from_utf8_lossy(&output.lock().expect("bash history probe output lock"))
            .into_owned(),
    )
}

#[cfg(unix)]
fn bash_history_probe_section(output: &str) -> &str {
    let start_marker = "__NYATERM_HISTORY_BEGIN__\r\n";
    let end_marker = "__NYATERM_HISTORY_END__";
    let start = output
        .rfind(start_marker)
        .expect("bash history probe start marker")
        + start_marker.len();
    let end = output[start..]
        .find(end_marker)
        .map(|offset| start + offset)
        .expect("bash history probe end marker");
    &output[start..end]
}

#[cfg(unix)]
#[test]
fn bash_inline_shell_integration_does_not_pollute_enabled_history() {
    for mode in [
        super::ShellIntegrationMode::Full,
        super::ShellIntegrationMode::CwdOnly,
    ] {
        let Some(output) = run_bash_injection_history_probe(mode, true) else {
            return;
        };
        assert!(
            output.contains("__NYATERM_HISTORY_STATE__:enabled"),
            "history was not restored for {mode:?}: {output:?}"
        );
        let history = bash_history_probe_section(&output);
        assert!(
            history.contains("__NYATERM_USER_BEFORE__"),
            "pre-injection history was lost for {mode:?}: {history:?}"
        );
        for leaked in ["NYATERM_INJ", "__nyaterm_", "__nya_bp_"] {
            assert!(
                !history.contains(leaked),
                "injected Bash source leaked into history for {mode:?}: {history:?}"
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn bash_inline_shell_integration_preserves_disabled_history() {
    for mode in [
        super::ShellIntegrationMode::Full,
        super::ShellIntegrationMode::CwdOnly,
    ] {
        let Some(output) = run_bash_injection_history_probe(mode, false) else {
            return;
        };
        assert!(
            output.contains("__NYATERM_HISTORY_STATE__:disabled"),
            "history was unexpectedly enabled for {mode:?}: {output:?}"
        );
        let history = bash_history_probe_section(&output);
        assert!(
            history.contains("__NYATERM_USER_BEFORE__"),
            "pre-injection history was lost for {mode:?}: {history:?}"
        );
        for leaked in ["NYATERM_INJ", "__nyaterm_", "__nya_bp_"] {
            assert!(
                !history.contains(leaked),
                "injected Bash source leaked into disabled history for {mode:?}: {history:?}"
            );
        }
    }
}

#[cfg(unix)]
#[derive(Clone, Copy)]
enum UploadedHistoryProbeState {
    Default,
    BashHistoryDisabled,
    FishPrivate,
    ZshSavedHistory,
    ZshSharedHistory,
    ZshIgnoreSpace,
    ZshUnprivileged,
}

#[cfg(unix)]
#[derive(Clone, Copy)]
enum HistoryProbeDelivery {
    Uploaded,
    Inline,
    RcActivation,
}

#[cfg(unix)]
fn run_uploaded_shell_history_probe(
    shell: crate::ssh_shell_integration::ShellKind,
    mode: super::ShellIntegrationMode,
    initial_state: UploadedHistoryProbeState,
) -> Option<(String, std::path::PathBuf)> {
    run_shell_history_probe(shell, mode, initial_state, HistoryProbeDelivery::Uploaded)
}

#[cfg(unix)]
fn run_shell_history_probe(
    shell: crate::ssh_shell_integration::ShellKind,
    mode: super::ShellIntegrationMode,
    initial_state: UploadedHistoryProbeState,
    delivery: HistoryProbeDelivery,
) -> Option<(String, std::path::PathBuf)> {
    let executable = match shell {
        crate::ssh_shell_integration::ShellKind::Bash => "bash",
        crate::ssh_shell_integration::ShellKind::Zsh => "zsh",
        crate::ssh_shell_integration::ShellKind::Fish => "fish",
        crate::ssh_shell_integration::ShellKind::PosixSh
        | crate::ssh_shell_integration::ShellKind::Unknown => return None,
    };
    if !std::process::Command::new(executable)
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success())
    {
        return None;
    }

    let probe_id = uuid::Uuid::new_v4().simple().to_string();
    let remote_dir = std::env::temp_dir().join(format!(".nyaterm_inj_{probe_id}"));
    let remote_path = remote_dir.join("script.sh");
    let state_dir_guard =
        nyaterm_core::test_support::TestTempDir::new(&format!("nyaterm-history-probe-{probe_id}"));
    let state_dir = state_dir_guard.path().to_path_buf();
    std::fs::create_dir(&remote_dir).expect("create uploaded integration probe directory");
    std::fs::create_dir(&state_dir).expect("create shell history probe state directory");

    let history_file = state_dir.join("original-history");
    std::fs::write(&history_file, "print -r -- '__NYATERM_FILE_BEFORE__'\n")
        .expect("history fixture");
    if matches!(initial_state, UploadedHistoryProbeState::ZshUnprivileged) {
        use std::os::unix::fs::PermissionsExt as _;
        for dir in [&state_dir, &remote_dir] {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o777)).unwrap();
        }
        std::fs::set_permissions(&history_file, std::fs::Permissions::from_mode(0o666)).unwrap();
    }
    if matches!(initial_state, UploadedHistoryProbeState::ZshUnprivileged)
        && unsafe { libc::geteuid() } == 0
        && std::path::Path::new("/usr/sbin/runuser").exists()
    {
        assert!(
            std::process::Command::new("chown")
                .arg("nobody")
                .arg(&remote_dir)
                .status()
                .unwrap()
                .success()
        );
    }
    let ready = crate::ssh_shell_integration::build_ssh_ready_marker("uploaded-history-probe");
    let integration =
        super::prepare_shell_integration(shell, &ready, mode).expect("prepared shell integration");
    std::fs::write(&remote_path, integration.upload_payload())
        .expect("write uploaded integration probe script");
    let injected = match delivery {
        HistoryProbeDelivery::Uploaded => String::from_utf8(integration.uploaded_script(
            remote_path.to_str().expect("utf8 uploaded script path"),
            remote_dir.to_str().expect("utf8 uploaded script directory"),
        ))
        .expect("utf8 uploaded integration command"),
        HistoryProbeDelivery::Inline => String::from_utf8(integration.inline_script()).unwrap(),
        HistoryProbeDelivery::RcActivation => {
            assert!(matches!(
                shell,
                crate::ssh_shell_integration::ShellKind::Zsh
            ));
            std::fs::write(
                &remote_path,
                crate::ssh_shell_integration::persistent_script(shell).unwrap(),
            )
            .unwrap();
            crate::ssh_shell_integration::activation_script(shell, &ready, mode)
                .unwrap()
                .replace(
                    "$HOME/.config/nyaterm/shell-integration.zsh",
                    remote_path.to_str().unwrap(),
                )
        }
    };

    let pty = native_pty_system()
        .openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("open uploaded shell history probe pty");
    let unprivileged = matches!(initial_state, UploadedHistoryProbeState::ZshUnprivileged);
    let mut command = if unprivileged && unsafe { libc::geteuid() } == 0 {
        if !std::path::Path::new("/usr/sbin/runuser").exists() {
            return None;
        }
        let mut command = CommandBuilder::new("/usr/sbin/runuser");
        command.args(["-u", "nobody", "--", executable]);
        command
    } else {
        CommandBuilder::new(executable)
    };
    match shell {
        crate::ssh_shell_integration::ShellKind::Bash => {
            command.args(["--noprofile", "--norc", "-i"]);
            command.env("HISTFILE", "/dev/null");
            command.env("PS1", "");
            command.env_remove("PROMPT_COMMAND");
            command.env_remove("HISTCONTROL");
        }
        crate::ssh_shell_integration::ShellKind::Zsh => {
            command.args(["-f", "-i"]);
            if matches!(initial_state, UploadedHistoryProbeState::Default) {
                command.env("HISTFILE", "/dev/null");
            } else {
                command.env("HISTFILE", history_file.to_string_lossy().to_string());
            }
            command.env("PROMPT", "");
            command.env("RPROMPT", "");
            // Any accidental history scratch files must remain inside the fixture.
            command.env("TMPDIR", state_dir.to_string_lossy().to_string());
        }
        crate::ssh_shell_integration::ShellKind::Fish => {
            if matches!(initial_state, UploadedHistoryProbeState::FishPrivate) {
                command.args(["--private", "--interactive"]);
            } else {
                command.arg("--interactive");
            }
            command.env("fish_greeting", "");
            command.env("fish_history", format!("nyaterm_probe_{probe_id}"));
            command.env("XDG_DATA_HOME", state_dir.to_string_lossy().to_string());
            command.env("XDG_CONFIG_HOME", state_dir.to_string_lossy().to_string());
        }
        crate::ssh_shell_integration::ShellKind::PosixSh
        | crate::ssh_shell_integration::ShellKind::Unknown => unreachable!(),
    }
    command.env("TERM", "xterm-256color");

    let mut reader = pty
        .master
        .try_clone_reader()
        .expect("clone uploaded shell history probe reader");
    let mut writer = pty
        .master
        .take_writer()
        .expect("take uploaded shell history probe writer");
    let mut child = pty
        .slave
        .spawn_command(command)
        .expect("spawn uploaded shell history probe");
    drop(pty.slave);

    let output = Arc::new(Mutex::new(Vec::new()));
    let reader_output = output.clone();
    let reader_thread = std::thread::spawn(move || {
        let mut buffer = [0_u8; 4096];
        while let Ok(read) = reader.read(&mut buffer) {
            if read == 0 {
                break;
            }
            reader_output
                .lock()
                .expect("uploaded shell history probe output lock")
                .extend_from_slice(&buffer[..read]);
        }
    });

    let setup = match shell {
        crate::ssh_shell_integration::ShellKind::Fish => {
            "stty -echo\nset -g fish_greeting\nfunction fish_prompt; end\nprintf '__NYATERM_PTY_READY__\\n'\n"
        }
        _ => "stty -echo\nprintf '__NYATERM_PTY_READY__\\n'\n",
    };
    writer
        .write_all(setup.as_bytes())
        .expect("initialize uploaded shell history probe");
    writer
        .flush()
        .expect("flush uploaded shell history probe setup");

    let setup_deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let ready = output
            .lock()
            .expect("uploaded shell history probe output lock")
            .windows(b"__NYATERM_PTY_READY__\r\n".len())
            .any(|window| window == b"__NYATERM_PTY_READY__\r\n");
        if ready {
            break;
        }
        if Instant::now() >= setup_deadline {
            let _ = child.kill();
            panic!("timed out preparing interactive {executable}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    let mut commands = match shell {
        crate::ssh_shell_integration::ShellKind::Bash => {
            "history -c\nprintf '__NYATERM_USER_BEFORE__\\n'\n".to_string()
        }
        crate::ssh_shell_integration::ShellKind::Zsh => {
            // -f suppresses user startup files and unsets RCS; re-enable exit history saving
            // after startup so the fixture exercises a normal persistent history context.
            "setopt RCS\nHISTSIZE=0\nHISTSIZE=1000\nprint -r -- '__NYATERM_USER_BEFORE__'\n"
                .to_string()
        }
        crate::ssh_shell_integration::ShellKind::Fish => {
            "printf '__NYATERM_USER_BEFORE__\\n'\n".to_string()
        }
        crate::ssh_shell_integration::ShellKind::PosixSh
        | crate::ssh_shell_integration::ShellKind::Unknown => unreachable!(),
    };
    match initial_state {
        UploadedHistoryProbeState::Default => {}
        UploadedHistoryProbeState::BashHistoryDisabled => commands.push_str("set +o history\n"),
        UploadedHistoryProbeState::FishPrivate => {}
        UploadedHistoryProbeState::ZshSavedHistory | UploadedHistoryProbeState::ZshUnprivileged => commands.push_str("SAVEHIST=1000\nunsetopt HIST_IGNORE_SPACE SHARE_HISTORY INC_APPEND_HISTORY\nfc -R \"$HISTFILE\"\n"),
        UploadedHistoryProbeState::ZshSharedHistory => commands.push_str("SAVEHIST=1000\nunsetopt HIST_IGNORE_SPACE\nsetopt SHARE_HISTORY\nfc -R \"$HISTFILE\"\n"),
        UploadedHistoryProbeState::ZshIgnoreSpace => commands.push_str("SAVEHIST=1000\nsetopt HIST_IGNORE_SPACE INC_APPEND_HISTORY\nfc -R \"$HISTFILE\"\n"),
    }
    if matches!(shell, crate::ssh_shell_integration::ShellKind::Zsh) {
        commands.push_str("printf '__NYATERM_OPTIONS_BEFORE__:%s:%s:%s\\n' $options[histignorespace] $options[sharehistory] $options[incappendhistory]\n");
    }
    commands.push_str(&injected);
    if matches!(shell, crate::ssh_shell_integration::ShellKind::Zsh) {
        commands.push_str("printf '__NYATERM_OPTIONS_AFTER__:%s:%s:%s\\n' $options[histignorespace] $options[sharehistory] $options[incappendhistory]\n");
    }
    match shell {
        crate::ssh_shell_integration::ShellKind::Bash => commands.push_str(
            "if [[ -o history ]]; then printf '__NYATERM_HISTORY_STATE__:enabled\\n'; else printf '__NYATERM_HISTORY_STATE__:disabled\\n'; fi\nprintf '__NYATERM_HISTORY_BEGIN__\\n'\nHISTTIMEFORMAT= builtin history\nprintf '__NYATERM_HISTORY_END__\\n'\nexit\n",
        ),
        crate::ssh_shell_integration::ShellKind::Zsh => commands.push_str(
            "print -r -- '__NYATERM_USER_AFTER__'\nprintf '__NYATERM_UID__:%s\\n' $(id -u)\nfc -P 2>/dev/null\nprintf '__NYATERM_HISTORY_STACK__:%s\\n' $?\nprintf '__NYATERM_HISTORY_BEGIN__\\n'\nfc -l 1\nprintf '__NYATERM_HISTORY_END__\\n'\nexit\n",
        ),
        crate::ssh_shell_integration::ShellKind::Fish => commands.push_str(
            "if set -q fish_private_mode; printf '__NYATERM_PRIVATE_STATE__:enabled\\n'; else; printf '__NYATERM_PRIVATE_STATE__:disabled\\n'; end\nprintf '__NYATERM_HISTORY_BEGIN__\\n'\nhistory\nprintf '__NYATERM_HISTORY_END__\\n'\nexit\n",
        ),
        crate::ssh_shell_integration::ShellKind::PosixSh | crate::ssh_shell_integration::ShellKind::Unknown => unreachable!(),
    }
    write_pty_paced(&mut writer, &commands);

    let child_deadline = Instant::now() + Duration::from_secs(30);
    let status = loop {
        if let Some(status) = child.try_wait().expect("poll uploaded shell history probe") {
            break status;
        }
        if Instant::now() >= child_deadline {
            let _ = child.kill();
            let captured = String::from_utf8_lossy(
                &output
                    .lock()
                    .expect("uploaded shell history probe output lock"),
            )
            .into_owned();
            panic!("interactive {executable} history probe timed out: {captured:?}");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(
        status.success(),
        "uploaded {executable} history probe failed: {status:?}"
    );
    drop(writer);
    drop(pty.master);
    reader_thread
        .join()
        .expect("join uploaded shell history probe reader");
    let captured =
        String::from_utf8_lossy(&output.lock().expect("uploaded history probe output lock"))
            .into_owned();
    if matches!(shell, crate::ssh_shell_integration::ShellKind::Zsh) {
        let option_value = |prefix: &str| {
            captured
                .lines()
                .filter_map(|line| {
                    line.find(prefix)
                        .map(|start| line[start + prefix.len()..].trim())
                })
                .find(|value| {
                    value.split(':').all(|part| part == "on" || part == "off")
                        || (!value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()))
                })
                .expect("shell probe result, excluding command echo and history entries")
        };
        assert_eq!(
            option_value("__NYATERM_OPTIONS_BEFORE__:"),
            option_value("__NYATERM_OPTIONS_AFTER__:")
        );
        if unprivileged {
            assert_ne!(option_value("__NYATERM_UID__:"), "0");
        }
    }
    if matches!(shell, crate::ssh_shell_integration::ShellKind::Zsh) {
        let leftovers: Vec<String> = std::fs::read_dir(&state_dir)
            .expect("read zsh history probe state directory")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with("nyaterm-hist."))
            .collect();
        assert!(
            leftovers.is_empty(),
            "zsh history guard left temporary files behind: {leftovers:?}"
        );
    }
    if matches!(
        initial_state,
        UploadedHistoryProbeState::ZshSavedHistory
            | UploadedHistoryProbeState::ZshSharedHistory
            | UploadedHistoryProbeState::ZshIgnoreSpace
            | UploadedHistoryProbeState::ZshUnprivileged
    ) {
        let history = std::fs::read_to_string(&history_file).unwrap();
        assert!(history.contains("__NYATERM_FILE_BEFORE__"));
        assert!(
            history.contains("__NYATERM_USER_AFTER__"),
            "saved history missing post-injection command for {mode:?}: {history:?}; PTY: {captured:?}"
        );
        for leaked in [
            "NYATERM_INJ",
            "__nyaterm_",
            ".nyaterm_inj_",
            "NyaTermReady:",
        ] {
            assert!(
                !history.contains(leaked),
                "injection leaked into history file: {leaked}"
            );
        }
    }
    let _ = std::fs::remove_dir_all(&state_dir);
    if !matches!(delivery, HistoryProbeDelivery::Uploaded) {
        std::fs::remove_dir_all(&remote_dir).unwrap();
    }
    Some((captured, remote_dir))
}

#[cfg(unix)]
fn uploaded_history_probe_section(output: &str) -> &str {
    let start_marker = "__NYATERM_HISTORY_BEGIN__";
    let end_marker = "__NYATERM_HISTORY_END__";
    let start_line = format!("{start_marker}\r\n");
    let start = output
        .rfind(&start_line)
        .map(|offset| offset + start_line.len())
        .expect("history probe start marker line");
    let end_line = format!("{end_marker}\r\n");
    let end = output[start..]
        .find(&end_line)
        .map(|offset| start + offset)
        .expect("history probe end marker line");
    &output[start..end]
}

#[cfg(unix)]
fn assert_uploaded_integration_is_private(
    shell: crate::ssh_shell_integration::ShellKind,
    mode: super::ShellIntegrationMode,
    initial_state: UploadedHistoryProbeState,
) -> Option<String> {
    let (output, remote_dir) = run_uploaded_shell_history_probe(shell, mode, initial_state)?;
    let ready = crate::ssh_shell_integration::build_ssh_ready_marker("uploaded-history-probe");
    assert!(
        output.contains(&ready),
        "ready marker missing for {shell:?} {mode:?}: {output:?}"
    );
    assert!(
        !remote_dir.exists(),
        "uploaded integration directory was not removed for {shell:?} {mode:?}: {remote_dir:?}"
    );
    let history = uploaded_history_probe_section(&output);
    assert!(
        history.contains("__NYATERM_USER_BEFORE__"),
        "pre-injection history was lost for {shell:?} {mode:?}: {history:?}"
    );
    for leaked in [
        ".nyaterm_inj_",
        "script.sh",
        "NYATERM_INJ",
        "__nyaterm_",
        "__nya_bp_",
        "NyaTermReady:",
    ] {
        assert!(
            !history.contains(leaked),
            "uploaded integration leaked {leaked:?} for {shell:?} {mode:?}: {history:?}"
        );
    }
    Some(output)
}

#[cfg(unix)]
#[test]
fn bash_uploaded_shell_integration_preserves_history_state_without_pollution() {
    for mode in [
        super::ShellIntegrationMode::Full,
        super::ShellIntegrationMode::CwdOnly,
    ] {
        let enabled = assert_uploaded_integration_is_private(
            crate::ssh_shell_integration::ShellKind::Bash,
            mode,
            UploadedHistoryProbeState::Default,
        );
        if let Some(output) = enabled {
            assert!(output.contains("__NYATERM_HISTORY_STATE__:enabled\r\n"));
        } else {
            return;
        }
        let disabled = assert_uploaded_integration_is_private(
            crate::ssh_shell_integration::ShellKind::Bash,
            mode,
            UploadedHistoryProbeState::BashHistoryDisabled,
        )
        .expect("Bash availability was already established");
        assert!(disabled.contains("__NYATERM_HISTORY_STATE__:disabled\r\n"));
    }
}

#[cfg(unix)]
#[test]
fn zsh_uploaded_shell_integration_restores_history_stack_without_pollution() {
    for mode in [
        super::ShellIntegrationMode::Full,
        super::ShellIntegrationMode::CwdOnly,
    ] {
        let Some(output) = assert_uploaded_integration_is_private(
            crate::ssh_shell_integration::ShellKind::Zsh,
            mode,
            UploadedHistoryProbeState::Default,
        ) else {
            return;
        };
        assert!(
            output.contains("__NYATERM_HISTORY_STACK__:1\r\n"),
            "injection left an extra Zsh history stack for {mode:?}: {output:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn zsh_saved_history_and_options_survive_injection_including_unprivileged_shell() {
    for state in [
        UploadedHistoryProbeState::ZshSavedHistory,
        UploadedHistoryProbeState::ZshSharedHistory,
        UploadedHistoryProbeState::ZshIgnoreSpace,
        UploadedHistoryProbeState::ZshUnprivileged,
    ] {
        for mode in [
            super::ShellIntegrationMode::Full,
            super::ShellIntegrationMode::CwdOnly,
        ] {
            let Some(output) = assert_uploaded_integration_is_private(
                crate::ssh_shell_integration::ShellKind::Zsh,
                mode,
                state,
            ) else {
                return;
            };
            assert!(output.contains("__NYATERM_HISTORY_STACK__:1\r\n"));
            assert!(uploaded_history_probe_section(&output).contains("__NYATERM_USER_AFTER__"));
        }
    }
}

#[cfg(unix)]
#[test]
fn fish_uploaded_shell_integration_preserves_private_mode_without_pollution() {
    for mode in [
        super::ShellIntegrationMode::Full,
        super::ShellIntegrationMode::CwdOnly,
    ] {
        for (initial_state, expected) in [
            (UploadedHistoryProbeState::Default, "disabled"),
            (UploadedHistoryProbeState::FishPrivate, "enabled"),
        ] {
            let Some(output) = assert_uploaded_integration_is_private(
                crate::ssh_shell_integration::ShellKind::Fish,
                mode,
                initial_state,
            ) else {
                return;
            };
            assert!(
                output.contains(&format!("__NYATERM_PRIVATE_STATE__:{expected}\r\n")),
                "Fish private mode changed for {mode:?}: {output:?}"
            );
        }
    }
}

/// A real GNU bash we can hand a script to, or `None` when the platform only has a
/// stand-in. On Windows `bash` on `PATH` is often `System32\bash.exe`, the WSL
/// launcher: it starts fine (so spawning succeeds) but without an installed
/// distribution it fails with its message on stdout, which used to surface as an
/// empty "bash syntax error:".
fn gnu_bash_for_syntax_check() -> Option<std::process::Command> {
    let probe = std::process::Command::new("bash")
        .arg("--version")
        .output()
        .ok()?;
    if !probe.status.success() {
        return None;
    }
    if !String::from_utf8_lossy(&probe.stdout).contains("GNU bash") {
        return None;
    }
    Some(std::process::Command::new("bash"))
}

#[test]
fn generated_bash_shell_integration_scripts_pass_syntax_check() {
    let Some(_) = gnu_bash_for_syntax_check() else {
        return;
    };
    let ready = crate::ssh_shell_integration::build_ssh_ready_marker("syntax-check");
    let scripts = [
        super::persistent_script(crate::ssh_shell_integration::ShellKind::Bash)
            .expect("persistent bash script")
            .to_string(),
        super::ssh_shell_injection_script(
            crate::ssh_shell_integration::ShellKind::Bash,
            &ready,
            super::ShellIntegrationMode::Full,
        )
        .expect("full bash script"),
        super::ssh_shell_injection_script(
            crate::ssh_shell_integration::ShellKind::Bash,
            &ready,
            super::ShellIntegrationMode::CwdOnly,
        )
        .expect("cwd-only bash script"),
        super::activation_script(
            crate::ssh_shell_integration::ShellKind::Bash,
            &ready,
            super::ShellIntegrationMode::Full,
        )
        .expect("bash activation script"),
    ];
    for (index, script) in scripts.into_iter().enumerate() {
        // Pipe the script into `bash -n` on stdin rather than passing it as a path or
        // as `-c <script>`: on Windows `bash` is either Git Bash, which rebuilds argv
        // from the raw command line and mangles a multi-KiB argument containing
        // newlines and quotes, or the WSL launcher, which cannot open a Windows path.
        // Stdin needs neither argv quoting nor path translation.
        let mut child = gnu_bash_for_syntax_check()
            .expect("gnu bash")
            .arg("-n")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn bash syntax check");
        child
            .stdin
            .take()
            .expect("bash syntax check stdin")
            .write_all(script.as_bytes())
            .expect("write bash syntax check script");
        let output = child
            .wait_with_output()
            .expect("wait for bash syntax check");
        assert!(
            output.status.success(),
            "script {index} failed bash syntax check ({}): {}{}",
            output.status,
            String::from_utf8_lossy(&output.stderr),
            String::from_utf8_lossy(&output.stdout),
        );
    }
}

#[test]
fn ssh_activation_and_persistent_scripts_match_rc_file_mode_contract() {
    let ready = crate::ssh_shell_integration::build_ssh_ready_marker("session-1");
    let activation = super::activation_script(
        crate::ssh_shell_integration::ShellKind::Bash,
        &ready,
        super::ShellIntegrationMode::Full,
    )
    .expect("activation script");
    let persistent = super::persistent_script(crate::ssh_shell_integration::ShellKind::Bash)
        .expect("persistent script");
    let block = super::rc_managed_block(crate::ssh_shell_integration::ShellKind::Bash)
        .expect("managed block");

    assert!(activation.contains("shell-integration.bash"));
    assert!(activation.contains("NyaTermReady:session-1"));
    assert!(activation.contains("__nyaterm_install_prompt full"));
    let cwd_activation = super::activation_script(
        crate::ssh_shell_integration::ShellKind::Bash,
        &ready,
        super::ShellIntegrationMode::CwdOnly,
    )
    .expect("cwd-only activation script");
    assert!(cwd_activation.contains("__nyaterm_install_prompt cwd"));
    assert!(persistent.contains("__nyaterm_install_prompt"));
    assert!(persistent.contains("NyaTermCommand:%s"));
    assert!(block.contains("# >>> nyaterm shell integration >>>"));
    assert!(block.contains("shell-integration.bash"));
}

#[test]
fn ssh_osc_stripper_extracts_cwd_and_command_without_leaking_private_markers() {
    let ready = crate::ssh_shell_integration::build_ssh_ready_marker("session-1");
    let legacy = crate::ssh_shell_integration::build_legacy_ssh_ready_marker(&ready);
    let mut stripper = super::OscStripper::new(&ready, legacy.as_deref());
    let command = base64::engine::general_purpose::STANDARD.encode("git status");

    let first = stripper.push("hello\x1b]7;file://host/home/user".as_bytes());
    assert_eq!(first.visible, b"hello");
    assert!(first.cwd_paths.is_empty());

    let second = stripper.push(
        format!(
            "\x07x\x1b]7777;DflyCommand:{command}\x07y\x1b]7777;DflyReady:session-1\x07prompt$ "
        )
        .as_bytes(),
    );

    assert_eq!(second.visible, b"xyprompt$ ");
    assert_eq!(second.visible_after_ready, b"prompt$ ");
    assert_eq!(second.cwd_paths, vec!["/home/user".to_string()]);
    assert_eq!(second.accepted_commands, vec!["git status".to_string()]);
    assert!(second.ready);
}

#[test]
fn ssh_osc_stripper_ignores_ready_marker_for_other_sessions() {
    let ready = crate::ssh_shell_integration::build_ssh_ready_marker("session-1");
    let mut stripper = super::OscStripper::new(&ready, None);

    let result = stripper.push(b"a\x1b]7777;NyaTermReady:session-2\x07b");

    assert_eq!(result.visible, b"ab");
    assert!(!result.ready);
    assert!(result.visible_after_ready.is_empty());
}

#[test]
fn ssh_ready_marker_helpers_strip_current_and_legacy_markers() {
    let ready = crate::ssh_shell_integration::build_ssh_ready_marker("session-1").into_bytes();
    let legacy = crate::ssh_shell_integration::build_legacy_ssh_ready_marker(
        "\x1b]7777;NyaTermReady:session-1\x07",
    )
    .expect("legacy marker")
    .into_bytes();
    let payload = [
        b"before".as_slice(),
        ready.as_slice(),
        b"middle".as_slice(),
        legacy.as_slice(),
        b"after".as_slice(),
    ]
    .concat();

    assert_eq!(
        super::strip_ssh_ready_markers(&payload, &ready, Some(&legacy)),
        b"beforemiddleafter"
    );
}

#[test]
fn local_reader_thread_preserves_startup_output_and_routes_cwd_events() {
    let (_, integration) = crate::local_shell_integration::LocalShellIntegration::prepare(
        &crate::local_shell::ResolvedLocalShell {
            program: "wsl.exe".to_string(),
            args: Vec::new(),
        },
        "session-1",
    )
    .expect("wsl.exe receives the prompt script");

    let mut payload = b"startup noise".to_vec();
    payload.extend_from_slice(b"\x1b]7777;NyaTermReady:session-1\x07prompt> ");
    payload.extend_from_slice(b"\x1b]7;file://host/mnt/d/Codes\x07");

    let queue = SessionEventQueue::new();
    let handle = super::spawn_reader_thread(
        "session-1".to_string(),
        Box::new(std::io::Cursor::new(payload)),
        queue.clone(),
        Some(integration),
    )
    .expect("reader thread spawns");
    handle.join().expect("reader thread reaches EOF");

    let drain = queue.drain_with_output_budget(8, Some(4096));
    assert_eq!(drain.events.len(), 3);
    assert!(matches!(
        &drain.events[0],
        SessionEvent::CwdChanged { session_id, cwd }
            if session_id == "session-1" && cwd == "/mnt/d/Codes"
    ));
    assert!(matches!(
        &drain.events[1],
        SessionEvent::Output { data, .. } if data.as_slice() == b"startup noiseprompt> "
    ));
    assert!(matches!(&drain.events[2], SessionEvent::Exited { .. }));
}

#[test]
fn session_event_queue_drains_metadata_even_with_zero_output_budget() {
    let queue = SessionEventQueue::new();
    queue.push(SessionEvent::CwdChanged {
        session_id: "s1".to_string(),
        cwd: "/opt/app".to_string(),
    });
    queue.push(SessionEvent::CommandAccepted {
        session_id: "s1".to_string(),
        command: "pwd".to_string(),
    });

    let drain = queue.drain_with_output_budget(8, Some(0));

    assert_eq!(drain.events.len(), 2);
    assert!(matches!(
        &drain.events[0],
        SessionEvent::CwdChanged { cwd, .. } if cwd == "/opt/app"
    ));
    assert!(matches!(
        &drain.events[1],
        SessionEvent::CommandAccepted { command, .. } if command == "pwd"
    ));
}

#[test]
fn ssh_ready_marker_detection_returns_bytes_after_marker() {
    let ready = crate::ssh_shell_integration::build_ssh_ready_marker("session-1").into_bytes();
    let mut split = b"echoed injection".to_vec();
    split.extend_from_slice(&ready[..8]);
    assert!(super::bytes_after_ssh_ready_marker(&split, &ready, None).is_none());
    split.extend_from_slice(&ready[8..]);
    split.extend_from_slice(b"prompt$ ");

    assert_eq!(
        super::bytes_after_ssh_ready_marker(&split, &ready, None),
        Some(b"prompt$ ".as_slice())
    );
}

#[test]
fn forwarded_tcpip_dispatch_prefers_listener_specific_sender() {
    let (fallback_tx, _fallback_rx) = tokio_mpsc::channel(4);
    let (specific_tx, _specific_rx) = tokio_mpsc::channel(4);
    let dispatch = ForwardedTcpIpDispatch {
        fallback: Some(fallback_tx.clone()),
        by_listener: HashMap::from([(("127.0.0.1".to_string(), 2022), specific_tx.clone())]),
        ..Default::default()
    };

    let exact = forwarded_tcpip_sender_for(&dispatch, "127.0.0.1", 2022).expect("specific sender");
    assert!(exact.same_channel(&specific_tx));

    let fallback =
        forwarded_tcpip_sender_for(&dispatch, "127.0.0.1", 2200).expect("fallback sender");
    assert!(fallback.same_channel(&fallback_tx));

    let empty = ForwardedTcpIpDispatch::default();
    assert!(forwarded_tcpip_sender_for(&empty, "127.0.0.1", 2022).is_none());
}

#[test]
fn ssh_config_debug_redacts_password() {
    let config = SshSessionConfig {
        password: Some("super-secret".to_string().into()),
        ..Default::default()
    };
    let debug = format!("{config:?}");
    assert!(debug.contains("<redacted>"));
    assert!(!debug.contains("super-secret"));
}

#[test]
fn ssh_config_debug_redacts_key_material() {
    let config = SshSessionConfig {
        key_auth: Some(SshKeyAuthConfig {
            key_data: "-----BEGIN PRIVATE KEY-----secret-key".to_string().into(),
            cert_data: Some(
                "ssh-ed25519-cert-v01@openssh.com secret-cert"
                    .to_string()
                    .into(),
            ),
            passphrase: Some("key-passphrase".to_string().into()),
        }),
        ..Default::default()
    };
    let debug = format!("{config:?}");
    assert!(debug.contains("<redacted>"));
    assert!(!debug.contains("secret-key"));
    assert!(!debug.contains("secret-cert"));
    assert!(!debug.contains("key-passphrase"));
}

#[test]
fn ssh_key_auth_debug_redacts_material_when_formatted_directly() {
    let key_auth = SshKeyAuthConfig {
        key_data: "private-key-material".to_string().into(),
        cert_data: Some("certificate-material".to_string().into()),
        passphrase: Some("passphrase-material".to_string().into()),
    };

    let debug = format!("{key_auth:?}");
    assert!(debug.contains("<redacted>"));
    assert!(!debug.contains("private-key-material"));
    assert!(!debug.contains("certificate-material"));
    assert!(!debug.contains("passphrase-material"));
}

#[test]
fn ssh_config_debug_redacts_proxy_password() {
    let config = SshSessionConfig {
        proxy: Some(SshProxyConfig {
            protocol: "socks5".to_string(),
            host: "127.0.0.1".to_string(),
            port: 1080,
            command: None,
            username: Some("proxy-user".to_string()),
            password: Some("proxy-secret".to_string().into()),
        }),
        ..Default::default()
    };
    let debug = format!("{config:?}");
    assert!(debug.contains("<redacted>"));
    assert!(debug.contains("proxy-user"));
    assert!(!debug.contains("proxy-secret"));
}

#[test]
fn ssh_client_config_disables_idle_timeout_and_maps_keepalive() {
    let config = SshSessionConfig {
        keep_alive_interval_secs: 45,
        ..Default::default()
    };

    let client_config = ssh_client_config(&config).expect("client config");

    assert_eq!(client_config.inactivity_timeout, None);
    assert_eq!(
        client_config.keepalive_interval,
        Some(Duration::from_secs(45))
    );
    assert_eq!(client_config.keepalive_max, 3);

    let disabled = SshSessionConfig {
        keep_alive_interval_secs: 0,
        ..Default::default()
    };
    let disabled_client_config = ssh_client_config(&disabled).expect("disabled client config");

    assert_eq!(disabled_client_config.inactivity_timeout, None);
    assert_eq!(disabled_client_config.keepalive_interval, None);
}

#[test]
fn short_rsa_host_keys_require_explicit_opt_in_for_every_profile() {
    for profile in [
        crate::SshSessionProfile::Standard,
        crate::SshSessionProfile::NetworkDevice,
    ] {
        for allow in [false, true] {
            let config = SshSessionConfig {
                profile,
                allow_short_rsa_host_keys: allow,
                ..Default::default()
            };
            assert_eq!(
                ssh_client_config(&config)
                    .unwrap()
                    .allow_short_rsa_host_keys,
                allow
            );
        }
    }
}

#[test]
fn ssh_client_config_maps_custom_algorithm_preferences() {
    let preferences = SshAlgorithmPreferences {
        mode: SshAlgorithmMode::Custom,
        kex: vec!["curve25519-sha256".to_string()],
        ciphers: vec!["aes128-ctr".to_string()],
        macs: vec!["hmac-sha2-256".to_string()],
        host_keys: vec!["ssh-ed25519".to_string()],
    };
    let config = SshSessionConfig {
        ssh_algorithms: Some(preferences),
        ..Default::default()
    };

    let client_config = ssh_client_config(&config).expect("client config");

    assert_eq!(client_config.preferred.kex.as_ref(), &[kex::CURVE25519]);
    assert_eq!(
        client_config.preferred.cipher.as_ref(),
        &[cipher::AES_128_CTR]
    );
    assert_eq!(client_config.preferred.mac.as_ref(), &[mac::HMAC_SHA256]);
    assert_eq!(
        client_config.preferred.key.as_ref(),
        &[russh::keys::Algorithm::Ed25519]
    );
}

#[test]
fn ssh_algorithm_validation_rejects_empty_or_unknown_custom_lists() {
    let empty = SshAlgorithmPreferences {
        mode: SshAlgorithmMode::Custom,
        ..Default::default()
    };
    assert_eq!(
        validate_ssh_algorithm_preferences(Some(&empty)),
        Err(SshAlgorithmValidationError::EmptyList {
            kind: SshAlgorithmListKind::KeyExchange,
        })
    );

    let unknown = SshAlgorithmPreferences {
        mode: SshAlgorithmMode::Custom,
        kex: vec!["not-a-kex".to_string()],
        ciphers: vec!["aes128-ctr".to_string()],
        macs: vec!["hmac-sha2-256".to_string()],
        host_keys: vec!["ssh-ed25519".to_string()],
    };
    assert_eq!(
        validate_ssh_algorithm_preferences(Some(&unknown)),
        Err(SshAlgorithmValidationError::Unsupported {
            kind: SshAlgorithmListKind::KeyExchange,
            algorithm: "not-a-kex".to_string(),
        })
    );
}

#[test]
fn supported_ssh_algorithms_expose_defaults_and_risk_metadata() {
    let supported = supported_ssh_algorithms();

    assert_eq!(
        supported.compatible.kex.first().map(String::as_str),
        Some("mlkem768x25519-sha256")
    );
    assert!(
        supported
            .secure
            .ciphers
            .iter()
            .all(|id| supported.ciphers.iter().any(|option| option.id == *id))
    );
    assert_eq!(
        supported
            .ciphers
            .iter()
            .find(|option| option.id == "3des-cbc")
            .map(|option| option.risk),
        Some(SshAlgorithmRisk::Insecure)
    );
    assert_eq!(
        supported
            .host_keys
            .iter()
            .find(|option| option.id == "ssh-rsa")
            .map(|option| option.risk),
        Some(SshAlgorithmRisk::Legacy)
    );
}

#[test]
fn ssh_algorithm_custom_order_reaches_runtime_unchanged() {
    let defaults = &supported_ssh_algorithms().compatible;
    let mut preferences = SshAlgorithmPreferences {
        mode: SshAlgorithmMode::Custom,
        kex: defaults.kex.clone(),
        ciphers: defaults.ciphers.clone(),
        macs: defaults.macs.clone(),
        host_keys: defaults.host_keys.clone(),
    };
    preferences.kex.swap(0, 1);
    preferences.ciphers.swap(0, 1);
    preferences.macs.swap(0, 1);
    preferences.host_keys.swap(0, 1);

    let resolved = resolve_preferred_algorithms(Some(&preferences)).expect("valid preferences");
    let resolved = defaults_from_preferred(resolved);
    assert_eq!(resolved.kex, preferences.kex);
    assert_eq!(resolved.ciphers, preferences.ciphers);
    assert_eq!(resolved.macs, preferences.macs);
    assert_eq!(resolved.host_keys, preferences.host_keys);
}

#[test]
fn local_config_defaults_to_unknown_pixel_dimensions() {
    let config = LocalSessionConfig::default();
    assert_eq!(config.cols, 80);
    assert_eq!(config.rows, 24);
    assert_eq!(config.pixel_width, 0);
    assert_eq!(config.pixel_height, 0);
}

#[test]
fn local_pty_size_preserves_cell_and_pixel_dimensions() {
    let size = local_pty_size(132, 43, 1056, 688);
    assert_eq!(size.cols, 132);
    assert_eq!(size.rows, 43);
    assert_eq!(size.pixel_width, 1056);
    assert_eq!(size.pixel_height, 688);
}

#[test]
fn ssh_pty_dimensions_clamp_to_positive_cells() {
    let dimensions = SshPtyDimensions::new(0, 0, 0, 0);
    assert_eq!(dimensions.cols, 1);
    assert_eq!(dimensions.rows, 1);
    assert_eq!(dimensions.pixel_width, 0);
    assert_eq!(dimensions.pixel_height, 0);

    let dimensions = SshPtyDimensions::new(132, 43, 1056, 688);
    assert_eq!(dimensions.cols, 132);
    assert_eq!(dimensions.rows, 43);
    assert_eq!(dimensions.pixel_width, 1056);
    assert_eq!(dimensions.pixel_height, 688);
}

#[test]
fn ssh_pty_dimensions_use_config_size() {
    let config = SshSessionConfig {
        cols: 101,
        rows: 37,
        pixel_width: 808,
        pixel_height: 592,
        ..Default::default()
    };
    let dimensions = SshPtyDimensions::from_config(&config);
    assert_eq!(dimensions.cols, 101);
    assert_eq!(dimensions.rows, 37);
    assert_eq!(dimensions.pixel_width, 808);
    assert_eq!(dimensions.pixel_height, 592);
}

#[test]
fn deferred_ssh_open_drain_keeps_writes_and_latest_resize() {
    let (tx, mut rx) = crate::ssh_mailbox::channel();
    tx.write(b"before".to_vec()).unwrap();
    tx.resize(100, 30, 800, 600);
    tx.resize(132, 43, 1056, 688);
    tx.write(b"after".to_vec()).unwrap();

    let mut dimensions = SshPtyDimensions::new(80, 24, 0, 0);
    let mut pending_writes = VecDeque::new();
    let should_close =
        drain_deferred_ssh_open_commands(&mut rx, &mut dimensions, &mut pending_writes);

    assert!(!should_close);
    assert_eq!(dimensions, SshPtyDimensions::new(132, 43, 1056, 688));
    assert_eq!(
        pending_writes
            .into_iter()
            .map(|write| write.bytes)
            .collect::<Vec<_>>(),
        vec![b"before".to_vec(), b"after".to_vec()]
    );
}

#[test]
fn deferred_ssh_open_drain_closes_before_shell_open() {
    let (tx, mut rx) = crate::ssh_mailbox::channel();
    tx.write(b"queued".to_vec()).unwrap();
    tx.close();

    let mut dimensions = SshPtyDimensions::new(80, 24, 0, 0);
    let mut pending_writes = VecDeque::new();
    let should_close =
        drain_deferred_ssh_open_commands(&mut rx, &mut dimensions, &mut pending_writes);

    assert!(should_close);
    assert!(pending_writes.is_empty(), "close bypasses queued writes");
}

#[test]
fn deferred_ssh_open_drain_closes_on_disconnected_command_channel() {
    let (tx, mut rx) = crate::ssh_mailbox::channel();
    drop(tx);

    let mut dimensions = SshPtyDimensions::new(80, 24, 0, 0);
    let mut pending_writes = VecDeque::new();

    assert!(drain_deferred_ssh_open_commands(
        &mut rx,
        &mut dimensions,
        &mut pending_writes
    ));
    assert!(pending_writes.is_empty());
}

#[test]
fn proxy_command_expansion_replaces_ssh_tokens() {
    let expanded = expand_proxy_command(
        Some("nc %h %p --user %r --literal %%"),
        "host name",
        2222,
        "user'name",
    )
    .expect("expanded command");

    #[cfg(windows)]
    {
        assert!(expanded.contains("\"host name\""));
        assert!(expanded.contains("2222"));
        assert!(expanded.contains("\"user'name\""));
    }
    #[cfg(not(windows))]
    {
        assert!(expanded.contains("'host name'"));
        assert!(expanded.contains("'2222'"));
        assert!(expanded.contains("'user'\\''name'"));
    }
    assert!(expanded.contains("--literal %"));
}

fn collect_output(manager: &SessionManager, session_id: &str, timeout: Duration) -> Vec<u8> {
    collect_output_until(manager, session_id, "nyaterm-transport-ready", timeout)
}

fn collect_output_until(
    manager: &SessionManager,
    session_id: &str,
    needle: &str,
    timeout: Duration,
) -> Vec<u8> {
    let started = Instant::now();
    let mut output = Vec::new();
    while started.elapsed() < timeout {
        for event in manager.drain_events(16).expect("events").events {
            match event {
                SessionEvent::Output {
                    session_id: event_session_id,
                    data,
                } if event_session_id == session_id => output.extend(data),
                SessionEvent::OutputDropped { .. } => {}
                SessionEvent::Error { message, .. } => panic!("session error: {message}"),
                _ => {}
            }
        }
        if String::from_utf8_lossy(&output).contains(needle) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    output
}

#[test]
fn session_event_queue_keeps_consecutive_output_chunks_separate() {
    let queue = SessionEventQueue::new();
    queue.push(SessionEvent::Output {
        session_id: "a".to_string(),
        data: b"hello ".to_vec(),
    });
    queue.push(SessionEvent::Output {
        session_id: "a".to_string(),
        data: b"world".to_vec(),
    });

    let drain = queue.drain(8);
    assert_eq!(drain.events.len(), 2);
    assert_eq!(drain.stats.drained_output_bytes, 11);
    assert_eq!(drain.stats.queued_output_bytes, 0);
    match &drain.events[0] {
        SessionEvent::Output { session_id, data } => {
            assert_eq!(session_id, "a");
            assert_eq!(data, b"hello ");
        }
        event => panic!("unexpected event: {event:?}"),
    }
    match &drain.events[1] {
        SessionEvent::Output { session_id, data } => {
            assert_eq!(session_id, "a");
            assert_eq!(data, b"world");
        }
        event => panic!("unexpected event: {event:?}"),
    }
}

#[test]
fn session_event_queue_keeps_sessions_separate() {
    let queue = SessionEventQueue::new();
    queue.push(SessionEvent::Output {
        session_id: "a".to_string(),
        data: b"a1".to_vec(),
    });
    queue.push(SessionEvent::Output {
        session_id: "b".to_string(),
        data: b"b1".to_vec(),
    });
    queue.push(SessionEvent::Output {
        session_id: "a".to_string(),
        data: b"a2".to_vec(),
    });

    let drain = queue.drain(8);
    assert_eq!(drain.events.len(), 3);
    assert!(matches!(
        &drain.events[0],
        SessionEvent::Output { session_id, data } if session_id == "a" && data == b"a1"
    ));
    assert!(matches!(
        &drain.events[1],
        SessionEvent::Output { session_id, data } if session_id == "b" && data == b"b1"
    ));
    assert!(matches!(
        &drain.events[2],
        SessionEvent::Output { session_id, data } if session_id == "a" && data == b"a2"
    ));
}

#[test]
fn consumer_wait_wakes_for_assigned_output_without_removing_events() {
    let queue = SessionEventQueue::new();
    let consumer_id = SessionEventConsumerId(1);
    queue.assign_consumer("assigned", consumer_id);
    queue.push(SessionEvent::Output {
        session_id: "other".into(),
        data: b"unrelated".to_vec(),
    });
    let waiter_queue = queue.clone();
    let (done_tx, done_rx) = mpsc::channel();
    let waiter = std::thread::spawn(move || {
        let ready = waiter_queue.wait_for_events_for_consumer(consumer_id, Duration::from_secs(30));
        done_tx.send(ready).expect("report readiness");
    });
    wait_for_queue_state(
        || queue.waiting_consumers() == 1,
        "the assigned consumer to park",
    );
    queue.push(SessionEvent::Output {
        session_id: "assigned".into(),
        data: b"ready".to_vec(),
    });
    let ready = done_rx.recv_timeout(Duration::from_secs(5));
    queue.close();
    waiter.join().expect("readiness waiter");
    assert!(ready.expect("assigned output must wake the consumer"));
    let drain = queue.drain(8);
    assert!(matches!(
        drain.events.as_slice(),
        [SessionEvent::Output { session_id: first, data: first_data },
         SessionEvent::Output { session_id: second, data: second_data }]
            if first == "other" && first_data == b"unrelated"
                && second == "assigned" && second_data == b"ready"
    ));
}

#[test]
fn consumer_readiness_does_not_reserve_events_across_reassignment() {
    let queue = SessionEventQueue::new();
    let source = SessionEventConsumerId(1);
    let target = SessionEventConsumerId(2);
    queue.assign_consumer("moved", source);
    for data in [b"before".as_slice(), b"after"] {
        queue.push(SessionEvent::Output {
            session_id: "moved".into(),
            data: data.to_vec(),
        });
    }
    assert!(queue.wait_for_events_for_consumer(source, Duration::ZERO));
    queue.clear_consumer("moved", source);
    queue.assign_consumer("moved", target);
    assert!(
        queue
            .drain_blocking_for_consumer_with_output_budget(source, 8, Some(1024), Duration::ZERO)
            .events
            .is_empty()
    );
    assert!(queue.wait_for_events_for_consumer(target, Duration::ZERO));
    let drain =
        queue.drain_blocking_for_consumer_with_output_budget(target, 8, Some(1024), Duration::ZERO);
    assert!(matches!(
        drain.events.as_slice(),
        [SessionEvent::Output { data: first, .. }, SessionEvent::Output { data: second, .. }]
            if first == b"before" && second == b"after"
    ));
}

#[test]
fn consumer_wait_returns_false_on_timeout_and_wakes_on_close() {
    let queue = SessionEventQueue::new();
    let consumer_id = SessionEventConsumerId(1);
    assert!(!queue.wait_for_events_for_consumer(consumer_id, Duration::from_millis(20)));
    let waiter_queue = queue.clone();
    let (done_tx, done_rx) = mpsc::channel();
    let waiter = std::thread::spawn(move || {
        let ready = waiter_queue.wait_for_events_for_consumer(consumer_id, Duration::from_secs(30));
        done_tx.send(ready).expect("report closed queue");
    });
    wait_for_queue_state(
        || queue.waiting_consumers() == 1,
        "the idle consumer to park",
    );
    queue.close();
    let ready = done_rx.recv_timeout(Duration::from_secs(5));
    waiter.join().expect("closed queue waiter");
    assert!(!ready.expect("closing the queue must wake the consumer"));
}

#[test]
fn session_event_consumers_only_drain_assigned_sessions_and_follow_reassignment() {
    let queue = SessionEventQueue::new();
    let first = SessionEventConsumerId(1);
    let second = SessionEventConsumerId(2);
    queue.assign_consumer("a", first);
    queue.assign_consumer("b", second);
    queue.push(SessionEvent::Output {
        session_id: "a".to_string(),
        data: b"a1".to_vec(),
    });
    queue.push(SessionEvent::Output {
        session_id: "b".to_string(),
        data: b"b1".to_vec(),
    });

    let first_drain =
        queue.drain_blocking_for_consumer_with_output_budget(first, 8, Some(1024), Duration::ZERO);
    assert!(matches!(
        first_drain.events.as_slice(),
        [SessionEvent::Output { session_id, data }]
            if session_id == "a" && data == b"a1"
    ));

    queue.assign_consumer("b", first);
    let reassigned =
        queue.drain_blocking_for_consumer_with_output_budget(first, 8, Some(1024), Duration::ZERO);
    assert!(matches!(
        reassigned.events.as_slice(),
        [SessionEvent::Output { session_id, data }]
            if session_id == "b" && data == b"b1"
    ));
    assert!(
        queue
            .drain_blocking_for_consumer_with_output_budget(second, 8, Some(1024), Duration::ZERO,)
            .events
            .is_empty()
    );
}

#[test]
fn session_event_queue_respects_output_drain_budget() {
    let queue = SessionEventQueue::new();
    queue.push(SessionEvent::Output {
        session_id: "a".to_string(),
        data: vec![b'a'; 128],
    });
    queue.push(SessionEvent::Output {
        session_id: "b".to_string(),
        data: vec![b'b'; 128],
    });

    let drain = queue.drain_with_output_budget(8, Some(200));
    assert_eq!(drain.events.len(), 2);
    assert_eq!(drain.stats.drained_output_bytes, 200);
    assert_eq!(drain.stats.queued_output_bytes, 56);
    assert!(matches!(
        &drain.events[0],
        SessionEvent::Output { session_id, data } if session_id == "a" && data.len() == 128
    ));
    assert!(matches!(
        &drain.events[1],
        SessionEvent::Output { session_id, data } if session_id == "b" && data.len() == 72
    ));

    let drain = queue.drain_with_output_budget(8, Some(200));
    assert_eq!(drain.events.len(), 1);
    assert_eq!(drain.stats.drained_output_bytes, 56);
    assert_eq!(drain.stats.queued_output_bytes, 0);
}

#[test]
fn session_event_queue_zero_output_budget_does_not_drain_output() {
    let queue = SessionEventQueue::new();
    queue.push(SessionEvent::Output {
        session_id: "a".to_string(),
        data: b"hello".to_vec(),
    });

    let drain = queue.drain_with_output_budget(8, Some(0));
    assert!(drain.events.is_empty());
    assert_eq!(drain.stats.drained_output_bytes, 0);
    assert_eq!(drain.stats.queued_output_bytes, 5);

    let drain = queue.drain_with_output_budget(8, Some(8));
    assert_eq!(drain.events.len(), 1);
    assert_eq!(drain.stats.drained_output_bytes, 5);
    assert_eq!(drain.stats.queued_output_bytes, 0);
}

#[test]
fn session_event_queue_zero_output_budget_preserves_oversized_output() {
    let queue = SessionEventQueue::new();
    queue.push(SessionEvent::Output {
        session_id: "a".to_string(),
        data: vec![b'x'; SESSION_EVENT_QUEUE_OUTPUT_EVENT_LIMIT + 32],
    });

    let drain = queue.drain_with_output_budget(8, Some(0));
    assert!(drain.events.is_empty());
    assert_eq!(drain.stats.drained_output_bytes, 0);
    assert_eq!(
        drain.stats.queued_output_bytes,
        SESSION_EVENT_QUEUE_OUTPUT_EVENT_LIMIT + 32
    );
}

#[test]
fn session_event_queue_splits_oversized_output_without_dropping_bytes() {
    let queue = SessionEventQueue::new();
    queue.push(SessionEvent::Output {
        session_id: "a".to_string(),
        data: vec![b'x'; SESSION_EVENT_QUEUE_OUTPUT_EVENT_LIMIT + 32],
    });

    let drain = queue.drain(8);
    assert_eq!(drain.events.len(), 2);
    assert!(matches!(
        &drain.events[0],
        SessionEvent::Output { data, .. } if data.len() == SESSION_EVENT_QUEUE_OUTPUT_EVENT_LIMIT
    ));
    assert!(matches!(
        &drain.events[1],
        SessionEvent::Output { data, .. } if data.len() == 32
    ));
    assert_eq!(
        drain.stats.drained_output_bytes,
        SESSION_EVENT_QUEUE_OUTPUT_EVENT_LIMIT + 32
    );
    assert_eq!(drain.stats.dropped_output_bytes, 0);
}

#[test]
fn session_event_queue_keeps_adjacent_output_chunks_separate() {
    let queue = SessionEventQueue::new();
    queue.push(SessionEvent::Output {
        session_id: "a".to_string(),
        data: vec![b'a'; SESSION_EVENT_QUEUE_OUTPUT_EVENT_LIMIT - 8],
    });
    queue.push(SessionEvent::Output {
        session_id: "a".to_string(),
        data: vec![b'b'; 16],
    });

    let drain = queue.drain(8);
    assert_eq!(drain.events.len(), 2);
    assert!(matches!(
        &drain.events[0],
        SessionEvent::Output { session_id, data } if session_id == "a"
            && data.len() == SESSION_EVENT_QUEUE_OUTPUT_EVENT_LIMIT - 8
            && data[0] == b'a'
    ));
    assert!(matches!(
        &drain.events[1],
        SessionEvent::Output { session_id, data } if session_id == "a"
            && data.len() == 16
            && *data.last().unwrap() == b'b'
    ));
    assert_eq!(drain.stats.dropped_output_bytes, 0);
}

#[test]
fn session_event_queue_backpressures_and_resumes_without_dropping_bytes() {
    let queue = SessionEventQueue::new();
    let producer_queue = queue.clone();
    let payload_bytes = SESSION_EVENT_QUEUE_OUTPUT_LIMIT + SESSION_EVENT_QUEUE_OUTPUT_EVENT_LIMIT;
    let producer = std::thread::spawn(move || {
        producer_queue.push(SessionEvent::Output {
            session_id: "session-a".to_string(),
            data: vec![b'x'; payload_bytes],
        });
    });

    let started = Instant::now();
    let mut received = Vec::with_capacity(payload_bytes);
    while received.len() < payload_bytes && started.elapsed() < Duration::from_secs(5) {
        let drain = queue.drain_with_output_budget(64, Some(1024 * 1024));
        for event in drain.events {
            match event {
                SessionEvent::Output { data, .. } => received.extend(data),
                SessionEvent::OutputDropped { bytes, .. } => {
                    panic!("local backpressure must not drop {bytes} bytes")
                }
                _ => {}
            }
        }
        if received.len() < payload_bytes {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    producer
        .join()
        .expect("producer resumes below low watermark");

    assert_eq!(received.len(), payload_bytes);
    assert!(received.iter().all(|byte| *byte == b'x'));
}

#[test]
fn cancelling_full_session_releases_producer_without_affecting_another_session() {
    let queue = SessionEventQueue::new();
    queue.push(SessionEvent::Output {
        session_id: "cancelled".to_string(),
        data: vec![b'x'; SESSION_EVENT_QUEUE_OUTPUT_LIMIT],
    });

    let blocked_queue = queue.clone();
    let (done_tx, done_rx) = mpsc::sync_channel(1);
    let producer = std::thread::spawn(move || {
        blocked_queue.push(SessionEvent::Output {
            session_id: "cancelled".to_string(),
            data: vec![b'y'; SESSION_EVENT_QUEUE_OUTPUT_EVENT_LIMIT],
        });
        done_tx.send(()).expect("report cancelled producer exit");
    });
    wait_for_queue_state(
        || queue.waiting_output_producers() == 1,
        "the full-queue producer to park",
    );

    queue.cancel_session("cancelled");
    done_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("cancellation must release the producer");
    producer.join().expect("cancelled producer");

    queue.push(SessionEvent::Output {
        session_id: "cancelled".to_string(),
        data: b"late output".to_vec(),
    });
    queue.push(SessionEvent::Exited {
        session_id: "cancelled".to_string(),
        reason: "late exit".to_string(),
    });
    queue.push(SessionEvent::Error {
        session_id: "cancelled".to_string(),
        message: "late error".to_string(),
    });
    queue.push(SessionEvent::Output {
        session_id: "active".to_string(),
        data: b"still running".to_vec(),
    });
    queue.push(SessionEvent::Exited {
        session_id: "active".to_string(),
        reason: "done".to_string(),
    });

    let drain = queue.drain(64);
    assert_eq!(drain.events.len(), 2);
    assert!(matches!(
        &drain.events[0],
        SessionEvent::Output { session_id, data }
            if session_id == "active" && data == b"still running"
    ));
    assert!(matches!(
        &drain.events[1],
        SessionEvent::Exited { session_id, reason }
            if session_id == "active" && reason == "done"
    ));
    assert_eq!(drain.stats.dropped_output_bytes, 0);
    assert_eq!(drain.stats.queued_output_bytes, 0);
}

#[test]
fn global_close_releases_full_producer_and_blocking_consumer() {
    let producer_queue = SessionEventQueue::new();
    producer_queue.push(SessionEvent::Output {
        session_id: "producer".to_string(),
        data: vec![b'x'; SESSION_EVENT_QUEUE_OUTPUT_LIMIT],
    });
    let blocked_producer_queue = producer_queue.clone();
    let (producer_done_tx, producer_done_rx) = mpsc::sync_channel(1);
    let producer = std::thread::spawn(move || {
        blocked_producer_queue.push(SessionEvent::Output {
            session_id: "producer".to_string(),
            data: vec![b'y'; SESSION_EVENT_QUEUE_OUTPUT_EVENT_LIMIT],
        });
        producer_done_tx
            .send(())
            .expect("report closed producer exit");
    });
    wait_for_queue_state(
        || producer_queue.waiting_output_producers() == 1,
        "the producer to park at the high watermark",
    );

    let consumer_queue = SessionEventQueue::new();
    let blocked_consumer_queue = consumer_queue.clone();
    let (consumer_done_tx, consumer_done_rx) = mpsc::sync_channel(1);
    let consumer = std::thread::spawn(move || {
        let drain = blocked_consumer_queue.drain_blocking_with_output_budget(
            16,
            Some(64 * 1024),
            Duration::from_secs(30),
        );
        consumer_done_tx
            .send(drain)
            .expect("report closed consumer exit");
    });
    wait_for_queue_state(
        || consumer_queue.waiting_consumers() == 1,
        "the blocking consumer to park",
    );

    producer_queue.close();
    consumer_queue.close();

    producer_done_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("global close must release the producer");
    let consumer_drain = consumer_done_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("global close must release the consumer");
    producer.join().expect("closed producer");
    consumer.join().expect("closed consumer");
    assert!(consumer_drain.events.is_empty());

    consumer_queue.push(SessionEvent::Error {
        session_id: "late".to_string(),
        message: "after close".to_string(),
    });
    assert!(consumer_queue.drain(1).events.is_empty());
}

#[test]
fn ssh_keepalive_policy_reaches_the_client_configuration() {
    use nyaterm_core::terminal::connection_input::KeepaliveMode;
    for (mode, expected) in [
        (KeepaliveMode::Strict, russh::client::KeepaliveMode::Strict),
        (
            KeepaliveMode::Compatible,
            russh::client::KeepaliveMode::Compatible,
        ),
    ] {
        let config = SshSessionConfig {
            keep_alive_mode: mode,
            keep_alive_interval_secs: 12,
            ..Default::default()
        };
        let client = ssh_client_config(&config).unwrap();
        assert_eq!(client.keepalive_mode, expected);
        assert_eq!(
            client.keepalive_interval,
            Some(std::time::Duration::from_secs(12))
        );
    }
    let disabled = SshSessionConfig {
        keep_alive_mode: KeepaliveMode::Disabled,
        keep_alive_interval_secs: 12,
        ..Default::default()
    };
    assert_eq!(
        ssh_client_config(&disabled).unwrap().keepalive_interval,
        None
    );
}

#[test]
fn serial_writer_does_not_flush_on_windows() {
    struct NoFlushWriter(mpsc::Sender<()>);
    impl std::io::Write for NoFlushWriter {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.0.send(()).unwrap();
            Ok(data.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            panic!("unexpected serial flush")
        }
    }
    let policy = if cfg!(windows) {
        crate::transport_io::WriterFlushPolicy::serial()
    } else {
        crate::transport_io::WriterFlushPolicy::Never
    };
    let (tx, rx) = mpsc::channel();
    let mut writer = QueuedTransportWriter::spawn(
        "serial".into(),
        NoFlushWriter(tx),
        policy,
        SessionEventQueue::new(),
    )
    .unwrap();
    writer.write(b"command\r".to_vec()).unwrap();
    rx.recv_timeout(Duration::from_secs(1)).unwrap();
    assert!(writer.close());
}

#[test]
fn bash_prompt_hooks_do_not_leak_into_child_shells() {
    let Some(_) = gnu_bash_for_syntax_check() else {
        return;
    };
    for mode in [
        super::ShellIntegrationMode::Full,
        super::ShellIntegrationMode::CwdOnly,
    ] {
        let script = super::ssh_shell_injection_script(
            crate::ssh_shell_integration::ShellKind::Bash,
            &crate::ssh_shell_integration::build_ssh_ready_marker("child-shell"),
            mode,
        )
        .unwrap();
        let input = format!(
            r#"
export PROMPT_COMMAND='printf "hook=%s\n" "$?"'
export __nyaterm_cwd_prompt_hook=stale __nya_bp_precmd_hook=stale __nya_bp_interactive_hook=stale __nya_bp_install_payload=stale
{script}
if [ -n "${{NYATERM_BASH_INSTALL_PENDING:-}}" ]; then eval "$PROMPT_COMMAND"; fi
false; eval "$PROMPT_COMMAND"
bash --noprofile --norc -c 'false; eval "$PROMPT_COMMAND"'
"#
        );
        let mut child = gnu_bash_for_syntax_check()
            .unwrap()
            .args(["--noprofile", "--norc"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
        assert!(!stderr.contains("command not found"), "{stderr}");
        assert_eq!(stdout.matches("hook=1").count(), 2, "{stdout} {stderr}");
    }
}

#[test]
fn bash_exported_arrays_and_readonly_prompt_commands_preserve_user_hooks() {
    for mode in [
        super::ShellIntegrationMode::Full,
        super::ShellIntegrationMode::CwdOnly,
    ] {
        for declaration in [
            "declare -ax PROMPT_COMMAND=('printf user-hook-ok')",
            "declare -rx PROMPT_COMMAND='printf user-hook-ok'",
        ] {
            let Some(mut command) = gnu_bash_for_syntax_check() else {
                return;
            };
            let script = super::ssh_shell_injection_script(
                crate::ssh_shell_integration::ShellKind::Bash,
                &crate::ssh_shell_integration::build_ssh_ready_marker("array-prompt"),
                mode,
            )
            .unwrap();
            let input = format!(
                "{declaration}\n{script}\nfor hook in \"${{PROMPT_COMMAND[@]}}\"; do eval \"$hook\"; done\n"
            );
            let mut child = command
                .args(["--noprofile", "--norc"])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(input.as_bytes())
                .unwrap();
            let output = child.wait_with_output().unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(output.status.success(), "{declaration}: {stderr}");
            assert!(!stderr.contains("command not found"), "{stderr}");
            assert!(
                stdout.contains("user-hook-ok"),
                "{declaration}: {stdout} {stderr}"
            );
        }
    }
}

#[test]
fn raw_wire_input_bypasses_text_policies_and_only_escapes_telnet_iac() {
    for raw_tcp in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let expected = if raw_tcp {
            b"\r\n\x7f\xff\x80".to_vec()
        } else {
            b"\r\n\x7f\xff\xff\x80".to_vec()
        };
        let size = expected.len();
        let (tx, rx) = mpsc::channel();
        let peer = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut bytes = vec![0; size];
            stream.read_exact(&mut bytes).unwrap();
            tx.send(bytes).unwrap();
        });
        let manager = SessionManager::new();
        let info = manager
            .create_telnet_session(TelnetSessionConfig {
                host: "127.0.0.1".into(),
                port,
                raw_tcp,
                backspace_mode: "bs".into(),
                local_line_edit: true,
                local_echo: true,
                encoding: "gbk".into(),
                send_naws: false,
                send_sga: false,
                force_character_at_a_time: false,
                ..Default::default()
            })
            .unwrap();
        manager.write_raw(&info.id, b"\r\n\x7f\xff\x80").unwrap();
        let actual = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        manager.close(&info.id).unwrap();
        peer.join().unwrap();
        assert_eq!(actual, expected);
    }
}

// A mock writer exposes completed write calls without depending on TCP buffering.
struct TimedWriteCapture(mpsc::Sender<(Vec<u8>, Instant)>);

impl Write for TimedWriteCapture {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.send((data.to_vec(), Instant::now())).unwrap();
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn test_telnet_writer<W: Write + Send + 'static>(
    output: W,
    flush_policy: crate::transport_io::WriterFlushPolicy,
    events: SessionEventQueue,
) -> QueuedTransportWriter {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let stream = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let _peer = listener.accept().unwrap();
    QueuedTransportWriter::spawn_with_lifecycle(
        "keep-alive-test".into(),
        output,
        flush_policy,
        events,
        Some(Arc::new(crate::transport_io::TelnetWriterLifecycle {
            stopped: std::sync::atomic::AtomicBool::new(false),
            stream,
        })),
        false,
    )
    .unwrap()
}

#[test]
fn telnet_writer_without_keepalive_blocks_until_close() {
    let (tx, rx) = mpsc::channel();
    let mut writer = test_telnet_writer(
        TimedWriteCapture(tx),
        crate::transport_io::WriterFlushPolicy::AfterWrite,
        SessionEventQueue::new(),
    );
    assert!(matches!(
        rx.recv_timeout(Duration::from_millis(150)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    let closed_at = Instant::now();
    writer.close();
    assert!(closed_at.elapsed() < Duration::from_secs(1));
}

#[test]
fn telnet_writer_failure_reports_error_and_exit_and_stops_lifecycle() {
    struct FailingWriter;
    impl Write for FailingWriter {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "test write failure",
            ))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let events = SessionEventQueue::new();
    let mut writer = test_telnet_writer(
        FailingWriter,
        crate::transport_io::WriterFlushPolicy::AfterWrite,
        events.clone(),
    );
    writer.write(b"test".to_vec()).unwrap();
    wait_for_queue_state(
        || writer.worker_thread.as_ref().unwrap().is_finished(),
        "failed Telnet writer to exit",
    );
    assert!(writer.telnet_lifecycle.as_ref().unwrap().is_stopped());
    assert!(matches!(
        events.drain(10).events.as_slice(),
        [SessionEvent::Error { .. }, SessionEvent::Exited { .. }]
    ));
    writer.close();
}

fn loopback_telnet_session(
    raw_tcp: bool,
    interval_secs: u32,
) -> (SessionManager, super::SessionInfo, std::net::TcpStream) {
    loopback_telnet_config(TelnetSessionConfig {
        raw_tcp,
        keep_alive_interval_secs: interval_secs,
        ..Default::default()
    })
}

fn loopback_telnet_config(
    mut config: TelnetSessionConfig,
) -> (SessionManager, super::SessionInfo, std::net::TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    config.host = "127.0.0.1".into();
    config.port = listener.local_addr().unwrap().port();
    config.send_naws = false;
    config.auto_login.enabled = false;
    let manager = SessionManager::new();
    let info = manager.create_telnet_session(config).unwrap();
    let (peer, _) = listener.accept().unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    (manager, info, peer)
}

#[test]
fn telnet_keepalive_does_not_inject_bytes_while_receiving_output_and_stops_on_close() {
    let (manager, info, mut peer) = loopback_telnet_session(false, 1);
    peer.set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(2200) {
        peer.write_all(b"server output").unwrap();
        let error = peer.read(&mut [0; 8]).unwrap_err();
        assert!(matches!(
            error.kind(),
            std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
        ));
    }
    let closed_at = Instant::now();
    manager.close(&info.id).unwrap();
    assert!(closed_at.elapsed() < Duration::from_secs(1));
    assert_eq!(peer.read(&mut [0; 8]).unwrap(), 0);
}

#[test]
fn telnet_periodic_commands_remain_intact_across_keepalive_deadlines() {
    for each_byte in [false, true] {
        let (manager, info, mut peer) = loopback_telnet_config(TelnetSessionConfig {
            keep_alive_interval_secs: 1,
            force_character_at_a_time: each_byte,
            ..Default::default()
        });
        for _ in 0..3 {
            // Cross the idle deadline before sending: the old NOP would precede
            // the command in the peer's stream and fail this exact-byte check.
            std::thread::sleep(Duration::from_millis(1050));
            manager.write(&info.id, b"show fan status\r").unwrap();
            let mut command = [0; 16];
            peer.read_exact(&mut command).unwrap();
            assert_eq!(&command, b"show fan status\r");
        }
        manager.close(&info.id).unwrap();
        assert_eq!(peer.read(&mut [0; 8]).unwrap(), 0);
    }
}

#[test]
fn telnet_session_configures_tcp_keepalive_without_changing_saved_interval() {
    for (raw_tcp, seconds, enabled, effective) in [
        (false, 60, true, 60),
        (false, 1, true, 1),
        (false, 0, false, 0),
        (true, 60, false, 0),
        (false, u32::MAX, true, 32767),
    ] {
        let (manager, info, _peer) = loopback_telnet_session(raw_tcp, seconds);
        {
            let sessions = manager.sessions.lock().unwrap();
            let Some(crate::ManagedSession::Tcp(session)) = sessions.get(&info.id) else {
                panic!("TCP session");
            };
            let socket = socket2::SockRef::from(&session.reader_stream);
            assert_eq!(socket.keepalive().unwrap(), enabled);
            assert_eq!(session.config.keep_alive_interval_secs, seconds);
            // Windows exposes setting these values but socket2 has no getters.
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            if enabled {
                let expected = Duration::from_secs(effective);
                assert_eq!(socket.tcp_keepalive_time().unwrap(), expected);
                assert_eq!(socket.tcp_keepalive_interval().unwrap(), expected);
            }
            let _ = effective;
        }
        manager.close(&info.id).unwrap();
    }
}

#[test]
fn telnet_disabled_and_raw_tcp_sessions_never_send_nops() {
    for (raw_tcp, interval_secs) in [(false, 0), (true, 1)] {
        let (manager, info, mut peer) = loopback_telnet_session(raw_tcp, interval_secs);
        peer.set_read_timeout(Some(Duration::from_millis(1250)))
            .unwrap();
        let error = peer.read(&mut [0; 8]).unwrap_err();
        assert!(matches!(
            error.kind(),
            std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
        ));
        manager.close(&info.id).unwrap();
    }
}

#[test]
fn telnet_peer_disconnect_stops_writer_even_before_manager_removes_session() {
    let (manager, info, peer) = loopback_telnet_session(false, 1);
    drop(peer);
    wait_for_queue_state(
        || {
            let sessions = manager.sessions.lock().unwrap();
            let Some(crate::ManagedSession::Tcp(session)) = sessions.get(&info.id) else {
                panic!("TCP session");
            };
            session.writer.worker_thread.as_ref().unwrap().is_finished()
                && session.reader_thread.as_ref().unwrap().is_finished()
        },
        "Telnet reader and writer after peer EOF",
    );
    assert!(
        manager
            .drain_events(10)
            .unwrap()
            .events
            .iter()
            .any(|event| matches!(event, SessionEvent::Exited { .. }))
    );
    manager.close(&info.id).unwrap();
}

#[cfg(unix)]
#[test]
fn telnet_peer_reset_reports_exit_for_telnet_and_raw_tcp() {
    use std::os::fd::AsRawFd;

    for raw_tcp in [false, true] {
        let (manager, info, peer) = loopback_telnet_session(raw_tcp, 0);
        let linger = libc::linger {
            l_onoff: 1,
            l_linger: 0,
        };
        // Closing with zero linger produces RST rather than the EOF path.
        assert_eq!(
            unsafe {
                libc::setsockopt(
                    peer.as_raw_fd(),
                    libc::SOL_SOCKET,
                    libc::SO_LINGER,
                    std::ptr::from_ref(&linger).cast(),
                    std::mem::size_of_val(&linger) as libc::socklen_t,
                )
            },
            0
        );
        drop(peer);
        wait_for_queue_state(
            || {
                let sessions = manager.sessions.lock().unwrap();
                let Some(crate::ManagedSession::Tcp(session)) = sessions.get(&info.id) else {
                    panic!("TCP session");
                };
                session.reader_thread.as_ref().unwrap().is_finished()
                    && session.writer.worker_thread.as_ref().unwrap().is_finished()
            },
            "TCP reader and writer after peer reset",
        );
        let events = manager.drain_events(32).unwrap().events;
        assert!(
            events
                .iter()
                .any(|event| matches!(event, SessionEvent::Error { .. }))
        );
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(event,
                    SessionEvent::Exited { session_id, .. } if session_id == &info.id
                ))
                .count(),
            1
        );
        manager.close(&info.id).unwrap();
    }
}

#[test]
fn telnet_explicit_close_does_not_publish_a_remote_disconnect() {
    let (manager, info, _peer) = loopback_telnet_session(false, 0);
    manager.close(&info.id).unwrap();
    assert!(
        !manager
            .drain_events(32)
            .unwrap()
            .events
            .iter()
            .any(|event| matches!(event, SessionEvent::Exited { .. }))
    );
}

#[test]
fn dropping_telnet_manager_interrupts_idle_writer() {
    let (manager, _, mut peer) = loopback_telnet_session(false, 60);
    let started = Instant::now();
    drop(manager);
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(peer.read(&mut [0; 8]).unwrap(), 0);
}

#[test]
fn telnet_single_writer_keeps_naws_negotiation_login_and_escaped_input_intact() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let config = TelnetSessionConfig {
        host: "127.0.0.1".into(),
        port: listener.local_addr().unwrap().port(),
        username: "operator".into(),
        force_character_at_a_time: true,
        keep_alive_interval_secs: 0,
        auto_login: crate::TelnetAutoLoginConfig {
            send_wake_enter: false,
            ..Default::default()
        },
        ..Default::default()
    };
    let manager = SessionManager::new();
    let info = manager.create_telnet_session(config).unwrap();
    let (mut peer, _) = listener.accept().unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();

    let mut offer = [0; 3];
    peer.read_exact(&mut offer).unwrap();
    assert_eq!(offer, [IAC, WILL, crate::telnet_codec::OPT_NAWS]);
    peer.write_all(&[IAC, DO, crate::telnet_codec::OPT_NAWS])
        .unwrap();
    let mut negotiated = [0; 9];
    peer.read_exact(&mut negotiated).unwrap();
    assert_eq!(
        negotiated,
        crate::telnet_codec::naws_subnegotiation(80, 24)[..]
    );

    peer.write_all(&[IAC, WILL, OPT_SUPPRESS_GO_AHEAD]).unwrap();
    peer.write_all(b"Username: ").unwrap();
    manager.write_raw(&info.id, b"a\xffb").unwrap();
    manager.resize(&info.id, 100, 40).unwrap();

    let mut packets = vec![
        crate::telnet_codec::naws_subnegotiation(100, 40),
        vec![IAC, DO, OPT_SUPPRESS_GO_AHEAD],
        b"operator\r".to_vec(),
        b"a\xff\xffb".to_vec(),
    ];
    let mut received = vec![0; packets.iter().map(Vec::len).sum()];
    peer.read_exact(&mut received).unwrap();
    let mut remaining = received.as_slice();
    while !remaining.is_empty() {
        let index = packets
            .iter()
            .position(|packet| remaining.starts_with(packet))
            .expect("whole queued packet");
        remaining = &remaining[packets.remove(index).len()..];
    }
    assert!(packets.is_empty());
    manager.close(&info.id).unwrap();
}

#[test]
fn telnet_resize_waits_for_naws_acceptance_and_reports_the_latest_size() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let manager = SessionManager::new();
    let info = manager
        .create_telnet_session(TelnetSessionConfig {
            host: "127.0.0.1".into(),
            port: listener.local_addr().unwrap().port(),
            keep_alive_interval_secs: 0,
            auto_login: crate::TelnetAutoLoginConfig {
                enabled: false,
                ..Default::default()
            },
            ..Default::default()
        })
        .unwrap();
    let (mut peer, _) = listener.accept().unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let mut offer = [0; 3];
    peer.read_exact(&mut offer).unwrap();
    assert_eq!(offer, [IAC, WILL, crate::telnet_codec::OPT_NAWS]);

    manager.resize(&info.id, 100, 40).unwrap();
    peer.set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    assert!(
        peer.read(&mut [0; 9]).is_err(),
        "resize must not send NAWS before the peer accepts the offer"
    );
    peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();

    peer.write_all(&[IAC, DO, crate::telnet_codec::OPT_NAWS])
        .unwrap();
    let mut negotiated = [0; 9];
    peer.read_exact(&mut negotiated).unwrap();
    assert_eq!(
        negotiated,
        crate::telnet_codec::naws_subnegotiation(100, 40)[..]
    );
    manager.close(&info.id).unwrap();
}

#[test]
fn telnet_local_line_buffer_stays_intact_across_keepalive_deadline() {
    let (manager, info, mut peer) = loopback_telnet_session(false, 1);
    {
        let mut sessions = manager.sessions.lock().unwrap();
        let Some(crate::ManagedSession::Tcp(session)) = sessions.get_mut(&info.id) else {
            panic!("TCP session");
        };
        session.config.local_line_edit = true;
    }
    manager.write(&info.id, b"buffered").unwrap();
    peer.set_read_timeout(Some(Duration::from_millis(1250)))
        .unwrap();
    let error = peer.read(&mut [0; 8]).unwrap_err();
    assert!(matches!(
        error.kind(),
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
    ));
    manager.write(&info.id, b"\r").unwrap();
    let mut command = [0; 9];
    peer.read_exact(&mut command).unwrap();
    assert_eq!(&command, b"buffered\r");
    manager.close(&info.id).unwrap();
}

#[cfg(windows)]
#[test]
fn local_connection_worker_failures_roll_back_without_registered_sessions() {
    for stage in 0..4 {
        let manager = SessionManager::new();
        let _failure = nyaterm_core::runtime::worker::fail_after(stage);
        let result = manager.create_local_session(LocalSessionConfig {
            shell_path: Some(super::default_local_shell_path()),
            ..Default::default()
        });
        assert!(
            result.is_err(),
            "startup stage {stage} must return an error"
        );
        assert!(manager.sessions.lock().unwrap().is_empty());
    }
}

#[test]
fn transfer_backpressure_retries_without_reordering_and_is_cancellable() {
    for cancel in [false, true] {
        let manager = Arc::new(SessionManager::new());
        let (started_tx, started_rx) = mpsc::sync_channel(1);
        let (release_tx, release_rx) = mpsc::sync_channel(1);
        let output = Arc::new(Mutex::new(Vec::new()));
        let writer = QueuedTransportWriter::spawn(
            "transfer-backpressure".into(),
            GatedWriter {
                started_tx,
                release_rx,
                output: output.clone(),
            },
            crate::transport_io::WriterFlushPolicy::Never,
            SessionEventQueue::new(),
        )
        .unwrap();
        writer
            .write(vec![0; crate::writer_mailbox::BYTE_LIMIT])
            .unwrap();
        started_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        let cancellation = Arc::new(std::sync::atomic::AtomicBool::new(false));
        // Exercise the retry API with a managed local-like writer without creating
        // a process: the Serial adapter uses the same raw write mailbox.
        manager.sessions.lock().unwrap().insert(
            "transfer-backpressure".into(),
            crate::ManagedSession::Serial(crate::SerialTransport {
                info: crate::SessionInfo {
                    id: "transfer-backpressure".into(),
                    name: String::new(),
                    kind: crate::SessionKind::Serial,
                    working_dir: None,
                    cols: 80,
                    rows: 24,
                },
                writer,
                backspace_as_bs: false,
                stop_reader: Arc::new(std::sync::atomic::AtomicBool::new(false)),
                reader_thread: None,
                flow_control: nyaterm_core::models::connection::SerialFlowControl::None,
            }),
        );
        let worker_manager = manager.clone();
        let worker_cancel = cancellation.clone();
        let (done, result) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            done.send(
                worker_manager
                    .write_raw_cancellable("transfer-backpressure", b"second", &worker_cancel)
                    .is_ok(),
            )
            .unwrap();
        });
        assert!(result.recv_timeout(Duration::from_millis(30)).is_err());
        if cancel {
            cancellation.store(true, std::sync::atomic::Ordering::Release);
            assert!(!result.recv_timeout(Duration::from_secs(1)).unwrap());
            release_tx.send(()).unwrap();
        } else {
            release_tx.send(()).unwrap();
            assert!(result.recv_timeout(Duration::from_secs(1)).unwrap());
            started_rx.recv_timeout(Duration::from_secs(1)).unwrap();
            release_tx.send(()).unwrap();
            // Wait for the second accepted write before closing (which discards pending data).
            let deadline = Instant::now() + Duration::from_secs(1);
            while output.lock().unwrap().len() < crate::writer_mailbox::BYTE_LIMIT + 6 {
                assert!(Instant::now() < deadline);
                std::thread::yield_now();
            }
        }
        worker.join().unwrap();
        manager.close("transfer-backpressure").unwrap();
        assert_eq!(
            output.lock().unwrap().len(),
            crate::writer_mailbox::BYTE_LIMIT + if cancel { 0 } else { 6 }
        );
        if !cancel {
            assert!(output.lock().unwrap().ends_with(b"second"));
        }
    }
}

#[cfg(windows)]
#[test]
fn detached_local_close_returns_before_a_full_pipe_write_finishes() {
    let manager = SessionManager::new();
    let info = manager
        .create_local_session(LocalSessionConfig {
            shell_path: Some("cmd.exe".into()),
            shell_args: vec!["/d".into(), "/c".into(), "ping -n 30 127.0.0.1 >nul".into()],
            ..Default::default()
        })
        .unwrap();
    manager
        .write_raw(&info.id, &vec![b'x'; 4 * 1024 * 1024])
        .unwrap();
    std::thread::sleep(Duration::from_millis(50));
    let started = Instant::now();
    manager.close_detached(&info.id).unwrap();
    assert!(started.elapsed() < Duration::from_millis(250));
    assert!(!manager.sessions.lock().unwrap().contains_key(&info.id));
    // A later session must still start while the former ConPTY is reclaimed.
    let next = manager
        .create_local_session(LocalSessionConfig {
            shell_path: Some("cmd.exe".into()),
            ..Default::default()
        })
        .unwrap();
    manager.close(&next.id).unwrap();
}

#[test]
fn output_boundary_preserves_source_order_across_budgeted_drains() {
    let manager = SessionManager::new();
    let consumer = manager.register_event_consumer();
    manager.assign_session_event_consumer("terminal", consumer);
    manager.event_queue.push(SessionEvent::Output {
        session_id: "terminal".into(),
        data: b"before".to_vec(),
    });
    manager.enqueue_output_boundary("terminal", "task");
    manager.event_queue.push(SessionEvent::Output {
        session_id: "terminal".into(),
        data: b"after".to_vec(),
    });
    let mut events = Vec::new();
    for _ in 0..3 {
        events.extend(
            manager
                .drain_events_blocking_for_consumer_with_output_budget(
                    consumer,
                    1,
                    1024,
                    Duration::ZERO,
                )
                .unwrap()
                .events,
        );
    }
    assert!(matches!(&events[0], SessionEvent::Output { data, .. } if data == b"before"));
    assert!(matches!(&events[1], SessionEvent::OutputBoundary { token, .. } if token == "task"));
    assert!(matches!(&events[2], SessionEvent::Output { data, .. } if data == b"after"));
}

#[test]
fn async_output_backpressure_keeps_executor_responsive_and_resumes_in_order() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let queue = SessionEventQueue::new();
        queue.push(SessionEvent::Output {
            session_id: "async".into(),
            data: vec![7; SESSION_EVENT_QUEUE_OUTPUT_LIMIT],
        });
        let producer = queue.clone();
        let task = tokio::spawn(async move {
            producer
                .push_async(SessionEvent::Output {
                    session_id: "async".into(),
                    data: vec![9; 1024],
                })
                .await;
        });
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert!(!task.is_finished());
        let first = queue.drain(1000);
        assert_eq!(
            first.stats.drained_output_bytes,
            SESSION_EVENT_QUEUE_OUTPUT_LIMIT
        );
        tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .unwrap()
            .unwrap();
        let next = queue.drain(1000);
        assert!(
            matches!(&next.events[0], SessionEvent::Output { data, .. } if data == &vec![9; 1024])
        );
        assert_eq!(queue.peak_output_bytes(), SESSION_EVENT_QUEUE_OUTPUT_LIMIT);
    });
}

#[test]
fn async_output_wait_and_producer_turn_are_released_by_cancellation() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let queue = SessionEventQueue::new();
            queue.push(SessionEvent::Output {
                session_id: "a".into(),
                data: vec![0; SESSION_EVENT_QUEUE_OUTPUT_LIMIT],
            });
            let mut tasks = Vec::new();
            for _ in 0..8 {
                let producer = queue.clone();
                tasks.push(tokio::spawn(async move {
                    producer
                        .push_async(SessionEvent::Output {
                            session_id: "a".into(),
                            data: vec![1; 1024],
                        })
                        .await;
                }));
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
            queue.cancel_session("a");
            for task in tasks {
                tokio::time::timeout(Duration::from_secs(2), task)
                    .await
                    .unwrap()
                    .unwrap();
            }
            assert!(queue.drain(100).events.is_empty());
        });
}

#[tokio::test]
async fn local_tmux_cleanup_never_sends_kill_and_explicit_close_is_coalesced() {
    for mode in ["close", "detached", "drop", "remote", "explicit"] {
        let manager = Arc::new(SessionManager::new());
        let (tx, receiver) = crate::tmux::mailbox::channel();
        let control = receiver.control_receiver();
        SessionManager::register_tmux_pane(
            &manager.sessions,
            &manager.event_queue,
            "host",
            crate::SessionInfo {
                id: "pane".into(),
                name: "pane".into(),
                kind: crate::SessionKind::Ssh,
                working_dir: None,
                cols: 80,
                rows: 24,
            },
            "%0".into(),
            tx,
        )
        .unwrap();
        if mode == "explicit" {
            let threads: Vec<_> = (0..8)
                .map(|_| {
                    let manager = manager.clone();
                    std::thread::spawn(move || manager.tmux_close_pane("pane").unwrap())
                })
                .collect();
            for thread in threads {
                thread.join().unwrap();
            }
            assert!(
                matches!(control.recv().await, crate::SshCommand::TmuxPaneClose { pane } if pane == "%0")
            );
            // Keep the mapping until the server confirms its disappearance.
            assert!(manager.sessions.lock().unwrap().contains_key("pane"));
        }
        match mode {
            "close" | "explicit" => manager.close("pane").unwrap(),
            "detached" => manager.close_detached("pane").unwrap(),
            "remote" => {
                SessionManager::remove_tmux_pane(&manager.sessions, &manager.event_queue, "pane")
            }
            "drop" => {}
            _ => unreachable!(),
        }
        drop(manager);
        assert!(
            tokio::time::timeout(Duration::from_millis(30), control.recv())
                .await
                .is_err(),
            "{mode} must not send an implicit or duplicate kill-pane"
        );
    }
}

#[test]
fn manager_drop_wakes_pane_output_and_unlocks_registry_before_joining_ssh() {
    let manager = SessionManager::new();
    let queue = manager.event_queue.clone();
    let registry = manager.sessions.clone();
    let (command_tx, _commands) = crate::ssh_mailbox::channel();
    let (tmux_tx, _tmux_commands) = crate::tmux::mailbox::channel();
    let info = crate::SessionInfo {
        id: "host".into(),
        name: "host".into(),
        kind: crate::SessionKind::Ssh,
        working_dir: None,
        cols: 80,
        rows: 24,
    };
    let mut pane_info = info.clone();
    pane_info.id = "projection".into();
    SessionManager::register_tmux_pane(
        &registry,
        &queue,
        "host",
        pane_info,
        "%0".into(),
        tmux_tx.clone(),
    )
    .unwrap();
    queue.push(SessionEvent::Output {
        session_id: "projection".into(),
        data: vec![b'x'; SESSION_EVENT_QUEUE_OUTPUT_LIMIT],
    });
    let (finished, result) = mpsc::channel();
    let worker_queue = queue.clone();
    let worker = std::thread::spawn(move || {
        worker_queue.push(SessionEvent::Output {
            session_id: "projection".into(),
            data: vec![b'y'; 1024],
        });
        // A timed probe lets a regressed Drop finish instead of hanging the suite.
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if let Ok(guard) = registry.try_lock() {
                drop(guard);
                SessionManager::remove_tmux_pane(&registry, &worker_queue, "projection");
                finished.send(true).unwrap();
                return;
            }
            if Instant::now() >= deadline {
                finished.send(false).unwrap();
                return;
            }
            std::thread::yield_now();
        }
    });
    wait_for_queue_state(
        || queue.waiting_output_producers() == 1,
        "pane backpressure",
    );
    manager.sessions.lock().unwrap().insert(
        "host".into(),
        crate::ManagedSession::Ssh(crate::SshChannelTransport {
            info,
            shell_enabled: true,
            command_tx,
            tmux_tx,
            tmux_active: Arc::new(std::sync::atomic::AtomicBool::new(true)),
            backspace_as_bs: false,
            worker_thread: Some(worker),
        }),
    );
    drop(manager);
    assert!(
        result.recv_timeout(Duration::from_secs(3)).unwrap(),
        "Drop held sessions while joining the tmux worker"
    );
}

#[cfg(unix)]
#[test]
fn zsh_inline_and_rc_activation_preserve_saved_history_and_pop_their_stack() {
    for delivery in [
        HistoryProbeDelivery::Inline,
        HistoryProbeDelivery::RcActivation,
    ] {
        for mode in [
            super::ShellIntegrationMode::Full,
            super::ShellIntegrationMode::CwdOnly,
        ] {
            let Some((output, _)) = run_shell_history_probe(
                crate::ssh_shell_integration::ShellKind::Zsh,
                mode,
                UploadedHistoryProbeState::ZshSavedHistory,
                delivery,
            ) else {
                return;
            };
            assert!(output.contains("__NYATERM_HISTORY_STACK__:1\r\n"));
            let history = uploaded_history_probe_section(&output);
            assert!(history.contains("__NYATERM_USER_BEFORE__"));
            assert!(history.contains("__NYATERM_USER_AFTER__"));
            assert!(!history.contains("NYATERM_INJ"));
        }
    }
}

#[cfg(unix)]
#[test]
fn zsh_injection_never_echoes_past_the_ready_marker() {
    // The client suppresses session output until the OSC 7777 ready marker and
    // shows everything after it (#1235). A shell echoes each injected physical
    // line before executing it, so a cleanup line trailing the marker's line
    // becomes visible whenever SSH channel packetization delivers it in a
    // later arrival window. Run a real interactive zsh in a PTY, delay the
    // bytes after the marker's physical line into their own arrival window,
    // and replay the captured stream through the client-side suppression
    // filter to require that no injection internals leak.
    if !std::process::Command::new("zsh")
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success())
    {
        return;
    }
    for mode in [
        super::ShellIntegrationMode::Full,
        super::ShellIntegrationMode::CwdOnly,
    ] {
        let ready = crate::ssh_shell_integration::build_ssh_ready_marker("echo-leak-probe");
        let integration = super::prepare_shell_integration(
            crate::ssh_shell_integration::ShellKind::Zsh,
            &ready,
            mode,
        )
        .expect("prepared zsh shell integration");
        let script = String::from_utf8(integration.inline_script()).expect("utf8 script");
        let marker_line_start = script
            .rfind("\nprintf '")
            .map(|index| index + 1)
            .expect("ready marker printf must start its own physical line for the probe split");
        let marker_line_end = marker_line_start
            + script[marker_line_start..]
                .find('\n')
                .map(|index| index + 1)
                .unwrap_or(script.len() - marker_line_start);
        let (head, tail) = script.split_at(marker_line_end);

        let pty = native_pty_system()
            .openpty(PtySize {
                rows: 24,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("open zsh echo leak probe pty");
        let mut command = CommandBuilder::new("zsh");
        command.args(["-f", "-i"]);
        command.env("PROMPT", "");
        command.env("RPROMPT", "");
        command.env("TERM", "xterm-256color");
        let mut reader = pty
            .master
            .try_clone_reader()
            .expect("clone zsh echo leak probe reader");
        let mut writer = pty
            .master
            .take_writer()
            .expect("take zsh echo leak probe writer");
        let mut child = pty
            .slave
            .spawn_command(command)
            .expect("spawn zsh echo leak probe");
        drop(pty.slave);

        let output = Arc::new(Mutex::new(Vec::new()));
        let reader_output = output.clone();
        let reader_thread = std::thread::spawn(move || {
            let mut buffer = [0_u8; 4096];
            while let Ok(read) = reader.read(&mut buffer) {
                if read == 0 {
                    break;
                }
                reader_output
                    .lock()
                    .expect("zsh echo leak probe output lock")
                    .extend_from_slice(&buffer[..read]);
            }
        });

        writer
            .write_all(b"printf '__NYATERM_PTY_READY__\\n'\n")
            .expect("initialize zsh echo leak probe");
        writer.flush().expect("flush zsh echo leak probe setup");
        let setup_deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let shell_ready = output
                .lock()
                .expect("zsh echo leak probe output lock")
                .windows(b"__NYATERM_PTY_READY__\r\n".len())
                .any(|window| window == b"__NYATERM_PTY_READY__\r\n");
            if shell_ready {
                break;
            }
            if Instant::now() >= setup_deadline {
                let _ = child.kill();
                panic!("timed out preparing interactive zsh echo leak probe");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(400));

        // Darwin drops excess PTY input instead of applying back-pressure to
        // a multi-KiB write. Keep echo enabled, but pace the physical lines just
        // like the history probes so this test receives the complete script.
        write_pty_paced(&mut writer, head);
        if !tail.is_empty() {
            // Deliver whatever trails the marker's line in a later arrival
            // window, the way SSH channel packetization does on real links.
            std::thread::sleep(Duration::from_millis(250));
            write_pty_paced(&mut writer, tail);
        }
        std::thread::sleep(Duration::from_millis(500));
        writer
            .write_all(b"printf '__NYATERM_AFTER__\\n'\nexit\n")
            .expect("finish zsh echo leak probe");
        let child_deadline = Instant::now() + Duration::from_secs(30);
        let status = loop {
            if let Some(status) = child.try_wait().expect("poll zsh echo leak probe") {
                break status;
            }
            if Instant::now() >= child_deadline {
                let _ = child.kill();
                let captured = String::from_utf8_lossy(
                    &output.lock().expect("zsh echo leak probe output lock"),
                )
                .into_owned();
                panic!("interactive zsh echo leak probe timed out: {captured:?}");
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(status.success(), "zsh echo leak probe failed: {status:?}");
        drop(writer);
        drop(pty.master);
        reader_thread
            .join()
            .expect("join zsh echo leak probe reader");
        let captured =
            String::from_utf8_lossy(&output.lock().expect("zsh echo leak probe output lock"))
                .into_owned();
        assert!(
            captured.contains("__NYATERM_AFTER__"),
            "zsh must keep executing input after the injection for {mode:?}: {captured:?}"
        );

        // Replay the stream through the client-side suppression filter.
        let mut state = crate::ssh_shell_integration::SshShellIntegrationState::new(
            Some(integration),
            ready,
            None,
        );
        state.begin_suppression();
        let mut visible_after_ready = Vec::new();
        for chunk in captured.as_bytes().chunks(1024) {
            let result = state.filter_output(chunk);
            visible_after_ready.extend_from_slice(&result.visible);
        }
        assert!(
            state.is_normal(),
            "ready marker must end output suppression for {mode:?}: {captured:?}"
        );
        let visible = String::from_utf8_lossy(&visible_after_ready);
        assert!(
            !visible.contains("NYATERM_INJ"),
            "injection internals echoed past the ready marker for {mode:?}: {visible:?}"
        );
        assert!(
            !visible.contains("fc -P"),
            "history cleanup echoed past the ready marker for {mode:?}: {visible:?}"
        );
    }
}

#[test]
fn gm_algorithms_are_available_only_through_explicit_custom_preferences() {
    let supported = crate::supported_ssh_algorithms();
    for defaults in [&supported.compatible, &supported.secure] {
        assert!(!defaults.kex.iter().any(|name| name == "sm2-sm3"));
        assert!(
            !defaults
                .ciphers
                .iter()
                .any(|name| name == "sm4-ctr" || name == "sm4-cbc")
        );
        assert!(!defaults.macs.iter().any(|name| name == "hmac-sm3"));
        assert!(!defaults.host_keys.iter().any(|name| name == "sm2"));
    }
    let config = SshSessionConfig {
        ssh_algorithms: Some(SshAlgorithmPreferences {
            mode: SshAlgorithmMode::Custom,
            kex: supported.gm.kex.clone(),
            ciphers: supported.gm.ciphers.clone(),
            macs: supported.gm.macs.clone(),
            host_keys: supported.gm.host_keys.clone(),
        }),
        ..Default::default()
    };
    let actual = ssh_client_config(&config).unwrap();
    assert!(actual.preferred.kex.contains(&kex::SM2_SM3));
    assert_eq!(actual.preferred.cipher.as_ref(), &[cipher::SM4_CTR]);
    assert_eq!(actual.preferred.mac.as_ref(), &[mac::HMAC_SM3]);
    assert_eq!(
        actual.preferred.key.as_ref(),
        &[russh::keys::Algorithm::Sm2]
    );
}

#[test]
fn sm4_cbc_is_an_explicit_legacy_option_without_changing_gm_preset() {
    let supported = crate::supported_ssh_algorithms();
    assert_eq!(supported.gm.ciphers, ["sm4-ctr"]);
    assert!(
        supported
            .ciphers
            .iter()
            .any(|option| option.id == "sm4-cbc" && option.risk == SshAlgorithmRisk::Legacy)
    );
    let preferences = SshAlgorithmPreferences {
        mode: SshAlgorithmMode::Custom,
        kex: supported.gm.kex.clone(),
        ciphers: vec!["sm4-cbc".into()],
        macs: supported.gm.macs.clone(),
        host_keys: supported.gm.host_keys.clone(),
    };
    crate::validate_ssh_algorithm_preferences(Some(&preferences)).unwrap();
}

#[test]
fn local_background_does_not_run_guest_commands_on_the_host() {
    for program in ["wsl.exe", "unknown-shell"] {
        let result = crate::ssh_execution::run_local_shell_command(
            program,
            "echo fixture",
            None,
            Duration::from_secs(3),
        );
        assert!(result.unwrap_err().to_string().contains("inline"));
    }
}

#[test]
#[ignore = "requires PowerShell 7; set NYATERM_TEST_PWSH or install pwsh"]
fn local_background_runs_powershell_syntax_and_preserves_exit_status() {
    let program = std::env::var("NYATERM_TEST_PWSH").unwrap_or_else(|_| "pwsh".into());
    let output = crate::ssh_execution::run_local_shell_command(
        &program,
        r#"Write-Output ("ps" + (3 + 4)); exit 7"#,
        None,
        Duration::from_secs(15),
    )
    .unwrap();
    assert_eq!(output.stdout.trim(), "ps7");
    assert_eq!(output.exit_status, Some(7));
}

#[test]
#[ignore = "requires PowerShell 7; set NYATERM_TEST_PWSH or install pwsh"]
fn powershell_capture_recovers_exit_code_from_legacy_local_profile() {
    use nyaterm_core::agent_capture::{build_agent_capture_command, local::LocalCommandShell};
    use nyaterm_core::models::connection::AiExecutionProfile;
    use nyaterm_terminal::agent_capture::AgentOutputCaptureProcessor;
    let program = std::env::var("NYATERM_TEST_PWSH").unwrap_or_else(|_| "pwsh".into());
    let profile =
        LocalCommandShell::from_program(&program).execution_profile(AiExecutionProfile::Posix);
    let marker = nyaterm_core::uuid();
    let wrapper = build_agent_capture_command(profile, &marker, "Write-Output (3 + 4)").unwrap();
    let output = crate::ssh_execution::run_local_shell_command(
        &program,
        &wrapper,
        None,
        Duration::from_secs(15),
    )
    .unwrap();
    let mut capture = AgentOutputCaptureProcessor::new();
    capture.register(marker);
    let result = capture.process(&output.stdout);
    assert_eq!(result.completed.len(), 1);
    assert_eq!(result.completed[0].exit_code, Some(0));
    assert_eq!(result.completed[0].output.trim(), "7");
}
