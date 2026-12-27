//! Bounded execution for short-lived blocking work.
//!
//! Jobs must not capture GPUI state. They return to feature owners through the
//! feature's typed event channel. Long-lived protocol and session workers keep
//! dedicated, explicitly owned threads instead of occupying this pool.

use std::fmt;
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::task::{Context, Poll};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use futures::channel::oneshot;

const DEFAULT_QUEUE_CAPACITY: usize = 256;
const MIN_WORKERS: usize = 2;
const MAX_WORKERS: usize = 8;
const TASK_QUEUED: u8 = 0;
const TASK_STARTED: u8 = 1;
const TASK_CANCELLED_BEFORE_START: u8 = 2;

#[derive(Clone)]
pub struct CancellationToken {
    job_cancelled: Arc<AtomicBool>,
    scheduler_stopping: Arc<AtomicBool>,
}

impl CancellationToken {
    pub fn is_cancelled(&self) -> bool {
        self.job_cancelled.load(Ordering::Acquire)
            || self.scheduler_stopping.load(Ordering::Acquire)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobFailure {
    Panicked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobOutcome {
    Completed,
    Cancelled,
    Failed(JobFailure),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobExecutionError {
    Cancelled,
    Failed(JobFailure),
}

impl fmt::Display for JobExecutionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => formatter.write_str("blocking job was cancelled"),
            Self::Failed(JobFailure::Panicked) => formatter.write_str("blocking job panicked"),
        }
    }
}

impl std::error::Error for JobExecutionError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobRejected {
    QueueFull,
    ShuttingDown,
}

impl fmt::Display for JobRejected {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::QueueFull => formatter.write_str("blocking job queue is full"),
            Self::ShuttingDown => formatter.write_str("blocking job scheduler is shutting down"),
        }
    }
}

impl std::error::Error for JobRejected {}

#[derive(Debug)]
pub struct SchedulerStartError {
    worker_index: usize,
    source: std::io::Error,
}

impl fmt::Display for SchedulerStartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "failed to start blocking worker {}: {}",
            self.worker_index, self.source
        )
    }
}

impl std::error::Error for SchedulerStartError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

pub struct JobHandle {
    id: u64,
    cancelled: Arc<AtomicBool>,
    outcome_rx: mpsc::Receiver<JobOutcome>,
}

/// Cancels a submitted job without owning or consuming its result future.
#[derive(Clone)]
pub struct JobCancellationHandle {
    cancelled: Arc<AtomicBool>,
}
impl JobCancellationHandle {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}

pub struct JobTask<T> {
    handle: JobHandle,
    result_rx: oneshot::Receiver<Result<T, JobExecutionError>>,
    start: Arc<AtomicU8>,
    queued_result: Weak<TaskResult<T>>,
}

impl<T> JobTask<T> {
    pub fn cancellation_handle(&self) -> JobCancellationHandle {
        JobCancellationHandle {
            cancelled: Arc::clone(&self.handle.cancelled),
        }
    }

    pub fn id(&self) -> u64 {
        self.handle.id()
    }

    pub fn cancel(&self) {
        self.handle.cancel();
    }

    /// Prevent work that has not started from running and make its future ready
    /// immediately, even when every worker is busy. A false result leaves running
    /// work untouched; callers must use its cooperative cancellation protocol.
    /// Captured resources remain in the bounded queue for disposal by a worker.
    pub fn try_cancel_queued(&mut self) -> bool {
        if self
            .start
            .compare_exchange(
                TASK_QUEUED,
                TASK_CANCELLED_BEFORE_START,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_err()
        {
            return false;
        }
        self.handle.cancel();
        if let Some(result_tx) = self.queued_result.upgrade() {
            send_task_result(&result_tx, Err(JobExecutionError::Cancelled));
        }
        true
    }
}

impl<T> Future for JobTask<T> {
    type Output = Result<T, JobExecutionError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match Pin::new(&mut self.result_rx).poll(cx) {
            Poll::Ready(Ok(result)) => Poll::Ready(result),
            Poll::Ready(Err(_)) => Poll::Ready(Err(JobExecutionError::Cancelled)),
            Poll::Pending => Poll::Pending,
        }
    }
}

