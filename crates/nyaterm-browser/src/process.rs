//! Supervision of the browser helper process.
//!
//! One helper owns one webview. It is a separate process because a webview
//! engine insists on owning a message loop (GTK absolutely, WebView2 and
//! WKWebView in practice) and because a page that crashes the renderer must not
//! take the terminal down with it. The cost of that isolation is this module:
//! framing and process-tree teardown. Admission and asynchronous lifetime
//! ownership live in the supervisor.
//!
//! The supervisor never blocks the UI thread. Commands go through a writer
//! thread that owns the child's stdin, events come back through a queue that
//! wakes the application, and the worker gives shutdown a bounded grace period
//! before it kills the process tree.

use std::collections::VecDeque;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::commands::{CommandBatch, CommandMailbox};
use crate::protocol::{BrowserCommand, BrowserEvent, FrameError, read_frame, write_frame};

/// How long the helper gets to exit on its own before it is killed.
const GRACEFUL_CLOSE_TIMEOUT: Duration = Duration::from_millis(750);

/// Events kept for the application. A wedged consumer must not turn into
/// unbounded memory growth; old viewport-level events are the least useful.
const EVENT_QUEUE_LIMIT: usize = 256;

/// Failure modes of starting or talking to a helper.
#[derive(Debug, thiserror::Error)]
pub enum HelperError {
    #[error("cannot start the browser helper: {0}")]
    Spawn(#[from] std::io::Error),
    #[error("the browser helper is no longer running")]
    Closed,
    #[error(transparent)]
    Frame(#[from] FrameError),
    #[error("All browser runtime slots are occupied")]
    Budget,
}

/// Everything the helper needs that is not a per-frame command.
#[derive(Debug, Clone)]
pub struct SpawnOptions {
    /// Parent window handle in decimal. `0` makes the helper open its own
    /// top-level window, which is what the smoke test uses.
    pub parent: u64,
    /// Unique, writable profile directory owned by the tab instance.
    pub user_data_dir: PathBuf,
    /// Environment-level proxy, for connections bound to an SSH tunnel.
    pub proxy: Option<String>,
    /// Accept a server certificate the platform trust store rejects.
    ///
    /// Appliance consoles serve self-signed certificates that WebView2 refuses
    /// by default, so the opt-in has to reach the helper before the first page
    /// load: it is a policy of this helper's webview, not of a navigation.
    pub allow_invalid_certificates: bool,
    /// Debug label used in log lines and in the helper's window title.
    pub label: String,
}

/// Extracts the host and port of the tab's loopback relay from the proxy
/// address the engine is handed.
///
/// The engine only ever sees the relay's own `http://127.0.0.1:<port>` — the
/// upstream proxy, its credentials and the jump host all stay inside the relay
/// — so anything else here is a wiring bug that must fail loudly instead of
/// sending the page straight to the network or leaking a secret.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn parse_relay_endpoint(proxy: &str) -> Result<(String, u16), String> {
    let (scheme, rest) = proxy
        .split_once("://")
        .ok_or_else(|| format!("proxy address '{proxy}' has no scheme"))?;
    if !matches!(scheme, "http" | "https") {
        return Err(format!("proxy address '{proxy}' is not an HTTP relay"));
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    if authority.contains('@') {
        // The relay address carries no credentials; upstream authentication is
        // answered by the relay itself, never through the engine.
        return Err("proxy address must not carry credentials".into());
    }
    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        let (ipv6, tail) = rest
            .split_once(']')
            .ok_or_else(|| "unterminated IPv6 literal".to_string())?;
        let port = tail
            .strip_prefix(':')
            .ok_or_else(|| "proxy address has no port".to_string())?;
        (ipv6.to_string(), port)
    } else {
        let (host, port) = authority
            .rsplit_once(':')
            .ok_or_else(|| "proxy address has no port".to_string())?;
        (host.to_string(), port)
    };
    let port: u16 = port
        .parse()
        .map_err(|_| format!("proxy port '{port}' is not a port number"))?;
    if port == 0 {
        return Err("proxy port is zero".into());
    }
    if !matches!(host.as_str(), "127.0.0.1" | "localhost" | "::1") {
        return Err(format!("proxy host '{host}' is not the loopback relay"));
    }
    Ok((host, port))
}

/// Shared mailbox between the helper's reader thread and the application.
#[derive(Default)]
pub(crate) struct EventQueue {
    inner: Mutex<QueueInner>,
}

#[derive(Default)]
struct QueueInner {
    events: VecDeque<BrowserEvent>,
    waker: Option<Arc<dyn Fn() + Send + Sync>>,
    last_event: Option<Instant>,
    dropped: u64,
    closed: bool,
    ready: bool,
}

impl EventQueue {
    pub(crate) fn push(&self, event: BrowserEvent) {
        let waker = {
            let mut inner = match self.inner.lock() {
                Ok(inner) => inner,
                Err(poisoned) => poisoned.into_inner(),
            };
            if inner.closed {
                return;
            }
            inner.last_event = Some(Instant::now());
            if let BrowserEvent::Ready { protocol, .. } = &event {
                if *protocol != crate::protocol::PROTOCOL_VERSION {
                    inner.events.push_back(BrowserEvent::Fatal {
                        code: "protocol".into(),
                        message: "Browser component protocol mismatch".into(),
                    });
                    inner.closed = true;
                } else {
                    inner.ready = true;
                }
            }
            // Keep navigation/lifecycle ordering. A saturated critical queue is
            // a terminal IPC failure, never silent loss of a completion or fatal.
            if inner.events.len() >= EVENT_QUEUE_LIMIT {
                if let Some(index) = inner.events.iter().position(|event| {
                    matches!(
                        event,
                        BrowserEvent::Heartbeat
                            | BrowserEvent::Pong { .. }
                            | BrowserEvent::BoundsApplied { .. }
                    )
                }) {
                    inner.events.remove(index);
                    inner.dropped += 1;
                } else {
                    inner.events.clear();
                    inner.events.push_back(BrowserEvent::Fatal {
                        code: "event_overflow".into(),
                        message: "Browser event queue overflow".into(),
                    });
                    inner.closed = true;
                }
            }
            if !inner.closed {
                inner.events.push_back(event);
            }
            inner.waker.clone()
        };
        // Waking outside the lock keeps a re-entrant application callback from
        // deadlocking against the reader thread.
        if let Some(waker) = waker {
            waker();
        }
    }

