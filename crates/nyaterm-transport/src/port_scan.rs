//! Single-host TCP port scan.
//!
//! This is the port scan tool's worker; the host scan in `host_scan` stays the
//! multi-host discovery sweep. Both reuse [`crate::tcp_probe`], so a port is
//! classified the same way by either tool.
//!
//! One host means one flat task list of ports and a fixed worker pool. Results
//! are published in batches: a full-range scan would otherwise push 65 535
//! events through a 200 ms UI pump, and the desktop only needs the states to
//! fold them into rows.

use std::net::{Ipv4Addr, SocketAddr, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use nyaterm_core::models::port_scan::{
    DEFAULT_CONNECT_TIMEOUT_MS, MAX_CONCURRENCY, MAX_CONNECT_TIMEOUT_MS, MIN_CONCURRENCY,
    MIN_CONNECT_TIMEOUT_MS,
};

use crate::ping::get_recommended_concurrency;
use crate::tcp_probe::{PortState, probe_port};

/// Worker count used when the settings leave it unset (`0`).
///
/// Deliberately the same expression as [`crate::host_scan::HostScanConfig::default`],
/// so the two scan tools put the same load on the network from the same machine
/// instead of drifting apart.
pub fn recommended_concurrency() -> u32 {
    get_recommended_concurrency().saturating_mul(2)
}

/// Whole-run budget. The worst case (every port silently dropped) would
/// otherwise take a multiple of the probe timeout, so the run gives up and the
/// window reports it stopped.
pub const SCAN_DEADLINE: Duration = Duration::from_secs(300);
/// A batch is published when it holds this many results...
const BATCH_ENTRIES: usize = 128;
/// ...or when this long has passed with results still pending.
const BATCH_INTERVAL: Duration = Duration::from_millis(200);

/// Configuration for one port scan run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortScanConfig {
    pub connect_timeout_ms: u64,
    pub concurrency: u32,
}

impl Default for PortScanConfig {
    fn default() -> Self {
        Self {
            connect_timeout_ms: DEFAULT_CONNECT_TIMEOUT_MS,
            concurrency: recommended_concurrency(),
        }
    }
}

impl PortScanConfig {
    /// Clamp every field into the range the worker pool and the probes honour.
    /// `0` means "not chosen yet" in both fields, which is what a settings
    /// document written before the field existed decodes to.
    pub fn sanitized(mut self) -> Self {
        if self.connect_timeout_ms == 0 {
            self.connect_timeout_ms = DEFAULT_CONNECT_TIMEOUT_MS;
        }
        self.connect_timeout_ms = self
            .connect_timeout_ms
            .clamp(MIN_CONNECT_TIMEOUT_MS, MAX_CONNECT_TIMEOUT_MS);
        if self.concurrency == 0 {
            self.concurrency = recommended_concurrency();
        }
        self.concurrency = self.concurrency.clamp(MIN_CONCURRENCY, MAX_CONCURRENCY);
        self
    }
}

/// Everything a port scan run publishes.
///
/// [`Self::Failed`] is terminal: it replaces [`Self::Done`] when the run could
/// not start, so a consumer never has to pair the two.
#[derive(Clone, Debug)]
pub enum PortScanEvent {
    /// The host was resolved and the run starts against `host`.
    Resolved {
        host: Ipv4Addr,
        total: u16,
    },
    /// A batch of probed ports. Arrival order, not port order.
    Ports {
        entries: Vec<(u16, PortState)>,
    },
    /// The run ended. `stopped` is set when the user stopped it or the run
    /// budget expired before every port was probed; `timed_out` singles out the
    /// second case, where the table is incomplete through no choice of the user.
    Done {
        stopped: bool,
        timed_out: bool,
    },
    Failed {
        message: String,
    },
}

/// A running port scan. Dropping it stops the workers and waits for them.
pub struct PortScanRunner {
    events: Mutex<mpsc::Receiver<PortScanEvent>>,
    stop: Arc<AtomicBool>,
    handle: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl PortScanRunner {
    /// Scan `ports` of `host` (an address or a name resolved on the worker
    /// thread, never on the caller's). Zero ports and an empty host are
    /// refused before a thread is spawned.
    pub fn start(host: String, ports: Vec<u16>, config: PortScanConfig) -> Result<Self, String> {
        Self::start_with_budget(host, ports, config, SCAN_DEADLINE)
    }

    fn start_with_budget(
        host: String,
        ports: Vec<u16>,
        config: PortScanConfig,
        budget: Duration,
    ) -> Result<Self, String> {
        let host = host.trim().to_string();
        if host.is_empty() {
            return Err("host is empty".to_string());
        }
        let mut ports = ports;
        ports.retain(|port| *port != 0);
        ports.sort_unstable();
        ports.dedup();
        if ports.is_empty() {
            return Err("no ports to probe".to_string());
        }
        let config = config.sanitized();

        let (sender, receiver) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            run(host, ports, config, budget, sender, thread_stop);
        });