impl JobHandle {
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub fn try_outcome(&self) -> Result<JobOutcome, mpsc::TryRecvError> {
        self.outcome_rx.try_recv()
    }

    pub fn wait(self) -> JobOutcome {
        self.outcome_rx.recv().unwrap_or(JobOutcome::Cancelled)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SchedulerMetrics {
    pub queue_depth: usize,
    pub submitted: u64,
    pub rejected: u64,
    pub panicked: u64,
    pub shutdown_millis: u64,
}

type JobFn = Box<dyn FnOnce(CancellationToken) + Send + 'static>;
type OutcomeFn = Box<dyn FnOnce(JobOutcome) + Send + 'static>;
type TaskResult<T> = Mutex<Option<oneshot::Sender<Result<T, JobExecutionError>>>>;
type TaskResultSender<T> = Arc<TaskResult<T>>;

struct QueuedJob {
    id: u64,
    name: &'static str,
    cancelled: Arc<AtomicBool>,
    run: JobFn,
    outcome_tx: mpsc::SyncSender<JobOutcome>,
    on_outcome: Option<OutcomeFn>,
}

struct SchedulerShared {
    stopping: Arc<AtomicBool>,
    queue_depth: AtomicUsize,
    submitted: AtomicU64,
    rejected: AtomicU64,
    panicked: AtomicU64,
    shutdown_millis: AtomicU64,
}

impl SchedulerShared {
    fn metrics(&self) -> SchedulerMetrics {
        SchedulerMetrics {
            queue_depth: self.queue_depth.load(Ordering::Acquire),
            submitted: self.submitted.load(Ordering::Relaxed),
            rejected: self.rejected.load(Ordering::Relaxed),
            panicked: self.panicked.load(Ordering::Relaxed),
            shutdown_millis: self.shutdown_millis.load(Ordering::Relaxed),
        }
    }
}

struct SchedulerInner {
    sender: Mutex<Option<mpsc::SyncSender<QueuedJob>>>,
    workers: Mutex<Vec<JoinHandle<()>>>,
    shared: Arc<SchedulerShared>,
    next_job_id: AtomicU64,
}

impl SchedulerInner {
    fn begin_shutdown(&self) -> impl FnOnce() + Send + 'static + use<> {
        let shared = Arc::clone(&self.shared);
        let started_at = Instant::now();
        let workers = self.take_shutdown_workers();
        move || {
            if workers.is_empty() {
                return;
            }
            for worker in workers {
                if worker.join().is_err() {
                    shared.panicked.fetch_add(1, Ordering::Relaxed);
                }
            }
            let elapsed = started_at.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
            shared.shutdown_millis.store(elapsed, Ordering::Relaxed);
        }
    }

    fn take_shutdown_workers(&self) -> Vec<JoinHandle<()>> {
        if self.shared.stopping.swap(true, Ordering::AcqRel) {
            return Vec::new();
        }
        self.sender
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        std::mem::take(
            &mut *self
                .workers
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        )
    }

    fn shutdown(&self) {
        self.begin_shutdown()();
    }
}

impl Drop for SchedulerInner {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[derive(Clone)]
pub struct BlockingJobScheduler {
    inner: Arc<SchedulerInner>,
}

impl BlockingJobScheduler {
    pub fn new() -> Self {
        Self::try_new().expect("start NyaTerm blocking job scheduler")
    }

    pub fn try_new() -> Result<Self, SchedulerStartError> {
        let workers = thread::available_parallelism()
            .map(|parallelism| parallelism.get())
            .unwrap_or(MIN_WORKERS)
            .clamp(MIN_WORKERS, MAX_WORKERS);
        Self::with_limits(workers, DEFAULT_QUEUE_CAPACITY)
    }

