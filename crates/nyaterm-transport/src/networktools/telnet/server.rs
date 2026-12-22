//! One Telnet listener generation: binding, accept loop and deterministic stop.
//!
//! Binding happens on the calling thread, so a busy port, a privileged port or
//! an unusable working directory surface as a start error instead of a silent
//! background failure. A dedicated thread owns the tokio runtime; the runtime is
//! shut down only after every connection was aborted and that thread joined, so
//! `Stopped` really means "no more sessions".

use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::SyncSender;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

use nyaterm_core::models::networktools::TelnetSettings;

use super::context::TelnetContext;
use super::session;
use crate::networktools::event::NetworkToolEvent;
use crate::networktools::registry::{NetworkToolError, NetworkToolKind};

/// How long the runtime may take to cancel connection tasks on stop.
const RUNTIME_SHUTDOWN: Duration = Duration::from_secs(2);

pub struct TelnetServer {
    shutdown: CancellationToken,
    thread: Option<JoinHandle<()>>,
    local_addr: SocketAddr,
    generation: u64,
    events: SyncSender<NetworkToolEvent>,
    stopped_announced: bool,
}

impl TelnetServer {
    pub(crate) fn start(
        settings: TelnetSettings,
        events: SyncSender<NetworkToolEvent>,
        generation: u64,
    ) -> Result<Self, NetworkToolError> {
        let ip = settings
            .parsed_bind_address()
            .map_err(|error| NetworkToolError::InvalidSettings(error.to_string()))?;
        if !settings.login_available() {
            return Err(NetworkToolError::InvalidSettings(
                "set a Telnet password account or allow anonymous access on loopback before starting"
                    .to_string(),
            ));
        }
        let shell_dir = resolve_shell_dir(&settings)?;

        let listener = TcpListener::bind(SocketAddr::new(ip, settings.port))
            .map_err(|error| NetworkToolError::Bind(error.to_string()))?;
        listener
            .set_nonblocking(true)
            .map_err(NetworkToolError::Io)?;
        let local_addr = listener.local_addr().map_err(NetworkToolError::Io)?;

        let shutdown = CancellationToken::new();
        let context = Arc::new(TelnetContext {
            settings,
            shell_dir,
            events: events.clone(),
            generation,
            shutdown: shutdown.clone(),
        });

        let thread = thread::Builder::new()
            .name("nyaterm-networktools-telnet".to_string())
            .spawn(move || run(listener, context))
            .map_err(NetworkToolError::Io)?;

        Ok(Self {
            shutdown,
            thread: Some(thread),
            local_addr,
            generation,
            events,
            stopped_announced: false,
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub(crate) fn is_running(&self) -> bool {
        !self.shutdown.is_cancelled()
            && self
                .thread
                .as_ref()
                .is_some_and(|thread| !thread.is_finished())
    }

    pub fn stop(&mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        self.shutdown.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        if !self.stopped_announced {
            self.stopped_announced = true;
            let _ = self.events.try_send(NetworkToolEvent::Stopped {
                kind: NetworkToolKind::Telnet,
                generation: self.generation,
            });
        }
    }
}

impl Drop for TelnetServer {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

/// A blank working directory means the user's home directory. A configured one
/// must resolve, so a typo cannot silently run shells somewhere unexpected.
fn resolve_shell_dir(settings: &TelnetSettings) -> Result<PathBuf, NetworkToolError> {
    let configured = settings.working_dir.trim();
    if configured.is_empty() {
        return Ok(dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")));
    }
    let path = PathBuf::from(configured);
    if !path.is_dir() {
        return Err(NetworkToolError::RootUnavailable(format!(
            "{} is not a directory",
            path.display()
        )));
    }
    Ok(std::fs::canonicalize(path).unwrap_or_else(|_| PathBuf::from(configured)))
}

fn run(listener: TcpListener, context: Arc<TelnetContext>) {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_io()
        .enable_time()
        .thread_name("nyaterm-networktools-telnet-worker")
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            context.send_failed(format!("cannot start the Telnet runtime: {error}"));
            return;
        }
    };
    runtime.block_on(supervise(listener, Arc::clone(&context)));
    runtime.shutdown_timeout(RUNTIME_SHUTDOWN);
}

async fn supervise(listener: TcpListener, context: Arc<TelnetContext>) {
    let Ok(addr) = listener.local_addr() else {
        return;
    };
    context.send(NetworkToolEvent::Started {
        kind: NetworkToolKind::Telnet,
        generation: context.generation,
        addr,
    });
    let listener = match tokio::net::TcpListener::from_std(listener) {
        Ok(listener) => listener,
        Err(error) => {
            context.send_failed(format!("cannot use the Telnet listener: {error}"));
            return;
        }
    };
    let mut sessions = tokio::task::JoinSet::new();
    let limit = Arc::new(tokio::sync::Semaphore::new(usize::from(
        context.settings.max_connections,
    )));
    let mut failure = None;
    loop {
        tokio::select! {
            biased;
            _ = context.shutdown.cancelled() => break,
            _ = sessions.join_next(), if !sessions.is_empty() => continue,
            accepted = listener.accept() => match accepted {
                Ok((stream, peer)) => {
                    // The cap counts live connections, including ones still on
                    // the login prompt, so a half-open client holds a slot.
                    let Ok(permit) = Arc::clone(&limit).try_acquire_owned() else {
                        drop(stream);
                        continue;
                    };
                    let context = Arc::clone(&context);
                    sessions.spawn(async move {
                        let _permit = permit;
                        session::serve(context, stream, peer).await;
                    });
                }
                Err(error) => {
                    failure = Some(error.to_string());
                    break;
                }
            }
        }
    }
    context.shutdown.cancel();
    sessions.shutdown().await;
    if let Some(message) = failure {
        context.send_failed(format!("the Telnet listener stopped: {message}"));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use nyaterm_core::models::networktools::TelnetSettings;

    use super::TelnetServer;
    use crate::networktools::event::NetworkToolEvent;
    use crate::networktools::registry::NetworkToolError;

    fn free_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0")
            .expect("bind probe")
            .local_addr()
            .expect("probe address")
            .port()
    }

    #[test]
    fn the_listener_starts_and_stops_cleanly() {
        let mut settings = TelnetSettings {
            bind_address: "127.0.0.1".into(),
            port: free_port(),
            username: "nyaterm".into(),
            ..TelnetSettings::default()
        };
        settings.set_password("secret");
        let (events, received) = std::sync::mpsc::sync_channel(16);
        let mut server = TelnetServer::start(settings, events, 11).expect("start the listener");
        assert!(server.is_running());
        assert_ne!(server.local_addr().port(), 0);
        assert!(matches!(
            received.recv_timeout(Duration::from_secs(5)),
            Ok(NetworkToolEvent::Started { generation: 11, addr, .. }) if addr == server.local_addr()
        ));

        server.stop();
        assert!(!server.is_running());
        assert!(matches!(
            received.recv_timeout(Duration::from_secs(5)),
            Ok(NetworkToolEvent::Stopped { generation: 11, .. })
        ));
    }

    #[test]
    fn a_busy_port_is_reported_as_a_bind_error() {
        let occupied = std::net::TcpListener::bind("127.0.0.1:0").expect("occupy a port");
        let port = occupied.local_addr().expect("address").port();
        let settings = TelnetSettings {
            bind_address: "127.0.0.1".into(),
            port,
            allow_anonymous: true,
            ..TelnetSettings::default()
        };
        let (events, _received) = std::sync::mpsc::sync_channel(4);
        let error = TelnetServer::start(settings, events, 1)
            .err()
            .expect("a busy port must fail");
        assert!(matches!(error, NetworkToolError::Bind(_)));
    }

    #[test]
    fn starting_without_a_login_method_is_refused() {
        let settings = TelnetSettings {
            bind_address: "127.0.0.1".into(),
            port: free_port(),
            ..TelnetSettings::default()
        };
        let (events, _received) = std::sync::mpsc::sync_channel(4);
        let error = TelnetServer::start(settings, events, 1)
            .err()
            .expect("no login must fail");
        assert!(matches!(error, NetworkToolError::InvalidSettings(_)));
    }

    #[cfg(unix)]
    #[test]
    fn active_shell_is_reaped_on_stop() {
        use std::io::Read;
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let script = root.path().join("shell");
        std::fs::write(
            &script,
            "#!/bin/sh
echo $$ > child.pid
echo ready
read wait_for_stop
",
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
        let settings = TelnetSettings {
            port: 0,
            allow_anonymous: true,
            working_dir: root.path().display().to_string(),
            shell_program: script.display().to_string(),
            ..Default::default()
        };
        let (tx, _rx) = std::sync::mpsc::sync_channel(8);
        let mut server = TelnetServer::start(settings, tx, 5).unwrap();
        let mut socket = std::net::TcpStream::connect(server.local_addr()).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut data = Vec::new();
        while !data.ends_with(b"ready") {
            let mut byte = [0];
            socket.read_exact(&mut byte).unwrap();
            data.push(byte[0]);
            assert!(data.len() < 4096);
        }
        let pid = std::fs::read_to_string(root.path().join("child.pid"))
            .unwrap()
            .trim()
            .parse::<i32>()
            .unwrap();
        server.stop();
        // Signal zero only queries whether the fixture process is still present.
        assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
        assert_eq!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(libc::ESRCH)
        );
    }
}
