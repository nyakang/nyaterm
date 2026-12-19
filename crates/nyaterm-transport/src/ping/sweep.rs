//! 批量并发扫描调度。
//!
//! 固定大小线程池 + mpsc channel 派发任务，
//! 每个目标完成后立即通过回调上报结果，无需等整批结束。
//! 支持一次性扫描和持续循环扫描两种模式。

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::Instant;

use super::platform::ping_one;

// ============================================================================
// 结果类型
// ============================================================================

/// 单个目标的 Ping 结果
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PingResult {
    pub ip: String,
    pub success: bool,
    pub latency_ms: Option<u64>,
    /// Why no attempt could be made (unresolvable name, refused socket). A
    /// plain timeout leaves this empty: silence is an answer, not an error.
    pub error: Option<String>,
}

/// 一轮扫描结束事件
#[derive(Clone, Debug)]
pub struct PingRoundDone {
    pub elapsed_ms: u64,
}

/// 批量一次性扫描全部完成事件
#[derive(Clone, Debug)]
pub struct PingBatchDone {
    pub total: usize,
}

/// 统一事件枚举
#[derive(Clone, Debug)]
pub enum PingEvent {
    Result(PingResult),
    RoundDone(PingRoundDone),
    BatchDone(PingBatchDone),
}

// ============================================================================
// 并发调度
// ============================================================================

fn effective_workers(concurrency: u32, target_count: usize) -> usize {
    let workers = if concurrency == 0 {
        get_recommended_concurrency()
    } else {
        concurrency
    } as usize;
    workers.min(target_count.max(1))
}

/// A stop must wake both the coordinator and workers sleeping between attempts.
#[derive(Default)]
struct Cancellation {
    cancelled: Mutex<bool>,
    wake: Condvar,
}

impl Cancellation {
    fn cancel(&self) {
        *self.cancelled.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.wake.notify_all();
    }