        Ok(Self {
            events: Mutex::new(receiver),
            stop,
            handle: Mutex::new(Some(handle)),
        })
    }

    /// Ask the workers to stop at their next task boundary.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    /// Non-blocking drain of every event published so far.
    pub fn take_events(&self) -> Vec<PortScanEvent> {
        let mut events = Vec::new();
        if let Ok(receiver) = self.events.lock() {
            while let Ok(event) = receiver.try_recv() {
                events.push(event);
            }
        }
        events
    }
}

impl Drop for PortScanRunner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Ok(mut handle) = self.handle.lock()
            && let Some(handle) = handle.take()
        {
            let _ = handle.join();
        }
    }
}

fn run(
    host: String,
    ports: Vec<u16>,
    config: PortScanConfig,
    budget: Duration,
    events: mpsc::Sender<PortScanEvent>,
    stop: Arc<AtomicBool>,
) {
    let Some(ip) = resolve_host(&host, &stop) else {
        // A stop during resolution is the user's own doing, so it is not
        // reported as a failure.
        if !stop.load(Ordering::SeqCst) {
            let _ = events.send(PortScanEvent::Failed {
                message: format!("cannot resolve host: {host}"),
            });
        }
        return;
    };
    let total = ports.len() as u16;
    if events
        .send(PortScanEvent::Resolved { host: ip, total })
        .is_err()
    {
        return;
    }

    // Measured after resolution so a slow lookup cannot stretch the budget.
    let deadline = Instant::now() + budget;
    let ports = Arc::new(ports);
    let cursor = Arc::new(AtomicUsize::new(0));
    let timeout = Duration::from_millis(config.connect_timeout_ms);
    let workers = (config.concurrency as usize).min(ports.len().max(1));
    let (outcomes, outcome_rx) = mpsc::channel::<(u16, PortState)>();

    let mut worker_handles = Vec::with_capacity(workers);
    for _ in 0..workers {
        let ports = Arc::clone(&ports);
        let cursor = Arc::clone(&cursor);
        let outcomes = outcomes.clone();
        let worker_stop = Arc::clone(&stop);
        worker_handles.push(std::thread::spawn(move || {
            loop {
                if worker_stop.load(Ordering::Relaxed) || Instant::now() >= deadline {
                    break;
                }
                let Some(port) = ports.get(cursor.fetch_add(1, Ordering::SeqCst)).copied() else {
                    break;
                };
                if outcomes
                    .send((port, probe_port(ip, port, timeout)))
                    .is_err()
                {
                    break;
                }
            }
        }));
    }
    drop(outcomes);

    // Coalesce results so a full-range scan publishes roughly one event per
    // hundred ports instead of one per port.
    let mut batch: Vec<(u16, PortState)> = Vec::with_capacity(BATCH_ENTRIES);
    let mut last_flush = Instant::now();
    loop {
        match outcome_rx.recv_timeout(BATCH_INTERVAL) {
            Ok(entry) => {
                batch.push(entry);
                if batch.len() >= BATCH_ENTRIES || last_flush.elapsed() >= BATCH_INTERVAL {
                    flush(&events, &mut batch);
                    last_flush = Instant::now();
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if !batch.is_empty() {
                    flush(&events, &mut batch);
                    last_flush = Instant::now();
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    flush(&events, &mut batch);

    for handle in worker_handles {
        let _ = handle.join();
    }
    let user_stopped = stop.load(Ordering::SeqCst);
    // Every worker leaves the cursor past the end once the list is exhausted,
    // so a cursor still inside it means ports were left unprobed.
    let incomplete = cursor.load(Ordering::SeqCst) < ports.len();
    let _ = events.send(PortScanEvent::Done {
        stopped: user_stopped || incomplete,
        timed_out: !user_stopped && incomplete,
    });
}

fn flush(events: &mpsc::Sender<PortScanEvent>, batch: &mut Vec<(u16, PortState)>) {
    if batch.is_empty() {
        return;
    }
    let entries = std::mem::replace(batch, Vec::with_capacity(BATCH_ENTRIES));
    let _ = events.send(PortScanEvent::Ports { entries });
}

/// Turn the target into one IPv4 address.
///
/// v1 is IPv4-only for the same reason the host scan is: every probe opens an
/// IPv4 socket, so an IPv6 target could never produce a result.
fn resolve_host(host: &str, stop: &AtomicBool) -> Option<Ipv4Addr> {
    if let Ok(ip) = host.trim().parse::<Ipv4Addr>() {
        return Some(ip);
    }
    if stop.load(Ordering::Relaxed) {
        return None;
    }
    let addrs = (host.trim(), 0u16).to_socket_addrs().ok()?;
    for addr in addrs {
        if let SocketAddr::V4(v4) = addr {
            return Some(*v4.ip());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{BATCH_ENTRIES, PortScanConfig, PortScanEvent, PortScanRunner, PortState};
    use std::net::{Ipv4Addr, TcpListener};
    use std::time::{Duration, Instant};

    fn quiet_config() -> PortScanConfig {
        PortScanConfig {
            connect_timeout_ms: 200,
            concurrency: 8,
        }
    }

    /// Drain events until the run reports its end, giving up after a few
    /// seconds so a stuck worker fails the test instead of hanging it.
    fn collect(runner: &PortScanRunner) -> Vec<PortScanEvent> {
        let started = Instant::now();
        let mut events = Vec::new();
        while started.elapsed() < Duration::from_secs(20) {
            events.extend(runner.take_events());
            if events.iter().any(|event| {
                matches!(
                    event,
                    PortScanEvent::Done { .. } | PortScanEvent::Failed { .. }
                )
            }) {
                return events;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the port scan did not finish in time");
    }

    fn probed(events: &[PortScanEvent]) -> Vec<(u16, PortState)> {
        events
            .iter()
            .filter_map(|event| match event {
                PortScanEvent::Ports { entries } => Some(entries.clone()),
                _ => None,
            })
            .flatten()
            .collect()
    }

    #[test]
    fn an_empty_host_or_port_list_is_refused() {
        assert!(PortScanRunner::start(String::new(), vec![22], quiet_config()).is_err());
        assert!(
            PortScanRunner::start("127.0.0.1".to_string(), Vec::new(), quiet_config()).is_err()
        );
        assert!(PortScanRunner::start("127.0.0.1".to_string(), vec![0], quiet_config()).is_err());
    }

    #[test]
    fn a_loopback_scan_reports_every_port_and_finishes() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("loopback listener");
        let port = listener.local_addr().expect("bound address").port();
        let runner = PortScanRunner::start("localhost".to_string(), vec![port, 1], quiet_config())
            .expect("scan starts");

        let events = collect(&runner);
        assert!(matches!(
            events.first(),
            Some(PortScanEvent::Resolved { total: 2, .. })
        ));
        assert!(matches!(
            events.last(),
            Some(PortScanEvent::Done {
                stopped: false,
                timed_out: false
            })
        ));
        let results = probed(&events);
        let mut ports = results.iter().map(|(port, _)| *port).collect::<Vec<_>>();
        ports.sort_unstable();
        assert_eq!(ports, vec![1, port], "every probed port is reported");
        assert_eq!(
            results
                .iter()
                .find(|(probed, _)| *probed == port)
                .map(|(_, state)| *state),
            Some(PortState::Open),
            "the listening port must be reported as open"
        );
    }

    #[test]
    fn results_are_coalesced_into_bounded_batches() {
        let runner = PortScanRunner::start(
            "127.0.0.1".to_string(),
            (1..=300).collect(),
            PortScanConfig {
                connect_timeout_ms: 100,
                concurrency: 32,
            },
        )
        .expect("scan starts");

        let events = collect(&runner);
        for event in &events {
            if let PortScanEvent::Ports { entries } = event {
                assert!(entries.len() <= BATCH_ENTRIES, "a batch must stay bounded");
            }
        }
        assert_eq!(probed(&events).len(), 300, "no result may be dropped");
    }

    #[test]
    fn a_run_that_exhausts_its_budget_reports_the_truncation() {
        let runner = PortScanRunner::start_with_budget(
            "127.0.0.1".to_string(),
            (1..=64).collect(),
            quiet_config(),
            Duration::ZERO,
        )
        .expect("scan starts");

        let events = collect(&runner);
        assert!(matches!(
            events.last(),
            Some(PortScanEvent::Done {
                stopped: true,
                timed_out: true
            })
        ));
        assert!(probed(&events).len() < 64, "the budget cut the run short");
    }

    #[test]
    fn stopping_a_scan_ends_it_without_waiting_for_every_port() {
        let runner = PortScanRunner::start(
            "127.0.0.1".to_string(),
            (1..=2000).collect(),
            PortScanConfig {
                connect_timeout_ms: 1_000,
                concurrency: 4,
            },
        )
        .expect("scan starts");
        runner.stop();
        let started = Instant::now();
        drop(runner);
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "a stopped scan must wind down promptly"
        );
    }

    #[test]
    fn an_unresolvable_host_reports_failure() {
        let runner = PortScanRunner::start("not a host name".to_string(), vec![22], quiet_config())
            .expect("the runner accepts any non-empty host");

        let events = collect(&runner);
        assert!(matches!(events.last(), Some(PortScanEvent::Failed { .. })));
    }

    #[test]
    fn configuration_is_clamped_to_supported_ranges() {
        let clamped = PortScanConfig {
            connect_timeout_ms: 1,
            concurrency: 0,
        }
        .sanitized();
        assert_eq!(
            clamped.connect_timeout_ms,
            nyaterm_core::models::port_scan::MIN_CONNECT_TIMEOUT_MS
        );
        assert!(clamped.concurrency >= 1);

        let clamped = PortScanConfig {
            connect_timeout_ms: 99_999,
            concurrency: 9_999,
        }
        .sanitized();
        assert_eq!(
            clamped.connect_timeout_ms,
            nyaterm_core::models::port_scan::MAX_CONNECT_TIMEOUT_MS
        );
        assert_eq!(
            clamped.concurrency,
            nyaterm_core::models::port_scan::MAX_CONCURRENCY
        );
    }
}
