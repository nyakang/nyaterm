//! Bounded per-instance task admission. Adapters own actual I/O and cancellation.
use crate::authority::Authority;
use nyaterm_core::plugins::extension::{HostRequest, TaskEvent};
use nyaterm_core::plugins::{ErrorCode, PluginError, PluginResult};
use std::collections::{BTreeMap, VecDeque};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

pub const MAX_TASK_BYTES: usize = 1024 * 1024;
const MAX_TASKS: usize = 16;
type WakeHandler = Arc<Mutex<Option<Arc<dyn Fn(u64) + Send + Sync>>>>;
#[derive(Default)]
struct OutputQueue {
    result: Option<TaskEvent>,
    chunks: VecDeque<Vec<u8>>,
    bytes: usize,
}

type Observations = Arc<Mutex<BTreeMap<String, Arc<Observation>>>>;

struct Observation {
    id: String,
    active: AtomicBool,
    cancelled: Mutex<Option<futures::channel::oneshot::Sender<()>>>,
}
impl Observation {
    fn invalidate(&self) {
        self.active.store(false, Ordering::Release);
        if let Some(wake) = self.cancelled.lock().unwrap().take() {
            let _ = wake.send(());
        }
    }
    fn invalid(&self) -> bool {
        !self.active.load(Ordering::Acquire)
    }
}

/// Shared across all desktop windows for one runtime instance. Queued writes
/// capture this flag at submission and become invalid on manual takeover.
pub struct ObservationLease {
    sessions: Observations,
    session: String,
}
impl Drop for ObservationLease {
    fn drop(&mut self) {
        if let Some(active) = self.sessions.lock().unwrap().remove(&self.session) {
            active.invalidate();
        }
    }
}

pub trait HostAdapter: Send + Sync + 'static {
    /// Check cancellation and session generation before side effects and during I/O.
    /// Never include credentials, request bodies or terminal output in errors.
    fn execute(&self, request: HostRequest, context: &TaskContext) -> PluginResult<TaskEvent>;
}

#[derive(Clone)]
pub struct TaskContext {
    observations: Observations,
    pub(crate) completion: Completion,
    authority: Authority,
}

#[derive(Clone)]
pub(crate) struct Completion {
    pub id: u64,
    pub origin: Option<u64>,
    task: Task,
    wake: WakeHandler,
}

impl Completion {
    pub fn cancelled(&self) -> bool {
        self.task.cancelled.load(Ordering::Acquire)
    }
    fn notify(&self) {
        let handler = self.wake.lock().unwrap().clone();
        if let Some(handler) = handler {
            handler(self.id);
        }
    }
    pub fn finish(&self, event: TaskEvent) {
        let event = if self.cancelled() {
            TaskEvent::Cancelled
        } else if matches!(&event, TaskEvent::Completed {bytes,..} | TaskEvent::Output {bytes} if bytes.len() > MAX_TASK_BYTES)
        {
            TaskEvent::Failed {
                code: "output_limit".into(),
            }
        } else {
            event
        };
        // One wake per nonempty queue. Poll re-arms after each chunk.
        let mut output = self.task.output.lock().unwrap();
        let wake = output.chunks.is_empty() && output.result.is_none();
        output.result = Some(event);
        drop(output);
        if wake {
            self.notify();
        }
    }
}

impl TaskContext {
    /// Complete a request whose adapter returned Pending after installing a listener.
    pub fn finish(&self, event: TaskEvent) {
        self.completion.finish(event);
    }
    pub fn instance_id(&self) -> u64 {
        self.authority.instance_id()
    }
    pub fn is_active(&self) -> bool {
        !self.completion.cancelled() && self.authority.is_active()
    }
    pub fn reserve_observer(
        &self,
        session: &str,
        observer_id: &str,
    ) -> Option<(ObservationLease, futures::channel::oneshot::Receiver<()>)> {
        let mut sessions = self.observations.lock().unwrap();
        if sessions.len() >= 4 || sessions.contains_key(session) {
            return None;
        }
        let (tx, rx) = futures::channel::oneshot::channel();
        let state = Arc::new(Observation {
            id: observer_id.to_owned(),
            active: AtomicBool::new(true),
            cancelled: Mutex::new(Some(tx)),
        });
        self.completion.task.observer.set(state.clone()).ok()?;
        if !self.is_active() {
            return None;
        }
        sessions.insert(session.to_owned(), state);
        Some((
            ObservationLease {
                sessions: self.observations.clone(),
                session: session.to_owned(),
            },
            rx,
        ))
    }
    pub fn output(&self, request: &HostRequest, bytes: &[u8]) -> PluginResult<()> {
        self.check(request)?;
        let mut output = self.completion.task.output.lock().unwrap();
        if output.chunks.len() >= 64 || output.bytes + bytes.len() > MAX_TASK_BYTES {
            return Err(PluginError::new(
                ErrorCode::QueueFull,
                "Extension output consumer is too slow",
            ));
        }
        let wake = output.chunks.is_empty();
        output.bytes += bytes.len();
        output.chunks.push_back(bytes.to_vec());
        drop(output);
        if wake {
            self.completion.notify();
        }
        Ok(())
    }