    /// Creates a bounded pool. Both limits must be greater than zero.
    pub fn with_limits(
        worker_count: usize,
        queue_capacity: usize,
    ) -> Result<Self, SchedulerStartError> {
        assert!(worker_count > 0, "blocking scheduler needs a worker");
        assert!(
            queue_capacity > 0,
            "blocking scheduler needs queue capacity"
        );
        let (sender, receiver) = mpsc::sync_channel(queue_capacity);
        let receiver = Arc::new(Mutex::new(receiver));
        let shared = Arc::new(SchedulerShared {
            stopping: Arc::new(AtomicBool::new(false)),
            queue_depth: AtomicUsize::new(0),
            submitted: AtomicU64::new(0),
            rejected: AtomicU64::new(0),
            panicked: AtomicU64::new(0),
            shutdown_millis: AtomicU64::new(0),
        });
        let mut workers = Vec::with_capacity(worker_count);
        for worker_index in 0..worker_count {
            let receiver = Arc::clone(&receiver);
            let worker_shared = Arc::clone(&shared);
            match thread::Builder::new()
                .name(format!("nyaterm-blocking-{worker_index}"))
                .spawn(move || worker_loop(receiver, worker_shared))
            {
                Ok(worker) => workers.push(worker),
                Err(source) => {
                    shared.stopping.store(true, Ordering::Release);
                    drop(sender);
                    for worker in workers {
                        let _ = worker.join();
                    }
                    return Err(SchedulerStartError {
                        worker_index,
                        source,
                    });
                }
            }
        }
        Ok(Self {
            inner: Arc::new(SchedulerInner {
                sender: Mutex::new(Some(sender)),
                workers: Mutex::new(workers),
                shared,
                next_job_id: AtomicU64::new(1),
            }),
        })
    }

    pub fn submit(
        &self,
        name: &'static str,
        run: impl FnOnce(CancellationToken) + Send + 'static,
    ) -> Result<JobHandle, JobRejected> {
        self.submit_inner(name, Box::new(run), None)
    }

    fn submit_inner(
        &self,
        name: &'static str,
        run: JobFn,
        on_outcome: Option<OutcomeFn>,
    ) -> Result<JobHandle, JobRejected> {
        if self.inner.shared.stopping.load(Ordering::Acquire) {
            self.inner.shared.rejected.fetch_add(1, Ordering::Relaxed);
            return Err(JobRejected::ShuttingDown);
        }
        let id = self.inner.next_job_id.fetch_add(1, Ordering::Relaxed);
        let cancelled = Arc::new(AtomicBool::new(false));
        let (outcome_tx, outcome_rx) = mpsc::sync_channel(1);
        let job = QueuedJob {
            id,
            name,
            cancelled: Arc::clone(&cancelled),
            run,
            outcome_tx,
            on_outcome,
        };
        let Some(sender) = self
            .inner
            .sender
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
        else {
            self.inner.shared.rejected.fetch_add(1, Ordering::Relaxed);
            return Err(JobRejected::ShuttingDown);
        };
        self.inner.shared.queue_depth.fetch_add(1, Ordering::AcqRel);
        match sender.try_send(job) {
            Ok(()) => {
                self.inner.shared.submitted.fetch_add(1, Ordering::Relaxed);
                Ok(JobHandle {
                    id,
                    cancelled,
                    outcome_rx,
                })
            }
            Err(mpsc::TrySendError::Full(_)) => {
                self.inner.shared.queue_depth.fetch_sub(1, Ordering::AcqRel);
                self.inner.shared.rejected.fetch_add(1, Ordering::Relaxed);
                Err(JobRejected::QueueFull)
            }
            Err(mpsc::TrySendError::Disconnected(_)) => {
                self.inner.shared.queue_depth.fetch_sub(1, Ordering::AcqRel);
                self.inner.shared.rejected.fetch_add(1, Ordering::Relaxed);
                Err(JobRejected::ShuttingDown)
            }
        }
    }

    pub fn submit_detached(
        &self,
        name: &'static str,
        run: impl FnOnce(CancellationToken) + Send + 'static,
    ) -> Result<(), JobRejected> {
        self.submit(name, run).map(drop)
    }

    pub fn submit_with_outcome(
        &self,
        name: &'static str,
        run: impl FnOnce(CancellationToken) + Send + 'static,
        on_outcome: impl FnOnce(JobOutcome) + Send + 'static,
    ) -> Result<JobHandle, JobRejected> {
        self.submit_inner(name, Box::new(run), Some(Box::new(on_outcome)))
    }

