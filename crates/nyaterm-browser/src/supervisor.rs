//! Process-wide admission and asynchronous lifetime ownership.
use crate::commands::CommandQueue;
use crate::process::{EventQueue, HelperError, RunningHelper, SpawnOptions};
use crate::profile::Profile;
use crate::protocol::{BrowserCommand, BrowserEvent};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

/// Live pages a process keeps when the caller names no budget.
///
/// Eight pages cover a few management consoles opened side by side without
/// letting a tab-collecting session turn into gigabytes of renderer processes.
pub const DEFAULT_LIVE_BUDGET: usize = 8;

/// The largest budget a caller may ask for.
///
/// A page is a WebView2 renderer (120–200 MB), so the ceiling is a memory
/// guard, not a product decision: sixteen is already about 2.5 GB of renderers
/// before any terminal work.
pub const MAX_LIVE_BUDGET: usize = 16;
struct Control {
    stop: AtomicBool,
    evicted: AtomicBool,
    finished: AtomicBool,
    state: Mutex<State>,
    wake: Condvar,
}
struct State {
    commands: CommandQueue,
    visible: bool,
    active: Instant,
}
fn registry() -> &'static Mutex<Vec<Weak<Control>>> {
    static REGISTRY: OnceLock<Mutex<Vec<Weak<Control>>>> = OnceLock::new();
    REGISTRY.get_or_init(Mutex::default)
}
fn admit(control: &Arc<Control>, limit: usize) -> Result<(), HelperError> {
    let limit = limit.clamp(1, MAX_LIVE_BUDGET);
    let mut registry = registry().lock().unwrap_or_else(|e| e.into_inner());
    registry.retain(|entry| {
        entry
            .upgrade()
            .is_some_and(|c| !c.finished.load(Ordering::Acquire))
    });
    if registry.len() >= limit {
        let victim = registry
            .iter()
            .filter_map(Weak::upgrade)
            .filter_map(|c| {
                let state = c.state.lock().unwrap_or_else(|e| e.into_inner());
                (!state.visible).then_some((state.active, c.clone()))
            })
            .min_by_key(|(active, _)| *active);
        if let Some((_, victim)) = victim {
            victim.evicted.store(true, Ordering::Release);
            victim.stop.store(true, Ordering::Release);
            victim.wake.notify_one();
        }
        // A slot is not released until its process tree has actually exited.
        return Err(HelperError::Budget);
    }
    registry.push(Arc::downgrade(control));
    Ok(())
}

/// A nonblocking UI handle. The worker exclusively owns spawn, watchdog and reap.
pub struct BrowserHelper {
    control: Arc<Control>,
    queue: Arc<EventQueue>,
}
impl BrowserHelper {
    fn admitted(limit: usize) -> Result<(Arc<Control>, Arc<EventQueue>), HelperError> {
        let control = Arc::new(Control {
            stop: AtomicBool::new(false),
            evicted: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            state: Mutex::new(State {
                commands: CommandQueue::default(),
                visible: true,
                active: Instant::now(),
            }),
            wake: Condvar::new(),
        });
        admit(&control, limit)?;
        let queue = Arc::new(EventQueue::default());
        Ok((control, queue))
    }

    pub fn spawn(path: &Path, options: SpawnOptions) -> Result<Self, HelperError> {
        Self::spawn_managed(path, options, None, Arc::new(()))
    }

    /// Spawns a helper that counts against the caller's live-page budget.
    ///
    /// The budget is per spawn rather than process-wide state: the desktop owns
    /// the setting, and admission is the only place that has to know it.
    pub fn spawn_with_budget(
        path: &Path,
        options: SpawnOptions,
        budget: usize,
    ) -> Result<Self, HelperError> {
        Self::spawn_managed_with_budget(path, options, None, Arc::new(()), budget)
    }

    pub fn spawn_managed(
        path: &Path,
        options: SpawnOptions,
        profile: Option<Profile>,
        lease: Arc<dyn Send + Sync>,
    ) -> Result<Self, HelperError> {
        Self::spawn_managed_with_budget(path, options, profile, lease, DEFAULT_LIVE_BUDGET)
    }