    pub(crate) fn ready(&self) -> bool {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).ready
    }

    pub(crate) fn close(&self) {
        let waker = {
            let mut inner = match self.inner.lock() {
                Ok(inner) => inner,
                Err(poisoned) => poisoned.into_inner(),
            };
            inner.closed = true;
            inner.waker.clone()
        };
        if let Some(waker) = waker {
            waker();
        }
    }

    pub(crate) fn drain(&self) -> Vec<BrowserEvent> {
        let mut inner = match self.inner.lock() {
            Ok(inner) => inner,
            Err(poisoned) => poisoned.into_inner(),
        };
        inner.events.drain(..).collect()
    }

    pub(crate) fn set_waker(&self, waker: Arc<dyn Fn() + Send + Sync>) {
        let pending = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.waker = Some(waker.clone());
            inner.closed || !inner.events.is_empty()
        };
        if pending {
            waker();
        }
    }

    pub(crate) fn is_closed(&self) -> bool {
        match self.inner.lock() {
            Ok(inner) => inner.closed,
            Err(poisoned) => poisoned.into_inner().closed,
        }
    }

    pub(crate) fn dropped(&self) -> u64 {
        match self.inner.lock() {
            Ok(inner) => inner.dropped,
            Err(poisoned) => poisoned.into_inner().dropped,
        }
    }

    pub(crate) fn last_event_age(&self) -> Option<Duration> {
        let inner = match self.inner.lock() {
            Ok(inner) => inner,
            Err(poisoned) => poisoned.into_inner(),
        };
        inner.last_event.map(|at| at.elapsed())
    }
}

