use nyaterm_core::models::port_scan::port_service_name;
use std::{
    collections::{BTreeMap, HashMap},
    net::Ipv4Addr,
    sync::Arc,
    time::Instant,
};
pub struct HostUpdate<P> {
    pub ip: Ipv4Addr,
    pub alive: bool,
    pub mac: Option<String>,
    pub hostname: Option<String>,
    pub ports: Vec<(u16, P)>,
    pub rtt_ms: Option<u64>,
    pub complete: bool,
}
/// Start a run's elapsed clock from zero.
pub fn start_elapsed_clock(now: Instant, started_at: &mut Option<Instant>, elapsed_ms: &mut u64) {
    *started_at = Some(now);
    *elapsed_ms = 0;
}

/// Advance a diagnostic run's elapsed clock by one pump tick.
///
/// The clock only moves while the run is live, so a finished scan keeps its
/// final duration instead of drifting on between notifications. Returns whether
/// the displayed value changed.
pub fn tick_elapsed_clock(
    now: Instant,
    running: bool,
    started_at: Option<Instant>,
    elapsed_ms: &mut u64,
) -> bool {
    if !running {
        return false;
    }
    let Some(started) = started_at else {
        return false;
    };
    let elapsed = now.saturating_duration_since(started).as_millis() as u64;
    if elapsed == *elapsed_ms {
        return false;
    }
    *elapsed_ms = elapsed;
    true
}

/// Freeze a run's elapsed clock at its final duration.
pub fn settle_elapsed_clock(now: Instant, started_at: &mut Option<Instant>, elapsed_ms: &mut u64) {
    if let Some(started) = started_at.take() {
        *elapsed_ms = now.saturating_duration_since(started).as_millis() as u64;
    }
}

/// Elapsed time to display: live while the run is in flight, final once it ends.
pub fn live_elapsed_clock(
    now: Instant,
    running: bool,
    started_at: Option<Instant>,
    settled_ms: u64,
) -> u64 {
    match (running, started_at) {
        (true, Some(started)) => now.saturating_duration_since(started).as_millis() as u64,
        _ => settled_ms,
    }
}

/// One host in the scan table.
///
/// Only hosts that answered become rows. The protocol columns are the ports the
/// scan probed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostScanRow<P> {
    pub ip: Ipv4Addr,
    /// Whether the host answered at all. Silent hosts are kept so the status
    /// line can report how many were probed, but they are never displayed.
    pub alive: bool,
    pub mac: Option<String>,
    pub hostname: Option<String>,
    /// Probed protocol ports with their state, ascending by port.
    pub ports: Vec<(u16, P)>,
    pub rtt_ms: Option<u64>,
    /// The value is still being looked up, so the cell must not be drawn like a
    /// final "there is none": the user cannot tell a slow answer from no answer
    /// otherwise.
    pub mac_pending: bool,
    pub name_pending: bool,
    pub ports_pending: bool,
}

impl<P: Clone + Copy> HostScanRow<P> {
    /// A row for the first message about a host. `name_expected` mirrors whether
    /// the run will ask for a reverse lookup, because only then is the name
    /// pending rather than absent.
    pub fn from_update(update: &HostUpdate<P>, name_expected: bool) -> Self {
        Self {
            ip: update.ip,
            alive: update.alive,
            mac: update.mac.clone(),
            hostname: update.hostname.clone(),
            ports: update.ports.clone(),
            rtt_ms: update.rtt_ms,
            mac_pending: update.mac.is_none(),
            name_pending: update.alive && name_expected,
            ports_pending: !update.complete,
        }
    }

    /// Fold a later message about a host that already has a row: the partial
    /// announcement of a live host, or the final result that completes it.
    ///
    /// An answered name is never undone by a later port result.
    pub fn merge_scan(&mut self, update: &HostUpdate<P>) {
        self.alive |= update.alive;
        if let Some(mac) = update.mac.clone() {
            self.mac = Some(mac);
            self.mac_pending = false;
        }
        if update.rtt_ms.is_some() {
            self.rtt_ms = update.rtt_ms;
        }
        self.ports = update.ports.clone();
        self.ports_pending = !update.complete;
    }

    /// Fold a reverse-lookup answer. Returns whether the row changed.
    ///
    /// A lookup can answer twice: once at its deadline and again when the
    /// system resolver finally returns. The later name only wins when it is the
    /// more informative one, in the order the lookup itself ranks them: a
    /// `.local` name gives way to a canonical one, and a bare label gives way
    /// to a qualified name.
    pub fn apply_name(&mut self, hostname: Option<String>) -> bool {
        let replace = match (self.hostname.as_deref(), hostname.as_deref()) {
            (None, Some(_)) => true,
            (Some(current), Some(name)) => {
                (current.ends_with(".local") && !name.ends_with(".local"))
                    || (!current.contains('.') && name.contains('.'))
            }
            _ => false,
        };
        let changed = replace || self.name_pending;
        if replace {
            self.hostname = hostname;
        }
        // A negative answer is an answer: the cell stops being pending even
        // though it still shows a dash.
        self.name_pending = false;
        changed
    }