    pub fn submit_task<T: Send + 'static>(
        &self,
        name: &'static str,
        run: impl FnOnce(CancellationToken) -> T + Send + 'static,
    ) -> Result<JobTask<T>, JobRejected> {
        let (result_tx, result_rx) = oneshot::channel();
        let result_tx = Arc::new(Mutex::new(Some(result_tx)));
        let queued_result = Arc::downgrade(&result_tx);
        let run_result_tx = Arc::clone(&result_tx);
        let start = Arc::new(AtomicU8::new(TASK_QUEUED));
        let worker_start = Arc::clone(&start);
        let run = Box::new(move |cancel: CancellationToken| {
            if worker_start
                .compare_exchange(
                    TASK_QUEUED,
                    TASK_STARTED,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                )
                .is_err()
            {
                return;
            }
            let result = run(cancel.clone());
            let result = if cancel.is_cancelled() {
                Err(JobExecutionError::Cancelled)
            } else {
                Ok(result)
            };
            send_task_result(&run_result_tx, result);
        });
        let on_outcome = Box::new(move |outcome| {
            let error = match outcome {
                JobOutcome::Failed(failure) => JobExecutionError::Failed(failure),
                JobOutcome::Completed | JobOutcome::Cancelled => JobExecutionError::Cancelled,
            };
            send_task_result(&result_tx, Err(error));
        });
        let handle = self.submit_inner(name, run, Some(on_outcome))?;
        Ok(JobTask {
            handle,
            result_rx,
            start,
            queued_result,
        })
    }

    pub fn metrics(&self) -> SchedulerMetrics {
        self.inner.shared.metrics()
    }

    pub fn shutdown(&self) {
        self.inner.shutdown();
    }

    /// Cancel queued/running jobs now, then wait on a background executor.
    #[must_use = "the returned cleanup must run before releasing workspace resources"]
    /// Stops admission immediately; run the returned join closure off the UI thread.
    pub fn begin_shutdown(&self) -> impl FnOnce() + Send + 'static + use<> {
        self.inner.begin_shutdown()
    }
}

impl Default for BlockingJobScheduler {
    fn default() -> Self {
        Self::new()
    }
}

fn worker_loop(receiver: Arc<Mutex<mpsc::Receiver<QueuedJob>>>, shared: Arc<SchedulerShared>) {
    loop {
        let received = receiver
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .recv();
        let Ok(job) = received else {
            break;
        };
        shared.queue_depth.fetch_sub(1, Ordering::AcqRel);
        let token = CancellationToken {
            job_cancelled: Arc::clone(&job.cancelled),
            scheduler_stopping: Arc::clone(&shared.stopping),
        };
        if token.is_cancelled() {
            let _ = job.outcome_tx.send(JobOutcome::Cancelled);
            if let Some(on_outcome) = job.on_outcome {
                invoke_outcome_callback(on_outcome, JobOutcome::Cancelled, &shared);
            }
            // Skipped work still owns resources. Its destructors must not kill
            // a worker and silently reduce the capacity of the shared queue.
            if catch_unwind(AssertUnwindSafe(|| drop(job.run))).is_err() {
                shared.panicked.fetch_add(1, Ordering::Relaxed);
            }
            continue;
        }
        let QueuedJob {
            id,
            name,
            run,
            outcome_tx,
            on_outcome,
            ..
        } = job;
        let _job_identity = (id, name);
        let outcome = match catch_unwind(AssertUnwindSafe(|| run(token.clone()))) {
            Ok(()) if token.is_cancelled() => JobOutcome::Cancelled,
            Ok(()) => JobOutcome::Completed,
            Err(_) => {
                shared.panicked.fetch_add(1, Ordering::Relaxed);
                JobOutcome::Failed(JobFailure::Panicked)
            }
        };
        let _ = outcome_tx.send(outcome);
        if let Some(on_outcome) = on_outcome {
            invoke_outcome_callback(on_outcome, outcome, &shared);
        }
    }
}

