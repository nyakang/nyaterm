//! Concurrent scan scheduling for the network scan tool.
//!
//! The model matches the ping sweep: a flat task list, one shared cursor handed
//! out by an atomic counter, and a fixed worker pool. Folding the work into
//! `(host, port)` pairs instead of nesting a worker pool per host keeps the
//! thread count bounded no matter how large the target list is.
//!
//! Results stream back as events. A deep scan reports progress per host instead
//! of one event per port, because 65 535 events per host would swamp the UI
//! pump.

use std::collections::HashSet;
use std::net::{Ipv4Addr, SocketAddr, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};

use super::hostname;
use super::neighbors;
use crate::ping::{get_recommended_concurrency, ping_one};
use crate::tcp_probe::{PortState, probe_port};

/// Whole-run budget for a deep scan. The worst case (every port silently
/// dropped) would otherwise take minutes; the window reports progress and can
/// still stop early.
const DEEP_SCAN_DEADLINE: Duration = Duration::from_secs(180);
/// Deep scans report progress once per this many probed ports.
const PROGRESS_INTERVAL: u32 = 1024;
/// Reverse lookups run on their own pool: every lookup owns up to three
/// protocol threads, and a queue keeps a large subnet from creating one thread
/// per host. The number bounds concurrency only; every host still gets a lookup.
const NAME_WORKERS: usize = 32;
/// How often the neighbour table is re-read while hosts complete. A row shows its
/// MAC as soon as the system learned it instead of only when the run ends.
const NEIGHBOR_REFRESH_INTERVAL: Duration = Duration::from_secs(2);
/// Budget for the on-demand ARP exchanges that run after the sweep.
const ACTIVE_MAC_DEADLINE: Duration = Duration::from_secs(3);
/// Upper bound on those on-demand exchanges; each one waits for the stack.
const MAX_ACTIVE_MAC_PROBES: usize = 32;

/// One unit of work: a liveness probe or a single port.
#[derive(Clone, Copy, Debug)]
enum Task {
    Ping(usize),
    Port(usize, u16),
}

enum OutcomeKind {
    Ping(Option<u64>),
    Port(u16, PortState),
}

struct Outcome {
    host: usize,
    kind: OutcomeKind,
}

/// Configuration for one scan run.
#[derive(Clone, Debug)]
pub struct HostScanConfig {
    /// Also send ICMP echoes. Port probes alone miss hosts whose TCP stack is
    /// silent; ICMP alone misses hosts that drop it.
    pub ping: bool,
    pub ping_timeout_ms: u64,
    pub ping_count: u32,
    pub connect_timeout_ms: u64,
    pub concurrency: u32,
    /// Resolve MAC and host names. Turned off for deep scans, whose results are
    /// merged into a row that already carries them.
    pub resolve_names: bool,
    pub name_timeout_ms: u64,
}

impl Default for HostScanConfig {
    fn default() -> Self {
        Self {
            ping: true,
            ping_timeout_ms: 1000,
            ping_count: 1,
            connect_timeout_ms: 500,
            concurrency: get_recommended_concurrency().saturating_mul(2),
            resolve_names: true,
            name_timeout_ms: 800,
        }
    }
}

impl HostScanConfig {
    pub const MIN_PING_TIMEOUT_MS: u64 = 100;
    pub const MAX_PING_TIMEOUT_MS: u64 = 60_000;
    pub const MIN_PING_COUNT: u32 = 1;
    pub const MAX_PING_COUNT: u32 = 5;
    pub const MIN_CONNECT_TIMEOUT_MS: u64 = 50;
    pub const MAX_CONNECT_TIMEOUT_MS: u64 = 5_000;
    pub const MIN_CONCURRENCY: u32 = 1;
    pub const MAX_CONCURRENCY: u32 = 256;
    pub const MIN_NAME_TIMEOUT_MS: u64 = 100;
    pub const MAX_NAME_TIMEOUT_MS: u64 = 5_000;

