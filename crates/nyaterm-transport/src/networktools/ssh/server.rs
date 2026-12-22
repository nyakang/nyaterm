//! One SSH listener generation: binding, accept loop and deterministic stop.
//!
//! Binding happens on the calling thread so a busy port, an unreadable SFTP
//! directory or a broken host key surface as a start error instead of a silent
//! background failure. A dedicated thread then owns the tokio runtime; the
//! runtime is shut down only after every connection task has been aborted and
//! the thread has joined, so `Stopped` really marks "no more connections".

use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use nyaterm_core::models::networktools::SshSettings;
use russh::{MethodKind, MethodSet};

use super::context::{
    SshContext, SshEventSink, default_host_key_path, fingerprint, load_authorized_keys,
    load_or_create_host_key,
};
use crate::networktools::event::NetworkToolEvent;
use crate::networktools::ftp::path;
use crate::networktools::registry::{NetworkToolError, NetworkToolKind};
use crate::networktools::status::TransferSnapshot;

/// How long the runtime may take to cancel connection tasks on stop.
const RUNTIME_SHUTDOWN: Duration = Duration::from_secs(2);

/// How long a rejected authentication attempt is padded with before the reply.
///
/// russh defaults to one second for every rejection. That default is meant to
/// slow down online password guessing, but it is also paid by the initial
/// `none` probe every OpenSSH-style client sends, so a single connection that
/// authenticates by password would idle for a full second. `max_auth_attempts`
/// still bounds guessing, and the padding below keeps a deliberate floor
/// without turning each connection into a one-second stall.
const AUTH_REJECTION_TIME: Duration = Duration::from_millis(200);

/// Padding for the very first rejection on a connection, which is normally the
/// `none` probe rather than a real credential.
const AUTH_REJECTION_TIME_INITIAL: Duration = Duration::from_millis(20);

pub struct SshServer {
    stop: Arc<AtomicBool>,
    shutdown: tokio::sync::watch::Sender<bool>,
    thread: Option<JoinHandle<()>>,
    local_addr: SocketAddr,
    generation: u64,
    events: SyncSender<NetworkToolEvent>,
    stopped_announced: bool,
}