    fn cancelled(&self) -> bool {
        *self.cancelled.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wait(&self, millis: u64) -> bool {
        let guard = self.cancelled.lock().unwrap_or_else(|e| e.into_inner());
        let (cancelled, _) = self
            .wake
            .wait_timeout_while(guard, std::time::Duration::from_millis(millis), |flag| {
                !*flag
            })
            .unwrap_or_else(|e| e.into_inner());
        *cancelled
    }
}

/// 每个目标执行 count 次 ping，聚合：
/// success = 至少一次通；latency_ms = 成功次均值
///
/// `interval_ms` 是相邻两次探测之间的等待，对应系统 ping 的 `-i`。
fn ping_target_aggregated(
    target: &str,
    count: u32,
    interval_ms: u64,
    timeout_ms: u64,
    data_size: u32,
    stop: &Cancellation,
) -> PingResult {
    let count = count.max(1);
    let mut total_latency: u64 = 0;
    let mut success_count: u32 = 0;
    let mut error: Option<String> = None;

    for c in 0..count {
        match ping_one(target, timeout_ms, data_size) {
            Ok(Some(lat)) => {
                success_count += 1;
                total_latency += lat;
            }
            Ok(None) => {}
            Err(message) => error = Some(message),
        }
        if c + 1 < count && stop.wait(interval_ms.max(1)) {
            break;
        }
    }

    aggregate_result(target, success_count, total_latency, error)
}

/// One answered attempt makes the target reachable, so an error from another
/// attempt is only reported when nothing answered at all.
fn aggregate_result(
    target: &str,
    success_count: u32,
    total_latency: u64,
    error: Option<String>,
) -> PingResult {
    let success = success_count > 0;
    PingResult {
        ip: target.to_string(),
        success,
        latency_ms: success.then(|| total_latency / u64::from(success_count)),
        error: if success { None } else { error },
    }
}

/// 执行一轮并发 ping。每个目标完成后立即通过 `on_result` 上报。
fn run_ping_round(
    targets: Arc<Vec<String>>,
    workers: usize,
    config: &PingSweepConfig,
    stop: Arc<Cancellation>,
    on_result: Arc<dyn Fn(PingResult) + Send + Sync>,
) {
    // One shared cursor hands out target indices, so each target is probed
    // exactly once regardless of how the workers interleave.
    let next = Arc::new(AtomicUsize::new(0));

    let handles: Vec<_> = (0..workers)
        .map(|_| {
            let targets = Arc::clone(&targets);
            let next = Arc::clone(&next);
            let stop = stop.clone();
            let config = config.clone();
            let on_result = Arc::clone(&on_result);

            std::thread::spawn(move || {
                loop {
                    if stop.cancelled() {
                        break;
                    }
                    let Some(target) = targets.get(next.fetch_add(1, Ordering::SeqCst)) else {
                        break;
                    };
                    on_result(ping_target_aggregated(
                        target,
                        config.count,
                        config.interval_ms,
                        config.timeout_ms,
                        config.data_size,
                        &stop,
                    ));
                }
            })
        })
        .collect();

    for handle in handles {
        let _ = handle.join();
    }
}

pub fn get_recommended_concurrency() -> u32 {
    std::thread::available_parallelism()
        .map(|n| n.get() as u32 * 4)
        .unwrap_or(8)
}

// ============================================================================
// PingSweepRunner
// ============================================================================

/// 启动配置
#[derive(Clone, Debug)]
pub struct PingSweepConfig {
    pub timeout_ms: u64,
    pub data_size: u32,
    pub concurrency: u32,
    pub interval_ms: u64,
    pub count: u32,
}

impl Default for PingSweepConfig {
    fn default() -> Self {
        Self {
            timeout_ms: 1000,
            data_size: 32,
            concurrency: get_recommended_concurrency(),
            // Shared by the repeat gap inside one target and the gap between
            // continuous rounds; 1s matches the system ping default.
            interval_ms: 1000,
            count: 1,
        }
    }
}

impl PingSweepConfig {
    pub const MIN_COUNT: u32 = 1;
    pub const MAX_COUNT: u32 = 20;
    pub const MIN_INTERVAL_MS: u64 = 100;
    pub const MAX_INTERVAL_MS: u64 = 60_000;
    pub const MIN_TIMEOUT_MS: u64 = 100;
    pub const MAX_TIMEOUT_MS: u64 = 60_000;
    pub const MIN_CONCURRENCY: u32 = 1;
    pub const MAX_CONCURRENCY: u32 = 256;
    pub const MIN_DATA_SIZE: u32 = 0;
    /// Largest payload every supported platform accepts: the Unix path caps at
    /// 1472 bytes and Windows stores the size in a `u16`.
    pub const MAX_DATA_SIZE: u32 = 1400;