    /// Clamp every field into the range the worker pool and the probes honour.
    pub fn sanitized(mut self) -> Self {
        self.ping_timeout_ms = self
            .ping_timeout_ms
            .clamp(Self::MIN_PING_TIMEOUT_MS, Self::MAX_PING_TIMEOUT_MS);
        self.ping_count = self
            .ping_count
            .clamp(Self::MIN_PING_COUNT, Self::MAX_PING_COUNT);
        self.connect_timeout_ms = self
            .connect_timeout_ms
            .clamp(Self::MIN_CONNECT_TIMEOUT_MS, Self::MAX_CONNECT_TIMEOUT_MS);
        // Unset means the same default the config starts from, so a scan does
        // not run at half its usual width just because the field was blank.
        self.concurrency = if self.concurrency == 0 {
            get_recommended_concurrency().saturating_mul(2)
        } else {
            self.concurrency
        }
        .clamp(Self::MIN_CONCURRENCY, Self::MAX_CONCURRENCY);
        self.name_timeout_ms = self
            .name_timeout_ms
            .clamp(Self::MIN_NAME_TIMEOUT_MS, Self::MAX_NAME_TIMEOUT_MS);
        self
    }
}

/// One host's result.
#[derive(Clone, Debug)]
pub struct HostScanHostUpdate {
    pub ip: Ipv4Addr,
    /// Any ICMP reply, or any port that answered at all.
    pub alive: bool,
    pub rtt_ms: Option<u64>,
    /// Layer-2 address of the next hop, not necessarily of this host.
    pub mac: Option<String>,
    pub hostname: Option<String>,
    /// Probed ports with their state, ascending. A deep scan reports only the
    /// open ones, since its 65 535 closed ports carry no information.
    pub ports: Vec<(u16, PortState)>,
    /// `false` for the intermediate update that announces a live host while its
    /// remaining ports are still being probed. `ports` then holds only what is
    /// known so far, which is what lets the table show a pending cell instead of
    /// the same dash it uses for "no answer".
    pub complete: bool,
    pub deep: bool,
}

/// Everything a scan run publishes.
///
/// A standard scan reports one [`HostScanEvent::Host`] per address as soon as that
/// address's probes finish, plus a name event when the resolver answers later. A
/// deep scan additionally reports [`HostScanEvent::Progress`] instead of one event
/// per port, because 65 535 events per host would swamp the UI pump.
#[derive(Clone, Debug)]
pub enum HostScanEvent {
    Host(HostScanHostUpdate),
    /// A name that arrived after the host row was already published.
    HostName {
        ip: Ipv4Addr,
        hostname: Option<String>,
    },
    Progress {
        ip: Ipv4Addr,
        probed: u32,
        total: u32,
        open_ports: u32,
    },
    /// A neighbour entry the system learned while this scan was probing.
    ///
    /// An address only reaches the ARP table after it answered an ARP request,
    /// so this is fresh layer-2 evidence: the host is up and this is its own
    /// MAC on a directly connected subnet. It is how hosts that ignore ICMP and
    /// drop every probed port are still discovered.
    Neighbor {
        ip: Ipv4Addr,
        mac: String,
    },
    Done {
        deep: bool,
    },
}

/// A running scan. Dropping it stops the workers and waits for them.
pub struct HostScanRunner {
    events: Mutex<mpsc::Receiver<HostScanEvent>>,
    stop: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
    handle: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl HostScanRunner {
    /// Start scanning `targets` (addresses, CIDR/range output or host names)
    /// against `ports`. `deep` bounds the run in time and switches the host
    /// results to open ports only.
    pub fn start(
        targets: Vec<String>,
        ports: Vec<u16>,
        config: HostScanConfig,
        deep: bool,
    ) -> Result<Self, String> {
        if targets.is_empty() {
            return Err("target list is empty".to_string());
        }
        let mut ports = ports;
        ports.retain(|port| *port != 0);
        ports.sort_unstable();
        ports.dedup();
        let config = config.sanitized();
        if ports.is_empty() && !config.ping {
            return Err("no ports to probe".to_string());
        }

        let (sender, receiver) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let running = Arc::new(AtomicBool::new(true));
        // The deadline is measured from the request, so a slow host resolution
        // cannot stretch the run past the budget.
        let deadline = deep.then(|| Instant::now() + DEEP_SCAN_DEADLINE);
        let thread_stop = Arc::clone(&stop);
        let thread_running = Arc::clone(&running);
        let handle = std::thread::spawn(move || {
            run(targets, ports, config, deep, deadline, sender, thread_stop);
            thread_running.store(false, Ordering::SeqCst);
        });

        Ok(Self {
            events: Mutex::new(receiver),
            stop,
            running,
            handle: Mutex::new(Some(handle)),
        })
    }

    /// Ask the workers to stop at their next task boundary.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    /// Non-blocking drain of every event published so far.
    pub fn take_events(&self) -> Vec<HostScanEvent> {
        self.drain_events().0
    }

    /// Returns the current batch and whether every sender has disconnected.
    /// Reverse lookups can outlive both the main worker and its Done event.
    pub fn drain_events(&self) -> (Vec<HostScanEvent>, bool) {
        let mut events = Vec::new();
        let receiver = self.events.lock().unwrap_or_else(|err| err.into_inner());
        loop {
            match receiver.try_recv() {
                Ok(event) => events.push(event),
                Err(mpsc::TryRecvError::Empty) => return (events, false),
                Err(mpsc::TryRecvError::Disconnected) => return (events, true),
            }
        }
    }
}

impl Drop for HostScanRunner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Ok(mut handle) = self.handle.lock()
            && let Some(handle) = handle.take()
        {
            let _ = handle.join();
        }
    }
}