impl SshServer {
    pub(crate) fn start(
        settings: SshSettings,
        events: SyncSender<NetworkToolEvent>,
        transfers: Arc<Mutex<Vec<TransferSnapshot>>>,
        generation: u64,
    ) -> Result<Self, NetworkToolError> {
        let ip = settings
            .parsed_bind_address()
            .map_err(|error| NetworkToolError::InvalidSettings(error.to_string()))?;
        if !settings.login_available() {
            return Err(NetworkToolError::InvalidSettings(
                "set an SSH password account or an authorized keys file before starting"
                    .to_string(),
            ));
        }
        let root = resolve_root(&settings)?;
        let shell_dir = resolve_shell_dir(&settings, root.as_deref());
        let root = root
            .map(|path| {
                cap_std::fs::Dir::open_ambient_dir(path, cap_std::ambient_authority()).map(Arc::new)
            })
            .transpose()
            .map_err(NetworkToolError::Io)?;
        let host_key_path = if settings.host_key_path.trim().is_empty() {
            default_host_key_path()
        } else {
            PathBuf::from(settings.host_key_path.trim())
        };
        let host_key = load_or_create_host_key(&host_key_path).map_err(|error| {
            NetworkToolError::InvalidSettings(format!(
                "SSH host key at {} is unusable: {error}",
                host_key_path.display()
            ))
        })?;
        let host_key_id = fingerprint(&host_key);

        let mut methods = MethodSet::empty();
        methods.push(MethodKind::Password);
        methods.push(MethodKind::PublicKey);
        let config = russh::server::Config {
            keys: vec![host_key],
            methods,
            max_auth_attempts: usize::from(settings.max_auth_attempts),
            inactivity_timeout: Some(Duration::from_secs(u64::from(settings.idle_timeout_secs))),
            keepalive_interval: (settings.keepalive_interval_secs > 0)
                .then(|| Duration::from_secs(u64::from(settings.keepalive_interval_secs))),
            nodelay: true,
            auth_rejection_time: AUTH_REJECTION_TIME,
            auth_rejection_time_initial: Some(AUTH_REJECTION_TIME_INITIAL),
            ..Default::default()
        };

        let listener = TcpListener::bind(SocketAddr::new(ip, settings.port))
            .map_err(|error| NetworkToolError::Bind(error.to_string()))?;
        listener
            .set_nonblocking(true)
            .map_err(NetworkToolError::Io)?;
        let local_addr = listener.local_addr().map_err(NetworkToolError::Io)?;

        let sink = SshEventSink::new(events.clone()).map_err(NetworkToolError::Io)?;
        let (shutdown, _) = tokio::sync::watch::channel(false);
        let context = Arc::new(SshContext {
            config: Arc::new(config),
            authorized_keys: Arc::new(load_authorized_keys(&settings.authorized_keys_path)),
            settings,
            root,
            shell_dir,
            events: sink.clone(),
            transfers,
            generation,
            shutdown: shutdown.clone(),
        });

        // Publish the fingerprint before the listener advertises itself, so the
        // panel can show what clients will be asked to trust.
        sink.send(NetworkToolEvent::HostKey {
            kind: NetworkToolKind::Ssh,
            generation,
            fingerprint: host_key_id,
        });

        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread = thread::Builder::new()
            .name("nyaterm-networktools-ssh".to_string())
            .spawn(move || run(listener, context, thread_stop))
            .map_err(NetworkToolError::Io)?;

        Ok(Self {
            stop,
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
        !self.stop.load(Ordering::Relaxed)
            && self
                .thread
                .as_ref()
                .is_some_and(|thread| !thread.is_finished())
    }

    pub fn stop(&mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.shutdown.send(true);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        if !self.stopped_announced {
            self.stopped_announced = true;
            let _ = self.events.send(NetworkToolEvent::Stopped {
                kind: NetworkToolKind::Ssh,
                generation: self.generation,
            });
        }
    }
}

impl Drop for SshServer {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

fn resolve_root(settings: &SshSettings) -> Result<Option<PathBuf>, NetworkToolError> {
    let configured = settings.root_dir.trim();
    if configured.is_empty() {
        if settings.allow_sftp {
            return Err(NetworkToolError::RootUnavailable(
                "the SFTP subsystem needs a shared directory".to_string(),
            ));
        }
        return Ok(None);
    }
    let root = path::canonical_root(&PathBuf::from(configured))
        .map_err(|error| NetworkToolError::RootUnavailable(error.to_string()))?;
    Ok(Some(root))
}

fn resolve_shell_dir(settings: &SshSettings, root: Option<&std::path::Path>) -> PathBuf {
    if let Some(root) = root {
        return root.to_path_buf();
    }
    if !settings.root_dir.trim().is_empty()
        && let Ok(canonical) = std::fs::canonicalize(settings.root_dir.trim())
    {
        return canonical;
    }
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

fn run(listener: TcpListener, context: Arc<SshContext>, stop: Arc<AtomicBool>) {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_io()
        .enable_time()
        .thread_name("nyaterm-networktools-ssh-worker")
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            let _ = context.send_failed(format!("cannot start the SSH runtime: {error}"));
            stop.store(true, Ordering::Relaxed);
            return;
        }
    };
    runtime.block_on(supervise(listener, Arc::clone(&context)));
    runtime.shutdown_timeout(RUNTIME_SHUTDOWN);
}

async fn supervise(listener: TcpListener, context: Arc<SshContext>) {
    let Ok(addr) = listener.local_addr() else {
        return;
    };
    context.send(NetworkToolEvent::Started {
        kind: NetworkToolKind::Ssh,
        generation: context.generation,
        addr,
    });
    let listener = match tokio::net::TcpListener::from_std(listener) {
        Ok(listener) => listener,
        Err(error) => {
            context.send_failed(format!("cannot use the SSH listener: {error}"));
            return;
        }
    };
    let mut shutdown = context.shutdown.subscribe();
    let mut sessions = tokio::task::JoinSet::new();
    let limit = Arc::new(tokio::sync::Semaphore::new(usize::from(
        context.settings.max_connections,
    )));
    let mut failure = None;
    loop {
        tokio::select! {
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    break;
                }
            }
            accepted = listener.accept() => match accepted {
                Ok((stream, peer)) => {
                    // The cap counts live connections, including ones that have
                    // not authenticated yet, so a half-open client holds a slot.
                    let Ok(permit) = Arc::clone(&limit).try_acquire_owned() else {
                        drop(stream);
                        continue;
                    };
                    let context = Arc::clone(&context);
                    sessions.spawn(async move {
                        let _permit = permit;
                        let scope = Arc::new(ConnectionScope::new());
                        let result = serve_connection(stream, peer, Arc::clone(&context), Arc::clone(&scope)).await;
                        scope.close();
                        let _ = result;
                    });
                }
                Err(error) => {
                    failure = Some(error.to_string());
                    break;
                }
            }
        }
    }
    // Abort every connection task; each one closes its socket on drop, which is
    // also what unblocks a PTY that is still running.
    sessions.shutdown().await;
    if let Some(message) = failure {
        context.send_failed(format!("the SSH listener stopped: {message}"));
    }
}

