//! Real terminal peers include stdout/stderr interleaving and tty mode changes.
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use portable_pty::{Child, CommandBuilder, PtySize, native_pty_system};

use super::{mock_session, output, output_bytes, wait_done};
use crate::ssh_shell_integration::SshShellIntegrationState;
use crate::ssh_worker::push_ssh_integration_output;
use crate::zmodem::runtime::ZmodemRuntime;
use crate::zmodem::{
    ZmodemAction, ZmodemDirection, ZmodemEvent, ZmodemTransfer, ZmodemTransferOptions,
};
use crate::{SessionEvent, SshCommand};

struct Peer(Box<dyn Child + Send + Sync>);
impl Drop for Peer {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

#[test]
fn real_pty_lrzsz_download_preserves_clean_shell_output() {
    download_with_delayed_finish(Duration::ZERO);
}

#[test]
fn real_pty_lrzsz_download_waits_for_delayed_finish_response() {
    download_with_delayed_finish(Duration::from_millis(400));
}

fn sz_available() -> bool {
    match Command::new("sz")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
    {
        Ok(status) => {
            assert!(status.success());
            true
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("skipping real ZMODEM PTY test: sz is not installed");
            false
        }
        Err(error) => panic!("cannot start sz: {error}"),
    }
}

fn download_with_delayed_finish(finish_delay: Duration) {
    if !sz_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("payload.bin");
    let destination = root.path().join("destination");
    std::fs::create_dir(&destination).unwrap();
    let payload: Vec<u8> = (0..1_048_577).map(|i| (i % 256) as u8).collect();
    std::fs::write(&source, &payload).unwrap();
    let pty = native_pty_system()
        .openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();
    let mut command = CommandBuilder::new("sh");
    command.args([
        "-c",
        "sz \"$1\"; printf '\\033]7;file://host/test\\007shell> '",
        "zmodem-test",
    ]);
    command.arg(&source);
    let mut reader = pty.master.try_clone_reader().unwrap();
    let mut writer = pty.master.take_writer().unwrap();
    let mut peer = Peer(pty.slave.spawn_command(command).unwrap());
    drop(pty.slave);
    let (tx, rx) = mpsc::channel();
    let reader_thread = std::thread::spawn(move || {
        let mut buffer = [0; 8192];
        loop {
            let len = match reader.read(&mut buffer) {
                Ok(len) => len,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            if len == 0 || tx.send(buffer[..len].to_vec()).is_err() {
                break;
            }
        }
    });
    let (manager, mut receiver) = mock_session();
    let runtime = ZmodemRuntime::spawn(
        manager.clone(),
        "test".into(),
        ZmodemTransfer::with_options(
            ZmodemDirection::Download,
            &[],
            ZmodemTransferOptions::reliable_transport(),
        ),
    )
    .unwrap();
    manager.assign_session_event_consumer("test", runtime.consumer_id());
    runtime.activate(Default::default());
    runtime.accept_download(destination.clone());
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut held = Vec::new();
    let mut forwarded_finish = false;
    loop {
        assert!(Instant::now() < deadline, "sz stalled");
        while let Ok(SshCommand::Write(write)) = receiver.try_recv() {
            if write.bytes.starts_with(b"**\x18B08") {
                // A successful mailbox enqueue does not mean SSH has sent the
                // response yet. Model writer scheduling and network latency.
                std::thread::sleep(finish_delay);
            }
            writer.write_all(&write.bytes).unwrap();
            writer.flush().unwrap();
        }
        match rx.recv_timeout(Duration::from_millis(5)) {
            Ok(data) => {
                held.extend(data);
                if forwarded_finish {
                    continue;
                }
                // Exercise a legitimate SSH packet boundary: ZFIN's CRC arrives
                // first, while its trailer is coalesced with the next prompt's
                // OSC cwd notification. The production integration emits that
                // metadata before the visible bytes from the same packet.
                const FINISH: &[u8] = b"**\x18B08";
                let emit = if let Some(start) =
                    held.windows(FINISH.len()).position(|bytes| bytes == FINISH)
                {
                    if held.len() >= start + 18 {
                        forwarded_finish = true;
                        start + 18
                    } else {
                        start
                    }
                } else {
                    let keep = (1..FINISH.len())
                        .rev()
                        .find(|len| held.ends_with(&FINISH[..*len]))
                        .unwrap_or(0);
                    held.len() - keep
                };
                if emit > 0 {
                    manager
                        .event_queue
                        .push(output(&held.drain(..emit).collect::<Vec<_>>()));
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
    assert!(peer.0.wait().unwrap().success());
    reader_thread.join().unwrap();
    assert!(forwarded_finish, "peer must send ZFIN");
    let mut integration = SshShellIntegrationState::new(None, String::new(), None);
    let filtered = integration.filter_output(&held);
    assert_eq!(filtered.cwd_paths, ["/test"]);
    futures::executor::block_on(push_ssh_integration_output(
        &manager.event_queue,
        "test",
        filtered,
    ));
    let done = wait_done(&runtime);
    assert!(done.actions.iter().any(|action| matches!(
        action,
        ZmodemAction::EmitEvent(ZmodemEvent::Complete { .. })
    )));
    let mut pending = done.pending_events;
    pending.extend(manager.event_queue.drain(100).events);
    assert!(
        pending
            .iter()
            .any(|event| matches!(event, SessionEvent::CwdChanged { cwd, .. } if cwd == "/test"))
    );
    let tail = output_bytes(
        pending
            .into_iter()
            .filter(|event| matches!(event, SessionEvent::Output { .. })),
    );
    assert_eq!(
        std::fs::read(destination.join("payload.bin")).unwrap(),
        payload
    );
    assert_eq!(
        tail,
        b"shell> ",
        "tail: {:?}",
        String::from_utf8_lossy(&tail)
    );
}

#[test]
fn actual_local_session_download_does_not_return_protocol_bytes_to_terminal() {
    use crate::{LocalSessionConfig, SessionManager, ZmodemDetectResult, ZmodemDetector};
    use std::sync::Arc;

    if !sz_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("payload.bin");
    let destination = root.path().join("destination");
    std::fs::create_dir(&destination).unwrap();
    let payload: Vec<u8> = (0..50 * 1024 * 1024).map(|i| (i % 251) as u8).collect();
    std::fs::write(&source, &payload).unwrap();
    let manager = Arc::new(SessionManager::new());
    let script = "stty -echo; printf 'ready\\n'; read launch; sz \"$1\"; result=$?; printf 'status=%s shell> ' \"$result\"; read finish";
    let session = manager
        .create_local_session(LocalSessionConfig {
            shell_path: Some("/bin/sh".into()),
            shell_args: vec![
                "-c".into(),
                script.into(),
                "zmodem-test".into(),
                source.to_str().unwrap().into(),
            ],
            ..Default::default()
        })
        .unwrap();
    struct SessionGuard(Arc<SessionManager>, String);
    impl Drop for SessionGuard {
        fn drop(&mut self) {
            let _ = self.0.close(&self.1);
        }
    }
    let _guard = SessionGuard(manager.clone(), session.id.clone());
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut initial = Vec::new();
    loop {
        assert!(Instant::now() < deadline);
        for event in manager
            .drain_events_blocking_with_output_budget(1, 65536, Duration::from_millis(20))
            .unwrap()
            .events
        {
            if let SessionEvent::Output { data, .. } = event {
                initial.extend(data);
            }
        }
        if initial.windows(5).any(|bytes| bytes == b"ready") {
            break;
        }
    }
    manager.write_raw(&session.id, b"start\n").unwrap();
    let mut detector = ZmodemDetector::new();
    let initial_bytes = 'detect: loop {
        assert!(Instant::now() < deadline);
        for event in manager
            .drain_events_blocking_with_output_budget(1, 65536, Duration::from_millis(20))
            .unwrap()
            .events
        {
            if let SessionEvent::Output { data, .. } = event
                && let ZmodemDetectResult::Detected { initial_bytes, .. } = detector.feed(&data)
            {
                break 'detect initial_bytes;
            }
        }
    };
    let runtime = ZmodemRuntime::spawn(
        manager.clone(),
        session.id.clone(),
        ZmodemTransfer::with_options(
            ZmodemDirection::Download,
            &initial_bytes,
            ZmodemTransferOptions::reliable_transport(),
        ),
    )
    .unwrap();
    manager.assign_session_event_consumer(&session.id, runtime.consumer_id());
    runtime.activate(Default::default());
    runtime.accept_download(destination.clone());
    let done = loop {
        assert!(Instant::now() < deadline, "transfer stalled");
        if let Some(event) = runtime.try_recv_event()
            && event.done
        {
            break event;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(done.actions.iter().any(|action| matches!(
        action,
        ZmodemAction::EmitEvent(ZmodemEvent::Complete { .. })
    )));
    let mut events = done.pending_events;
    let mut tail = Vec::new();
    loop {
        for event in events.drain(..) {
            if let SessionEvent::Output { data, .. } = event {
                tail.extend(data);
            }
        }
        if tail.ends_with(b"shell> ") {
            break;
        }
        assert!(Instant::now() < deadline, "missing prompt");
        events.extend(
            manager
                .drain_events_blocking_for_consumer_with_output_budget(
                    runtime.consumer_id(),
                    100,
                    65536,
                    Duration::from_millis(20),
                )
                .unwrap()
                .events,
        );
    }
    assert_eq!(
        std::fs::read(destination.join("payload.bin")).unwrap(),
        payload
    );
    assert_eq!(
        tail,
        b"status=0 shell> ",
        "tail: {:?}",
        String::from_utf8_lossy(&tail)
    );
}
