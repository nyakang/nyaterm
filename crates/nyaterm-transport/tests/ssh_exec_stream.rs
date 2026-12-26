//! Controlled SSH peer exercises lifecycle ordering on actual encrypted channels.
mod tunnel_recovery;
use nyaterm_transport::ssh_execution::streaming::{SshExecEvent, stream_ssh_command};
use nyaterm_transport::{SshHostKey, SshHostKeyDecision, SshHostKeyVerifier, SshSessionConfig};
use russh::keys::ssh_key::private::{Ed25519Keypair, KeypairData};
use russh::{ChannelId, Sig, server};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

struct Peer {
    channels: Vec<russh::Channel<server::Msg>>,
    signals: Arc<AtomicUsize>,
    ignore_int: bool,
    allow_shell: bool,
    reject_next_shell: bool,
}
impl server::Handler for Peer {
    type Error = russh::Error;
    async fn auth_none(&mut self, _: &str) -> Result<server::Auth, Self::Error> {
        Ok(server::Auth::Accept)
    }
    async fn channel_open_session(
        &mut self,
        channel: russh::Channel<server::Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        self.channels.push(channel);
        reply.accept().await;
        Ok(())
    }
    async fn exec_request(
        &mut self,
        id: ChannelId,
        command: &[u8],
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if command == b"reject" {
            session.channel_failure(id)?;
            session.close(id)?;
            return Ok(());
        }
        session.channel_success(id)?;
        match command {
            b"reject_next_shell" => {
                self.reject_next_shell = true;
                session.exit_status_request(id, 0)?;
                session.eof(id)?;
                session.close(id)?;
            }
            b"eof_first" => {
                session.data(id, b"before eof".to_vec())?;
                session.eof(id)?;
                let handle = session.handle();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(75)).await;
                    handle.exit_status_request(id, 7).await.unwrap();
                    handle.close(id).await.unwrap();
                });
            }
            b"exit_first" => {
                session.exit_status_request(id, 0)?;
                session.data(id, b"tail after exit".to_vec())?;
                session.eof(id)?;
                session.close(id)?;
            }
            b"ignore_int" => {
                self.ignore_int = true;
                session.data(id, b"running".to_vec())?;
            }
            _ => {
                session.data(id, b"running".to_vec())?;
            }
        }
        Ok(())
    }
    async fn shell_request(
        &mut self,
        id: ChannelId,
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        assert!(
            self.allow_shell,
            "background transport must never request a shell"
        );
        if std::mem::take(&mut self.reject_next_shell) {
            session.channel_failure(id)?;
        } else {
            session.channel_success(id)?;
        }
        Ok(())
    }
    async fn pty_request(
        &mut self,
        id: ChannelId,
        _: &str,
        _: u32,
        _: u32,
        _: u32,
        _: u32,
        _: &[(russh::Pty, u32)],
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        assert!(
            self.allow_shell,
            "background transport must never request a PTY"
        );
        session.channel_success(id)?;
        Ok(())
    }
    async fn data(
        &mut self,
        id: ChannelId,
        data: &[u8],
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        // Only echo shell input. Direct TCP channels already forward these
        // bytes to the destination and must not reflect them to the client.
        if self.channels.iter().any(|channel| channel.id() == id) {
            session.data(id, data.to_vec())?;
        }
        Ok(())
    }
    async fn channel_open_direct_tcpip(
        &mut self,
        channel: russh::Channel<server::Msg>,
        host: &str,
        port: u32,
        _: &str,
        _: u32,
        reply: server::ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        let Ok(mut target) = tokio::net::TcpStream::connect((host, port as u16)).await else {
            reply.reject(russh::ChannelOpenFailure::ConnectFailed).await;
            return Ok(());
        };
        reply.accept().await;
        tokio::spawn(async move {
            let mut stream = channel.into_stream();
            let _ = tokio::io::copy_bidirectional(&mut stream, &mut target).await;
        });
        Ok(())
    }
    async fn signal(
        &mut self,
        id: ChannelId,
        signal: Sig,
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        assert!(matches!(signal, Sig::INT));
        self.signals.fetch_add(1, Ordering::SeqCst);
        if !self.ignore_int {
            session.exit_status_request(id, 130)?;
            session.eof(id)?;
            session.close(id)?;
        }
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ssh_compatibility_mode_preserves_interactive_shell_and_shared_tunnel_channels() {
    use nyaterm_transport::{
        SessionEvent, SessionManager, SftpCwdFollowMode, SshTunnelConfig, SshTunnelManager,
        SshTunnelMode, open_ssh_multiplex_handle,
    };
    use std::io::{Read as _, Write as _};
    use std::time::Instant;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    for enabled in [false, true] {
        let (mut config, _, server) = peer().await;
        config.ssh_compatibility_mode = enabled;
        config.terminal_shell_integration = false;
        config.sftp.cwd_follow_mode = SftpCwdFollowMode::Off;
        let target = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_port = target.local_addr().unwrap().port();
        let echo = tokio::spawn(async move {
            let (mut socket, _) = target.accept().await.unwrap();
            let mut input = [0; 6];
            socket.read_exact(&mut input).await.unwrap();
            socket.write_all(&input).await.unwrap();
        });
        tokio::time::timeout(
            Duration::from_secs(15),
            tokio::task::spawn_blocking(move || {
                let multiplex = open_ssh_multiplex_handle(config.clone()).unwrap();
                let sessions = SessionManager::new();
                let session = sessions
                    .create_ssh_session_with_multiplex(config.clone(), multiplex.clone())
                    .unwrap();
                sessions.write_raw(&session.id, b"shell-input").unwrap();
                let deadline = Instant::now() + Duration::from_secs(3);
                let mut output = Vec::new();
                while Instant::now() < deadline {
                    for event in sessions.drain_events(64).unwrap().events {
                        if let SessionEvent::Output { data, .. } = event {
                            output.extend(data);
                        }
                    }
                    if output
                        .windows(b"shell-input".len())
                        .any(|part| part == b"shell-input")
                    {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                assert!(
                    output
                        .windows(b"shell-input".len())
                        .any(|part| part == b"shell-input")
                );
                let tunnels = SshTunnelManager::new();
                let tunnel = tunnels
                    .open_with_multiplex(
                        SshTunnelConfig {
                            id: "compatibility-tunnel".into(),
                            ssh_config: config,
                            mode: SshTunnelMode::Local,
                            bind_host: "127.0.0.1".into(),
                            listen_port: 0,
                            target_host: Some("127.0.0.1".into()),
                            target_port: Some(target_port),
                        },
                        multiplex.clone(),
                    )
                    .unwrap();
                let mut client =
                    std::net::TcpStream::connect(("127.0.0.1", tunnel.listen_port)).unwrap();
                client
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                client.write_all(b"tunnel").unwrap();
                let mut returned = [0; 6];
                client.read_exact(&mut returned).unwrap();
                assert_eq!(&returned, b"tunnel");
                drop(client);
                tunnels.close(&tunnel.id).unwrap();
                sessions.close(&session.id).unwrap();
                multiplex.disconnect().unwrap();
            }),
        )
        .await
        .unwrap()
        .unwrap();
        tokio::time::timeout(Duration::from_secs(3), echo)
            .await
            .unwrap()
            .unwrap();
        tokio::time::timeout(Duration::from_secs(3), server)
            .await
            .unwrap()
            .unwrap();
    }
}
struct Verify;
impl SshHostKeyVerifier for Verify {
    fn verify(&self, _: &SshHostKey) -> Result<SshHostKeyDecision, String> {
        Ok(SshHostKeyDecision::Accept)
    }
}
async fn peer() -> (
    SshSessionConfig,
    Arc<AtomicUsize>,
    tokio::task::JoinHandle<()>,
) {
    peer_with_shell(true).await
}

async fn peer_with_shell(
    allow_shell: bool,
) -> (
    SshSessionConfig,
    Arc<AtomicUsize>,
    tokio::task::JoinHandle<()>,
) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let signals = Arc::new(AtomicUsize::new(0));
    let count = signals.clone();
    let worker = tokio::spawn(async move {
        let key = russh::keys::PrivateKey::new(
            KeypairData::Ed25519(Ed25519Keypair::from_seed(&[17; 32])),
            "lifecycle-test",
        )
        .unwrap();
        let mut config = server::Config::default();
        config.keys = vec![key];
        config.auth_rejection_time = Duration::ZERO;
        let config = Arc::new(config);
        let (socket, _) = listener.accept().await.unwrap();
        let session = server::run_stream(
            config,
            socket,
            Peer {
                channels: Vec::new(),
                signals: count,
                ignore_int: false,
                allow_shell,
                reject_next_shell: false,
            },
        )
        .await
        .unwrap();
        let _ = session.await;
    });
    (
        SshSessionConfig {
            host: "127.0.0.1".into(),
            port,
            username: "test".into(),
            allow_none_auth: true,
            host_key_verifier: Some(Arc::new(Verify)),
            ..Default::default()
        },
        signals,
        worker,
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn background_multiplex_reuses_one_transport_and_cancels_only_its_channel() {
    use nyaterm_transport::open_ssh_multiplex_handle;

    let (config, signals, peer) = peer_with_shell(false).await;
    let dial_config = config.clone();
    let multiplex = tokio::task::spawn_blocking(move || open_ssh_multiplex_handle(dial_config))
        .await
        .unwrap()
        .unwrap();
    for _ in 0..20 {
        let (tx, mut rx) = mpsc::channel(64);
        stream_ssh_command(
            config.clone(),
            Some(multiplex.clone()),
            b"exit_first".to_vec(),
            Duration::from_secs(3),
            CancellationToken::new(),
            tx,
        )
        .await;
        let mut output = Vec::new();
        let mut confirmed = false;
        while let Some(event) = rx.recv().await {
            match event {
                SshExecEvent::Output { data, .. } => output.extend(data),
                SshExecEvent::Finished {
                    confirmed: value, ..
                } => confirmed = value,
                _ => {}
            }
        }
        assert!(confirmed);
        assert_eq!(output, b"tail after exit");
    }
    assert_eq!(
        config.attempt.shell_availability(),
        nyaterm_transport::connection_attempt::ShellAvailability::Unknown
    );
    assert_eq!(
        multiplex.shell_availability(),
        nyaterm_transport::connection_attempt::ShellAvailability::Unknown
    );
    let (tx, mut rx) = mpsc::channel(64);
    let interrupt = CancellationToken::new();
    let running = tokio::spawn(stream_ssh_command(
        config.clone(),
        Some(multiplex.clone()),
        b"wait_int".to_vec(),
        Duration::from_secs(5),
        interrupt.clone(),
        tx,
    ));
    loop {
        match tokio::time::timeout(Duration::from_secs(6), rx.recv())
            .await
            .unwrap()
        {
            Some(SshExecEvent::Started) => break,
            Some(_) => {}
            None => panic!("background command did not start"),
        }
    }
    let (tx, mut independent) = mpsc::channel(64);
    let concurrent = tokio::spawn(stream_ssh_command(
        config,
        Some(multiplex.clone()),
        b"exit_first".to_vec(),
        Duration::from_secs(5),
        CancellationToken::new(),
        tx,
    ));
    interrupt.cancel();
    let mut stopped = false;
    while let Some(event) = rx.recv().await {
        if matches!(event, SshExecEvent::ExitStatus(130)) {
            stopped = true;
        }
    }
    let mut output = Vec::new();
    let mut independent_exit = false;
    while let Some(event) = independent.recv().await {
        match event {
            SshExecEvent::Output { data, .. } => output.extend(data),
            SshExecEvent::ExitStatus(0) => independent_exit = true,
            _ => {}
        }
    }
    running.await.unwrap();
    concurrent.await.unwrap();
    assert!(stopped && independent_exit);
    assert_eq!(output, b"tail after exit");
    assert_eq!(signals.load(Ordering::SeqCst), 1);
    assert!(!multiplex.is_closed());
    tokio::task::spawn_blocking(move || multiplex.disconnect().unwrap())
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(3), peer)
        .await
        .unwrap()
        .unwrap();
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancellation_before_submission_never_opens_an_ssh_connection() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (sender, mut receiver) = mpsc::channel(1);
    let cancellation = CancellationToken::new();
    cancellation.cancel();
    stream_ssh_command(
        SshSessionConfig {
            host: "127.0.0.1".into(),
            port: listener.local_addr().unwrap().port(),
            ..Default::default()
        },
        None,
        b"must not run".to_vec(),
        Duration::from_secs(1),
        cancellation,
        sender,
    )
    .await;
    assert!(matches!(
        receiver.recv().await,
        Some(SshExecEvent::CancelledBeforeStart)
    ));
    assert!(receiver.recv().await.is_none());
    assert!(
        tokio::time::timeout(Duration::from_millis(50), listener.accept())
            .await
            .is_err()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn eof_before_exit_and_output_after_exit_are_observed_until_close() {
    for (command, expected, code) in [
        ("eof_first", "before eof", 7),
        ("exit_first", "tail after exit", 0),
    ] {
        let (config, _, peer) = peer().await;
        let (tx, mut rx) = mpsc::channel(64);
        let worker = tokio::spawn(stream_ssh_command(
            config,
            None,
            command.into(),
            Duration::from_secs(5),
            CancellationToken::new(),
            tx,
        ));
        let mut output = Vec::new();
        let mut exit = None;
        let mut finished = false;
        while let Some(event) = tokio::time::timeout(Duration::from_secs(6), rx.recv())
            .await
            .unwrap()
        {
            match event {
                SshExecEvent::Output { data, .. } => output.extend(data),
                SshExecEvent::ExitStatus(code) => exit = Some(code),
                SshExecEvent::Finished { confirmed, .. } => {
                    assert!(confirmed);
                    finished = true;
                }
                _ => {}
            }
        }
        assert_eq!(String::from_utf8(output).unwrap(), expected);
        assert_eq!(exit, Some(code));
        assert!(finished);
        worker.await.unwrap();
        tokio::time::timeout(Duration::from_secs(3), peer)
            .await
            .unwrap()
            .unwrap();
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn interrupt_is_sent_once_and_ignored_interrupt_times_out_without_exit_evidence() {
    for command in ["wait_int", "ignore_int"] {
        let (config, signals, peer) = peer().await;
        let (tx, mut rx) = mpsc::channel(64);
        let interrupt = CancellationToken::new();
        let worker = tokio::spawn(stream_ssh_command(
            config,
            None,
            command.into(),
            Duration::from_secs(1),
            interrupt.clone(),
            tx,
        ));
        let mut confirmed = false;
        let mut timed_out = false;
        while let Some(event) = tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .unwrap()
        {
            match event {
                SshExecEvent::Started => {
                    interrupt.cancel();
                    interrupt.cancel();
                }
                SshExecEvent::Finished { confirmed: c, .. } => confirmed = c,
                SshExecEvent::TimedOut => timed_out = true,
                _ => {}
            }
        }
        assert_eq!(signals.load(Ordering::SeqCst), 1);
        assert_eq!(confirmed, command == "wait_int");
        assert_eq!(timed_out, command == "ignore_int");
        worker.await.unwrap();
        tokio::time::timeout(Duration::from_secs(3), peer)
            .await
            .unwrap()
            .unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn legacy_synchronous_exec_also_waits_for_exit_status_after_eof() {
    let (config, _, peer) = peer().await;
    let output = tokio::task::spawn_blocking(move || {
        nyaterm_transport::ssh_execution::run_ssh_command(
            config,
            None,
            b"eof_first".to_vec(),
            Duration::from_secs(5),
        )
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(output.stdout, "before eof");
    assert_eq!(output.exit_status, Some(7));
    tokio::time::timeout(Duration::from_secs(3), peer)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn exec_rejection_and_timeout_leave_established_shell_available() {
    use nyaterm_core::models::ssh_runtime::SshRuntimeMode;
    use nyaterm_transport::connection_attempt::ShellAvailability;
    use nyaterm_transport::ssh_execution::{ExecRequestDenied, exec_ssh_command_with_multiplex};
    use nyaterm_transport::{SessionEvent, SessionManager, open_ssh_multiplex_handle};
    for deferred in [false, true] {
        let (mut config, _, server) = peer().await;
        config.deferred_pty = deferred;
        config.terminal_shell_integration = false;
        config.sftp.cwd_follow_mode = nyaterm_transport::SftpCwdFollowMode::Off;
        let start_config = config.clone();
        let (manager, session, multiplex) = tokio::task::spawn_blocking(move || {
            let multiplex = open_ssh_multiplex_handle(start_config.clone()).unwrap();
            let manager = SessionManager::new();
            let session = manager
                .create_ssh_session_with_multiplex(start_config, multiplex.clone())
                .unwrap();
            (manager, session, multiplex)
        })
        .await
        .unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let events = manager.drain_events(64).unwrap().events;
                if events.iter().any(|event| {
                    matches!(
                        event,
                        SessionEvent::SshRuntimeModeConfirmed {
                            mode: SshRuntimeMode::Standard,
                            ..
                        }
                    )
                }) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        for command in [b"reject".as_slice(), b"wait", b"exit_first"] {
            let result = exec_ssh_command_with_multiplex(
                config.clone(),
                multiplex.clone(),
                command.to_vec(),
                Duration::from_millis(300),
            )
            .await;
            if command == b"reject" {
                assert!(result.unwrap_err().is::<ExecRequestDenied>());
            } else if command == b"wait" {
                assert!(result.is_err());
            } else {
                assert!(result.is_ok());
            }
            assert_eq!(
                config.attempt.shell_availability(),
                ShellAvailability::Available
            );
            assert_eq!(multiplex.shell_availability(), ShellAvailability::Available);
            let (tx, mut rx) = mpsc::channel(64);
            stream_ssh_command(
                config.clone(),
                Some(multiplex.clone()),
                command.to_vec(),
                Duration::from_millis(300),
                CancellationToken::new(),
                tx,
            )
            .await;
            let mut failed = false;
            while let Some(event) = rx.recv().await {
                failed |= matches!(event, SshExecEvent::Failed { .. } | SshExecEvent::TimedOut);
            }
            assert_eq!(failed, command != b"exit_first");
            assert_eq!(
                config.attempt.shell_availability(),
                ShellAvailability::Available
            );
            assert_eq!(multiplex.shell_availability(), ShellAvailability::Available);
        }
        exec_ssh_command_with_multiplex(
            config.clone(),
            multiplex.clone(),
            b"reject_next_shell".to_vec(),
            Duration::from_secs(3),
        )
        .await
        .unwrap();
        let mut other_config = config.clone();
        other_config.bind_attempt(Default::default());
        other_config.deferred_pty = false;
        other_config.runtime_mode = SshRuntimeMode::Terminal;
        let other_multiplex = multiplex.clone();
        let second = tokio::task::spawn_blocking(move || {
            SessionManager::new().create_ssh_session_with_multiplex(other_config, other_multiplex)
        })
        .await
        .unwrap();
        assert!(second.is_err());
        // The shared connection has now seen a rejected shell on another channel.
        // The already established terminal must still accept input.
        manager
            .write_raw(&session.id, b"still-interactive")
            .unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            let mut output = Vec::new();
            loop {
                for event in manager.drain_events(64).unwrap().events {
                    match event {
                        SessionEvent::Output { data, .. } => output.extend(data),
                        SessionEvent::SshRuntimeModeConfirmed { .. } => {
                            panic!("mode confirmed twice")
                        }
                        _ => {}
                    }
                }
                if output
                    .windows(17)
                    .any(|bytes| bytes == b"still-interactive")
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        tokio::task::spawn_blocking(move || {
            manager.close(&session.id).unwrap();
            multiplex.disconnect().unwrap();
        })
        .await
        .unwrap();
        server.abort();
    }
}