/// One running helper process.
pub(super) struct RunningHelper {
    child: Child,
    commands: Option<Arc<CommandMailbox>>,
    queue: Arc<EventQueue>,
    threads: Vec<JoinHandle<()>>,
    shutting_down: bool,
    /// Kept alive for the lifetime of the helper so the job object's
    /// `KILL_ON_JOB_CLOSE` limit still protects the process tree.
    #[cfg(windows)]
    job: Option<std::os::windows::io::OwnedHandle>,
}

impl RunningHelper {
    /// Starts a helper and its three I/O threads.
    pub fn spawn(
        path: &Path,
        options: SpawnOptions,
        queue: Arc<EventQueue>,
    ) -> Result<Self, HelperError> {
        let mut command = Command::new(path);
        command
            .arg("--parent-hwnd")
            .arg(options.parent.to_string())
            .arg("--user-data-dir")
            .arg(&options.user_data_dir)
            .arg("--label")
            .arg(&options.label);
        if let Some(proxy) = options.proxy.as_deref() {
            command.arg("--proxy").arg(proxy);
        }
        if options.allow_invalid_certificates {
            command.arg("--allow-invalid-certificates");
        }
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        hide_console_window(&mut command);

        #[allow(unused_mut)]
        let mut child = command.spawn()?;
        #[cfg(windows)]
        let job = match adopt_process_tree(&child) {
            Some(job) => Some(job),
            None => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(HelperError::Spawn(std::io::Error::other(
                    "Cannot supervise browser process tree",
                )));
            }
        };
        // Own the child before any fallible pipe/thread setup so partial startup
        // failures also terminate and reap the entire process tree.
        let mut helper = Self {
            child,
            commands: None,
            queue: queue.clone(),
            threads: Vec::with_capacity(3),
            shutting_down: false,
            #[cfg(windows)]
            job,
        };
        let stdin = helper
            .child
            .stdin
            .take()
            .ok_or_else(|| std::io::Error::other("helper stdin is unavailable"))?;
        let stdout = helper
            .child
            .stdout
            .take()
            .ok_or_else(|| std::io::Error::other("helper stdout is unavailable"))?;
        let stderr = helper
            .child
            .stderr
            .take()
            .ok_or_else(|| std::io::Error::other("helper stderr is unavailable"))?;
        helper.threads.push(spawn_named("nyaterm-browser-stdout", {
            let queue = queue.clone();
            move || read_events(stdout, queue)
        })?);
        helper
            .threads
            .push(spawn_named("nyaterm-browser-stderr", move || {
                log_stderr(stderr)
            })?);
        let sender = Arc::new(CommandMailbox::default());
        let receiver = sender.clone();
        helper
            .threads
            .push(spawn_named("nyaterm-browser-stdin", move || {
                write_commands(stdin, receiver, queue)
            })?);
        helper.commands = Some(sender);
        Ok(helper)
    }

    /// Queues a command for the helper. Never blocks the caller.
    pub fn send(&self, command: BrowserCommand) -> Result<(), HelperError> {
        self.send_batch(command.into())
    }

    pub(crate) fn send_batch(&self, batch: CommandBatch) -> Result<(), HelperError> {
        let Some(sender) = self.commands.as_ref() else {
            return Err(HelperError::Closed);
        };
        sender.send(batch).map_err(|_| HelperError::Closed)
    }

    /// Whether the helper is still running, reaping it if it just exited.
    pub fn poll_exit(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Asks the helper to close, then makes sure it did.
    ///
    /// Idempotent, because both `Drop` and an explicit close path call it.
    pub fn shutdown(&mut self) {
        if self.shutting_down {
            return;
        }
        self.shutting_down = true;
        // Closing the mailbox ends the writer after queued commands, closing
        // stdin even if the shutdown command could not be queued.
        if let Some(sender) = self.commands.take() {
            let _ = sender.send(BrowserCommand::Shutdown.into());
            sender.close();
        }
        let deadline = Instant::now() + GRACEFUL_CLOSE_TIMEOUT;
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                // Still alive past the deadline, or the state is unknown: the
                // process tree goes down either way.
                _ => {
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    break;
                }
            }
        }
        // Killing the helper does not necessarily kill the browser processes it
        // started: WebView2's renderer and GPU processes are grandchildren, and a
        // forced kill skips the controller's own teardown. Terminating the job
        // collects them, so a closed tab leaves no `msedgewebview2.exe` behind.
        #[cfg(windows)]
        if let Some(job) = self.job.as_ref() {
            terminate_job(job);
        }
        // Pipes are broken now, so every thread reaches its end of stream.
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
        self.queue.close();
    }
}