/// Per-host accumulator owned by the coordinator thread.
struct Aggregate {
    remaining: usize,
    reachable: bool,
    rtt_ms: Option<u64>,
    ports: Vec<(u16, PortState)>,
    probed: u32,
    open: u32,
    /// Whether the intermediate "this host is up" update went out.
    announced: bool,
}

/// Queue feeding the reverse-lookup pool.
///
/// The pool exists so a subnet of any size gets every name looked up once,
/// instead of the first N hosts claiming a fixed budget. Closing wakes the
/// workers only after the queue is empty, so no enqueued lookup is skipped.
#[derive(Default)]
struct NameJobs {
    queue: Mutex<Vec<Ipv4Addr>>,
    wake: Condvar,
    closed: AtomicBool,
}

impl NameJobs {
    fn push(&self, ip: Ipv4Addr) {
        if let Ok(mut queue) = self.queue.lock() {
            queue.push(ip);
            self.wake.notify_one();
        }
    }

    /// Stop accepting work. The flag is set under the queue lock so a worker
    /// cannot miss the wake-up between checking `closed` and waiting.
    fn close(&self) {
        if let Ok(_queue) = self.queue.lock() {
            self.closed.store(true, Ordering::SeqCst);
            self.wake.notify_all();
        }
    }
}

/// Take addresses from the queue and publish their names until it is closed and
/// drained. `HostName` is sent by the worker itself, so a name computed while
/// the run is finishing can never lose a race with `Done` and be dropped.
///
/// A stopped run abandons whatever is still queued: nobody reads those names,
/// and each lookup would hold three protocol threads for its full timeout.
fn name_worker(
    jobs: Arc<NameJobs>,
    events: mpsc::Sender<HostScanEvent>,
    timeout: Duration,
    stop: Arc<AtomicBool>,
) {
    loop {
        let ip = {
            let Ok(mut queue) = jobs.queue.lock() else {
                return;
            };
            loop {
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                if let Some(ip) = queue.pop() {
                    break ip;
                }
                if jobs.closed.load(Ordering::SeqCst) {
                    return;
                }
                queue = match jobs.wake.wait(queue) {
                    Ok(queue) => queue,
                    Err(_) => return,
                };
            }
        };
        let late_events = events.clone();
        let hostname = hostname::reverse_lookup(
            ip,
            timeout,
            Some(Box::new(move |late_name| {
                // The resolver's fallback can outlive the scan: publish the name
                // whenever it lands, the row is still on screen.
                let _ = late_events.send(HostScanEvent::HostName {
                    ip,
                    hostname: Some(late_name),
                });
            })),
        );
        let _ = events.send(HostScanEvent::HostName { ip, hostname });
    }
}

