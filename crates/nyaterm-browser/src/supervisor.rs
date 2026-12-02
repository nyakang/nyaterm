//! Process-wide admission and asynchronous lifetime ownership.
use crate::process::{EventQueue, HelperError, RunningHelper, SpawnOptions};
use crate::profile::Profile;
use crate::protocol::{BrowserCommand, BrowserEvent};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

const LIMIT: usize = 4;
struct Control {
    stop: AtomicBool,
    evicted: AtomicBool,
    finished: AtomicBool,
    state: Mutex<State>,
    wake: Condvar,
}
struct State {
    commands: VecDeque<BrowserCommand>,
    visible: bool,
    active: Instant,
}
fn registry() -> &'static Mutex<Vec<Weak<Control>>> {
    static REGISTRY: OnceLock<Mutex<Vec<Weak<Control>>>> = OnceLock::new();
    REGISTRY.get_or_init(Mutex::default)
}
fn admit(control: &Arc<Control>) -> Result<(), HelperError> {
    let mut registry = registry().lock().unwrap_or_else(|e| e.into_inner());
    registry.retain(|entry| {
        entry
            .upgrade()
            .is_some_and(|c| !c.finished.load(Ordering::Acquire))
    });
    if registry.len() >= LIMIT {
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
    pub fn spawn(path: &Path, options: SpawnOptions) -> Result<Self, HelperError> {
        Self::spawn_managed(path, options, None, Arc::new(()))
    }
    pub fn spawn_managed(
        path: &Path,
        options: SpawnOptions,
        profile: Option<Profile>,
        lease: Arc<dyn Send + Sync>,
    ) -> Result<Self, HelperError> {
        let control = Arc::new(Control {
            stop: AtomicBool::new(false),
            evicted: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            state: Mutex::new(State {
                commands: VecDeque::new(),
                visible: true,
                active: Instant::now(),
            }),
            wake: Condvar::new(),
        });
        admit(&control)?;
        let queue = Arc::new(EventQueue::default());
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
                        for command in state.commands.drain(..) {
                            helper.send(command)?;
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
    pub fn send(&self, command: BrowserCommand) -> Result<(), HelperError> {
        if self.control.stop.load(Ordering::Acquire) || self.queue.is_closed() {
            return Err(HelperError::Closed);
        }
        let mut state = self.control.state.lock().unwrap_or_else(|e| e.into_inner());
        if let BrowserCommand::SetVisible { visible } = &command {
            state.visible = *visible;
            if *visible {
                state.active = Instant::now();
            }
        }
        // Coalesce only adjacent presentation commands; never move a viewport
        // mutation across Initialize/Navigate or another ordered command.
        if let Some(last) = state.commands.back_mut() {
            if matches!(
                (&*last, &command),
                (
                    BrowserCommand::SetBounds { .. },
                    BrowserCommand::SetBounds { .. }
                ) | (
                    BrowserCommand::SetVisible { .. },
                    BrowserCommand::SetVisible { .. }
                )
            ) {
                *last = command;
                return Ok(());
            }
        }
        if state.commands.len() >= 64 {
            self.queue.push(BrowserEvent::Fatal {
                code: "command_overflow".into(),
                message: "Browser command queue overflow".into(),
            });
            self.control.stop.store(true, Ordering::Release);
            return Err(HelperError::Closed);
        }
        state.commands.push_back(command);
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
    use crate::process::HelperError;
    use crate::supervisor::{Control, State, admit};
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::{Duration, Instant};
    fn control(active: Instant) -> Arc<Control> {
        Arc::new(Control {
            stop: AtomicBool::new(false),
            evicted: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            state: Mutex::new(State {
                commands: VecDeque::new(),
                visible: true,
                active,
            }),
            wake: Condvar::new(),
        })
    }
    #[test]
    fn global_budget_includes_starting_and_reaping_and_evicts_only_hidden_lru() {
        let start = Instant::now();
        let controls: Vec<_> = (0..4)
            .map(|i| control(start + Duration::from_secs(i)))
            .collect();
        for control in &controls {
            admit(control).unwrap();
        }
        let next = control(start);
        assert!(matches!(admit(&next), Err(HelperError::Budget)));
        assert!(controls.iter().all(|c| !c.stop.load(Ordering::Acquire)));
        for c in &controls[1..3] {
            c.state.lock().unwrap().visible = false;
        }
        assert!(matches!(admit(&next), Err(HelperError::Budget)));
        assert!(controls[1].evicted.load(Ordering::Acquire));
        assert!(!controls[2].evicted.load(Ordering::Acquire));
        assert!(
            matches!(admit(&next), Err(HelperError::Budget)),
            "reaping retains the slot"
        );
        controls[1].finished.store(true, Ordering::Release);
        admit(&next).unwrap();
        for c in controls.iter().chain(std::iter::once(&next)) {
            c.finished.store(true, Ordering::Release);
        }
    }
}