    pub fn spawn_managed_with_budget(
        path: &Path,
        options: SpawnOptions,
        profile: Option<Profile>,
        lease: Arc<dyn Send + Sync>,
        budget: usize,
    ) -> Result<Self, HelperError> {
        let (control, queue) = Self::admitted(budget)?;
        let worker_control = control.clone();
        let worker_queue = queue.clone();
        let path = path.to_path_buf();
        std::thread::Builder::new()
            .name("nyaterm-browser-supervisor".into())
            .spawn(move || {
                // Keep component and profile leases until the running helper is reaped.
                let _lease = lease;
                let result = (|| {
                    let _profile_runtime = profile.as_ref().map(Profile::runtime_guard);
                    if worker_control.stop.load(Ordering::Acquire) {
                        return Ok(());
                    }
                    if let Some(profile) = &profile {
                        profile.prepare()?;
                    }
                    let mut helper = RunningHelper::spawn(&path, options, worker_queue.clone())?;
                    let start = Instant::now();
                    let mut ping = start;
                    loop {
                        if worker_control.stop.load(Ordering::Acquire) || worker_queue.is_closed() {
                            break;
                        }
                        if !helper.poll_exit() {
                            break;
                        }
                        let age = worker_queue.last_event_age();
                        if age.is_some_and(|age| age > Duration::from_secs(20))
                            || (!worker_queue.ready() && start.elapsed() > Duration::from_secs(30))
                        {
                            worker_queue.push(BrowserEvent::Fatal {
                                code: "watchdog".into(),
                                message: "Browser helper stopped responding".into(),
                            });
                            break;
                        }
                        let mut state = worker_control
                            .state
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        while let Some(batch) = state.commands.pop() {
                            helper.send_batch(batch)?;
                        }
                        if ping.elapsed() >= Duration::from_secs(5) {
                            helper.send(BrowserCommand::Ping {
                                seq: start.elapsed().as_secs(),
                            })?;
                            ping = Instant::now();
                        }
                        let _ = worker_control
                            .wake
                            .wait_timeout(state, Duration::from_millis(100));
                    }
                    helper.shutdown();
                    Ok::<(), HelperError>(())
                })();
                if let Err(error) = result {
                    worker_queue.push(BrowserEvent::Fatal {
                        code: "supervisor".into(),
                        message: error.to_string(),
                    });
                }
                worker_queue.close();
                worker_control.finished.store(true, Ordering::Release);
            })
            .map_err(HelperError::Spawn)?;
        Ok(Self { control, queue })
    }

    /// Hosts the webview inside this process instead of a helper executable.
    ///
    /// macOS only: an NSView cannot be shared between processes, so WKWebView
    /// lives here while everything else — admission, budget, event queue,
    /// watchdog semantics — stays identical. The worker pumps commands onto
    /// the main queue and keeps a heartbeat flowing; the webview is created
    /// and torn down on the main thread, where WebKit requires it. Call this
    /// entry point on AppKit's main thread while the parent view is still live;
    /// it retains the parent before scheduling any background work.
    #[cfg(target_os = "macos")]
    pub fn spawn_in_process(
        options: SpawnOptions,
        profile: Option<Profile>,
        lease: Arc<dyn Send + Sync>,
    ) -> Result<Self, HelperError> {
        Self::spawn_in_process_with_budget(options, profile, lease, DEFAULT_LIVE_BUDGET)
    }

