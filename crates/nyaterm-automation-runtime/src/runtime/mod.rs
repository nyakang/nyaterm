//! Each root run owns one bounded worker; child tasks are cooperative futures on that worker.
mod control;
mod evaluate;
mod session;
mod value;

use std::collections::BTreeMap;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
};

use tokio::sync::Notify;

use crate::host::{
    AutomationError, ErrorKind, Host, HostRequest, HostResponse, RunEvent, RunStatus, SharedHost,
};
use crate::syntax::Program;
use nyaterm_core::automation::SessionHandle;

pub use control::RunControl;
use value::Memory;

static WORKERS: AtomicUsize = AtomicUsize::new(0);
pub const MAX_WORKERS: usize = 16;

struct WorkerPermit {
    released: AtomicBool,
}
impl WorkerPermit {
    fn release(&self) {
        if !self.released.swap(true, Ordering::AcqRel) {
            WORKERS.fetch_sub(1, Ordering::AcqRel);
        }
    }
}
impl Drop for WorkerPermit {
    fn drop(&mut self) {
        self.release();
    }
}

struct CompletionHost {
    inner: SharedHost,
    permit: Arc<WorkerPermit>,
}
impl Host for CompletionHost {
    fn request(
        &self,
        request: HostRequest,
    ) -> futures::future::BoxFuture<'static, Result<HostResponse, AutomationError>> {
        self.inner.request(request)
    }
    fn request_for(
        &self,
        task: u64,
        operation: u64,
        request: HostRequest,
    ) -> futures::future::BoxFuture<'static, Result<HostResponse, AutomationError>> {
        self.inner.request_for(task, operation, request)
    }
    fn event(&self, event: RunEvent) {
        // A batch coordinator may immediately start a replacement in this callback.
        if matches!(event, RunEvent::Finished { .. }) {
            self.permit.release();
        }
        self.inner.event(event);
    }
}

#[derive(Clone)]
pub struct RunOptions {
    pub max_tasks: usize,
    pub max_sessions: usize,
    pub max_instructions: u64,
    pub max_receive_bytes: usize,
    pub max_value_bytes: usize,
    pub max_log_bytes: usize,
    pub max_log_entries: usize,
}
impl Default for RunOptions {
    fn default() -> Self {
        Self {
            max_tasks: 32,
            max_sessions: 16,
            max_instructions: 1_000_000,
            max_receive_bytes: 8 * 1024 * 1024,
            max_value_bytes: 8 * 1024 * 1024,
            max_log_bytes: 1024 * 1024,
            max_log_entries: 2000,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RunOutcome {
    pub error: Option<AutomationError>,
}
impl RunOutcome {
    pub fn succeeded(&self) -> bool {
        self.error.is_none()
    }
}

pub struct RunHandle {
    pub control: RunControl,
}
impl RunHandle {
    pub fn pause(&self) {
        self.control.pause();
    }
    pub fn resume(&self) {
        self.control.resume();
    }
    pub fn cancel(&self) {
        self.control.cancel();
    }
}
impl Drop for RunHandle {
    fn drop(&mut self) {
        self.control.cancel();
    }
}

pub fn start(
    program: Program,
    host: SharedHost,
    options: RunOptions,
) -> Result<RunHandle, AutomationError> {
    start_with_control(program, host, options, RunControl::default())
}

pub fn start_with_control(
    program: Program,
    host: SharedHost,
    options: RunOptions,
    control: RunControl,
) -> Result<RunHandle, AutomationError> {
    WORKERS
        .try_update(Ordering::AcqRel, Ordering::Acquire, |value| {
            (value < MAX_WORKERS).then_some(value + 1)
        })
        .map_err(|_| AutomationError::new(ErrorKind::Limit, "Too many active automation runs"))?;
    let worker_control = control.clone();
    let permit = Arc::new(WorkerPermit {
        released: AtomicBool::new(false),
    });
    let host: SharedHost = Arc::new(CompletionHost {
        inner: host,
        permit: permit.clone(),
    });
    let result = std::thread::Builder::new()
        .name("nyaterm-automation".into())
        .spawn(move || {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run_blocking(program, host.clone(), options, worker_control)
            }));
            if outcome.is_err() {
                host.event(RunEvent::Status(RunStatus::Failed));
                host.event(RunEvent::Finished {
                    error: Some(AutomationError::new(
                        ErrorKind::Failed,
                        "Automation worker failed",
                    )),
                });
            }
        });
    if result.is_err() {
        permit.release();
        return Err(AutomationError::new(
            ErrorKind::Host,
            "Unable to start automation worker",
        ));
    }
    Ok(RunHandle { control })
}