    pub fn plugin_id(&self) -> String {
        self.authority.plugin_id()
    }
    pub fn check(&self, request: &HostRequest) -> PluginResult<()> {
        if self.completion.cancelled()
            || (matches!(request, HostRequest::TerminalWrite { .. })
                && self
                    .completion
                    .task
                    .observer
                    .get()
                    .is_some_and(|a| a.invalid()))
        {
            return Err(PluginError::new(
                ErrorCode::Cancelled,
                "Extension task cancelled",
            ));
        }
        self.authority.check(request)
    }
}

#[derive(Clone)]
struct Task {
    observer: Arc<std::sync::OnceLock<Arc<Observation>>>,
    cancels_observer: bool,
    cancelled: Arc<AtomicBool>,
    output: Arc<Mutex<OutputQueue>>,
}

struct Work {
    origin: Option<u64>,
    id: u64,
    request: HostRequest,
    task: Task,
}

pub struct TaskBroker {
    observations: Observations,
    adapter: Arc<dyn HostAdapter>,
    wake: WakeHandler,
    sender: Option<mpsc::SyncSender<Work>>,
    tasks: BTreeMap<u64, Task>,
    next: u64,
    authority: Authority,
}

impl TaskBroker {
    pub(crate) fn authority(&self) -> Authority {
        self.authority.clone()
    }
    pub fn new(authority: Authority, adapter: Arc<dyn HostAdapter>) -> Self {
        Self {
            adapter,
            observations: Default::default(),
            sender: None,
            tasks: BTreeMap::new(),
            next: 0,
            authority,
            wake: Arc::new(Mutex::new(None)),
        }
    }