/// Signals every task of one accepted connection that the connection ended.
pub(super) struct ConnectionScope {
    closed: tokio::sync::watch::Sender<bool>,
}

impl ConnectionScope {
    pub(super) fn new() -> Self {
        let (closed, _) = tokio::sync::watch::channel(false);
        Self { closed }
    }

    pub(super) fn close(&self) {
        let _ = self.closed.send(true);
    }

    pub(super) fn subscribe(&self) -> tokio::sync::watch::Receiver<bool> {
        self.closed.subscribe()
    }
}

async fn serve_connection(
    stream: tokio::net::TcpStream,
    peer: SocketAddr,
    context: Arc<SshContext>,
    scope: Arc<ConnectionScope>,
) -> Result<(), String> {
    let handler =
        super::handler::SshSession::new(Arc::clone(&context), peer.to_string(), Arc::clone(&scope));
    let session = russh::server::run_stream(Arc::clone(&context.config), stream, handler)
        .await
        .map_err(|error| error.to_string())?;
    let handle = session.handle();
    let mut shutdown = context.shutdown.subscribe();
    tokio::select! {
        result = session => result.map_err(|error| error.to_string())?,
        _ = shutdown.changed() => {
            let _ = handle
                .disconnect(russh::Disconnect::ByApplication, String::new(), "en".to_string())
                .await;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::RecvTimeoutError;
    use std::time::Duration;

    use nyaterm_core::models::networktools::SshSettings;

    use super::SshServer;
    use crate::networktools::event::NetworkToolEvent;

    fn free_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0")
            .expect("bind probe")
            .local_addr()
            .expect("probe address")
            .port()
    }

    #[test]
    fn the_listener_announces_a_host_key_starts_and_stops_cleanly() {
        let dir = tempfile::tempdir().expect("temp dir");
        let host_key = dir.path().join("ssh_host_ed25519");
        let mut settings = SshSettings {
            bind_address: "127.0.0.1".into(),
            port: free_port(),
            root_dir: dir.path().display().to_string(),
            username: "nyaterm".into(),
            host_key_path: host_key.display().to_string(),
            ..SshSettings::default()
        };
        settings.set_password("secret");
        let (events, received) = std::sync::mpsc::sync_channel(16);
        let mut server = SshServer::start(
            settings,
            events,
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
            7,
        )
        .expect("start the SSH listener");
        assert!(server.is_running());
        assert_ne!(server.local_addr().port(), 0);

        let mut host_key_announced = false;
        let mut started = false;
        while !started {
            match received.recv_timeout(Duration::from_secs(5)) {
                Ok(NetworkToolEvent::HostKey {
                    generation,
                    fingerprint,
                    ..
                }) => {
                    assert_eq!(generation, 7);
                    assert!(fingerprint.starts_with("SHA256:"));
                    host_key_announced = true;
                }
                Ok(NetworkToolEvent::Started { addr, .. }) => {
                    assert_eq!(addr, server.local_addr());
                    started = true;
                }
                Ok(other) => panic!("unexpected event before start: {other:?}"),
                Err(RecvTimeoutError::Timeout) => panic!("the listener never announced itself"),
                Err(RecvTimeoutError::Disconnected) => panic!("the event channel closed"),
            }
        }
        assert!(host_key_announced, "the fingerprint must precede Started");
        assert!(host_key.exists(), "a host key is generated on first start");

        server.stop();
        assert!(!server.is_running());
        assert!(matches!(
            received.recv_timeout(Duration::from_secs(5)),
            Ok(NetworkToolEvent::Stopped { generation: 7, .. })
        ));
    }

    #[test]
    fn starting_without_a_login_method_is_refused() {
        let dir = tempfile::tempdir().expect("temp dir");
        let settings = SshSettings {
            bind_address: "127.0.0.1".into(),
            port: free_port(),
            root_dir: dir.path().display().to_string(),
            host_key_path: dir.path().join("host_key").display().to_string(),
            ..SshSettings::default()
        };
        let (events, _received) = std::sync::mpsc::sync_channel(4);
        let error = SshServer::start(
            settings,
            events,
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
            1,
        )
        .err()
        .expect("no login must fail");
        assert!(matches!(
            error,
            crate::networktools::registry::NetworkToolError::InvalidSettings(_)
        ));
    }
}