/// Runs on the caller's blocking worker, never on a GPUI update callback.
pub fn run_blocking(
    program: Program,
    host: SharedHost,
    options: RunOptions,
    control: RunControl,
) -> RunOutcome {
    match tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
    {
        Ok(runtime) => runtime.block_on(execute(program, host, options, control)),
        Err(_) => {
            let error =
                AutomationError::new(ErrorKind::Host, "Unable to initialize automation worker");
            host.event(RunEvent::Finished {
                error: Some(error.clone()),
            });
            RunOutcome { error: Some(error) }
        }
    }
}

struct Shared {
    host: SharedHost,
    options: RunOptions,
    control: RunControl,
    memory: Arc<Memory>,
    next_task: AtomicU64,
    next_operation: AtomicU64,
    instructions: AtomicU64,
    tasks: AtomicUsize,
    session_slots: AtomicUsize,
    receive_bytes: AtomicUsize,
    log_bytes: AtomicUsize,
    log_entries: AtomicUsize,
    log_truncated: AtomicBool,
    sessions: Mutex<BTreeMap<SessionHandle, u64>>,
    failure: Mutex<Option<AutomationError>>,
    changed: Notify,
}
impl Shared {
    fn fail(&self, error: AutomationError) {
        let mut failure = self.failure.lock().unwrap_or_else(|e| e.into_inner());
        if failure.is_none() {
            *failure = Some(error);
        }
        self.changed.notify_waiters();
    }
    fn failure(&self) -> Option<AutomationError> {
        self.failure
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

async fn execute(
    program: Program,
    host: SharedHost,
    options: RunOptions,
    control: RunControl,
) -> RunOutcome {
    let mut options = options;
    options.max_tasks = options.max_tasks.clamp(1, 32);
    options.max_sessions = options.max_sessions.clamp(1, 16);
    options.max_instructions = options.max_instructions.clamp(1, 1_000_000);
    options.max_receive_bytes = options.max_receive_bytes.clamp(1, 8 * 1024 * 1024);
    options.max_value_bytes = options.max_value_bytes.clamp(1, 8 * 1024 * 1024);
    options.max_log_bytes = options.max_log_bytes.min(1024 * 1024);
    options.max_log_entries = options.max_log_entries.min(2000);
    let shared = Arc::new(Shared {
        host: host.clone(),
        memory: Arc::new(Memory::new(options.max_value_bytes)),
        options,
        control,
        next_task: AtomicU64::new(1),
        next_operation: AtomicU64::new(1),
        instructions: AtomicU64::new(0),
        tasks: AtomicUsize::new(1),
        session_slots: AtomicUsize::new(0),
        receive_bytes: AtomicUsize::new(0),
        log_bytes: AtomicUsize::new(0),
        log_entries: AtomicUsize::new(0),
        log_truncated: AtomicBool::new(false),
        sessions: Mutex::new(BTreeMap::new()),
        failure: Mutex::new(None),
        changed: Notify::new(),
    });
    host.event(RunEvent::Status(RunStatus::Running));
    let mut task = evaluate::Task::new(0, shared.clone(), RunControl::default(), BTreeMap::new())
        .expect("empty root environment");
    let result = task.execute(&program.statements).await;
    let error = shared.failure().or_else(|| result.err());
    host.event(RunEvent::Status(match &error {
        None => RunStatus::Succeeded,
        Some(error) if error.kind == ErrorKind::Cancelled => RunStatus::Cancelled,
        _ => RunStatus::Failed,
    }));
    host.event(RunEvent::Finished {
        error: error.clone(),
    });
    RunOutcome { error }
}