    fn start_workers(&mut self) -> PluginResult<()> {
        if self.sender.is_some() {
            return Ok(());
        }
        let (sender, receiver) = mpsc::sync_channel::<Work>(MAX_TASKS);
        let receiver = Arc::new(Mutex::new(receiver));
        for _ in 0..2 {
            let observations = self.observations.clone();
            let receiver = receiver.clone();
            let authority = self.authority.clone();
            let adapter = self.adapter.clone();
            let wake = self.wake.clone();
            std::thread::Builder::new()
                .name("extension-io".into())
                .spawn(move || {
                    loop {
                        let work = match receiver.lock().unwrap().recv() {
                            Ok(work) => work,
                            Err(_) => break,
                        };
                        let context = TaskContext {
                            observations: observations.clone(),
                            authority: authority.clone(),
                            completion: Completion {
                                id: work.id,
                                origin: work.origin,
                                task: work.task,
                                wake: wake.clone(),
                            },
                        };
                        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            context.check(&work.request)?;
                            if let HostRequest::RequestPermissions { grants } = work.request {
                                return authority
                                    .request_permissions(grants, context.completion.clone());
                            }
                            adapter.execute(work.request, &context)
                        }));
                        let event = match result {
                            Ok(Ok(TaskEvent::Pending)) => continue,
                            Ok(Ok(event)) => event,
                            Ok(Err(error)) => TaskEvent::Failed {
                                code: format!("{:?}", error.code),
                            },
                            Err(_) => TaskEvent::Failed {
                                code: "adapter_fault".into(),
                            },
                        };
                        context.finish(event);
                    }
                })
                .map_err(|_| {
                    PluginError::new(
                        ErrorCode::Initialization,
                        "Cannot start extension I/O worker",
                    )
                })?;
        }
        self.sender = Some(sender);
        Ok(())
    }

    pub fn set_wake(&self, handler: Arc<dyn Fn(u64) + Send + Sync>) {
        *self.wake.lock().unwrap() = Some(handler);
    }

    pub fn submit(&mut self, request: HostRequest) -> PluginResult<u64> {
        self.submit_from(request, None)
    }
    pub(crate) fn submit_from(
        &mut self,
        request: HostRequest,
        origin: Option<u64>,
    ) -> PluginResult<u64> {
        self.authority.check_from(&request, origin)?;
        if self.tasks.len() >= MAX_TASKS {
            return Err(PluginError::new(
                ErrorCode::QueueFull,
                "Too many extension tasks",
            ));
        }
        self.start_workers()?;
        let observer = Arc::new(std::sync::OnceLock::new());
        let target = match &request {
            HostRequest::TerminalWrite { session, .. } => Some((session, None)),
            HostRequest::TerminalReadSince {
                session, cursor, ..
            }
            | HostRequest::TerminalWait {
                session, cursor, ..
            } => Some((session, Some(cursor))),
            _ => None,
        };
        // Cancelling a stale read must never stop a newer observer on this session.
        if let Some((session, cursor)) = target
            && let Some(state) = self.observations.lock().unwrap().get(&session.id)
            && cursor.is_none_or(|c| c.observer_id == state.id)
        {
            let _ = observer.set(state.clone());
        }
        let task = Task {
            observer,
            cancels_observer: matches!(
                request,
                HostRequest::TerminalObserve { .. }
                    | HostRequest::TerminalWait { .. }
                    | HostRequest::TerminalReadSince { .. }
            ),
            cancelled: Arc::new(AtomicBool::new(false)),
            output: Arc::new(Mutex::new(OutputQueue::default())),
        };
        self.sender
            .as_ref()
            .ok_or_else(missing)?
            .try_send(Work {
                origin,
                id: self.next + 1,
                request,
                task: task.clone(),
            })
            .map_err(|_| PluginError::new(ErrorCode::QueueFull, "Extension task queue is full"))?;
        self.next += 1;
        self.tasks.insert(self.next, task);
        Ok(self.next)
    }

    pub fn poll(&mut self, id: u64) -> PluginResult<TaskEvent> {
        if !self.authority.is_active() {
            self.cancel(id)?;
            self.tasks.remove(&id);
            return Ok(TaskEvent::Cancelled);
        }
        let task = self.tasks.get(&id).ok_or_else(missing)?;
        if task.cancelled.load(Ordering::Acquire) {
            self.tasks.remove(&id);
            return Ok(TaskEvent::Cancelled);
        }
        let mut output = task.output.lock().unwrap();
        if let Some(bytes) = output.chunks.pop_front() {
            output.bytes -= bytes.len();
            let buffered = !output.chunks.is_empty() || output.result.is_some();
            drop(output);
            if buffered {
                let handler = self.wake.lock().unwrap().clone();
                if let Some(wake) = handler {
                    wake(id);
                }
            }
            return Ok(TaskEvent::Output { bytes });
        }
        let event = output.result.take();
        drop(output);
        if let Some(event) = event {
            let event = if matches!(&event, TaskEvent::Completed { .. })
                && task.observer.get().is_some_and(|a| a.invalid())
            {
                TaskEvent::Cancelled
            } else {
                event
            };
            self.tasks.remove(&id);
            Ok(event)
        } else {
            Ok(TaskEvent::Pending)
        }
    }

    pub fn cancel(&self, id: u64) -> PluginResult<()> {
        let task = self.tasks.get(&id).ok_or_else(missing)?;
        task.cancelled.store(true, Ordering::Release);
        if task.cancels_observer
            && let Some(o) = task.observer.get()
        {
            o.invalidate();
        }
        self.authority.cancel_request(id);
        Ok(())
    }
}

impl Drop for TaskBroker {
    fn drop(&mut self) {
        for task in self.tasks.values() {
            task.cancelled.store(true, Ordering::Release);
        }
        for observer in self.observations.lock().unwrap().values() {
            observer.invalidate();
        }
        self.authority.revoke();
        self.sender.take();
    }
}

fn missing() -> PluginError {
    PluginError::new(ErrorCode::NotFound, "Extension task does not exist")
}