fn run(
    targets: Vec<String>,
    ports: Vec<u16>,
    config: HostScanConfig,
    deep: bool,
    deadline: Option<Instant>,
    events: mpsc::Sender<HostScanEvent>,
    stop: Arc<AtomicBool>,
) {
    let hosts = resolve_hosts(&targets, &stop);
    if hosts.is_empty() {
        let _ = events.send(HostScanEvent::Done { deep });
        return;
    }
    // Read once up front so addresses the system already knows show their MAC
    // immediately; the table is re-read as the sweep progresses.
    let mut neighbors = neighbors::neighbor_table();
    let mut neighbors_read_at = Instant::now();
    let per_host = ports.len() + usize::from(config.ping);
    let mut tasks = Vec::with_capacity(hosts.len().saturating_mul(per_host));
    for (index, _) in hosts.iter().enumerate() {
        if config.ping {
            tasks.push(Task::Ping(index));
        }
        for port in &ports {
            tasks.push(Task::Port(index, *port));
        }
    }
    let port_count = ports.len() as u32;

    let workers = (config.concurrency as usize).min(tasks.len().max(1));
    let tasks = Arc::new(tasks);
    let hosts = Arc::new(hosts);
    let cursor = Arc::new(AtomicUsize::new(0));
    let connect_timeout = Duration::from_millis(config.connect_timeout_ms);
    let ping_timeout = config.ping_timeout_ms;
    let ping_count = config.ping_count;
    let (outcomes, outcome_rx) = mpsc::channel::<Outcome>();

    let mut worker_handles = Vec::with_capacity(workers);
    for _ in 0..workers {
        let tasks = Arc::clone(&tasks);
        let hosts = Arc::clone(&hosts);
        let cursor = Arc::clone(&cursor);
        let worker_stop = Arc::clone(&stop);
        let outcomes = outcomes.clone();
        worker_handles.push(std::thread::spawn(move || {
            loop {
                if worker_stop.load(Ordering::Relaxed)
                    || deadline.is_some_and(|limit| Instant::now() >= limit)
                {
                    break;
                }
                let Some(task) = tasks.get(cursor.fetch_add(1, Ordering::SeqCst)).copied() else {
                    break;
                };
                let outcome = match task {
                    Task::Ping(host) => Outcome {
                        host,
                        kind: OutcomeKind::Ping(ping_host(hosts[host], ping_timeout, ping_count)),
                    },
                    Task::Port(host, port) => Outcome {
                        host,
                        kind: OutcomeKind::Port(
                            port,
                            probe_port(hosts[host], port, connect_timeout),
                        ),
                    },
                };
                if outcomes.send(outcome).is_err() {
                    break;
                }
            }
        }));
    }
    drop(outcomes);

    let mut aggregates: Vec<Aggregate> = (0..hosts.len())
        .map(|_| Aggregate {
            remaining: per_host,
            reachable: false,
            rtt_ms: None,
            ports: Vec::with_capacity(ports.len()),
            probed: 0,
            open: 0,
            announced: false,
        })
        .collect();
    // Names are resolved by a small pool fed from this queue. Every alive host
    // is enqueued exactly once, no matter how many hosts the target list holds.
    let name_jobs = (!deep && config.resolve_names).then(|| {
        let jobs = Arc::new(NameJobs::default());
        let timeout = Duration::from_millis(config.name_timeout_ms);
        for _ in 0..NAME_WORKERS.min(hosts.len()).max(1) {
            let jobs = Arc::clone(&jobs);
            let events = events.clone();
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || name_worker(jobs, events, timeout, stop));
        }
        jobs
    });
    let mut requested_names: HashSet<Ipv4Addr> = HashSet::new();
    // One enqueue per host; the pool bounds how many run at once, never whether
    // a host is looked up at all.
    let mut request_name = |ip: Ipv4Addr| {
        if let Some(jobs) = name_jobs.as_ref()
            && requested_names.insert(ip)
        {
            jobs.push(ip);
        }
    };
    // MACs already published per host, so the post-run neighbour refresh only
    // reports entries the table did not have when the row went out.
    let mut published_mac: Vec<Option<String>> = vec![None; hosts.len()];

    for outcome in outcome_rx {
        if neighbors_read_at.elapsed() >= NEIGHBOR_REFRESH_INTERVAL {
            // A probe resolves the next hop, so entries keep appearing while the
            // sweep runs. Reporting them here puts a MAC on rows that are already
            // on screen instead of only when the run ends.
            neighbors = neighbors::neighbor_table();
            neighbors_read_at = Instant::now();
            for (index, ip) in hosts.iter().enumerate() {
                let Some(mac) = neighbors.get(ip) else {
                    continue;
                };
                // A neighbour entry is the only sign of life a host that drops
                // every probe leaves; it still deserves a name.
                request_name(*ip);
                if published_mac[index].as_deref() == Some(mac.as_str()) {
                    continue;
                }
                published_mac[index] = Some(mac.clone());
                let _ = events.send(HostScanEvent::Neighbor {
                    ip: *ip,
                    mac: mac.clone(),
                });
            }
        }
        let ip = hosts[outcome.host];
        let aggregate = &mut aggregates[outcome.host];
        match outcome.kind {
            OutcomeKind::Ping(rtt) => {
                if let Some(rtt) = rtt {
                    aggregate.reachable = true;
                    aggregate.rtt_ms = Some(rtt);
                }
            }
            OutcomeKind::Port(port, state) => {
                aggregate.probed += 1;
                if state.proves_host_alive() {
                    aggregate.reachable = true;
                }
                if state.is_open() {
                    aggregate.open += 1;
                }
                if deep && aggregate.probed.is_multiple_of(PROGRESS_INTERVAL) {
                    let _ = events.send(HostScanEvent::Progress {
                        ip,
                        probed: aggregate.probed,
                        total: port_count,
                        open_ports: aggregate.open,
                    });
                }
                aggregate.ports.push((port, state));
            }
        }
        // The moment the host proves it exists, say so. Waiting for the whole
        // port list would keep a discovered host invisible for as long as its
        // slowest (filtered) port takes, and the table could not tell "still
        // probing" from "nothing answered". Its name lookup starts here too, so
        // resolution overlaps the remaining port probes instead of queueing
        // behind them.
        if !deep && aggregate.reachable && !aggregate.announced {
            aggregate.announced = true;
            request_name(ip);
            let mut known = aggregate.ports.clone();
            known.sort_unstable_by_key(|(port, _)| *port);
            let _ = events.send(HostScanEvent::Host(HostScanHostUpdate {
                ip,
                alive: true,
                rtt_ms: aggregate.rtt_ms,
                mac: neighbors.get(&ip).cloned(),
                hostname: None,
                ports: known,
                complete: false,
                deep: false,
            }));
        }
        aggregate.remaining -= 1;
        if aggregate.remaining > 0 {
            continue;
        }

        // A host that drops every probe still exists when the stack already has
        // its ARP entry; those rows appear through the neighbour event, so they
        // count as alive here for the name lookup and for the name cell.
        let alive = aggregate.reachable || neighbors.contains_key(&ip);
        let mut states = std::mem::take(&mut aggregate.ports);
        states.sort_unstable_by_key(|(port, _)| *port);
        if deep {
            states.retain(|(_, state)| state.is_open());
        }
        let mac = neighbors.get(&ip).cloned();
        published_mac[outcome.host] = mac.clone();
        let _ = events.send(HostScanEvent::Host(HostScanHostUpdate {
            ip,
            alive,
            rtt_ms: aggregate.rtt_ms,
            mac,
            hostname: None,
            ports: states,
            complete: true,
            deep,
        }));

        // Names arrive after the row does: the lookup is queued now and its
        // answer may land after this run reported itself finished.
        if alive {
            request_name(ip);
        }
    }

    for handle in worker_handles {
        let _ = handle.join();
    }

    // Re-read the neighbour table *after* probing. A TCP probe has to resolve
    // the next hop first, so every on-link target that answered ARP is now in
    // the table even when it ignored ICMP and dropped all probed ports. The
    // entries a row published before that are kept as they are; only additions
    // and corrections are reported. A stale entry cannot survive the scan: the
    // failed resolution our own probes triggered invalidates it. A stopped run
    // skips all of it: the window already settled its rows, and the on-demand
    // exchanges below would keep this thread alive for seconds.
    if config.resolve_names && !stop.load(Ordering::SeqCst) {
        let learned = neighbors::neighbor_table();
        for (index, ip) in hosts.iter().enumerate() {
            let Some(mac) = learned.get(ip) else {
                continue;
            };
            request_name(*ip);
            if published_mac[index].as_deref() == Some(mac.as_str()) {
                continue;
            }
            let _ = events.send(HostScanEvent::Neighbor {
                ip: *ip,
                mac: mac.clone(),
            });
        }

        // A host that answered a probe but has no neighbour entry still gets its
        // MAC from an on-demand ARP exchange, which is the only way to recover an
        // entry the system already dropped. Each unanswered exchange waits for
        // the stack, so both the count and the total time are capped.
        if neighbors::ACTIVE_PROBE {
            let deadline = Instant::now() + ACTIVE_MAC_DEADLINE;
            let mut asked = 0;
            for (index, ip) in hosts.iter().enumerate() {
                if asked >= MAX_ACTIVE_MAC_PROBES || Instant::now() >= deadline {
                    break;
                }
                if published_mac[index].is_some()
                    || learned.contains_key(ip)
                    || !aggregates[index].reachable
                {
                    continue;
                }
                asked += 1;
                if let Some(mac) = neighbors::probe_mac(*ip) {
                    request_name(*ip);
                    let _ = events.send(HostScanEvent::Neighbor { ip: *ip, mac });
                }
            }
        }
    }

    // The queue stops accepting work, but the pool keeps draining it: a name
    // that is still being resolved lands on its row after `Done`, so the scan
    // status never has to wait for the slowest resolver.
    if let Some(jobs) = name_jobs.as_ref() {
        jobs.close();
    }

    let _ = events.send(HostScanEvent::Done { deep });
}

