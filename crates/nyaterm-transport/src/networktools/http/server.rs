//! Listener and accepted connections for one HTTP service generation.

use std::io::Read as _;
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use nyaterm_core::models::networktools::HttpSettings;

use super::path;
use super::session::{self, SessionContext};
use crate::networktools::event::NetworkToolEvent;
use crate::networktools::registry::{NetworkToolError, NetworkToolKind};

/// How long an idle accept loop sleeps before rechecking the stop flag.
const ACCEPT_POLL: Duration = Duration::from_millis(20);
/// A rejected client is told why before the socket closes.
const REJECT_TIMEOUT: Duration = Duration::from_secs(2);

pub struct HttpServer {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    local_addr: SocketAddr,
    generation: u64,
    events: SyncSender<NetworkToolEvent>,
    stopped_announced: bool,
}

impl HttpServer {
    pub(crate) fn start(
        config: HttpSettings,
        events: SyncSender<NetworkToolEvent>,
        generation: u64,
    ) -> Result<Self, NetworkToolError> {
        // Port 0 is deliberately accepted here so callers and tests can ask the
        // OS for an ephemeral port; the settings form rejects 0 before saving.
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
            kind: NetworkToolKind::Http,
            generation,
            root,
            config,
            events: events.clone(),
            stop: Arc::clone(&stop),
        };
        let thread = thread::Builder::new()
            .name("nyaterm-networktools-http".to_string())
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
                kind: NetworkToolKind::Http,
                generation: self.generation,
            });
        }
    }
}

impl Drop for HttpServer {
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
        // Accepted sockets can inherit the listener's nonblocking mode on
        // macOS. Both sessions and the 503 drain rely on socket timeouts.
        if stream.set_nonblocking(false).is_err() {
            continue;
        }
        // The cap counts open connections, so a slow client holds a slot just
        // like one that is streaming a body.
        if sessions.len() >= usize::from(context.config.max_connections) {
            reject_over_capacity(stream);
            continue;
        }
        let session_context = SessionContext {
            kind: context.kind,
            generation: context.generation,
            root: context.root.clone(),
            config: context.config.clone(),
            events: context.events.clone(),
            stop: Arc::clone(&context.stop),
        };
        let session_stream = match stream.try_clone() {
            Ok(clone) => clone,
            Err(_) => {
                reject_over_capacity(stream);
                continue;
            }
        };
        match thread::Builder::new()
            .name("nyaterm-networktools-http-session".to_string())
            .spawn(move || session::run(session_stream, peer, session_context))
        {
            Ok(handle) => sessions.push(handle),
            Err(_) => reject_over_capacity(stream),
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

/// Tell a client the connection cap is full. The write is bounded so a client
/// that never reads cannot hold the accept loop.
fn reject_over_capacity(mut stream: TcpStream) {
    use std::io::Write as _;
    let _ = stream.set_write_timeout(Some(REJECT_TIMEOUT));
    let response = "HTTP/1.1 503 Service Unavailable\r\n\
         Retry-After: 1\r\n\
         Content-Length: 0\r\n\
         Connection: close\r\n\r\n";
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
    // The request may still be in flight when we send the 503. Closing with
    // unread bytes can reset the connection. Bound the entire drain so a
    // client sending continuously cannot hold the accept loop.
    let _ = stream.shutdown(Shutdown::Write);
    let deadline = Instant::now() + Duration::from_millis(500);
    let mut sink = [0u8; 512];
    while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
        if stream.set_read_timeout(Some(remaining)).is_err()
            || !matches!(stream.read(&mut sink), Ok(read) if read > 0)
        {
            break;
        }
    }
}