    /// Clamp every field into the range the spawner and the platform probes can
    /// honor. Applied by [`PingSweepRunner::start`] so callers cannot pass a
    /// value the worker would silently ignore or fail on.
    pub fn sanitized(mut self) -> Self {
        self.count = self.count.clamp(Self::MIN_COUNT, Self::MAX_COUNT);
        self.interval_ms = self
            .interval_ms
            .clamp(Self::MIN_INTERVAL_MS, Self::MAX_INTERVAL_MS);
        self.timeout_ms = self
            .timeout_ms
            .clamp(Self::MIN_TIMEOUT_MS, Self::MAX_TIMEOUT_MS);
        self.data_size = self
            .data_size
            .clamp(Self::MIN_DATA_SIZE, Self::MAX_DATA_SIZE);
        self.concurrency = if self.concurrency == 0 {
            get_recommended_concurrency()
        } else {
            self.concurrency
                .clamp(Self::MIN_CONCURRENCY, Self::MAX_CONCURRENCY)
        };
        self
    }
}

/// 批量并发扫描 Runner。
///
/// Desktop 侧持有唯一实例，通过 `take_events()` 定时 drain 事件，
/// 通过 `stop()` 取消当前任务。
pub struct PingSweepRunner {
    rx: Mutex<mpsc::Receiver<PingEvent>>,
    stop: Arc<Cancellation>,
    running: Arc<AtomicBool>,
    join_handles: Mutex<Vec<std::thread::JoinHandle<()>>>,
}

impl PingSweepRunner {
    pub fn start(
        targets: Vec<String>,
        config: PingSweepConfig,
        continuous: bool,
    ) -> Result<Self, String> {
        if targets.is_empty() {
            return Err("IP list is empty".to_string());
        }

        // Every caller goes through the same clamp, so the worker never runs
        // with a value outside the supported range.
        let config = config.sanitized();

        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(Cancellation::default());
        let running = Arc::new(AtomicBool::new(true));
        let workers = effective_workers(config.concurrency, targets.len());
        let targets_arc = Arc::new(targets);

        let stop_for_loop = Arc::clone(&stop);
        let running_for_loop = Arc::clone(&running);

        // Both modes report each target through the same sink; only the round
        // bookkeeping around it differs.
        let on_result: Arc<dyn Fn(PingResult) + Send + Sync> = {
            let tx = tx.clone();
            Arc::new(move |res: PingResult| {
                let _ = tx.send(PingEvent::Result(res));
            })
        };

        let join_handle = std::thread::spawn(move || {
            if continuous {
                let interval = config.interval_ms;
                while !stop_for_loop.cancelled() {
                    let round_start = Instant::now();

                    run_ping_round(
                        Arc::clone(&targets_arc),
                        workers,
                        &config,
                        Arc::clone(&stop_for_loop),
                        Arc::clone(&on_result),
                    );

                    let round_elapsed = round_start.elapsed().as_millis() as u64;
                    let _ = tx.send(PingEvent::RoundDone(PingRoundDone {
                        elapsed_ms: round_elapsed,
                    }));

                    if stop_for_loop.wait(interval) {
                        break;
                    }
                }
            } else {
                let round_start = Instant::now();

                run_ping_round(
                    Arc::clone(&targets_arc),
                    workers,
                    &config,
                    Arc::clone(&stop_for_loop),
                    Arc::clone(&on_result),
                );

                // A one-shot scan is still one round: report its elapsed time so
                // the window's elapsed clock is not stuck at 0.
                let _ = tx.send(PingEvent::RoundDone(PingRoundDone {
                    elapsed_ms: round_start.elapsed().as_millis() as u64,
                }));

                let _ = tx.send(PingEvent::BatchDone(PingBatchDone {
                    total: targets_arc.len(),
                }));
            }

            running_for_loop.store(false, Ordering::SeqCst);
        });

        let runner = Self {
            rx: Mutex::new(rx),
            stop,
            running,
            join_handles: Mutex::new(vec![join_handle]),
        };

        Ok(runner)
    }

    /// 取消任务，并唤醒仍在等待的线程。
    pub fn stop(&self) {
        self.stop.cancel();
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    /// 非阻塞 drain 所有可用事件（由 desktop PUMP_INTERVAL 定时调用）。
    pub fn take_events(&self) -> Vec<PingEvent> {
        let mut events = Vec::new();
        if let Ok(lock) = self.rx.lock() {
            while let Ok(event) = lock.try_recv() {
                events.push(event);
            }
        }
        events
    }
}

impl Drop for PingSweepRunner {
    fn drop(&mut self) {
        self.stop.cancel();
        if let Ok(mut handles) = self.join_handles.lock() {
            for h in handles.drain(..) {
                let _ = h.join();
            }
        }
    }
}

// ============================================================================
// 测试
// ============================================================================

#[cfg(test)]
mod tests {
    use super::{PingEvent, PingSweepConfig, PingSweepRunner, aggregate_result, effective_workers};
    use std::time::Instant;