impl Drop for RunningHelper {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn spawn_named(
    name: &str,
    body: impl FnOnce() + Send + 'static,
) -> std::io::Result<JoinHandle<()>> {
    std::thread::Builder::new()
        .name(name.to_string())
        .spawn(body)
}

fn read_events(stdout: std::process::ChildStdout, queue: Arc<EventQueue>) {
    let mut reader = BufReader::new(stdout);
    loop {
        match read_frame::<_, BrowserEvent>(&mut reader) {
            Ok(event) => {
                let fatal = event.is_fatal();
                queue.push(event);
                if fatal {
                    break;
                }
            }
            // Invalid events violate the negotiated protocol and fail closed.
            Err(FrameError::Json(error)) => {
                let _ = error;
                queue.push(BrowserEvent::Fatal {
                    code: "protocol".into(),
                    message: "Invalid browser event".into(),
                });
                break;
            }
            Err(FrameError::EndOfStream | FrameError::Io(_)) => break,
            Err(FrameError::TooLong { length }) => {
                tracing::warn!(target: "nyaterm_browser", length, "helper frame exceeds the limit");
                break;
            }
        }
    }
    queue.close();
}

fn clear_credentials(command: &mut BrowserCommand) {
    use zeroize::Zeroize;
    match command {
        BrowserCommand::SetCredentials { username, password }
        | BrowserCommand::FillLogin {
            username, password, ..
        } => {
            username.zeroize();
            password.zeroize();
        }
        _ => {}
    }
}

fn write_commands(mut stdin: ChildStdin, receiver: Arc<CommandMailbox>, queue: Arc<EventQueue>) {
    'write: while let Some(batch) = receiver.recv() {
        for mut command in batch.into_commands() {
            let result = write_frame(&mut stdin, &command);
            clear_credentials(&mut command);
            if let Err(error) = result {
                queue.push(BrowserEvent::Fatal {
                    code: "ipc_write".to_string(),
                    message: error.to_string(),
                });
                break 'write;
            }
        }
    }
    receiver.close();
    let _ = stdin.flush();
}

fn log_stderr(mut stderr: std::process::ChildStderr) {
    // Third-party runtime diagnostics can contain page URLs or user data.
    // Drain in bounded chunks without forwarding them into application logs.
    let _ = std::io::copy(&mut stderr, &mut std::io::sink());
}

#[cfg(windows)]
fn hide_console_window(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    // CREATE_NO_WINDOW: the helper is a console-subsystem binary and would flash
    // a console window over the application otherwise.
    command.creation_flags(0x0800_0000);
}

#[cfg(not(windows))]
fn hide_console_window(_command: &mut Command) {}

/// Kills every process still in the helper's job object.
#[cfg(windows)]
fn terminate_job(job: &std::os::windows::io::OwnedHandle) {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::TerminateJobObject;

    unsafe {
        let _ = TerminateJobObject(HANDLE(job.as_raw_handle() as *mut _), 0);
    }
}

/// Puts the helper in a job object that kills it when NyaTerm dies.
///
/// Closing stdin already covers a clean exit; the job covers the crash case,
/// where nothing runs to close anything. Assignment is required: a process
/// tree the application cannot supervise must not be allowed to open.
#[cfg(windows)]
fn adopt_process_tree(child: &Child) -> Option<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };

    unsafe {
        let raw = CreateJobObjectW(None, None).ok()?;
        let job = OwnedHandle::from_raw_handle(raw.0 as *mut _);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            HANDLE(job.as_raw_handle() as *mut _),
            JobObjectExtendedLimitInformation,
            &limits as *const _ as *const _,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
        .is_err()
        {
            return None;
        }
        if AssignProcessToJobObject(
            HANDLE(job.as_raw_handle() as *mut _),
            HANDLE(child.as_raw_handle() as *mut _),
        )
        .is_err()
        {
            return None;
        }
        Some(job)
    }
}