/// Turn the target list into unique IPv4 addresses.
///
/// v1 is IPv4-only, exactly like the ping sweep: every probe opens an IPv4
/// socket, so an IPv6 target could never light up a column.
fn resolve_hosts(targets: &[String], stop: &AtomicBool) -> Vec<Ipv4Addr> {
    let mut seen = HashSet::new();
    let mut hosts = Vec::new();
    for target in targets {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let target = target.trim();
        if target.is_empty() {
            continue;
        }
        if let Ok(ip) = target.parse::<Ipv4Addr>() {
            if seen.insert(ip) {
                hosts.push(ip);
            }
            continue;
        }
        let Ok(addrs) = (target, 0u16).to_socket_addrs() else {
            continue;
        };
        for addr in addrs {
            if let SocketAddr::V4(v4) = addr {
                let ip = *v4.ip();
                if seen.insert(ip) {
                    hosts.push(ip);
                }
                break;
            }
        }
    }
    hosts
}

/// Ping up to `count` times and keep the first reply, matching the sweep's
/// "at least one echo" liveness rule.
fn ping_host(ip: Ipv4Addr, timeout_ms: u64, count: u32) -> Option<u64> {
    let target = ip.to_string();
    for _ in 0..count.max(1) {
        if let Ok(Some(rtt)) = ping_one(&target, timeout_ms, 32) {
            return Some(rtt);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{HostScanConfig, HostScanEvent, HostScanRunner, PortState};
    use std::net::{Ipv4Addr, TcpListener};
    use std::time::{Duration, Instant};

    fn quiet_config() -> HostScanConfig {
        HostScanConfig {
            ping: false,
            connect_timeout_ms: 200,
            concurrency: 4,
            resolve_names: false,
            ..HostScanConfig::default()
        }
    }

    /// Drain events until the run finishes, giving up after a few seconds so a
    /// stuck worker fails the test instead of hanging it.
    fn collect(runner: &HostScanRunner) -> Vec<HostScanEvent> {
        let started = Instant::now();
        let mut events = Vec::new();
        while started.elapsed() < Duration::from_secs(5) {
            events.extend(runner.take_events());
            if events
                .iter()
                .any(|event| matches!(event, HostScanEvent::Done { .. }))
            {
                return events;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the scan did not finish in time");
    }

    #[test]
    fn drain_waits_for_late_names_after_done() {
        use std::sync::{Arc, Mutex, atomic::AtomicBool, mpsc};

        let (sender, receiver) = mpsc::channel();
        let runner = HostScanRunner {
            events: Mutex::new(receiver),
            stop: Arc::new(AtomicBool::new(false)),
            running: Arc::new(AtomicBool::new(false)),
            handle: Mutex::new(None),
        };
        sender.send(HostScanEvent::Done { deep: false }).unwrap();
        let (events, closed) = runner.drain_events();
        assert!(matches!(events.as_slice(), [HostScanEvent::Done { .. }]));
        assert!(!closed);
        assert!(!runner.drain_events().1);
        sender
            .send(HostScanEvent::HostName {
                ip: Ipv4Addr::LOCALHOST,
                hostname: Some("localhost".into()),
            })
            .unwrap();
        drop(sender);
        let (events, closed) = runner.drain_events();
        assert!(matches!(
            events.as_slice(),
            [HostScanEvent::HostName { .. }]
        ));
        assert!(closed);
    }

    #[test]
    fn an_empty_target_list_is_refused() {
        assert!(HostScanRunner::start(Vec::new(), vec![22], quiet_config(), false).is_err());
    }

    #[test]
    fn a_scan_without_ping_or_ports_is_refused() {
        let config = HostScanConfig {
            ping: false,
            ..quiet_config()
        };
        assert!(
            HostScanRunner::start(vec!["127.0.0.1".to_string()], Vec::new(), config, false)
                .is_err()
        );
    }

    #[test]
    fn loopback_scan_reports_the_host_and_finishes() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("loopback listener");
        let port = listener.local_addr().expect("bound address").port();
        let runner = HostScanRunner::start(
            vec!["127.0.0.1".to_string()],
            vec![port, 1],
            quiet_config(),
            false,
        )
        .expect("scan starts");

        let events = collect(&runner);
        assert!(matches!(
            events.last(),
            Some(HostScanEvent::Done { deep: false })
        ));
        let host = events
            .iter()
            .filter_map(|event| match event {
                HostScanEvent::Host(update) => Some(update.clone()),
                _ => None,
            })
            .find(|update| update.complete)
            .expect("one completed host update");
        assert_eq!(host.ip, Ipv4Addr::LOCALHOST);
        assert!(host.alive, "a refused port still proves the host is up");
        let mut expected = vec![1, port];
        expected.sort_unstable();
        assert_eq!(
            host.ports.iter().map(|(port, _)| *port).collect::<Vec<_>>(),
            expected,
            "every probed port is reported in ascending order"
        );
        assert_eq!(
            host.ports
                .iter()
                .find(|(probed, _)| *probed == port)
                .map(|(_, state)| *state),
            Some(PortState::Open),
            "the listening port must be reported as open"
        );
        assert!(
            events.iter().any(|event| matches!(
                event,
                HostScanEvent::Host(update) if !update.complete && update.alive
            )),
            "a host that proved it is up is announced before every port is done"
        );
    }

    #[test]
    fn a_deep_scan_reports_only_open_ports() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("loopback listener");
        let port = listener.local_addr().expect("bound address").port();
        let runner = HostScanRunner::start(
            vec!["127.0.0.1".to_string()],
            vec![port, 1, 2],
            quiet_config(),
            true,
        )
        .expect("scan starts");

        let events = collect(&runner);
        assert!(matches!(
            events.last(),
            Some(HostScanEvent::Done { deep: true })
        ));
        let host = events
            .iter()
            .find_map(|event| match event {
                HostScanEvent::Host(update) => Some(update.clone()),
                _ => None,
            })
            .expect("one host update");
        assert!(host.deep);
        assert_eq!(host.ports, vec![(port, PortState::Open)]);
    }

    #[test]
    fn stopping_a_scan_ends_it_without_waiting_for_every_target() {
        let targets = (1..=200)
            .map(|last| format!("192.0.2.{last}"))
            .collect::<Vec<_>>();
        let runner = HostScanRunner::start(targets, vec![22, 80, 443], quiet_config(), false)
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
    fn configuration_is_clamped_to_supported_ranges() {
        let clamped = HostScanConfig {
            ping: true,
            ping_timeout_ms: 1,
            ping_count: 99,
            connect_timeout_ms: 1,
            concurrency: 0,
            resolve_names: true,
            name_timeout_ms: 1,
        }
        .sanitized();
        assert_eq!(clamped.ping_timeout_ms, HostScanConfig::MIN_PING_TIMEOUT_MS);
        assert_eq!(clamped.ping_count, HostScanConfig::MAX_PING_COUNT);
        assert_eq!(
            clamped.connect_timeout_ms,
            HostScanConfig::MIN_CONNECT_TIMEOUT_MS
        );
        assert_eq!(clamped.name_timeout_ms, HostScanConfig::MIN_NAME_TIMEOUT_MS);
        assert!(clamped.concurrency >= HostScanConfig::MIN_CONCURRENCY);
        assert!(clamped.concurrency <= HostScanConfig::MAX_CONCURRENCY);
    }
}