    /// Fold a neighbour-table entry. Returns whether the row changed.
    ///
    /// The system only learns a neighbour address after it answered an ARP
    /// request, so this is both the host's MAC and proof it exists, even when
    /// its ports and ICMP stayed silent.
    pub fn apply_neighbor(&mut self, mac: String) -> bool {
        let changed = !self.alive || self.mac_pending || self.mac.as_deref() != Some(mac.as_str());
        self.alive = true;
        self.mac = Some(mac);
        self.mac_pending = false;
        changed
    }

    /// Stop drawing unanswered cells as in flight. Returns whether any was.
    pub fn settle_pending(&mut self) -> bool {
        let changed = self.mac_pending || self.name_pending || self.ports_pending;
        self.mac_pending = false;
        self.name_pending = false;
        self.ports_pending = false;
        changed
    }

    pub fn port_state(&self, port: u16) -> Option<P> {
        self.ports
            .iter()
            .find(|(probed, _)| *probed == port)
            .map(|(_, state)| *state)
    }
}

/// One row of the port scan results table.
///
/// The rows are a projection of the probed ports after the "only open ports"
/// filter, so the table never has to know about the filter itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortScanRow<P> {
    pub port: u16,
    pub service: Option<&'static str>,
    pub state: P,
}

pub fn port_rows<P: Copy>(
    states: &BTreeMap<u16, P>,
    show_closed: bool,
    is_open: fn(P) -> bool,
) -> Arc<[PortScanRow<P>]> {
    states
        .iter()
        .filter(|(_, state)| show_closed || is_open(**state))
        .map(|(&port, &state)| PortScanRow {
            port,
            service: port_service_name(port),
            state,
        })
        .collect()
}
pub fn record_ping<T>(
    results: &mut HashMap<String, T>,
    ip: String,
    result: T,
    success: fn(&T) -> bool,
    reachable: &mut usize,
    unreachable: &mut usize,
) {
    let current = success(&result);
    if let Some(previous) = results.insert(ip, result) {
        if success(&previous) {
            *reachable -= 1
        } else {
            *unreachable -= 1
        }
    }
    if current {
        *reachable += 1
    } else {
        *unreachable += 1
    }
}
use crate::tables::host_scan::ProbePortState;

pub struct PortCounts<'a> {
    pub open: &'a mut usize,
    pub closed: &'a mut usize,
    pub filtered: &'a mut usize,
}

impl PortCounts<'_> {
    fn counter(&mut self, state: ProbePortState) -> &mut usize {
        match state {
            ProbePortState::Open => self.open,
            ProbePortState::Closed => self.closed,
            ProbePortState::Filtered => self.filtered,
        }
    }
}

pub fn record_port<P: Copy>(
    states: &mut BTreeMap<u16, P>,
    port: u16,
    state: P,
    classify: fn(P) -> ProbePortState,
    mut counts: PortCounts<'_>,
) -> Option<P> {
    let previous = states.insert(port, state);
    if let Some(old) = previous {
        *counts.counter(classify(old)) -= 1;
    }
    *counts.counter(classify(state)) += 1;
    previous
}
#[cfg(test)]
mod tests {
    use super::{
        PortCounts, ProbePortState, record_ping, record_port, settle_elapsed_clock,
        tick_elapsed_clock,
    };
    use std::{
        collections::HashMap,
        time::{Duration, Instant},
    };
    #[test]
    fn completed_run_keeps_its_duration() {
        let now = Instant::now();
        let mut start = Some(now);
        let mut elapsed = 0;
        settle_elapsed_clock(now + Duration::from_millis(73), &mut start, &mut elapsed);
        assert!(!tick_elapsed_clock(
            now + Duration::from_secs(5),
            false,
            start,
            &mut elapsed
        ));
        assert_eq!(elapsed, 73);
    }
    #[test]
    fn a_repeated_port_changes_only_its_own_counter() {
        use ProbePortState::{Closed, Filtered, Open};
        let mut states = std::collections::BTreeMap::new();
        let (mut open, mut closed, mut filtered) = (0, 0, 0);
        for (port, state) in [(22, Filtered), (80, Closed), (22, Open), (22, Open)] {
            record_port(
                &mut states,
                port,
                state,
                |value| value,
                PortCounts {
                    open: &mut open,
                    closed: &mut closed,
                    filtered: &mut filtered,
                },
            );
        }
        assert_eq!((open, closed, filtered), (1, 1, 0));
    }

    #[test]
    fn repeated_results_replace_counts() {
        let mut results = HashMap::new();
        let (mut up, mut down) = (0, 0);
        for ok in [false, true, true] {
            record_ping(&mut results, "local".into(), ok, |x| *x, &mut up, &mut down);
        }
        assert_eq!((up, down), (1, 0));
    }
}