fn invoke_outcome_callback(callback: OutcomeFn, outcome: JobOutcome, shared: &SchedulerShared) {
    // Outcome callbacks are supplied by feature owners. A callback panic must not
    // terminate a pool worker and silently reduce capacity for all later jobs.
    if catch_unwind(AssertUnwindSafe(|| callback(outcome))).is_err() {
        shared.panicked.fetch_add(1, Ordering::Relaxed);
    }
}

fn send_task_result<T>(result_tx: &TaskResultSender<T>, result: Result<T, JobExecutionError>) {
    let result_tx = result_tx
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take();
    // Wakers may run arbitrary caller code; never invoke one under our mutex.
    if let Some(result_tx) = result_tx {
        let _ = result_tx.send(result);
    }
}

#[cfg(test)]
mod tests {
    use futures::FutureExt;
    use std::sync::mpsc;
    use std::time::Duration;

    use super::{
        BlockingJobScheduler, JobExecutionError, JobFailure, JobOutcome, JobRejected,
        SchedulerMetrics,
    };

    #[test]
    fn full_queue_rejects_without_running_the_extra_job() {
        let scheduler = BlockingJobScheduler::with_limits(1, 1).expect("scheduler");
        let (release_tx, release_rx) = mpsc::channel();
        let (started_tx, started_rx) = mpsc::channel();
        let first = scheduler
            .submit("test-blocking", move |_| {
                started_tx.send(()).expect("report started");
                release_rx.recv().expect("release worker");
            })
            .expect("first job");
        started_rx.recv().expect("first job started");
        let second = scheduler.submit("test-queued", |_| {}).expect("queued job");
        assert!(matches!(
            scheduler.submit("test-rejected", |_| {}),
            Err(JobRejected::QueueFull)
        ));
        release_tx.send(()).expect("release first job");
        assert_eq!(first.wait(), JobOutcome::Completed);
        assert_eq!(second.wait(), JobOutcome::Completed);
        assert_eq!(scheduler.metrics().rejected, 1);
        scheduler.shutdown();
    }

    #[test]
    fn queued_and_running_jobs_observe_cooperative_cancellation() {
        let scheduler = BlockingJobScheduler::with_limits(1, 2).expect("scheduler");
        let (started_tx, started_rx) = mpsc::channel();
        let running = scheduler
            .submit("test-running-cancel", move |cancel| {
                started_tx.send(()).expect("report started");
                while !cancel.is_cancelled() {
                    std::thread::yield_now();
                }
            })
            .expect("running job");
        started_rx.recv().expect("running job started");
        let queued = scheduler
            .submit("test-queued-cancel", |_| panic!("cancelled job ran"))
            .expect("queued job");
        queued.cancel();
        running.cancel();
        assert_eq!(running.wait(), JobOutcome::Cancelled);
        assert_eq!(queued.wait(), JobOutcome::Cancelled);
        scheduler.shutdown();
    }

    #[test]
    fn panics_become_typed_failures_and_workers_keep_running() {
        let scheduler = BlockingJobScheduler::with_limits(1, 2).expect("scheduler");
        let panicked = scheduler
            .submit("test-panic", |_| panic!("expected test panic"))
            .expect("panic job");
        assert_eq!(panicked.wait(), JobOutcome::Failed(JobFailure::Panicked));
        let after = scheduler
            .submit("test-after-panic", |_| {})
            .expect("next job");
        assert_eq!(after.wait(), JobOutcome::Completed);
        assert_eq!(scheduler.metrics().panicked, 1);
        scheduler.shutdown();
    }

    #[test]
    fn panicking_outcome_callback_does_not_kill_workers() {
        let scheduler = BlockingJobScheduler::with_limits(1, 2).expect("scheduler");
        let first = scheduler
            .submit_with_outcome("callback-panic", |_| {}, |_| panic!("callback panic"))
            .expect("first job");
        assert_eq!(first.wait(), JobOutcome::Completed);
        let second = scheduler
            .submit("after-callback-panic", |_| {})
            .expect("worker remains available");
        assert_eq!(second.wait(), JobOutcome::Completed);
        scheduler.shutdown();
        assert_eq!(scheduler.metrics().panicked, 1);
    }

