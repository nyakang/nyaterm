//! Supervision of the browser helper process.
//!
//! One helper owns one webview. It is a separate process because a webview
//! engine insists on owning a message loop (GTK absolutely, WebView2 and
//! WKWebView in practice) and because a page that crashes the renderer must not
//! take the terminal down with it. The cost of that isolation is this module:
//! spawning, framing, liveness and — most importantly — guaranteed reaping.
//!
//! The supervisor never blocks the UI thread. Commands go through a writer
//! thread that owns the child's stdin, events come back through a queue that
//! wakes the application, and [`BrowserHelper::shutdown`] has a bounded wait
//! before it kills the process tree.

use std::collections::VecDeque;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::protocol::{BrowserCommand, BrowserEvent, FrameError, read_frame, write_frame};

/// Package name of the helper binary, without the `.exe` suffix.
pub const HELPER_PACKAGE: &str = "nyaterm-browser-helper";

/// Overrides helper discovery, for development and for tests.
pub const HELPER_ENV_VAR: &str = "NYATERM_BROWSER_HELPER";

/// How long the helper gets to exit on its own before it is killed.
const GRACEFUL_CLOSE_TIMEOUT: Duration = Duration::from_millis(750);

/// Events kept for the application. A wedged consumer must not turn into
/// unbounded memory growth; old viewport-level events are the least useful.
const EVENT_QUEUE_LIMIT: usize = 256;