#[cfg(test)]
mod tests {
    use super::{EventQueue, clear_credentials};
    use crate::protocol::{BrowserCommand, BrowserEvent};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn writer_clears_both_fields_after_a_fill_attempt() {
        let mut command = BrowserCommand::FillLogin {
            token: 1,
            username: "user".into(),
            password: "fixture".into(),
            submit: false,
        };
        clear_credentials(&mut command);
        assert!(
            matches!(command, BrowserCommand::FillLogin { username, password, .. }
            if username.is_empty() && password.is_empty())
        );
    }

    #[test]
    fn events_wake_the_application_once_per_push() {
        let queue = Arc::new(EventQueue::default());
        let wakes = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&wakes);
        queue.set_waker(Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        }));
        queue.push(BrowserEvent::Heartbeat);
        queue.push(BrowserEvent::Pong { seq: 1 });
        assert_eq!(wakes.load(Ordering::SeqCst), 2);
        assert_eq!(queue.drain().len(), 2);
        assert!(queue.drain().is_empty());
    }

    #[test]
    fn registering_after_fast_startup_or_exit_wakes_the_consumer() {
        let queue = EventQueue::default();
        queue.close();
        let calls = Arc::new(AtomicUsize::new(0));
        let observed = calls.clone();
        queue.set_waker(Arc::new(move || {
            observed.fetch_add(1, Ordering::SeqCst);
        }));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn critical_event_overflow_is_an_explicit_failure_not_a_lost_completion() {
        let queue = EventQueue::default();
        for navigation in 0..300 {
            queue.push(BrowserEvent::LoadingStarted {
                navigation,
                url: "https://example.test/".into(),
            });
        }
        assert!(queue.is_closed());
        assert!(
            matches!(queue.drain().as_slice(), [BrowserEvent::Fatal { code, .. }] if code == "event_overflow")
        );
    }

    #[test]
    fn the_queue_is_bounded_so_a_stalled_consumer_cannot_grow_memory() {
        let queue = EventQueue::default();
        for seq in 0..300 {
            queue.push(BrowserEvent::Pong { seq });
        }
        assert_eq!(queue.drain().len(), super::EVENT_QUEUE_LIMIT);
        assert_eq!(queue.dropped(), 300 - super::EVENT_QUEUE_LIMIT as u64);
    }

    #[test]
    fn closing_marks_the_mailbox_and_wakes_the_application() {
        let queue = Arc::new(EventQueue::default());
        let woken = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&woken);
        queue.set_waker(Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        }));
        queue.close();
        assert!(queue.is_closed());
        assert_eq!(woken.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_relay_address_is_the_only_accepted_proxy_form() {
        use super::parse_relay_endpoint;

        assert_eq!(
            parse_relay_endpoint("http://127.0.0.1:4567").unwrap(),
            ("127.0.0.1".to_string(), 4567)
        );
        assert_eq!(
            parse_relay_endpoint("http://localhost:80").unwrap(),
            ("localhost".to_string(), 80)
        );
        assert_eq!(
            parse_relay_endpoint("http://[::1]:8080").unwrap(),
            ("::1".to_string(), 8080)
        );
        // A page load target may carry a path; the relay address does not.
        assert_eq!(
            parse_relay_endpoint("http://127.0.0.1:4567/console/login").unwrap(),
            ("127.0.0.1".to_string(), 4567)
        );

        assert!(parse_relay_endpoint("socks5://127.0.0.1:1080").is_err());
        assert!(parse_relay_endpoint("127.0.0.1:4567").is_err());
        // An upstream endpoint with credentials must never reach the engine.
        assert!(parse_relay_endpoint("http://user:pw@127.0.0.1:4567").is_err());
        assert!(parse_relay_endpoint("http://proxy.internal:8080").is_err());
        assert!(parse_relay_endpoint("http://127.0.0.1").is_err());
        assert!(parse_relay_endpoint("http://127.0.0.1:0").is_err());
        assert!(parse_relay_endpoint("http://127.0.0.1:notaport").is_err());
        assert!(parse_relay_endpoint("").is_err());
    }
}