    #[test]
    fn task_returns_typed_result_and_converts_panics() {
        let scheduler = BlockingJobScheduler::with_limits(1, 2).expect("scheduler");
        let completed = scheduler
            .submit_task("test-result", |_| 42)
            .expect("result job");
        assert_eq!(futures::executor::block_on(completed), Ok(42));

        let panicked = scheduler
            .submit_task::<usize>("test-result-panic", |_| panic!("expected test panic"))
            .expect("panic job");
        assert_eq!(
            futures::executor::block_on(panicked),
            Err(JobExecutionError::Failed(JobFailure::Panicked))
        );
        scheduler.shutdown();
    }

    #[test]
    fn cloned_cancellation_handle_skips_queued_work_without_consuming_the_future() {
        let scheduler = BlockingJobScheduler::with_limits(1, 2).unwrap();
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let running = scheduler
            .submit_task("held", move |_| {
                started_tx.send(()).unwrap();
                release_rx.recv_timeout(Duration::from_secs(3)).unwrap();
            })
            .unwrap();
        started_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let queued = scheduler
            .submit_task::<()>("cancelled", |_| panic!("queued job executed"))
            .unwrap();
        let cancellation = queued.cancellation_handle();
        cancellation.clone().cancel();
        release_tx.send(()).unwrap();
        assert_eq!(futures::executor::block_on(running), Ok(()));
        assert_eq!(
            futures::executor::block_on(queued),
            Err(JobExecutionError::Cancelled)
        );
        assert!(cancellation.is_cancelled());
        assert_eq!(scheduler.metrics().panicked, 0);
        scheduler.shutdown();
    }