/// Failure modes of starting or talking to a helper.
#[derive(Debug, thiserror::Error)]
pub enum HelperError {
    /// The helper binary is not installed.
    #[error("{0}")]
    Missing(String),
    #[error("cannot start the browser helper: {0}")]
    Spawn(#[from] std::io::Error),
    #[error("the browser helper is no longer running")]
    Closed,
    #[error(transparent)]
    Frame(#[from] FrameError),
}

/// Everything the helper needs that is not a per-frame command.
#[derive(Debug, Clone)]
pub struct SpawnOptions {
    /// Parent window handle in decimal. `0` makes the helper open its own
    /// top-level window, which is what the smoke test uses.
    pub parent: u64,
    /// WebView2 profile directory. Shared between tabs so logins survive, but
    /// never inside the installation directory: a read-only install path makes
    /// WebView2 fail at startup.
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

/// Locates the helper binary.
///
/// Packaged builds put it beside the application executable; development builds
/// find the cargo output of the same profile through the same rule. The
/// environment override exists so a test or a developer can point at a
/// differently named build without touching the installation.
pub fn resolve_helper_path() -> Result<PathBuf, HelperError> {
    if let Some(path) = std::env::var_os(HELPER_ENV_VAR).filter(|value| !value.is_empty()) {
        let path = PathBuf::from(path);
        return path.is_file().then_some(path).ok_or_else(|| {
            HelperError::Missing(format!("{HELPER_ENV_VAR} does not name an existing file"))
        });
    }
    let filename = if cfg!(windows) {
        format!("{HELPER_PACKAGE}.exe")
    } else {
        HELPER_PACKAGE.to_string()
    };
    let executable = std::env::current_exe()
        .map_err(|error| HelperError::Missing(format!("cannot locate NyaTerm itself: {error}")))?;
    let path = executable
        .parent()
        .map(|parent| parent.join(&filename))
        .ok_or_else(|| HelperError::Missing("the NyaTerm executable has no directory".to_string()))?;
    if path.is_file() {
        Ok(path)
    } else {
        Err(HelperError::Missing(format!(
            "{filename} is missing beside NyaTerm ({}); build it with `cargo build -p {HELPER_PACKAGE}`",
            path.display()
        )))
    }
}

/// Whether this build can host a webview at all.
///
/// The policy answer lives in `nyaterm_core::browser`; this is the runtime half:
/// no helper binary means `embedded` degrades exactly like an unsupported
/// platform.
pub fn helper_available() -> bool {
    cfg!(windows) && resolve_helper_path().is_ok()
}

/// Shared mailbox between the helper's reader thread and the application.
#[derive(Default)]
struct EventQueue {
    inner: Mutex<QueueInner>,
}

#[derive(Default)]
struct QueueInner {
    events: VecDeque<BrowserEvent>,
    waker: Option<Arc<dyn Fn() + Send + Sync>>,
    last_event: Option<Instant>,
    dropped: u64,
    closed: bool,
}

impl EventQueue {
    fn push(&self, event: BrowserEvent) {
        let waker = {
            let mut inner = match self.inner.lock() {
                Ok(inner) => inner,
                Err(poisoned) => poisoned.into_inner(),
            };
            inner.last_event = Some(Instant::now());
            inner.events.push_back(event);
            while inner.events.len() > EVENT_QUEUE_LIMIT {
                inner.events.pop_front();
                inner.dropped += 1;
            }
            inner.waker.clone()
        };
        // Waking outside the lock keeps a re-entrant application callback from
        // deadlocking against the reader thread.
        if let Some(waker) = waker {
            waker();
        }
    }

    fn close(&self) {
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

    fn drain(&self) -> Vec<BrowserEvent> {
        let mut inner = match self.inner.lock() {
            Ok(inner) => inner,
            Err(poisoned) => poisoned.into_inner(),
        };
        inner.events.drain(..).collect()
    }

    fn set_waker(&self, waker: Arc<dyn Fn() + Send + Sync>) {
        let mut inner = match self.inner.lock() {
            Ok(inner) => inner,
            Err(poisoned) => poisoned.into_inner(),
        };
        inner.waker = Some(waker);
    }

    fn is_closed(&self) -> bool {
        match self.inner.lock() {
            Ok(inner) => inner.closed,
            Err(poisoned) => poisoned.into_inner().closed,
        }
    }

    fn dropped(&self) -> u64 {
        match self.inner.lock() {
            Ok(inner) => inner.dropped,
            Err(poisoned) => poisoned.into_inner().dropped,
        }
    }

    fn last_event_age(&self) -> Option<Duration> {
        let inner = match self.inner.lock() {
            Ok(inner) => inner,
            Err(poisoned) => poisoned.into_inner(),
        };
        inner.last_event.map(|at| at.elapsed())
    }
}

/// One running helper process.
pub struct BrowserHelper {
    child: Child,
    commands: Option<Sender<BrowserCommand>>,
    queue: Arc<EventQueue>,
    threads: Vec<JoinHandle<()>>,
    shutting_down: bool,
    /// Kept alive for the lifetime of the helper so the job object's
    /// `KILL_ON_JOB_CLOSE` limit still protects the process tree.
    #[cfg(windows)]
    job: Option<std::os::windows::io::OwnedHandle>,
}

impl BrowserHelper {
    /// Starts a helper and its three I/O threads.
    pub fn spawn(path: &Path, options: SpawnOptions) -> Result<Self, HelperError> {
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

        let mut child = command.spawn()?;
        #[cfg(windows)]
        let job = adopt_process_tree(&child);
        let stdin = child.stdin.take().ok_or_else(|| {
            HelperError::Spawn(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "helper stdin is unavailable",
            ))
        })?;
        let stdout = child.stdout.take().ok_or_else(|| {
            HelperError::Spawn(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "helper stdout is unavailable",
            ))
        })?;
        let stderr = child.stderr.take().ok_or_else(|| {
            HelperError::Spawn(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "helper stderr is unavailable",
            ))
        })?;

        let queue = Arc::new(EventQueue::default());
        let mut threads = Vec::with_capacity(3);
        threads.push(spawn_named("nyaterm-browser-stdout", {
            let queue = Arc::clone(&queue);
            move || read_events(stdout, queue)
        }));
        threads.push(spawn_named("nyaterm-browser-stderr", move || {
            log_stderr(stderr)
        }));

        let (sender, receiver) = channel::<BrowserCommand>();
        threads.push(spawn_named("nyaterm-browser-stdin", {
            let queue = Arc::clone(&queue);
            move || write_commands(stdin, receiver, queue)
        }));

        Ok(Self {
            child,
            commands: Some(sender),
            queue,
            threads,
            shutting_down: false,
            #[cfg(windows)]
            job,
        })
    }

    /// Queues a command for the helper. Never blocks the caller.
    pub fn send(&self, command: BrowserCommand) -> Result<(), HelperError> {
        let Some(sender) = self.commands.as_ref() else {
            return Err(HelperError::Closed);
        };
        sender.send(command).map_err(|_| HelperError::Closed)
    }

    /// Takes every event received since the last call.
    pub fn drain_events(&self) -> Vec<BrowserEvent> {
        self.queue.drain()
    }

    /// Registers the callback that wakes the application when an event lands.
    pub fn set_waker(&self, waker: Arc<dyn Fn() + Send + Sync>) {
        self.queue.set_waker(waker);
    }

    /// Whether the helper's pipes are gone, which is the only reliable signal
    /// that it will never produce another event.
    pub fn is_closed(&self) -> bool {
        self.queue.is_closed()
    }

    /// Time since the last event, for the stall watchdog.
    pub fn silence(&self) -> Option<Duration> {
        self.queue.last_event_age()
    }

    /// Events discarded because the application stopped draining.
    pub fn dropped_events(&self) -> u64 {
        self.queue.dropped()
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
        // Dropping the sender is the load-bearing part: the writer thread ends,
        // closes stdin, and a helper that missed the command still sees EOF and
        // exits on its own.
        if let Some(sender) = self.commands.take() {
            let _ = sender.send(BrowserCommand::Shutdown);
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

impl Drop for BrowserHelper {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn spawn_named(name: &str, body: impl FnOnce() + Send + 'static) -> JoinHandle<()> {
    std::thread::Builder::new()
        .name(name.to_string())
        .spawn(body)
        .expect("browser helper I/O thread")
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
            // A frame whose JSON this build does not understand is skipped, not
            // fatal: the length prefix kept the stream aligned.
            Err(FrameError::Json(error)) => {
                tracing::debug!(target: "nyaterm_browser", %error, "skipping an unreadable helper event");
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

fn write_commands(
    mut stdin: ChildStdin,
    receiver: Receiver<BrowserCommand>,
    queue: Arc<EventQueue>,
) {
    while let Ok(command) = receiver.recv() {
        if let Err(error) = write_frame(&mut stdin, &command) {
            queue.push(BrowserEvent::Fatal {
                code: "ipc_write".to_string(),
                message: error.to_string(),
            });
            break;
        }
    }
    let _ = stdin.flush();
}

fn log_stderr(stderr: std::process::ChildStderr) {
    use std::io::BufRead;
    for line in BufReader::new(stderr).lines() {
        match line {
            Ok(line) if !line.is_empty() => {
                tracing::debug!(target: "nyaterm_browser_helper", "{line}")
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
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
/// where nothing runs to close anything. Best effort: a locked-down
/// environment may refuse the assignment, and losing the safety net must not
/// stop a tab from opening.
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
    use super::{EventQueue, HELPER_ENV_VAR, HelperError, resolve_helper_path};
    use crate::protocol::BrowserEvent;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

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
    fn an_override_that_does_not_exist_is_reported_by_name() {
        // The variable name is part of the diagnosis: a developer who set it
        // wrongly must see which variable was wrong.
        let previous = std::env::var_os(HELPER_ENV_VAR);
        unsafe { std::env::set_var(HELPER_ENV_VAR, "definitely-not-a-helper") };
        let error = resolve_helper_path().expect_err("must not resolve");
        unsafe {
            match previous {
                Some(value) => std::env::set_var(HELPER_ENV_VAR, value),
                None => std::env::remove_var(HELPER_ENV_VAR),
            }
        }
        assert!(matches!(error, HelperError::Missing(_)));
        assert!(error.to_string().contains(HELPER_ENV_VAR));
    }
}