    #[cfg(target_os = "macos")]
    pub fn spawn_in_process_with_budget(
        options: SpawnOptions,
        profile: Option<Profile>,
        lease: Arc<dyn Send + Sync>,
        budget: usize,
    ) -> Result<Self, HelperError> {
        // Even callers without a retained tab profile get a unique ephemeral
        // store whose final reference is released after host disposal.
        let profile = profile.unwrap_or_default();
        let mut options = options;
        options.user_data_dir = profile.path().to_owned();
        // Retain before returning to GPUI: the containing window may close
        // before the worker's first dispatch to the main queue is serviced.
        let parent = crate::host_macos::ParentLease::retain(options.parent)?;
        let (control, queue) = Self::admitted(budget)?;
        let worker_control = control.clone();
        let worker_queue = queue.clone();
        std::thread::Builder::new()
            .name("nyaterm-browser-host".into())
            .spawn(move || {
                // Keep component and profile leases until the host is gone.
                let _lease = lease;
                let _parent = parent;
                let _profile_runtime = profile.runtime_guard();
                let host_pointer = crate::host_macos::create(&options, worker_queue.clone());
                if host_pointer != 0 {
                    let mut heartbeat = Instant::now();
                    loop {
                        if worker_control.stop.load(Ordering::Acquire) || worker_queue.is_closed() {
                            break;
                        }
                        // Apply queued commands in arrival order; `exec_sync`
                        // against the main queue keeps them ordered, and a
                        // wedged main run loop shows up as heartbeat silence.
                        let commands: Vec<BrowserCommand> = {
                            let mut state = worker_control
                                .state
                                .lock()
                                .unwrap_or_else(|e| e.into_inner());
                            let mut commands = Vec::new();
                            while let Some(batch) = state.commands.pop() {
                                commands.extend(batch.into_commands());
                            }
                            commands
                        };
                        for command in commands {
                            if matches!(command, BrowserCommand::Shutdown) {
                                worker_control.stop.store(true, Ordering::Release);
                                break;
                            }
                            crate::host_macos::apply(host_pointer, command);
                        }
                        if worker_control.stop.load(Ordering::Acquire) {
                            break;
                        }
                        if heartbeat.elapsed() >= Duration::from_secs(5) {
                            worker_queue.push(BrowserEvent::Heartbeat);
                            heartbeat = Instant::now();
                        }
                        let state = worker_control
                            .state
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        let _ = worker_control
                            .wake
                            .wait_timeout(state, Duration::from_millis(100));
                    }
                }
                if host_pointer != 0 {
                    crate::host_macos::dispose(host_pointer);
                }
                worker_queue.close();
                worker_control.finished.store(true, Ordering::Release);
            })
            .map_err(HelperError::Spawn)?;
        Ok(Self { control, queue })
    }
    pub fn send(&self, command: BrowserCommand) -> Result<(), HelperError> {
        if self.control.stop.load(Ordering::Acquire) || self.queue.is_closed() {
            return Err(HelperError::Closed);
        }
        let mut state = self.control.state.lock().unwrap_or_else(|e| e.into_inner());
        let visibility = match &command {
            BrowserCommand::SetVisible { visible } => Some(*visible),
            _ => None,
        };
        if state.commands.push(command.into()).is_err() {
            self.queue.push(BrowserEvent::Fatal {
                code: "command_overflow".into(),
                message: "Browser command queue overflow".into(),
            });
            self.control.stop.store(true, Ordering::Release);
            return Err(HelperError::Closed);
        }
        if let Some(visible) = visibility {
            state.visible = visible;
            if visible {
                state.active = Instant::now();
            }
        }
        self.control.wake.notify_one();
        Ok(())
    }
    pub fn drain_events(&self) -> Vec<BrowserEvent> {
        self.queue.drain()
    }
    pub fn set_waker(&self, waker: Arc<dyn Fn() + Send + Sync>) {
        self.queue.set_waker(waker);
    }
    pub fn is_ready(&self) -> bool {
        self.queue.ready()
    }
    pub fn is_closed(&self) -> bool {
        self.queue.is_closed()
    }
    pub fn was_evicted(&self) -> bool {
        self.control.evicted.load(Ordering::Acquire)
    }
    pub fn silence(&self) -> Option<Duration> {
        self.queue.last_event_age()
    }
    pub fn dropped_events(&self) -> u64 {
        self.queue.dropped()
    }
    pub fn poll_exit(&mut self) -> bool {
        !self.control.finished.load(Ordering::Acquire)
    }
    /// Requests shutdown without waiting on the calling thread.
    pub fn shutdown(&mut self) {
        self.control.stop.store(true, Ordering::Release);
        self.control.wake.notify_one();
    }
}
impl Drop for BrowserHelper {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use crate::commands::CommandQueue;
    use crate::process::HelperError;
    use crate::supervisor::{Control, MAX_LIVE_BUDGET, State, admit};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::{Duration, Instant};
    fn control(active: Instant) -> Arc<Control> {
        Arc::new(Control {
            stop: AtomicBool::new(false),
            evicted: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            state: Mutex::new(State {
                commands: CommandQueue::default(),
                visible: true,
                active,
            }),
            wake: Condvar::new(),
        })
    }
    #[test]
    fn global_budget_includes_starting_and_reaping_and_evicts_only_hidden_lru() {
        // The budget is a parameter now, so this test states the limit it
        // exercises instead of relying on a crate-wide constant.
        let limit = 4;
        let start = Instant::now();
        let controls: Vec<_> = (0..limit)
            .map(|i| control(start + Duration::from_secs(i as u64)))
            .collect();
        for control in &controls {
            admit(control, limit).unwrap();
        }
        let next = control(start);
        assert!(matches!(admit(&next, limit), Err(HelperError::Budget)));
        assert!(controls.iter().all(|c| !c.stop.load(Ordering::Acquire)));
        for c in &controls[1..3] {
            c.state.lock().unwrap().visible = false;
        }
        assert!(matches!(admit(&next, limit), Err(HelperError::Budget)));
        assert!(controls[1].evicted.load(Ordering::Acquire));
        assert!(!controls[2].evicted.load(Ordering::Acquire));
        assert!(
            matches!(admit(&next, limit), Err(HelperError::Budget)),
            "reaping retains the slot"
        );
        controls[1].finished.store(true, Ordering::Release);
        admit(&next, limit).unwrap();
        for c in controls.iter().chain(std::iter::once(&next)) {
            c.finished.store(true, Ordering::Release);
        }

        // Same registry, so the ceiling case runs here rather than in a second
        // test that could race this one: a budget of `usize::MAX` still behaves
        // as the documented ceiling.
        let ceiling: Vec<_> = (0..=MAX_LIVE_BUDGET)
            .map(|i| control(start + Duration::from_secs(i as u64)))
            .collect();
        for c in &ceiling[..MAX_LIVE_BUDGET] {
            admit(c, usize::MAX).unwrap();
        }
        assert!(matches!(
            admit(&ceiling[MAX_LIVE_BUDGET], usize::MAX),
            Err(HelperError::Budget)
        ));
        for c in ceiling {
            c.finished.store(true, Ordering::Release);
        }
    }
}