    #[test]
    fn an_error_is_reported_only_when_no_attempt_answered() {
        let failed = aggregate_result("host", 0, 0, Some("no such host".to_string()));
        assert!(!failed.success);
        assert_eq!(failed.latency_ms, None);
        assert_eq!(failed.error.as_deref(), Some("no such host"));

        let answered = aggregate_result("host", 2, 30, Some("transient".to_string()));
        assert!(answered.success);
        assert_eq!(answered.latency_ms, Some(15));
        assert_eq!(answered.error, None);

        let silent = aggregate_result("host", 0, 0, None);
        assert!(!silent.success);
        assert_eq!(silent.error, None);
    }

    #[test]
    fn cancellation_wakes_waiters_and_remains_set() {
        let stop = std::sync::Arc::new(super::Cancellation::default());
        let waiter = stop.clone();
        let thread = std::thread::spawn(move || waiter.wait(5000));
        stop.cancel();
        assert!(thread.join().unwrap());
        assert!(stop.wait(1));
    }

    #[test]
    fn recommended_workers_caps_to_target_count() {
        assert_eq!(effective_workers(32, 10), 10);
        assert_eq!(effective_workers(2, 100), 2);
    }

    #[test]
    fn empty_targets_rejected() {
        assert!(PingSweepRunner::start(vec![], PingSweepConfig::default(), false,).is_err());
    }

    #[test]
    fn one_target_runs_to_completion() {
        let target = "127.0.0.1".to_string();
        let runner = PingSweepRunner::start(
            vec![target.clone()],
            PingSweepConfig {
                timeout_ms: 1000,
                data_size: 32,
                concurrency: 1,
                interval_ms: 100,
                count: 1,
            },
            false,
        )
        .unwrap();

        let mut results = Vec::new();
        let mut batch_done = false;
        let mut round_elapsed: Option<u64> = None;
        // Drain events until runner finishes
        let start = Instant::now();
        while start.elapsed() < std::time::Duration::from_secs(3) {
            for event in runner.take_events() {
                match event {
                    PingEvent::Result(r) => results.push(r),
                    PingEvent::BatchDone(_) => {
                        batch_done = true;
                    }
                    PingEvent::RoundDone(e) => round_elapsed = Some(e.elapsed_ms),
                }
            }
            if batch_done {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        assert!(batch_done, "BatchDone event should be received");
        assert!(
            round_elapsed.is_some(),
            "a one-shot scan must report its round elapsed time"
        );
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].ip, target);
        // Some containers deny both ping sockets and the raw socket fallback.
        // Only an explicit permission denial changes the expected result.
        #[cfg(unix)]
        {
            use socket2::{Domain, Protocol, Socket, Type};
            if [Type::DGRAM, Type::RAW].into_iter().all(|kind| {
                matches!(
                    Socket::new(Domain::IPV4, kind, Some(Protocol::ICMPV4)),
                    Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied
                )
            }) {
                assert!(!results[0].success);
                assert_eq!(results[0].latency_ms, None);
                return;
            }
        }
        assert!(results[0].success, "loopback should be reachable");
        assert!(results[0].latency_ms.is_some());
    }

    #[test]
    fn config_is_clamped_to_supported_ranges() {
        let clamped = PingSweepConfig {
            timeout_ms: 1,
            data_size: u32::MAX,
            concurrency: 0,
            interval_ms: 1,
            count: 999,
        }
        .sanitized();

        assert_eq!(clamped.count, PingSweepConfig::MAX_COUNT);
        assert_eq!(clamped.interval_ms, PingSweepConfig::MIN_INTERVAL_MS);
        assert_eq!(clamped.timeout_ms, PingSweepConfig::MIN_TIMEOUT_MS);
        assert_eq!(clamped.data_size, PingSweepConfig::MAX_DATA_SIZE);
        assert!(clamped.concurrency >= PingSweepConfig::MIN_CONCURRENCY);
        assert!(clamped.concurrency <= PingSweepConfig::MAX_CONCURRENCY);
    }
}