    #[test]
    fn queued_task_cancellation_finishes_before_busy_worker_is_released() {
        struct WakeCounter(std::sync::atomic::AtomicUsize);
        impl std::task::Wake for WakeCounter {
            fn wake(self: std::sync::Arc<Self>) {
                self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
        let scheduler = BlockingJobScheduler::with_limits(1, 2).unwrap();
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let held = scheduler
            .submit_task("held", move |_| {
                started_tx.send(()).unwrap();
                release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            })
            .unwrap();
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let mut cancelled = scheduler
            .submit_task::<()>("cancelled", |_| panic!("cancelled work ran"))
            .unwrap();
        let wakes = std::sync::Arc::new(WakeCounter(Default::default()));
        let waker = std::task::Waker::from(wakes.clone());
        assert!(
            std::future::Future::poll(
                std::pin::Pin::new(&mut cancelled),
                &mut std::task::Context::from_waker(&waker),
            )
            .is_pending()
        );
        assert!(cancelled.try_cancel_queued());
        assert!(wakes.0.load(std::sync::atomic::Ordering::Relaxed) > 0);
        assert_eq!(
            cancelled.now_or_never(),
            Some(Err(JobExecutionError::Cancelled))
        );
        let next = scheduler.submit_task("next", |_| 42).unwrap();
        release_tx.send(()).unwrap();
        assert_eq!(futures::executor::block_on(held), Ok(()));
        assert_eq!(futures::executor::block_on(next), Ok(42));
        scheduler.shutdown();
        assert_eq!(scheduler.metrics().panicked, 0);
        assert_eq!(scheduler.metrics().queue_depth, 0);
    }

    #[test]
    fn cancelling_only_queued_work_preserves_a_started_tasks_result() {
        let scheduler = BlockingJobScheduler::with_limits(1, 1).unwrap();
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let mut task = scheduler
            .submit_task("started", move |cancel| {
                started_tx.send(()).unwrap();
                release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                assert!(!cancel.is_cancelled());
                42
            })
            .unwrap();
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(!task.try_cancel_queued());
        release_tx.send(()).unwrap();
        assert_eq!(futures::executor::block_on(task), Ok(42));
        scheduler.shutdown();
    }

    #[test]
    fn panicking_cleanup_of_cancelled_work_does_not_kill_the_worker() {
        struct PanickingCleanup;
        impl Drop for PanickingCleanup {
            fn drop(&mut self) {
                panic!("test cancellation cleanup panic");
            }
        }
        let scheduler = BlockingJobScheduler::with_limits(1, 2).unwrap();
        let (started, ready) = mpsc::channel();
        let (release, held) = mpsc::channel();
        let blocker = scheduler
            .submit("held", move |_| {
                started.send(()).unwrap();
                held.recv_timeout(Duration::from_secs(5)).unwrap();
            })
            .unwrap();
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        let cleanup = PanickingCleanup;
        let mut cancelled = scheduler
            .submit_task("cancelled", move |_| drop(cleanup))
            .unwrap();
        assert!(cancelled.try_cancel_queued());
        assert_eq!(
            cancelled.now_or_never(),
            Some(Err(JobExecutionError::Cancelled))
        );
        let next = scheduler.submit_task("next", |_| 42).unwrap();
        release.send(()).unwrap();
        assert_eq!(blocker.wait(), JobOutcome::Completed);
        assert_eq!(futures::executor::block_on(next), Ok(42));
        scheduler.shutdown();
        assert_eq!(scheduler.metrics().panicked, 1);
        assert_eq!(scheduler.metrics().queue_depth, 0);
    }

    #[test]
    fn queued_cancellation_racing_worker_start_never_runs_cancelled_work() {
        let scheduler = BlockingJobScheduler::with_limits(2, 2).unwrap();
        for _ in 0..256 {
            let (ran, observed) = mpsc::channel();
            let mut task = scheduler
                .submit_task("race", move |_| ran.send(()).unwrap())
                .unwrap();
            let cancelled = task.try_cancel_queued();
            assert_eq!(
                futures::executor::block_on(task),
                if cancelled {
                    Err(JobExecutionError::Cancelled)
                } else {
                    Ok(())
                }
            );
            // Drain the bounded queue before the next round, including closures
            // cancelled before start whose captures still need worker disposal.
            let barrier = scheduler.submit_task("barrier", |_| ()).unwrap();
            futures::executor::block_on(barrier).unwrap();
            assert_eq!(observed.try_recv().is_ok(), !cancelled);
        }
        scheduler.shutdown();
        assert_eq!(scheduler.metrics().panicked, 0);
    }

    #[test]
    fn beginning_shutdown_cancels_jobs_without_waiting_on_the_caller() {
        let scheduler = BlockingJobScheduler::with_limits(1, 1).expect("scheduler");
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let job = scheduler
            .submit("held-http-request", move |cancel| {
                started_tx.send(()).unwrap();
                release_rx.recv().unwrap();
                assert!(cancel.is_cancelled());
            })
            .unwrap();
        started_rx.recv().unwrap();
        let cleanup = scheduler.begin_shutdown();
        assert!(matches!(
            scheduler.submit("after-shutdown", |_| {}),
            Err(JobRejected::ShuttingDown)
        ));
        // The caller can continue serving UI events while an in-flight request finishes.
        release_tx.send(()).unwrap();
        std::thread::spawn(cleanup).join().unwrap();
        assert_eq!(job.wait(), JobOutcome::Cancelled);
    }

    #[test]
    fn shutdown_cancels_waiting_work_wakes_workers_and_joins() {
        let scheduler = BlockingJobScheduler::with_limits(2, 2).expect("scheduler");
        let (started_tx, started_rx) = mpsc::channel();
        let first = scheduler
            .submit("test-shutdown", move |cancel| {
                started_tx.send(()).expect("report started");
                while !cancel.is_cancelled() {
                    std::thread::sleep(Duration::from_millis(1));
                }
            })
            .expect("shutdown job");
        started_rx.recv().expect("job started");
        scheduler.shutdown();
        assert_eq!(first.wait(), JobOutcome::Cancelled);
        assert!(matches!(
            scheduler.submit("after-shutdown", |_| {}),
            Err(JobRejected::ShuttingDown)
        ));
        assert!(scheduler.metrics().shutdown_millis < 5_000);
    }

    #[test]
    fn metrics_never_include_job_payloads() {
        let metrics = SchedulerMetrics::default();
        let debug = format!("{metrics:?}");
        assert!(debug.contains("queue_depth"));
        assert!(!debug.contains("payload"));
    }
}