#[cfg(test)]
mod tests {
    use super::{HostAdapter, TaskBroker, TaskContext};
    use crate::authority::Authority;
    use nyaterm_core::plugins::PluginResult;
    use nyaterm_core::plugins::extension::{
        Authorization, Capability, Grant, HostRequest, Scope, SessionHandle, TaskEvent,
        TerminalCursor,
    };
    use std::{
        sync::{Arc, mpsc},
        time::Duration,
    };

    struct Deferred(mpsc::Sender<TaskContext>);

    impl HostAdapter for Deferred {
        fn execute(&self, _: HostRequest, context: &TaskContext) -> PluginResult<TaskEvent> {
            self.0.send(context.clone()).unwrap();
            Ok(TaskEvent::Pending)
        }
    }

    #[test]
    fn cancelled_stale_reads_do_not_stop_the_new_stream_and_takeover_fences_writes() {
        let session = SessionHandle {
            id: "device".into(),
            connection_id: None,
            generation: 0,
        };
        let capabilities = vec![Capability::TerminalRead, Capability::TerminalWrite];
        let grants = capabilities
            .iter()
            .map(|&capability| Grant {
                capability,
                scope: Scope::Connection {
                    id: session.id.clone(),
                },
            })
            .collect();
        let authority = Authority::new(
            capabilities,
            Authorization {
                plugin_id: "inspector".into(),
                source: "fixture".into(),
                grants,
            },
        );
        let (tx, rx) = mpsc::channel();
        let mut broker = TaskBroker::new(authority, Arc::new(Deferred(tx)));
        let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let observe = broker
            .submit(HostRequest::TerminalObserve {
                session: session.clone(),
            })
            .unwrap();
        let attached = next();
        let (lease, mut cancelled) = attached.reserve_observer(&session.id, "new").unwrap();
        let done = || TaskEvent::Completed {
            bytes: vec![],
            exit_code: None,
        };
        attached.finish(done());
        assert!(matches!(
            broker.poll(observe),
            Ok(TaskEvent::Completed { .. })
        ));

        let read = |token: &str| HostRequest::TerminalReadSince {
            session: session.clone(),
            cursor: TerminalCursor {
                observer_id: token.into(),
                offset: 0,
            },
            max_bytes: 64,
        };
        let stale = broker.submit(read("old")).unwrap();
        let _stale = next();
        broker.cancel(stale).unwrap();
        assert!(cancelled.try_recv().unwrap().is_none());

        let write = HostRequest::TerminalWrite {
            session: session.clone(),
            bytes: vec![1],
        };
        let _queued = broker.submit(write.clone()).unwrap();
        let queued = next();
        assert!(queued.check(&write).is_ok());
        let current = broker.submit(read("new")).unwrap();
        next().finish(done());
        drop(lease);
        assert!(cancelled.try_recv().unwrap().is_some());
        assert!(queued.check(&write).is_err());
        assert!(matches!(broker.poll(current), Ok(TaskEvent::Cancelled)));
    }

    #[test]
    fn coalesced_wakes_deliver_every_chunk_before_completion() {
        let authority = Authority::new(
            vec![Capability::Storage],
            Authorization {
                plugin_id: "test".into(),
                source: "fixture".into(),
                grants: vec![],
            },
        );
        let (tx, rx) = mpsc::channel();
        let mut broker = TaskBroker::new(authority, Arc::new(Deferred(tx)));
        let (wake, wakes) = mpsc::channel();
        broker.set_wake(Arc::new(move |task| wake.send(task).unwrap()));
        let request = HostRequest::StorageRead { key: "test".into() };
        let id = broker.submit(request.clone()).unwrap();
        let context = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        for i in 0..24 {
            context.output(&request, &[i]).unwrap();
        }
        context.finish(TaskEvent::Completed {
            bytes: vec![],
            exit_code: None,
        });
        for i in 0..24 {
            assert_eq!(wakes.try_recv().unwrap(), id);
            assert!(wakes.try_recv().is_err());
            assert!(matches!(broker.poll(id), Ok(TaskEvent::Output { bytes }) if bytes == [i]));
        }
        assert_eq!(wakes.try_recv().unwrap(), id);
        assert!(matches!(broker.poll(id), Ok(TaskEvent::Completed { .. })));
        assert!(wakes.try_recv().is_err());
    }
}
