//! Listener and accepted control connections for one FTP service generation.

use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use nyaterm_core::models::networktools::FtpSettings;

use super::path;
use super::session::{self, SessionContext};
use crate::networktools::event::NetworkToolEvent;
use crate::networktools::registry::{NetworkToolError, NetworkToolKind};
use crate::networktools::status::TransferSnapshot;

/// How long an idle accept loop sleeps before rechecking the stop flag.
const ACCEPT_POLL: Duration = Duration::from_millis(20);
/// A rejected client is told why before the socket closes.
const REJECT_TIMEOUT: Duration = Duration::from_secs(2);

static NEXT_TRANSFER_ID: AtomicU64 = AtomicU64::new(1);

/// One transfer identity shared by every session of this service.
pub(super) fn next_transfer_id() -> u64 {
    NEXT_TRANSFER_ID.fetch_add(1, Ordering::Relaxed)
}

pub struct FtpServer {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    local_addr: SocketAddr,
    generation: u64,
    events: SyncSender<NetworkToolEvent>,
    stopped_announced: bool,
}

impl FtpServer {
    pub(crate) fn start(
        config: FtpSettings,
        events: SyncSender<NetworkToolEvent>,
        transfers: Arc<Mutex<Vec<TransferSnapshot>>>,
        generation: u64,
    ) -> Result<Self, NetworkToolError> {
        let ip = config
            .parsed_bind_address()
            .map_err(|error| NetworkToolError::InvalidSettings(error.to_string()))?;
        if config.root_dir.trim().is_empty() {
            return Err(NetworkToolError::RootUnavailable(
                "root directory is not configured".to_string(),
            ));
        }
        let root = path::canonical_root(&PathBuf::from(&config.root_dir))
            .map_err(|error| NetworkToolError::RootUnavailable(error.to_string()))?;
        let listener = TcpListener::bind(SocketAddr::new(ip, config.port))
            .map_err(|error| NetworkToolError::Bind(error.to_string()))?;
        listener
            .set_nonblocking(true)
            .map_err(NetworkToolError::Io)?;
        let local_addr = listener.local_addr().map_err(NetworkToolError::Io)?;
        let stop = Arc::new(AtomicBool::new(false));
        let context = SessionContext {
            kind: NetworkToolKind::Ftp,
            generation,
            root,
            config,
            events: events.clone(),
            transfers,
            stop: Arc::clone(&stop),
        };
        let thread = thread::Builder::new()
            .name("nyaterm-networktools".to_string())
            .spawn(move || run_loop(listener, context))
            .map_err(NetworkToolError::Io)?;
        Ok(Self {
            stop,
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
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        if !self.stopped_announced {
            self.stopped_announced = true;
            let _ = self.events.send(NetworkToolEvent::Stopped {
                kind: NetworkToolKind::Ftp,
                generation: self.generation,
            });
        }
    }
}

impl Drop for FtpServer {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

fn run_loop(listener: TcpListener, context: SessionContext) {
    let Ok(addr) = listener.local_addr() else {
        return;
    };
    if context
        .events
        .send(NetworkToolEvent::Started {
            kind: context.kind,
            generation: context.generation,
            addr,
        })
        .is_err()
    {
        return;
    }
    let mut sessions: Vec<JoinHandle<()>> = Vec::new();
    let mut failure = None;
    while !context.stop.load(Ordering::Relaxed) {
        // Reap finished sessions even while the listener is idle. Keeping all
        // handles makes Stopped a barrier after every connection has closed.
        let mut index = 0;
        while index < sessions.len() {
            if sessions[index].is_finished() {
                let _ = sessions.swap_remove(index).join();
            } else {
                index += 1;
            }
        }
        let (stream, peer) = match listener.accept() {
            Ok(accepted) => accepted,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(ACCEPT_POLL);
                continue;
            }
            Err(error) => {
                failure = Some(error.to_string());
                break;
            }
        };
        if context.stop.load(Ordering::Relaxed) {
            break;
        }
        // The cap counts live control connections, so an idle client holds a
        // slot exactly like a transferring one.
        if sessions.len() >= usize::from(context.config.max_connections) {
            reject(stream);
            continue;
        }
        let session_context = SessionContext {
            kind: context.kind,
            generation: context.generation,
            root: context.root.clone(),
            config: context.config.clone(),
            events: context.events.clone(),
            transfers: Arc::clone(&context.transfers),
            stop: Arc::clone(&context.stop),
        };
        let session_stream = match stream.try_clone() {
            Ok(clone) => clone,
            Err(_) => {
                reject(stream);
                continue;
            }
        };
        match thread::Builder::new()
            .name("nyaterm-networktools-ftp".to_string())
            .spawn(move || session::run(session_stream, peer, session_context))
        {
            Ok(handle) => sessions.push(handle),
            Err(_) => reject(stream),
        }
    }
    context.stop.store(true, Ordering::Relaxed);
    for session in sessions {
        let _ = session.join();
    }
    if let Some(message) = failure {
        let _ = context.events.send(NetworkToolEvent::Failed {
            kind: context.kind,
            generation: context.generation,
            message,
        });
    }
}

/// Tell a client it cannot be served. The write is bounded so a client that
/// never reads cannot hold the accept loop.
fn reject(mut stream: TcpStream) {
    use std::io::Write as _;
    let _ = stream.set_write_timeout(Some(REJECT_TIMEOUT));
    let _ = stream.write_all(b"421 Too many connections. Try again later.\r\n");
    let _ = stream.flush();
}
