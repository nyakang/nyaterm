//! Authoritative state for the built-in network tools panel.
//!
//! The transport registry owns listeners and file IO. This state owns the saved
//! settings, each service's configuration draft and child window, the bounded
//! event channel and the presentation-only caches (transfers and service
//! status). Runtime snapshots are the authority for live transfers;
//! lifecycle events drive notifications and logs.
//!
//! Every mutable map here is keyed by [`NetworkToolKind`], so adding a service
//! never shares a draft, window slot, error or transfer row with another one.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::Instant;

use crate::thread_owner::BackgroundCleanup;
use gpui::Task;
use nyaterm_core::models::host_scan::host_scan_ports;
use nyaterm_core::models::networktools::{
    FtpSettings, HttpSettings, NetworkToolsSettings, NtpSettings, SshSettings, TelnetSettings,
    TftpSettings,
};
use nyaterm_core::models::port_scan::{
    PortScanGroup, PortScanGroupError, PortScanSettings, PortSpecError, port_service_name,
};
use nyaterm_transport::host_scan::{
    HostScanConfig, HostScanEvent, HostScanHostUpdate, HostScanRunner,
};
use nyaterm_transport::networktools::{
    NetworkToolEvent, NetworkToolKind, NetworkToolStatus, TransferSnapshot,
};
use nyaterm_transport::ping::{PingEvent, PingResult, PingSweepConfig, PingSweepRunner};
use nyaterm_transport::port_scan::{
    PortScanConfig, PortScanEvent, PortScanRunner, recommended_concurrency,
};
use nyaterm_transport::tcp_probe::PortState;
use nyaterm_ui::{ChildWindowSlot, NyaWindowHandle};

use super::common::form::BindOption;
use super::common::worst_case_ms;
use nyaterm_transport::networktools::runtime::{
    NetworkToolsRuntime, RuntimeCommand, RuntimeResult, RuntimeSnapshot, ServiceSnapshot,
};

const EVENT_CHANNEL_CAPACITY: usize = 4096;
const EVENT_BATCH_SIZE: usize = 256;

/// Each run owns its event receiver. Removing the slot immediately retires
/// that generation, even if a worker sends a last event during cancellation.
fn retire<T: Send + 'static>(slot: &mut Option<(T, BackgroundCleanup)>, cancel: fn(&T)) {
    if let Some((runner, cleanup)) = slot.take() {
        cancel(&runner);
        // The transport destructor joins worker threads, which can still be in I/O.
        cleanup.submit(move || drop(runner));
    }
}

/// Start a run's elapsed clock from zero.
fn start_elapsed_clock(started_at: &mut Option<Instant>, elapsed_ms: &mut u64) {
    *started_at = Some(Instant::now());
    *elapsed_ms = 0;
}

/// Advance a diagnostic run's elapsed clock by one pump tick.
///
/// The clock only moves while the run is live, so a finished scan keeps its
/// final duration instead of drifting on between notifications. Returns whether
/// the displayed value changed.
fn tick_elapsed_clock(running: bool, started_at: Option<Instant>, elapsed_ms: &mut u64) -> bool {
    if !running {
        return false;
    }
    let Some(started) = started_at else {
        return false;
    };
    let elapsed = started.elapsed().as_millis() as u64;
    if elapsed == *elapsed_ms {
        return false;
    }
    *elapsed_ms = elapsed;
    true
}

/// Freeze a run's elapsed clock at its final duration.
fn settle_elapsed_clock(started_at: &mut Option<Instant>, elapsed_ms: &mut u64) {
    if let Some(started) = started_at.take() {
        *elapsed_ms = started.elapsed().as_millis() as u64;
    }
}

/// Elapsed time to display: live while the run is in flight, final once it ends.
fn live_elapsed_clock(running: bool, started_at: Option<Instant>, settled_ms: u64) -> u64 {
    match (running, started_at) {
        (true, Some(started)) => started.elapsed().as_millis() as u64,
        _ => settled_ms,
    }
}

/// Editable snapshot of one service, keyed by that service in the draft maps.
#[derive(Clone)]
pub(in crate::features) enum NetworkToolDraft {
    Tftp(TftpSettings),
    Ftp(FtpSettings),
    Http(HttpSettings),
    Ssh(SshSettings),
    Telnet(TelnetSettings),
    Ntp(NtpSettings),
}

impl NetworkToolDraft {
    pub(super) fn kind(&self) -> NetworkToolKind {
        match self {
            Self::Tftp(_) => NetworkToolKind::Tftp,
            Self::Ftp(_) => NetworkToolKind::Ftp,
            Self::Http(_) => NetworkToolKind::Http,
            Self::Ssh(_) => NetworkToolKind::Ssh,
            Self::Telnet(_) => NetworkToolKind::Telnet,
            Self::Ntp(_) => NetworkToolKind::Ntp,
        }
    }

    pub(super) fn apply(self, settings: &mut NetworkToolsSettings) {
        match self {
            Self::Tftp(draft) => settings.tftp = draft,
            Self::Ftp(draft) => settings.ftp = draft,
            Self::Http(draft) => settings.http = draft,
            Self::Ssh(draft) => settings.ssh = draft,
            Self::Telnet(draft) => settings.telnet = draft,
            Self::Ntp(draft) => settings.ntp = draft,
        }
    }

    /// The directory this draft serves. Every card renders the same field, so
    /// the window's probe does not need a per-service branch. Telnet has no
    /// jail, so it shows its shell working directory here. NTP serves no files
    /// at all and shows an empty value.
    fn root_dir(&self) -> &str {
        match self {
            Self::Tftp(draft) => &draft.root_dir,
            Self::Ftp(draft) => &draft.root_dir,
            Self::Http(draft) => &draft.root_dir,
            Self::Ssh(draft) => &draft.root_dir,
            Self::Telnet(draft) => &draft.working_dir,
            Self::Ntp(_) => "",
        }
    }

    fn bind_address(&self) -> &str {
        match self {
            Self::Tftp(draft) => &draft.bind_address,
            Self::Ftp(draft) => &draft.bind_address,
            Self::Http(draft) => &draft.bind_address,
            Self::Ssh(draft) => &draft.bind_address,
            Self::Telnet(draft) => &draft.bind_address,
            Self::Ntp(draft) => &draft.bind_address,
        }
    }

    fn set_root_dir(&mut self, value: String) {
        match self {
            Self::Tftp(draft) => draft.root_dir = value,
            Self::Ftp(draft) => draft.root_dir = value,
            Self::Http(draft) => draft.root_dir = value,
            Self::Ssh(draft) => draft.root_dir = value,
            Self::Telnet(draft) => draft.working_dir = value,
            // NTP has no share directory; the panel never renders the field.
            Self::Ntp(_) => {}
        }
    }

    fn set_bind_address(&mut self, value: String) {
        match self {
            Self::Tftp(draft) => draft.bind_address = value,
            Self::Ftp(draft) => draft.bind_address = value,
            Self::Http(draft) => draft.bind_address = value,
            Self::Ssh(draft) => draft.bind_address = value,
            Self::Telnet(draft) => draft.bind_address = value,
            Self::Ntp(draft) => draft.bind_address = value,
        }
    }
}

/// One service's configuration window plus whether an unlock must reopen it.
#[derive(Default)]
struct ConfigWindowEntry {
    window: ChildWindowSlot,
    reopen_on_unlock: bool,
}

/// Ping sweep state.
///
/// Single child window + single concurrent runner, enough for a diagnostic tool.
/// Desktop EventBus pumps events via PUMP_INTERVAL from `runner.take_events()`.
///
/// The window borrows this state instead of copying it: the targets are one
/// shared slice and the counts are kept as results arrive, so a frame costs
/// nothing proportional to the size of the sweep.
#[derive(Default)]
pub struct PingState {
    pub window: ChildWindowSlot,
    runner: Option<(PingSweepRunner, BackgroundCleanup)>,
    pub targets: Arc<[String]>,
    pub results: HashMap<String, PingResult>,
    /// Targets whose latest result answered, and those whose latest did not.
    pub reachable: usize,
    pub unreachable: usize,
    pub continuous: bool,
    pub running: bool,
    /// Duration of the current (or last) sweep. Refreshed on every pump tick
    /// while the sweep runs, including inside a continuous round.
    pub last_elapsed_ms: u64,
    pub config: PingSweepConfig,
    /// Why the last request did not start a sweep.
    pub last_error: Option<String>,
    /// Start of the current sweep, so the elapsed clock keeps moving while the
    /// run is still in flight instead of jumping to its value at the end.
    started_at: Option<Instant>,
    /// A target pushed in by another part of the app: (generation, text). The
    /// window applies the newest generation once.
    pub target_request: Option<(u64, String)>,
    target_request_seq: u64,
}

impl PingState {
    pub fn is_open(&self) -> bool {
        self.window.is_open()
    }

    /// Fill the sweep's target draft with an address or network chosen
    /// elsewhere in the app. The sweep itself is started by the caller, so the
    /// window shows exactly the targets the runner got.
    pub fn request_target(&mut self, target: &str) {
        self.target_request_seq = self.target_request_seq.wrapping_add(1);
        self.target_request = Some((self.target_request_seq, target.to_string()));
    }
    pub fn is_open_or_pending(&self) -> bool {
        self.window.is_open_or_pending()
    }
    pub fn begin_open(&mut self) -> bool {
        self.window.begin_open()
    }
    pub fn cancel_open(&mut self) {
        self.window.cancel_open();
    }
    pub fn finish_open(&mut self, handle: nyaterm_ui::NyaWindowHandle) {
        self.window.finish_open(handle);
    }

    /// The live runner, for the event pump to drain.
    pub fn runner(&self) -> Option<&PingSweepRunner> {
        self.runner.as_ref().map(|(runner, _)| runner)
    }

    /// Start a sweep. Any previous run is stopped first, so only one runner
    /// exists at a time; a refused request leaves the previous results on
    /// screen and records why.
    pub fn start(
        &mut self,
        targets: Arc<[String]>,
        config: PingSweepConfig,
        continuous: bool,
        cleanup: BackgroundCleanup,
    ) {
        self.stop_runner();
        // Store the clamped values so the window shows exactly what the worker runs.
        let config = config.sanitized();
        match PingSweepRunner::start(targets.to_vec(), config.clone(), continuous) {
            Ok(runner) => {
                self.targets = targets;
                self.results.clear();
                self.reachable = 0;
                self.unreachable = 0;
                self.config = config;
                self.continuous = continuous;
                self.last_error = None;
                self.running = true;
                self.runner = Some((runner, cleanup));
                start_elapsed_clock(&mut self.started_at, &mut self.last_elapsed_ms);
            }
            Err(error) => self.last_error = Some(error),
        }
    }

    /// Fold a batch of runner events into the grid. Returns whether anything
    /// changed, so the caller can skip a repaint.
    pub fn apply_events(&mut self, events: Vec<PingEvent>) -> bool {
        let mut changed = false;
        for event in events {
            match event {
                PingEvent::Result(result) => {
                    self.record(result);
                    changed = true;
                }
                // The header clock is driven from the run start; a finished
                // round must not pull it back to that round's duration.
                PingEvent::RoundDone(_) => {}
                PingEvent::BatchDone(_) => {
                    self.stop_runner();
                    changed = true;
                }
            }
        }
        changed
    }

    /// Store one result and move its target between the two counts. A
    /// continuous sweep reports every target once per round, so a later result
    /// replaces the earlier one instead of being counted again.
    fn record(&mut self, result: PingResult) {
        let success = result.success;
        if let Some(previous) = self.results.insert(result.ip.clone(), result) {
            *self.count_mut(previous.success) -= 1;
        }
        *self.count_mut(success) += 1;
    }

    fn count_mut(&mut self, success: bool) -> &mut usize {
        if success {
            &mut self.reachable
        } else {
            &mut self.unreachable
        }
    }

    /// Advance the header clock while the sweep runs.
    pub fn tick_elapsed(&mut self) -> bool {
        tick_elapsed_clock(self.running, self.started_at, &mut self.last_elapsed_ms)
    }

    pub fn stop_runner(&mut self) {
        retire(&mut self.runner, PingSweepRunner::stop);
        self.running = false;
        settle_elapsed_clock(&mut self.started_at, &mut self.last_elapsed_ms);
    }
    pub fn close(&mut self) {
        self.window.cancel_open();
        self.window = ChildWindowSlot::default();
        self.stop_runner();
    }
}

/// One host in the scan table.
///
/// Only hosts that answered become rows. The protocol columns are the ports the
/// scan probed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostScanRow {
    pub ip: Ipv4Addr,
    /// Whether the host answered at all. Silent hosts are kept so the status
    /// line can report how many were probed, but they are never displayed.
    pub alive: bool,
    pub mac: Option<String>,
    pub hostname: Option<String>,
    /// Probed protocol ports with their state, ascending by port.
    pub ports: Vec<(u16, PortState)>,
    pub rtt_ms: Option<u64>,
    /// The value is still being looked up, so the cell must not be drawn like a
    /// final "there is none": the user cannot tell a slow answer from no answer
    /// otherwise.
    pub mac_pending: bool,
    pub name_pending: bool,
    pub ports_pending: bool,
}

impl HostScanRow {
    /// A row for the first message about a host. `name_expected` mirrors whether
    /// the run will ask for a reverse lookup, because only then is the name
    /// pending rather than absent.
    fn from_update(update: &HostScanHostUpdate, name_expected: bool) -> Self {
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
    fn merge_scan(&mut self, update: &HostScanHostUpdate) {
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
    fn apply_name(&mut self, hostname: Option<String>) -> bool {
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
    fn apply_neighbor(&mut self, mac: String) -> bool {
        let changed = !self.alive || self.mac_pending || self.mac.as_deref() != Some(mac.as_str());
        self.alive = true;
        self.mac = Some(mac);
        self.mac_pending = false;
        changed
    }

    /// Stop drawing unanswered cells as in flight. Returns whether any was.
    fn settle_pending(&mut self) -> bool {
        let changed = self.mac_pending || self.name_pending || self.ports_pending;
        self.mac_pending = false;
        self.name_pending = false;
        self.ports_pending = false;
        changed
    }

    pub fn port_state(&self, port: u16) -> Option<PortState> {
        self.ports
            .iter()
            .find(|(probed, _)| *probed == port)
            .map(|(_, state)| *state)
    }
}

/// Network scan state.
///
/// The runner publishes events; this state folds them into rows. Rows are
/// republished as one `Arc<[HostScanRow]>` snapshot so a 65 000-host sweep never
/// deep-copies the table per frame.
#[derive(Default)]
pub struct HostScanState {
    pub window: ChildWindowSlot,
    runner: Option<(HostScanRunner, BackgroundCleanup)>,
    /// Every probed host, keyed for a stable IP order. Rows are the alive subset.
    pending: BTreeMap<Ipv4Addr, HostScanRow>,
    /// Lookup answers for hosts that have no row yet. A neighbour entry starts
    /// a host's only lookup before any probe reported it, so the answer can
    /// arrive first; it is held here and applied when the row is created.
    early_names: HashMap<Ipv4Addr, Option<String>>,
    /// Alive rows in IP order; only the `Arc` is cloned when rendering.
    pub rows: Arc<[HostScanRow]>,
    pub targets: Vec<String>,
    pub config: HostScanConfig,
    pub running: bool,
    /// Hosts that finished probing, and how many of them answered.
    pub probed: usize,
    pub alive: usize,
    pub elapsed_ms: u64,
    started_at: Option<Instant>,
    pub last_error: Option<String>,
    /// Target pushed in from another tool, with a generation so an open window
    /// applies each request exactly once.
    pub target_request: Option<(u64, String)>,
    target_request_seq: u64,
}

impl HostScanState {
    pub fn is_open(&self) -> bool {
        self.window.is_open()
    }
    pub fn is_open_or_pending(&self) -> bool {
        self.window.is_open_or_pending()
    }
    pub fn begin_open(&mut self) -> bool {
        self.window.begin_open()
    }
    pub fn cancel_open(&mut self) {
        self.window.cancel_open();
    }
    pub fn finish_open(&mut self, handle: NyaWindowHandle) {
        self.window.finish_open(handle);
    }

    /// Fill this tool's target draft with a host chosen elsewhere in the app.
    pub fn request_target(&mut self, ip: &str) {
        self.request_targets(&[ip.to_string()]);
    }

    /// Fill this tool's target draft with a whole list of hosts, as another
    /// tool would after expanding a network.
    pub fn request_targets(&mut self, targets: &[String]) {
        self.target_request_seq = self.target_request_seq.wrapping_add(1);
        self.target_request = Some((self.target_request_seq, targets.join("\n")));
        self.targets = targets.to_vec();
    }

    /// Advance the elapsed clock while the standard scan runs.
    pub fn tick_elapsed(&mut self) -> bool {
        tick_elapsed_clock(self.running, self.started_at, &mut self.elapsed_ms)
    }

    /// The live runner, for the event pump to drain.
    pub fn runner(&self) -> Option<&HostScanRunner> {
        self.runner.as_ref().map(|(runner, _)| runner)
    }

    /// Elapsed time to display: live while the run is in flight, final after it
    /// ends. Reading the clock here keeps the header moving even on a tick that
    /// carried no host results.
    pub fn elapsed_now(&self) -> u64 {
        live_elapsed_clock(self.running, self.started_at, self.elapsed_ms)
    }

    /// Worst case for the current target list: every host stays silent, so
    /// each echo and each port probe burns its full timeout.
    pub fn worst_case_ms(&self) -> u64 {
        let hosts = self.targets.len();
        let ping = if self.config.ping {
            worst_case_ms(
                hosts,
                self.config.concurrency,
                self.config.ping_timeout_ms * u64::from(self.config.ping_count),
            )
        } else {
            0
        };
        ping + worst_case_ms(
            hosts.saturating_mul(host_scan_ports().len()),
            self.config.concurrency,
            self.config.connect_timeout_ms,
        )
    }

    /// Start a standard scan. Any previous run is stopped first, so only one
    /// standard runner exists at a time.
    pub fn start(
        &mut self,
        targets: Vec<String>,
        config: HostScanConfig,
        cleanup: BackgroundCleanup,
    ) -> Result<(), String> {
        self.stop();
        let ports = host_scan_ports()
            .iter()
            .map(|(port, _)| *port)
            .collect::<Vec<_>>();
        let runner = HostScanRunner::start(targets.clone(), ports, config.clone(), false)?;
        self.targets = targets;
        self.config = config;
        self.pending.clear();
        self.early_names.clear();
        self.rows = Arc::from(Vec::new());
        self.probed = 0;
        self.alive = 0;
        self.last_error = None;
        start_elapsed_clock(&mut self.started_at, &mut self.elapsed_ms);
        self.runner = Some((runner, cleanup));
        self.running = true;
        Ok(())
    }

    /// Stop the run. The retired runner is never read again, so nothing can
    /// still answer a pending cell; they are settled here rather than left
    /// spinning beside a stopped scan.
    pub fn stop(&mut self) {
        retire(&mut self.runner, HostScanRunner::stop);
        self.running = false;
        settle_elapsed_clock(&mut self.started_at, &mut self.elapsed_ms);
        self.early_names.clear();
        if self.settle_pending_cells() {
            self.rebuild_rows();
        }
    }

    /// Settle every row. Returns whether a displayed row changed; a silent
    /// host has pending cells too, but it is never drawn.
    fn settle_pending_cells(&mut self) -> bool {
        let mut changed = false;
        for row in self.pending.values_mut() {
            let settled = row.settle_pending();
            changed |= settled && row.alive;
        }
        changed
    }

    /// Fold a batch of runner events into the table. Returns whether anything
    /// changed, so the caller can skip a repaint.
    ///
    /// The row snapshot is rebuilt only when a displayed row changed. Most of a
    /// wide sweep is silent hosts, which move the probed count and nothing else.
    pub fn apply_events(&mut self, events: Vec<HostScanEvent>) -> bool {
        let name_expected = self.config.resolve_names;
        let mut changed = false;
        let mut rows_changed = false;
        for event in events {
            match event {
                HostScanEvent::Host(update) => {
                    let ip = update.ip;
                    changed = true;
                    if let Some(row) = self.pending.get_mut(&ip) {
                        row.merge_scan(&update);
                        rows_changed |= row.alive;
                    } else {
                        let mut row = HostScanRow::from_update(&update, name_expected);
                        if let Some(hostname) = self.early_names.remove(&ip) {
                            row.apply_name(hostname);
                        }
                        rows_changed |= row.alive;
                        self.pending.insert(ip, row);
                    }
                }
                HostScanEvent::HostName { ip, hostname } => match self.pending.get_mut(&ip) {
                    Some(row) => rows_changed |= row.apply_name(hostname),
                    None => {
                        self.early_names.insert(ip, hostname);
                    }
                },
                HostScanEvent::Neighbor { ip, mac } => {
                    // An address outside the run's rows is not a scan result.
                    if let Some(row) = self.pending.get_mut(&ip) {
                        rows_changed |= row.apply_neighbor(mac);
                    }
                }
                // Deep runs report progress; this table no longer starts one.
                HostScanEvent::Progress { .. } => {}
                HostScanEvent::Done { .. } => {
                    changed = true;
                    self.running = false;
                    settle_elapsed_clock(&mut self.started_at, &mut self.elapsed_ms);
                    // The probe run is over, but the reverse-lookup pool keeps
                    // draining: the runner is retained so its channel stays
                    // readable and a name computed after `Done` still lands on
                    // its row.
                    // Cells that are still pending are either lookups that were
                    // abandoned at their deadline or probes the run never
                    // completed; showing a spinner forever would claim a scan is
                    // still going.
                    rows_changed |= self.settle_pending_cells();
                }
            }
        }
        self.probed = self.pending.len();
        if rows_changed {
            self.rebuild_rows();
        }
        changed || rows_changed
    }

    /// Republish the alive rows as one snapshot.
    fn rebuild_rows(&mut self) {
        self.probed = self.pending.len();
        self.rows = self
            .pending
            .values()
            .filter(|row| row.alive)
            .cloned()
            .collect::<Vec<_>>()
            .into();
        self.alive = self.rows.len();
    }

    /// Close the window and stop the run.
    pub fn close(&mut self) {
        self.window.cancel_open();
        self.window = ChildWindowSlot::default();
        self.stop();
    }
}

/// One row of the port scan results table.
///
/// The rows are a projection of the probed ports after the "only open ports"
/// filter, so the table never has to know about the filter itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortScanRow {
    pub port: u16,
    pub service: Option<&'static str>,
    pub state: PortState,
}

/// Editable ports of one group, before they are saved.
///
/// `id` is `None` while a new group is being created, so the same editor serves
/// "edit the ports of this group" and "create a group".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortScanDraft {
    pub id: Option<String>,
    /// Name of a user group; empty for a preset, whose label comes from the
    /// translation catalog.
    pub name: String,
    pub ports: Vec<u16>,
}

/// Fold a saved document into what the window and the runner actually use.
///
/// `0` in the concurrency field means "the user never chose one", so it is
/// replaced by the scan runtime's recommendation — the same expression the host
/// scan uses — instead of leaving the field showing a value the runner ignores.
fn resolved_settings(settings: PortScanSettings) -> PortScanSettings {
    let mut settings = settings.sanitized();
    if settings.concurrency == 0 {
        settings.concurrency = recommended_concurrency();
    }
    settings
}

/// Port scan state.
///
/// The saved settings are the authority for the catalogue, the selected group
/// and the scan parameters; the probed states are the authority for the table.
/// Rows are republished as one `Arc<[PortScanRow]>` snapshot so a full-range
/// scan never deep-copies the table per frame.
pub struct PortScanState {
    pub window: ChildWindowSlot,
    runner: Option<(PortScanRunner, BackgroundCleanup)>,
    settings: PortScanSettings,
    /// Group editor draft; `None` while the editor is closed.
    pub draft: Option<PortScanDraft>,
    /// Bumped on every edit, so a delayed save result cannot replace a newer
    /// draft.
    pub settings_revision: u64,
    /// Every probed port of the current run, ascending.
    states: BTreeMap<u16, PortState>,
    /// Rows after the filter, for rendering.
    pub rows: Arc<[PortScanRow]>,
    pub total: u16,
    pub open: usize,
    pub closed: usize,
    pub filtered: usize,
    pub running: bool,
    /// The last run hit the engine's deadline with ports still unprobed.
    pub timed_out: bool,
    pub elapsed_ms: u64,
    /// The address the current (or last) run resolved its host to.
    pub target: Option<Ipv4Addr>,
    pub last_error: Option<String>,
    /// Host pushed in from another tool, with a generation so an open window
    /// applies each request exactly once.
    pub host_request: Option<(u64, String)>,
    host_request_seq: u64,
    started_at: Option<Instant>,
}

impl Default for PortScanState {
    /// Spelled out instead of derived: the derived version would leave the
    /// worker count unset (`0`), and `new` builds on this default.
    fn default() -> Self {
        Self {
            window: ChildWindowSlot::default(),
            runner: None,
            settings: resolved_settings(PortScanSettings::default()),
            draft: None,
            settings_revision: 0,
            states: BTreeMap::new(),
            rows: Arc::from(Vec::new()),
            total: 0,
            open: 0,
            closed: 0,
            filtered: 0,
            running: false,
            timed_out: false,
            elapsed_ms: 0,
            target: None,
            last_error: None,
            host_request: None,
            host_request_seq: 0,
            started_at: None,
        }
    }
}

impl PortScanState {
    pub fn new(settings: PortScanSettings) -> Self {
        Self {
            settings: resolved_settings(settings),
            ..Self::default()
        }
    }

    pub fn is_open(&self) -> bool {
        self.window.is_open()
    }
    pub fn is_open_or_pending(&self) -> bool {
        self.window.is_open_or_pending()
    }
    pub fn begin_open(&mut self) -> bool {
        self.window.begin_open()
    }
    pub fn cancel_open(&mut self) {
        self.window.cancel_open();
    }
    pub fn finish_open(&mut self, handle: NyaWindowHandle) {
        self.window.finish_open(handle);
    }

    /// The live runner, for the event pump to drain.
    pub fn runner(&self) -> Option<&PortScanRunner> {
        self.runner.as_ref().map(|(runner, _)| runner)
    }

    /// Fill the host field with an address chosen elsewhere in the app.
    pub fn request_host(&mut self, host: &str) {
        self.host_request_seq = self.host_request_seq.wrapping_add(1);
        self.host_request = Some((self.host_request_seq, host.to_string()));
        self.set_host_input(host.to_string());
    }

    /// Advance the elapsed clock while the scan runs.
    pub fn tick_elapsed(&mut self) -> bool {
        tick_elapsed_clock(self.running, self.started_at, &mut self.elapsed_ms)
    }

    /// Elapsed time to display: live while the run is in flight, final after it
    /// ends. Computing it at render time keeps the header moving no matter how
    /// often the pump folds events.
    pub fn elapsed_now(&self) -> u64 {
        live_elapsed_clock(self.running, self.started_at, self.elapsed_ms)
    }

    // Each submission gets its own revision, including retries of an unchanged draft.
    pub(super) fn advance_revision(&mut self) -> u64 {
        self.settings_revision = self.settings_revision.wrapping_add(1);
        self.settings_revision
    }

    pub(super) fn edit_draft(&mut self) -> Option<&mut PortScanDraft> {
        self.draft.as_ref()?;
        self.advance_revision();
        self.draft.as_mut()
    }

    pub fn settings(&self) -> &PortScanSettings {
        &self.settings
    }

    /// Replace the saved settings from storage. Always applied through
    /// `sanitized`, so the window never shows a value the worker would clamp.
    pub fn set_settings(&mut self, settings: PortScanSettings) {
        self.settings = resolved_settings(settings);
        self.rebuild_rows();
    }

    pub fn selected_group(&self) -> PortScanGroup {
        self.settings.selected()
    }

    /// The ports a scan started now would probe.
    pub fn scan_ports(&self) -> Result<Vec<u16>, PortSpecError> {
        self.settings.scan_ports()
    }

    pub fn select_group(&mut self, id: &str) {
        self.settings.select(id);
        self.advance_revision();
    }

    pub fn custom_input(&self) -> &str {
        &self.settings.custom_input
    }

    pub fn set_custom_input(&mut self, value: String) {
        if self.settings.custom_input == value {
            return;
        }
        self.advance_revision();
        self.settings.custom_input = value;
    }

    pub fn show_closed(&self) -> bool {
        self.settings.show_closed
    }

    pub fn set_show_closed(&mut self, value: bool) {
        if self.settings.show_closed == value {
            return;
        }
        self.advance_revision();
        self.settings.show_closed = value;
        self.rebuild_rows();
    }

    pub fn connect_timeout_ms(&self) -> u64 {
        self.settings.connect_timeout_ms
    }

    pub fn set_connect_timeout_ms(&mut self, value: u64) {
        if self.settings.connect_timeout_ms == value {
            return;
        }
        self.advance_revision();
        self.settings.connect_timeout_ms = value;
    }

    pub fn concurrency(&self) -> u32 {
        self.settings.concurrency
    }

    pub fn set_concurrency(&mut self, value: u32) {
        if self.settings.concurrency == value {
            return;
        }
        self.advance_revision();
        self.settings.concurrency = value;
    }

    pub fn host_input(&self) -> &str {
        &self.settings.last_host
    }

    pub fn set_host_input(&mut self, value: String) {
        if self.settings.last_host == value {
            return;
        }
        self.advance_revision();
        self.settings.last_host = value;
    }

    pub fn probed(&self) -> usize {
        self.states.len()
    }

    /// Start scanning the saved host with the selected group's ports. Any
    /// previous run is stopped first, so only one runner exists at a time.
    pub fn start(&mut self, cleanup: BackgroundCleanup) -> Result<(), String> {
        self.stop();
        let ports = self
            .settings
            .scan_ports()
            .map_err(|error| error.to_string())?;
        let config = PortScanConfig {
            connect_timeout_ms: self.settings.connect_timeout_ms,
            concurrency: self.settings.concurrency,
        };
        let runner = PortScanRunner::start(self.settings.last_host.clone(), ports, config)?;
        self.states.clear();
        self.rows = Arc::from(Vec::new());
        self.total = 0;
        self.open = 0;
        self.closed = 0;
        self.filtered = 0;
        self.timed_out = false;
        self.target = None;
        self.last_error = None;
        start_elapsed_clock(&mut self.started_at, &mut self.elapsed_ms);
        self.runner = Some((runner, cleanup));
        self.running = true;
        Ok(())
    }

    pub fn stop(&mut self) {
        retire(&mut self.runner, PortScanRunner::stop);
        self.running = false;
        settle_elapsed_clock(&mut self.started_at, &mut self.elapsed_ms);
    }

    /// Open the editor for a group, seeded with the ports it scans now.
    pub fn begin_draft(&mut self, id: &str) {
        let Some(group) = self.settings.group(id) else {
            return;
        };
        if !group.is_editable() {
            return;
        }
        self.advance_revision();
        self.draft = Some(PortScanDraft {
            id: Some(id.to_string()),
            name: group.user_name().unwrap_or_default().to_string(),
            ports: self.settings.group_ports(id),
        });
    }

    /// Open the editor for a group that does not exist yet.
    pub fn begin_new_draft(&mut self) {
        self.advance_revision();
        self.draft = Some(PortScanDraft {
            id: None,
            name: String::new(),
            ports: Vec::new(),
        });
    }

    pub fn set_draft_name(&mut self, name: String) {
        if let Some(draft) = self.edit_draft() {
            draft.name = name;
        }
    }

    pub fn discard_draft(&mut self) {
        self.draft = None;
    }

    /// Fold the draft into the saved groups and hand back the settings to
    /// persist. A preset list that matches the defaults drops the override, so
    /// a future default port still reaches a user who edited the group back. A
    /// rejected draft stays open so the user can correct it.
    pub fn commit_draft(&mut self) -> Result<Option<PortScanSettings>, PortScanGroupError> {
        let Some(draft) = self.draft.clone() else {
            return Ok(None);
        };
        let result = match draft.id.as_deref() {
            Some(id) => {
                self.settings.set_group_ports(id, draft.ports.clone());
                Ok(())
            }
            None => self
                .settings
                .add_group(&draft.name, draft.ports.clone())
                .map(|id| self.settings.select(&id)),
        };
        match result {
            Ok(()) => {
                self.draft = None;
                self.advance_revision();
                self.rebuild_rows();
                Ok(Some(self.settings.clone()))
            }
            Err(error) => {
                self.draft = Some(draft);
                Err(error)
            }
        }
    }

    /// Delete the user group the draft edits. Presets are never removed.
    pub fn delete_draft_group(&mut self) -> Option<PortScanSettings> {
        let id = self.draft.take()?.id?;
        if !self.settings.remove_group(&id) {
            return None;
        }
        self.advance_revision();
        Some(self.settings.clone())
    }

    /// Fold a batch of runner events into the table. Returns whether anything
    /// changed, so the caller can skip a repaint.
    ///
    /// The counts follow every result, but the row snapshot is rebuilt only
    /// when a displayed row changed: with closed ports hidden, a batch that
    /// touched no open port leaves the table as it was.
    pub fn apply_events(&mut self, events: Vec<PortScanEvent>) -> bool {
        if events.is_empty() {
            return false;
        }
        let show_closed = self.settings.show_closed;
        let mut rows_changed = false;
        for event in events {
            match event {
                PortScanEvent::Resolved { host, total } => {
                    self.target = Some(host);
                    self.total = total;
                }
                PortScanEvent::Ports { entries } => {
                    for (port, state) in entries {
                        let previous = self.record(port, state);
                        rows_changed |= previous != Some(state)
                            && (show_closed
                                || state.is_open()
                                || previous.is_some_and(PortState::is_open));
                    }
                }
                PortScanEvent::Done { timed_out, .. } => {
                    self.stop();
                    self.timed_out = timed_out;
                }
                PortScanEvent::Failed { message } => {
                    self.stop();
                    self.last_error = Some(message);
                }
            }
        }
        if rows_changed {
            self.rebuild_rows();
        }
        true
    }

    /// Store one result and move its port between the three counts. Returns
    /// the state the port had before, so a repeated report is counted once.
    fn record(&mut self, port: u16, state: PortState) -> Option<PortState> {
        let previous = self.states.insert(port, state);
        if let Some(previous) = previous {
            *self.count_mut(previous) -= 1;
        }
        *self.count_mut(state) += 1;
        previous
    }

    fn count_mut(&mut self, state: PortState) -> &mut usize {
        match state {
            PortState::Open => &mut self.open,
            PortState::Closed => &mut self.closed,
            PortState::Filtered => &mut self.filtered,
        }
    }

    /// Republish the filtered rows.
    fn rebuild_rows(&mut self) {
        let show_closed = self.settings.show_closed;
        self.rows = self
            .states
            .iter()
            .filter(|(_, state)| show_closed || state.is_open())
            .map(|(port, state)| PortScanRow {
                port: *port,
                service: port_service_name(*port),
                state: *state,
            })
            .collect::<Vec<_>>()
            .into();
    }

    /// Close the window, stop the run and drop an unsaved draft.
    pub fn close(&mut self) {
        self.window.cancel_open();
        self.window = ChildWindowSlot::default();
        self.stop();
        self.draft = None;
    }
}

pub(in crate::features) struct NetworkToolsFeatureState {
    settings: NetworkToolsSettings,
    /// Per-service editable snapshot, populated when its window opens.
    drafts: HashMap<NetworkToolKind, NetworkToolDraft>,
    /// Saved snapshot used to restore the draft when the window is cancelled.
    draft_backups: HashMap<NetworkToolKind, NetworkToolDraft>,
    config_windows: HashMap<NetworkToolKind, ConfigWindowEntry>,
    runtime: Option<NetworkToolsRuntime>,
    cleanup: Option<BackgroundCleanup>,
    statuses: HashMap<NetworkToolKind, NetworkToolStatus>,
    generations: HashMap<NetworkToolKind, u64>,
    pending_operations: HashSet<NetworkToolKind>,
    config_revisions: HashMap<NetworkToolKind, u64>,
    close_after_restart: HashMap<NetworkToolKind, u64>,
    events: Option<Receiver<NetworkToolEvent>>,
    pub(super) pump: Option<Task<()>>,
    transfers: HashMap<NetworkToolKind, Vec<TransferSnapshot>>,
    /// Enumerated once when a configuration window opens; rendering only reads
    /// this snapshot and never touches the network stack.
    bind_options: HashMap<NetworkToolKind, Vec<BindOption>>,
    /// Last directory existence/readability probe, with the exact path it was
    /// taken for so an edited path does not inherit a stale error.
    root_dir_probes: HashMap<NetworkToolKind, (String, bool)>,
    status_messages: HashMap<NetworkToolKind, String>,
    /// Last reported host key fingerprint per listener (SSH only).
    host_key_fingerprints: HashMap<NetworkToolKind, String>,
    // Ping sweep (diagnostic tool, not a listening service)
    pub ping: PingState,
    // Network scan (diagnostic tool, not a listening service)
    pub host_scan: HostScanState,
    // Port scan (diagnostic tool, not a listening service)
    pub port_scan: PortScanState,
}

impl NetworkToolsFeatureState {
    pub(in crate::features) fn new(settings: NetworkToolsSettings) -> Self {
        let (sender, receiver) = sync_channel(EVENT_CHANNEL_CAPACITY);
        let mut status_messages = HashMap::new();
        let runtime = match NetworkToolsRuntime::new(sender) {
            Ok(runtime) => Some(runtime),
            Err(error) => {
                status_messages.insert(NetworkToolKind::Tftp, error.to_string());
                None
            }
        };
        let port_scan = PortScanState::new(settings.port_scan.clone());
        Self {
            settings,
            drafts: HashMap::new(),
            draft_backups: HashMap::new(),
            config_windows: HashMap::new(),
            runtime,
            cleanup: None,
            statuses: HashMap::new(),
            generations: HashMap::new(),
            pending_operations: HashSet::new(),
            config_revisions: HashMap::new(),
            close_after_restart: HashMap::new(),
            events: Some(receiver),
            pump: None,
            transfers: HashMap::new(),
            bind_options: HashMap::new(),
            root_dir_probes: HashMap::new(),
            status_messages,
            host_key_fingerprints: HashMap::new(),
            ping: PingState::default(),
            host_scan: HostScanState::default(),
            port_scan,
        }
    }

    /// Apply a finished save. A delayed result may only reach the port scan
    /// tool when nothing has been edited since the save was requested, so a
    /// group editor opened in the meantime keeps its draft.
    pub(super) fn accept_saved_port_scan(
        &mut self,
        settings: PortScanSettings,
        revision: u64,
    ) -> bool {
        if self.port_scan.settings_revision != revision {
            return false;
        }
        self.settings.port_scan = settings.clone();
        self.port_scan.set_settings(settings);
        true
    }

    pub(super) fn is_busy(&self, kind: NetworkToolKind) -> bool {
        self.pending_operations.contains(&kind)
    }

    pub(super) fn begin_operation(&mut self, kind: NetworkToolKind) -> bool {
        self.pending_operations.insert(kind)
    }

    pub(super) fn finish_operation(&mut self, kind: NetworkToolKind) {
        self.pending_operations.remove(&kind);
    }

    pub(super) fn submit(&self, command: RuntimeCommand) -> Result<(), String> {
        self.runtime
            .as_ref()
            .ok_or("network tools are unavailable")?
            .submit(command)
    }

    pub(super) fn take_runtime_results(&self) -> Vec<RuntimeResult> {
        self.runtime
            .as_ref()
            .map(NetworkToolsRuntime::take_results)
            .unwrap_or_default()
    }

    pub(super) fn needs_pump(&self, events_drained: usize) -> bool {
        events_drained == EVENT_BATCH_SIZE
            || !self.pending_operations.is_empty()
            || self.statuses.values().any(NetworkToolStatus::is_running)
            || self.ping.runner().is_some()
            || self.host_scan.runner().is_some()
            || self.port_scan.runner().is_some()
            || self
                .runtime
                .as_ref()
                .is_some_and(NetworkToolsRuntime::has_pending_snapshot)
    }

    pub(super) fn refresh_runtime_snapshot(&mut self) -> bool {
        let Some(snapshot) = self
            .runtime
            .as_ref()
            .and_then(NetworkToolsRuntime::take_snapshot)
        else {
            return false;
        };
        self.apply_runtime_snapshot(snapshot)
    }

    fn apply_runtime_snapshot(&mut self, snapshot: RuntimeSnapshot) -> bool {
        let mut changed = false;
        for (
            kind,
            ServiceSnapshot {
                generation,
                status,
                transfers,
            },
        ) in snapshot.services
        {
            let current = self.generations.get(&kind).copied().unwrap_or(0);
            if generation < current
                || (generation == current
                    && self.status(kind) == status
                    && self.transfers(kind) == transfers)
            {
                continue;
            }
            changed = true;
            self.generations.insert(kind, generation);
            self.statuses.insert(kind, status);
            self.transfers.insert(kind, transfers);
        }
        changed
    }

    /// Lifecycle and request events only log. A generation change can still
    /// remove visible transfers before the next runtime snapshot arrives.
    pub(super) fn accept_event(&mut self, event: &NetworkToolEvent) -> (bool, bool) {
        let (kind, generation) = event.service();
        let current = self.generations.entry(kind).or_default();
        if generation < *current {
            return (false, false);
        }
        let mut cleared = false;
        if generation > *current {
            *current = generation;
            cleared = self
                .transfers
                .remove(&kind)
                .is_some_and(|rows| !rows.is_empty());
        }
        (true, cleared)
    }

    pub(super) fn config_revision(&self, kind: NetworkToolKind) -> u64 {
        self.config_revisions.get(&kind).copied().unwrap_or(0)
    }

    pub(super) fn config_matches(&self, kind: NetworkToolKind, revision: u64) -> bool {
        self.is_config_open(kind) && self.config_revision(kind) == revision
    }

    pub(super) fn set_bind_options(&mut self, kind: NetworkToolKind, options: Vec<BindOption>) {
        self.bind_options.insert(kind, options);
    }

    pub(super) fn close_on_restart(&mut self, kind: NetworkToolKind, revision: u64) {
        self.close_after_restart.insert(kind, revision);
    }

    pub(super) fn take_close_on_restart(&mut self, kind: NetworkToolKind) -> bool {
        self.close_after_restart
            .remove(&kind)
            .is_some_and(|revision| self.config_matches(kind, revision))
    }

    pub(super) fn cleanup(&mut self, cx: &gpui::App) -> BackgroundCleanup {
        self.cleanup
            .get_or_insert_with(|| BackgroundCleanup::new(cx.background_executor().clone()))
            .clone()
    }

    pub(in crate::features) fn take_cleanup(&mut self) -> Option<BackgroundCleanup> {
        self.cleanup.take()
    }

    pub(in crate::features) fn take_shutdown(&mut self) -> Option<std::thread::JoinHandle<()>> {
        self.ping.stop_runner();
        self.host_scan.stop();
        self.port_scan.stop();
        // Disconnect before joining: reliable lifecycle sends may be waiting
        // for capacity while the UI is already closing.
        self.events.take();
        self.pump.take();
        self.runtime
            .as_mut()
            .and_then(NetworkToolsRuntime::take_shutdown)
    }

    pub(in crate::features) fn is_running(&self, kind: NetworkToolKind) -> bool {
        self.status(kind).is_running()
    }

    pub(in crate::features) fn status(&self, kind: NetworkToolKind) -> NetworkToolStatus {
        self.statuses.get(&kind).cloned().unwrap_or_default()
    }

    #[cfg(test)]
    pub(super) fn apply_saved_settings(&mut self, settings: NetworkToolsSettings) {
        self.settings = settings;
    }

    pub(in crate::features) fn settings(&self) -> &NetworkToolsSettings {
        &self.settings
    }

    pub(in crate::features) fn status_message(&self, kind: NetworkToolKind) -> Option<&str> {
        self.status_messages.get(&kind).map(String::as_str)
    }

    pub(in crate::features) fn set_status_message(
        &mut self,
        kind: NetworkToolKind,
        message: Option<String>,
    ) {
        match message {
            Some(message) => {
                self.status_messages.insert(kind, message);
            }
            None => {
                self.status_messages.remove(&kind);
            }
        }
    }

    /// The SSH listener's last reported host key fingerprint.
    pub(in crate::features) fn host_key_fingerprint(&self, kind: NetworkToolKind) -> Option<&str> {
        self.host_key_fingerprints.get(&kind).map(String::as_str)
    }

    pub(in crate::features) fn set_host_key_fingerprint(
        &mut self,
        kind: NetworkToolKind,
        fingerprint: String,
    ) {
        self.host_key_fingerprints.insert(kind, fingerprint);
    }

    /// Whether a configuration session exists for this service. A session is
    /// created when the open is requested and removed when it ends, so it also
    /// covers the gap before the OS window appears.
    pub(in crate::features) fn is_config_open(&self, kind: NetworkToolKind) -> bool {
        self.config_windows.contains_key(&kind)
    }

    pub(in crate::features) fn config_window_is_open_or_pending(&self) -> bool {
        self.config_windows
            .values()
            .any(|entry| entry.window.is_open_or_pending())
    }

    pub(in crate::features) fn begin_window_open(&mut self, kind: NetworkToolKind) -> bool {
        self.config_windows
            .entry(kind)
            .or_default()
            .window
            .begin_open()
    }

    pub(in crate::features) fn config_window_handle(
        &self,
        kind: NetworkToolKind,
    ) -> Option<NyaWindowHandle> {
        self.config_windows
            .get(&kind)
            .and_then(|entry| entry.window.handle())
    }

    pub(in crate::features) fn config_window_is_pending(&self, kind: NetworkToolKind) -> bool {
        self.config_windows
            .get(&kind)
            .is_some_and(|entry| entry.window.is_pending())
    }

    pub(in crate::features) fn config_window_slot(
        &mut self,
        kind: NetworkToolKind,
    ) -> Option<&mut ChildWindowSlot> {
        self.config_windows
            .get_mut(&kind)
            .map(|entry| &mut entry.window)
    }

    pub(in crate::features) fn attach_config_window(
        &mut self,
        kind: NetworkToolKind,
        handle: NyaWindowHandle,
    ) {
        if let Some(entry) = self.config_windows.get_mut(&kind) {
            entry.window.finish_open(handle);
            entry.reopen_on_unlock = false;
        }
    }

    pub(in crate::features) fn fail_config_window(&mut self, kind: NetworkToolKind) {
        if let Some(mut entry) = self.config_windows.remove(&kind) {
            entry.window.fail_open();
        }
    }

    /// End the session for one service and hand back its window, if any. Other
    /// services' sessions are untouched.
    pub(in crate::features) fn end_config_session(
        &mut self,
        kind: NetworkToolKind,
    ) -> Option<NyaWindowHandle> {
        self.config_windows
            .remove(&kind)
            .and_then(|entry| entry.window.handle())
    }

    /// Close every service's window for the lock screen, keeping the drafts and
    /// the intent to reopen. Returns the windows that were actually open.
    pub(in crate::features) fn suspend_config_windows(&mut self) -> Vec<NyaWindowHandle> {
        let mut handles = Vec::new();
        for entry in self.config_windows.values_mut() {
            if !entry.window.is_open_or_pending() {
                continue;
            }
            entry.reopen_on_unlock = true;
            entry.window.cancel_open();
            if let Some(handle) = entry.window.handle() {
                entry.window.clear();
                handles.push(handle);
            }
        }
        handles
    }

    /// Consume the services whose windows must come back after unlocking.
    pub(in crate::features) fn take_reopen_kinds(&mut self) -> Vec<NetworkToolKind> {
        self.config_windows
            .iter_mut()
            .filter_map(|(kind, entry)| {
                std::mem::take(&mut entry.reopen_on_unlock).then_some(*kind)
            })
            .collect()
    }

    /// Snapshot the saved settings into the draft before the window edits them.
    pub(in crate::features) fn begin_config_edit(&mut self, kind: NetworkToolKind) {
        *self.config_revisions.entry(kind).or_default() += 1;
        let mut draft = match kind {
            NetworkToolKind::Tftp => NetworkToolDraft::Tftp(self.settings.tftp.clone()),
            NetworkToolKind::Ftp => NetworkToolDraft::Ftp(self.settings.ftp.clone()),
            NetworkToolKind::Http => NetworkToolDraft::Http(self.settings.http.clone()),
            NetworkToolKind::Ssh => NetworkToolDraft::Ssh(self.settings.ssh.clone()),
            NetworkToolKind::Telnet => NetworkToolDraft::Telnet(self.settings.telnet.clone()),
            NetworkToolKind::Ntp => NetworkToolDraft::Ntp(self.settings.ntp.clone()),
        };
        // The backup keeps the saved value (possibly an empty directory) so
        // Cancel restores exactly what is persisted.
        self.draft_backups.insert(kind, draft.clone());
        // Only legacy TFTP has an implicit share directory.
        if kind == NetworkToolKind::Tftp
            && draft.root_dir().trim().is_empty()
            && let Some(directory) = super::default_networktools_share_dir()
        {
            draft.set_root_dir(directory.display().to_string());
        }
        self.root_dir_probes.remove(&kind);
        let options = super::common::form::bind_options(&[], draft.bind_address());
        self.bind_options.insert(kind, options);
        self.drafts.insert(kind, draft);
    }

    pub(in crate::features) fn discard_config_edits(&mut self, kind: NetworkToolKind) {
        if let Some(backup) = self.draft_backups.remove(&kind) {
            self.drafts.insert(kind, backup);
        }
    }

    pub(in crate::features) fn commit_config_edits(&mut self, kind: NetworkToolKind) {
        if let Some(draft) = self.drafts.get(&kind) {
            draft.clone().apply(&mut self.settings);
        }
        self.draft_backups.remove(&kind);
    }

    pub(super) fn needs_share_directory(&self, kind: NetworkToolKind) -> bool {
        match kind {
            NetworkToolKind::Tftp => false,
            NetworkToolKind::Ftp => self.settings.ftp.root_dir.trim().is_empty(),
            NetworkToolKind::Http => self.settings.http.root_dir.trim().is_empty(),
            NetworkToolKind::Ssh => self.settings.ssh.root_dir.trim().is_empty(),
            // A Telnet listener has no share directory; its working directory
            // is optional and defaults to the user's home.
            NetworkToolKind::Telnet => false,
            // NTP serves time, not files.
            NetworkToolKind::Ntp => false,
        }
    }

    // A delayed completion must not roll back changes from another service.
    pub(super) fn accept_saved_draft(&mut self, draft: NetworkToolDraft, revision: u64) {
        let kind = draft.kind();
        if self.config_matches(kind, revision) {
            self.drafts.insert(kind, draft);
            self.commit_config_edits(kind);
        } else {
            draft.apply(&mut self.settings);
        }
    }

    /// The service's draft directory. Falls back to the saved settings when no
    /// window has opened yet, so a caller never sees a fabricated default.
    pub(in crate::features) fn draft_root_dir(&self, kind: NetworkToolKind) -> String {
        self.drafts
            .get(&kind)
            .map(|draft| draft.root_dir().to_string())
            .unwrap_or_else(|| match kind {
                NetworkToolKind::Tftp => self.settings.tftp.root_dir.clone(),
                NetworkToolKind::Ftp => self.settings.ftp.root_dir.clone(),
                NetworkToolKind::Http => self.settings.http.root_dir.clone(),
                NetworkToolKind::Ssh => self.settings.ssh.root_dir.clone(),
                NetworkToolKind::Telnet => self.settings.telnet.working_dir.clone(),
                NetworkToolKind::Ntp => String::new(),
            })
    }

    pub(in crate::features) fn draft_bind_address(&self, kind: NetworkToolKind) -> String {
        self.drafts
            .get(&kind)
            .map(|draft| draft.bind_address().to_string())
            .unwrap_or_else(|| match kind {
                NetworkToolKind::Tftp => self.settings.tftp.bind_address.clone(),
                NetworkToolKind::Ftp => self.settings.ftp.bind_address.clone(),
                NetworkToolKind::Http => self.settings.http.bind_address.clone(),
                NetworkToolKind::Ssh => self.settings.ssh.bind_address.clone(),
                NetworkToolKind::Telnet => self.settings.telnet.bind_address.clone(),
                NetworkToolKind::Ntp => self.settings.ntp.bind_address.clone(),
            })
    }

    /// Update one service's draft bind address from the shared selector.
    pub(in crate::features) fn set_draft_bind_address(
        &mut self,
        kind: NetworkToolKind,
        value: String,
    ) {
        if self.drafts.contains_key(&kind) {
            self.drafts
                .get_mut(&kind)
                .expect("checked above")
                .set_bind_address(value);
        }
    }

    /// The TFTP draft. Falls back to the saved settings when no window has
    /// opened yet, so a caller never sees a fabricated default.
    pub(in crate::features) fn tftp_draft(&self) -> TftpSettings {
        match self.drafts.get(&NetworkToolKind::Tftp) {
            Some(NetworkToolDraft::Tftp(draft)) => draft.clone(),
            _ => self.settings.tftp.clone(),
        }
    }

    pub(in crate::features) fn set_tftp_draft(&mut self, draft: TftpSettings) {
        self.drafts
            .insert(NetworkToolKind::Tftp, NetworkToolDraft::Tftp(draft));
    }

    /// Mutable TFTP draft for the form's switches. Creates the entry from the
    /// saved settings if the window has not populated it yet.
    pub(in crate::features) fn tftp_draft_mut(&mut self) -> &mut TftpSettings {
        let kind = NetworkToolKind::Tftp;
        if !self.drafts.contains_key(&kind) {
            let draft = self.settings.tftp.clone();
            self.drafts.insert(kind, NetworkToolDraft::Tftp(draft));
        }
        match self.drafts.get_mut(&kind) {
            Some(NetworkToolDraft::Tftp(draft)) => draft,
            _ => unreachable!("the TFTP draft was just inserted"),
        }
    }

    /// The FTP draft. Falls back to the saved settings when no window has
    /// opened yet, so a caller never sees a fabricated default.
    pub(in crate::features) fn ftp_draft(&self) -> FtpSettings {
        match self.drafts.get(&NetworkToolKind::Ftp) {
            Some(NetworkToolDraft::Ftp(draft)) => draft.clone(),
            _ => self.settings.ftp.clone(),
        }
    }

    pub(in crate::features) fn set_ftp_draft(&mut self, draft: FtpSettings) {
        self.drafts
            .insert(NetworkToolKind::Ftp, NetworkToolDraft::Ftp(draft));
    }

    /// Mutable FTP draft for the form's switches. Creates the entry from the
    /// saved settings if the window has not populated it yet.
    pub(in crate::features) fn ftp_draft_mut(&mut self) -> &mut FtpSettings {
        let kind = NetworkToolKind::Ftp;
        if !self.drafts.contains_key(&kind) {
            let draft = self.settings.ftp.clone();
            self.drafts.insert(kind, NetworkToolDraft::Ftp(draft));
        }
        match self.drafts.get_mut(&kind) {
            Some(NetworkToolDraft::Ftp(draft)) => draft,
            _ => unreachable!("the FTP draft was just inserted"),
        }
    }

    /// The HTTP draft. Falls back to the saved settings when no window has
    /// opened yet, so a caller never sees a fabricated default.
    pub(in crate::features) fn http_draft(&self) -> HttpSettings {
        match self.drafts.get(&NetworkToolKind::Http) {
            Some(NetworkToolDraft::Http(draft)) => draft.clone(),
            _ => self.settings.http.clone(),
        }
    }

    pub(in crate::features) fn set_http_draft(&mut self, draft: HttpSettings) {
        self.drafts
            .insert(NetworkToolKind::Http, NetworkToolDraft::Http(draft));
    }

    /// Mutable HTTP draft for the form's switches. Creates the entry from the
    /// saved settings if the window has not populated it yet.
    pub(in crate::features) fn http_draft_mut(&mut self) -> &mut HttpSettings {
        let kind = NetworkToolKind::Http;
        if !self.drafts.contains_key(&kind) {
            let draft = self.settings.http.clone();
            self.drafts.insert(kind, NetworkToolDraft::Http(draft));
        }
        match self.drafts.get_mut(&kind) {
            Some(NetworkToolDraft::Http(draft)) => draft,
            _ => unreachable!("the HTTP draft was just inserted"),
        }
    }

    /// The SSH draft. Falls back to the saved settings when no window has
    /// opened yet, so a caller never sees a fabricated default.
    pub(in crate::features) fn ssh_draft(&self) -> SshSettings {
        match self.drafts.get(&NetworkToolKind::Ssh) {
            Some(NetworkToolDraft::Ssh(draft)) => draft.clone(),
            _ => self.settings.ssh.clone(),
        }
    }

    pub(in crate::features) fn set_ssh_draft(&mut self, draft: SshSettings) {
        self.drafts
            .insert(NetworkToolKind::Ssh, NetworkToolDraft::Ssh(draft));
    }

    /// Mutable SSH draft for the form's switches. Creates the entry from the
    /// saved settings if the window has not populated it yet.
    pub(in crate::features) fn ssh_draft_mut(&mut self) -> &mut SshSettings {
        let kind = NetworkToolKind::Ssh;
        if !self.drafts.contains_key(&kind) {
            let draft = self.settings.ssh.clone();
            self.drafts.insert(kind, NetworkToolDraft::Ssh(draft));
        }
        match self.drafts.get_mut(&kind) {
            Some(NetworkToolDraft::Ssh(draft)) => draft,
            _ => unreachable!("the SSH draft was just inserted"),
        }
    }

    /// The Telnet draft. Falls back to the saved settings when no window has
    /// opened yet, so a caller never sees a fabricated default.
    pub(in crate::features) fn telnet_draft(&self) -> TelnetSettings {
        match self.drafts.get(&NetworkToolKind::Telnet) {
            Some(NetworkToolDraft::Telnet(draft)) => draft.clone(),
            _ => self.settings.telnet.clone(),
        }
    }

    pub(in crate::features) fn set_telnet_draft(&mut self, draft: TelnetSettings) {
        self.drafts
            .insert(NetworkToolKind::Telnet, NetworkToolDraft::Telnet(draft));
    }

    /// Mutable Telnet draft for the form's switches. Creates the entry from the
    /// saved settings if the window has not populated it yet.
    pub(in crate::features) fn telnet_draft_mut(&mut self) -> &mut TelnetSettings {
        let kind = NetworkToolKind::Telnet;
        if !self.drafts.contains_key(&kind) {
            let draft = self.settings.telnet.clone();
            self.drafts.insert(kind, NetworkToolDraft::Telnet(draft));
        }
        match self.drafts.get_mut(&kind) {
            Some(NetworkToolDraft::Telnet(draft)) => draft,
            _ => unreachable!("the Telnet draft was just inserted"),
        }
    }

    /// The NTP draft. Falls back to the saved settings when no window has
    /// opened yet, so a caller never sees a fabricated default.
    pub(in crate::features) fn ntp_draft(&self) -> NtpSettings {
        match self.drafts.get(&NetworkToolKind::Ntp) {
            Some(NetworkToolDraft::Ntp(draft)) => draft.clone(),
            _ => self.settings.ntp.clone(),
        }
    }

    pub(in crate::features) fn set_ntp_draft(&mut self, draft: NtpSettings) {
        self.drafts
            .insert(NetworkToolKind::Ntp, NetworkToolDraft::Ntp(draft));
    }

    /// Mutable NTP draft for the form's controls. Creates the entry from the
    /// saved settings if the window has not populated it yet.
    pub(in crate::features) fn ntp_draft_mut(&mut self) -> &mut NtpSettings {
        let kind = NetworkToolKind::Ntp;
        if !self.drafts.contains_key(&kind) {
            let draft = self.settings.ntp.clone();
            self.drafts.insert(kind, NetworkToolDraft::Ntp(draft));
        }
        match self.drafts.get_mut(&kind) {
            Some(NetworkToolDraft::Ntp(draft)) => draft,
            _ => unreachable!("the NTP draft was just inserted"),
        }
    }

    pub(in crate::features) fn take_events(&self) -> Vec<NetworkToolEvent> {
        let Some(receiver) = self.events.as_ref() else {
            return Vec::new();
        };
        let mut events = Vec::new();
        events.extend(receiver.try_iter().take(EVENT_BATCH_SIZE));
        events
    }

    pub(in crate::features) fn bind_options(&self, kind: NetworkToolKind) -> &[BindOption] {
        self.bind_options
            .get(&kind)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// `Some(usable)` only when the probe was taken for this exact path.
    pub(in crate::features) fn root_dir_probe(
        &self,
        kind: NetworkToolKind,
        path: &str,
    ) -> Option<bool> {
        self.root_dir_probes
            .get(&kind)
            .filter(|(probed, _)| probed == path)
            .map(|(_, usable)| *usable)
    }

    pub(in crate::features) fn set_root_dir_probe(
        &mut self,
        kind: NetworkToolKind,
        path: String,
        usable: bool,
    ) {
        self.root_dir_probes.insert(kind, (path, usable));
    }

    pub(in crate::features) fn transfers(&self, kind: NetworkToolKind) -> &[TransferSnapshot] {
        self.transfers.get(&kind).map(Vec::as_slice).unwrap_or(&[])
    }
}

impl Drop for NetworkToolsFeatureState {
    fn drop(&mut self) {
        self.take_shutdown();
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestForegroundExecutorExt as _;
    use nyaterm_core::models::networktools::{NetworkToolsSettings, TftpSettings};
    use nyaterm_transport::host_scan::{HostScanEvent, HostScanHostUpdate};
    use nyaterm_transport::networktools::{NetworkToolKind, TransferDirection, TransferSnapshot};
    use nyaterm_transport::tcp_probe::PortState;
    use std::net::Ipv4Addr;
    use std::sync::Arc;

    use super::{
        EVENT_BATCH_SIZE, NetworkToolStatus, NetworkToolsFeatureState, RuntimeSnapshot,
        ServiceSnapshot,
    };

    fn host_update(ip: Ipv4Addr, alive: bool, ports: Vec<(u16, PortState)>) -> HostScanHostUpdate {
        HostScanHostUpdate {
            ip,
            alive,
            rtt_ms: None,
            mac: None,
            hostname: None,
            ports,
            complete: true,
            deep: false,
        }
    }

    fn scan_state() -> super::HostScanState {
        super::HostScanState::default()
    }

    fn state() -> NetworkToolsFeatureState {
        NetworkToolsFeatureState::new(NetworkToolsSettings::default())
    }

    #[gpui::test]
    fn retiring_a_run_disconnects_the_ui_before_background_cleanup(cx: &mut gpui::TestAppContext) {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };
        struct Worker(Arc<AtomicBool>, Arc<AtomicBool>);
        impl Drop for Worker {
            fn drop(&mut self) {
                self.1.store(true, Ordering::Release);
            }
        }
        let cleanup = crate::thread_owner::BackgroundCleanup::new(cx.executor());
        let cancelled = Arc::new(AtomicBool::new(false));
        let dropped = Arc::new(AtomicBool::new(false));
        let mut slot = Some((Worker(cancelled.clone(), dropped.clone()), cleanup.clone()));
        super::retire(&mut slot, |worker| worker.0.store(true, Ordering::Release));
        assert!(slot.is_none());
        assert!(cancelled.load(Ordering::Acquire));
        assert!(!dropped.load(Ordering::Acquire));
        cx.foreground_executor().block_test(cleanup.drain());
        assert!(dropped.load(Ordering::Acquire));
    }

    #[test]
    fn scan_elapsed_clock_advances_only_while_the_run_is_live() {
        let mut host_scan = scan_state();
        host_scan.running = true;
        host_scan.started_at =
            Some(std::time::Instant::now() - std::time::Duration::from_millis(400));
        assert!(host_scan.tick_elapsed());
        assert!(host_scan.elapsed_ms >= 400);

        // A stopped run keeps its final value instead of drifting on.
        host_scan.running = false;
        let frozen = host_scan.elapsed_ms;
        assert!(!host_scan.tick_elapsed());
        assert_eq!(host_scan.elapsed_ms, frozen);
        assert_eq!(host_scan.elapsed_now(), frozen);
    }

    #[test]
    fn port_scan_elapsed_reads_live_while_the_run_is_in_flight() {
        let mut port_scan = port_scan_state();
        port_scan.running = true;
        port_scan.started_at =
            Some(std::time::Instant::now() - std::time::Duration::from_millis(400));
        assert!(port_scan.elapsed_now() >= 400);
        assert!(port_scan.tick_elapsed());

        port_scan.running = false;
        let frozen = port_scan.elapsed_ms;
        assert_eq!(port_scan.elapsed_now(), frozen);
    }

    #[test]
    fn a_requested_target_fills_the_draft_and_bumps_its_generation() {
        let mut host_scan = scan_state();
        assert!(host_scan.target_request.is_none());
        host_scan.request_target("192.168.1.9");
        assert_eq!(host_scan.targets, vec!["192.168.1.9".to_string()]);
        let first = host_scan.target_request.clone().expect("request recorded");
        host_scan.request_target("192.168.1.10");
        let second = host_scan.target_request.clone().expect("request recorded");
        assert!(second.0 > first.0);
    }

    #[test]
    fn window_claim_is_refused_while_open_or_pending() {
        let kind = NetworkToolKind::Tftp;
        let mut state = state();
        assert!(!state.is_config_open(kind));
        assert!(state.begin_window_open(kind));
        assert!(state.is_config_open(kind));
        assert!(!state.begin_window_open(kind));
        state.suspend_config_windows();
        assert!(state.begin_window_open(kind));
        assert_eq!(state.take_reopen_kinds(), vec![kind]);
    }

    #[test]
    fn ending_a_session_drops_its_own_window_claim() {
        let mut state = state();
        let kind = NetworkToolKind::Tftp;
        assert!(state.begin_window_open(kind));
        state.begin_config_edit(kind);
        assert_eq!(state.end_config_session(kind), None);
        assert!(!state.is_config_open(kind));
    }

    #[test]
    fn tcp_services_require_explicit_directories_and_apply_only_their_own_result() {
        let mut state = state();
        for kind in [
            NetworkToolKind::Http,
            NetworkToolKind::Ftp,
            NetworkToolKind::Ssh,
        ] {
            state.begin_config_edit(kind);
            assert!(state.needs_share_directory(kind));
            assert!(state.draft_root_dir(kind).is_empty());
            assert_eq!(state.draft_bind_address(kind), "127.0.0.1");
        }
        let mut ftp = state.ftp_draft();
        ftp.root_dir = "/chosen".into();
        let mut http = state.http_draft();
        http.port = 8181;
        state.accept_saved_draft(super::NetworkToolDraft::Ftp(ftp), 0);
        state.accept_saved_draft(super::NetworkToolDraft::Http(http), 0);
        assert!(!state.needs_share_directory(NetworkToolKind::Ftp));
        assert_eq!(state.settings.http.port, 8181);
        assert!(state.ftp_draft().root_dir.is_empty());
    }

    #[test]
    fn cancel_restores_the_saved_draft() {
        let kind = NetworkToolKind::Tftp;
        let mut state = state();
        state.begin_config_edit(kind);
        state.set_tftp_draft(TftpSettings {
            port: 1069,
            root_dir: "/tmp/share".to_string(),
            ..TftpSettings::default()
        });
        state.discard_config_edits(kind);
        assert_eq!(state.tftp_draft(), state.settings.tftp);
    }

    #[test]
    fn commit_persists_the_draft() {
        let kind = NetworkToolKind::Tftp;
        let mut state = state();
        state.begin_config_edit(kind);
        state.set_tftp_draft(TftpSettings {
            port: 1069,
            root_dir: "/tmp/share".to_string(),
            ..TftpSettings::default()
        });
        state.commit_config_edits(kind);
        assert_eq!(state.settings.tftp.port, 1069);
        assert_eq!(state.settings.tftp.root_dir, "/tmp/share");
    }

    #[test]
    fn transfers_and_errors_stay_with_their_service() {
        let kind = NetworkToolKind::Tftp;
        let mut state = state();
        let mut snapshot = super::RuntimeSnapshot::default();
        snapshot.services.insert(
            kind,
            super::ServiceSnapshot {
                generation: 1,
                status: nyaterm_transport::networktools::NetworkToolStatus::default(),
                transfers: vec![TransferSnapshot::new(
                    1,
                    1,
                    TransferDirection::Download,
                    "firmware.bin".into(),
                    "10.0.0.2:69".into(),
                    Some(1024),
                )],
            },
        );
        state.apply_runtime_snapshot(snapshot);
        state.set_status_message(kind, Some("port in use".to_string()));
        assert_eq!(state.transfers(kind).len(), 1);
        assert_eq!(state.status_message(kind), Some("port in use"));

        let mut stopped = super::RuntimeSnapshot::default();
        stopped.services.insert(
            kind,
            super::ServiceSnapshot {
                generation: 1,
                status: nyaterm_transport::networktools::NetworkToolStatus::default(),
                transfers: Vec::new(),
            },
        );
        state.apply_runtime_snapshot(stopped);
        state.set_status_message(kind, None);
        assert!(state.transfers(kind).is_empty());
        assert_eq!(state.status_message(kind), None);
    }

    #[test]
    fn suspend_marks_every_open_window_for_reopen() {
        let kind = NetworkToolKind::Tftp;
        let mut state = state();
        assert!(state.begin_window_open(kind));
        assert!(state.suspend_config_windows().is_empty());
        assert_eq!(state.take_reopen_kinds(), vec![kind]);
        assert!(state.take_reopen_kinds().is_empty());
    }

    #[test]
    fn pump_stays_active_until_the_last_service_and_event_batch_finish() {
        let mut state = state();
        let http = NetworkToolKind::Http;
        let ftp = NetworkToolKind::Ftp;
        let update = |kind, status| RuntimeSnapshot {
            services: [(
                kind,
                ServiceSnapshot {
                    generation: 1,
                    status,
                    transfers: Vec::new(),
                },
            )]
            .into(),
        };
        assert!(!state.needs_pump(0));
        assert!(state.begin_operation(http));
        assert!(state.needs_pump(0));
        let running = NetworkToolStatus::running("127.0.0.1:8080".parse().unwrap());
        assert!(state.apply_runtime_snapshot(update(http, running.clone())));
        state.finish_operation(http);
        assert!(state.needs_pump(0));
        assert!(!state.apply_runtime_snapshot(update(http, running.clone())));
        assert!(state.apply_runtime_snapshot(update(ftp, running)));
        assert!(state.apply_runtime_snapshot(update(http, NetworkToolStatus::default())));
        assert!(state.needs_pump(0));
        assert!(
            state
                .apply_runtime_snapshot(update(ftp, NetworkToolStatus::failed("listener stopped")))
        );
        assert!(state.needs_pump(EVENT_BATCH_SIZE));
        assert!(!state.needs_pump(0));
    }

    #[test]
    fn stale_events_and_snapshots_cannot_mutate_a_restarted_service() {
        let mut state = state();
        let kind = NetworkToolKind::Tftp;
        let mut latest = super::RuntimeSnapshot::default();
        latest.services.insert(
            kind,
            super::ServiceSnapshot {
                generation: 2,
                status: nyaterm_transport::networktools::NetworkToolStatus::running(
                    "127.0.0.1:1069".parse().unwrap(),
                ),
                transfers: vec![TransferSnapshot::new(
                    2,
                    8,
                    TransferDirection::Upload,
                    "new.bin".into(),
                    "peer".into(),
                    None,
                )],
            },
        );
        state.apply_runtime_snapshot(latest);
        let current = nyaterm_transport::networktools::NetworkToolEvent::Stopped {
            kind,
            generation: 2,
        };
        assert_eq!(state.accept_event(&current), (true, false));
        let old = nyaterm_transport::networktools::NetworkToolEvent::Stopped {
            kind,
            generation: 1,
        };
        assert_eq!(state.accept_event(&old), (false, false));
        let mut stale = super::RuntimeSnapshot::default();
        stale.services.insert(
            kind,
            super::ServiceSnapshot {
                generation: 1,
                status: nyaterm_transport::networktools::NetworkToolStatus::default(),
                transfers: Vec::new(),
            },
        );
        assert!(!state.apply_runtime_snapshot(stale));
        assert!(state.is_running(kind));
        assert_eq!(state.transfers(kind)[0].id, 8);
        let restarted = nyaterm_transport::networktools::NetworkToolEvent::Stopped {
            kind,
            generation: 3,
        };
        assert_eq!(state.accept_event(&restarted), (true, true));
        assert_eq!(state.accept_event(&restarted), (true, false));
        assert!(state.transfers(kind).is_empty());
    }

    #[test]
    fn operations_refuse_duplicate_submission_and_failure_keeps_the_config_session() {
        let mut state = state();
        let kind = NetworkToolKind::Tftp;
        assert!(state.begin_window_open(kind));
        state.begin_config_edit(kind);
        let before = state.settings().clone();
        assert!(state.begin_operation(kind));
        assert!(!state.begin_operation(kind));
        state.finish_operation(kind);
        state.set_status_message(kind, Some("save failed".into()));
        assert!(!state.is_busy(kind));
        assert!(state.is_config_open(kind));
        assert_eq!(state.settings(), &before);
    }

    #[test]
    fn an_old_probe_or_restart_cannot_close_a_reopened_config_session() {
        let mut state = state();
        let kind = NetworkToolKind::Tftp;
        assert!(state.begin_window_open(kind));
        state.begin_config_edit(kind);
        let revision = state.config_revision(kind);
        state.close_on_restart(kind, revision);
        state.end_config_session(kind);
        assert!(state.begin_window_open(kind));
        state.begin_config_edit(kind);
        assert!(!state.config_matches(kind, revision));
        assert!(!state.take_close_on_restart(kind));
        assert!(state.is_config_open(kind));
    }

    #[test]
    fn progress_snapshots_replace_rows_and_finished_rows_are_reconciled() {
        let mut state = state();
        let kind = NetworkToolKind::Tftp;
        let mut transfer = TransferSnapshot::new(
            1,
            1,
            TransferDirection::Upload,
            "progress.bin".into(),
            "peer".into(),
            None,
        );
        for (done, elapsed, changed) in [
            (0, 0, true),
            (0, 0, false),
            (8, 0, true),
            (8, 1, true),
            (16, 1, true),
        ] {
            let mut snapshot = super::RuntimeSnapshot::default();
            transfer.done = done;
            transfer.elapsed_secs = elapsed;
            snapshot.services.insert(
                kind,
                super::ServiceSnapshot {
                    generation: 1,
                    status: nyaterm_transport::networktools::NetworkToolStatus::default(),
                    transfers: vec![transfer.clone()],
                },
            );
            assert_eq!(state.apply_runtime_snapshot(snapshot), changed);
            assert_eq!(state.transfers(kind).len(), 1);
            assert_eq!(state.transfers(kind)[0].done, done);
        }
        let mut snapshot = super::RuntimeSnapshot::default();
        snapshot.services.insert(
            kind,
            super::ServiceSnapshot {
                generation: 1,
                status: nyaterm_transport::networktools::NetworkToolStatus::default(),
                transfers: Vec::new(),
            },
        );
        assert!(state.apply_runtime_snapshot(snapshot));
        assert!(state.transfers(kind).is_empty());
    }

    #[test]
    fn a_neighbour_entry_reveals_a_host_that_answered_no_probe() {
        let mut scan = scan_state();
        let ip = Ipv4Addr::new(10, 0, 0, 4);
        scan.apply_events(vec![HostScanEvent::Host(host_update(
            ip,
            false,
            vec![(22, PortState::Filtered)],
        ))]);
        assert!(scan.rows.is_empty(), "a silent host is not projected");

        scan.apply_events(vec![HostScanEvent::Neighbor {
            ip,
            mac: "AA:BB:CC:DD:EE:FF".to_string(),
        }]);
        assert_eq!(scan.rows.len(), 1, "answering ARP proves the host exists");
        assert_eq!(scan.rows[0].mac.as_deref(), Some("AA:BB:CC:DD:EE:FF"));

        // The same entry reported twice changes nothing, so it asks for no repaint.
        let changed = scan.apply_events(vec![HostScanEvent::Neighbor {
            ip,
            mac: "AA:BB:CC:DD:EE:FF".to_string(),
        }]);
        assert!(!changed);
        assert_eq!(scan.rows.len(), 1);
    }

    #[test]
    fn a_name_that_arrives_before_its_host_is_kept_for_the_row() {
        let mut scan = scan_state();
        scan.config.resolve_names = true;
        let ip = Ipv4Addr::new(10, 0, 0, 5);
        // A neighbour entry starts the lookup before any probe reports the host.
        scan.apply_events(vec![HostScanEvent::HostName {
            ip,
            hostname: Some("printer.lan".to_string()),
        }]);
        assert!(scan.rows.is_empty(), "a name alone is not a scan result");
        assert_eq!(scan.probed, 0);

        scan.apply_events(vec![HostScanEvent::Host(host_update(
            ip,
            true,
            vec![(22, PortState::Open)],
        ))]);
        assert_eq!(scan.rows[0].hostname.as_deref(), Some("printer.lan"));
        assert!(!scan.rows[0].name_pending, "the lookup already answered");
    }

    #[test]
    fn stopping_the_run_settles_every_pending_cell() {
        let mut scan = scan_state();
        scan.config.resolve_names = true;
        scan.apply_events(vec![HostScanEvent::Host(HostScanHostUpdate {
            ports: vec![(22, PortState::Open)],
            complete: false,
            ..host_update(Ipv4Addr::new(10, 0, 0, 8), true, Vec::new())
        })]);
        assert!(scan.rows[0].name_pending);

        scan.stop();
        let row = &scan.rows[0];
        assert!(!row.ports_pending && !row.mac_pending && !row.name_pending);
    }

    #[test]
    fn a_late_qualified_name_replaces_a_bare_one_but_not_the_reverse() {
        let mut scan = scan_state();
        let ip = Ipv4Addr::new(10, 0, 0, 3);
        scan.apply_events(vec![
            HostScanEvent::Host(host_update(ip, true, vec![(22, PortState::Open)])),
            HostScanEvent::HostName {
                ip,
                hostname: Some("NAS".to_string()),
            },
        ]);
        assert_eq!(scan.rows[0].hostname.as_deref(), Some("NAS"));

        assert!(scan.apply_events(vec![HostScanEvent::HostName {
            ip,
            hostname: Some("nas.example.com".to_string()),
        }]));
        assert_eq!(scan.rows[0].hostname.as_deref(), Some("nas.example.com"));

        assert!(!scan.apply_events(vec![HostScanEvent::HostName {
            ip,
            hostname: Some("NAS".to_string()),
        }]));
        assert_eq!(scan.rows[0].hostname.as_deref(), Some("nas.example.com"));
    }

    #[test]
    fn a_silent_host_moves_the_count_without_republishing_the_rows() {
        let mut scan = scan_state();
        scan.apply_events(vec![HostScanEvent::Host(host_update(
            Ipv4Addr::new(10, 0, 0, 1),
            true,
            vec![(22, PortState::Open)],
        ))]);
        let rows = Arc::clone(&scan.rows);

        assert!(scan.apply_events(vec![HostScanEvent::Host(host_update(
            Ipv4Addr::new(10, 0, 0, 2),
            false,
            vec![(22, PortState::Filtered)],
        ))]));
        assert_eq!(scan.probed, 2);
        assert!(Arc::ptr_eq(&rows, &scan.rows));
    }

    #[test]
    fn a_neighbour_entry_for_an_unscanned_address_adds_no_row() {
        let mut scan = scan_state();
        scan.apply_events(vec![HostScanEvent::Neighbor {
            ip: Ipv4Addr::new(10, 0, 0, 9),
            mac: "AA:BB:CC:DD:EE:FF".to_string(),
        }]);
        assert!(scan.rows.is_empty());
        assert_eq!(scan.probed, 0);
    }

    #[test]
    fn a_provisional_host_keeps_its_cells_pending_until_the_results_arrive() {
        let mut scan = scan_state();
        let ip = Ipv4Addr::new(10, 0, 0, 6);
        scan.apply_events(vec![HostScanEvent::Host(HostScanHostUpdate {
            ports: vec![(22, PortState::Open)],
            complete: false,
            ..host_update(ip, true, Vec::new())
        })]);
        let row = &scan.rows[0];
        assert!(row.ports_pending, "the remaining ports are still probing");
        assert!(row.mac_pending, "no neighbour entry yet");
        assert!(row.name_pending, "the resolver has not answered yet");

        scan.apply_events(vec![
            HostScanEvent::Host(host_update(
                ip,
                true,
                vec![(22, PortState::Open), (80, PortState::Filtered)],
            )),
            HostScanEvent::HostName { ip, hostname: None },
            HostScanEvent::Neighbor {
                ip,
                mac: "AA:BB:CC:DD:EE:FF".to_string(),
            },
        ]);
        let row = &scan.rows[0];
        assert!(!row.ports_pending);
        assert!(
            !row.name_pending,
            "an address without a name is an answer, not a pending cell"
        );
        assert!(!row.mac_pending);
        assert_eq!(row.mac.as_deref(), Some("AA:BB:CC:DD:EE:FF"));
        assert_eq!(
            row.ports.len(),
            2,
            "the final result replaces the partial one"
        );
    }

    #[test]
    fn ending_the_run_settles_every_pending_cell() {
        let mut scan = scan_state();
        let ip = Ipv4Addr::new(10, 0, 0, 7);
        scan.apply_events(vec![HostScanEvent::Host(HostScanHostUpdate {
            ports: vec![(22, PortState::Open)],
            complete: false,
            ..host_update(ip, true, Vec::new())
        })]);
        scan.apply_events(vec![HostScanEvent::Done { deep: false }]);
        let row = &scan.rows[0];
        assert!(!row.ports_pending && !row.mac_pending && !row.name_pending);
        assert_eq!(row.mac, None, "no MAC found reads as unknown, not pending");
        assert_eq!(row.hostname, None);
    }

    #[test]
    fn scan_rows_keep_only_the_hosts_that_answered() {
        let mut scan = scan_state();
        assert!(scan.apply_events(vec![
            HostScanEvent::Host(host_update(
                Ipv4Addr::new(10, 0, 0, 2),
                true,
                vec![(22, PortState::Open)],
            )),
            HostScanEvent::Host(host_update(
                Ipv4Addr::new(10, 0, 0, 1),
                true,
                vec![(22, PortState::Closed)],
            )),
            HostScanEvent::Host(host_update(
                Ipv4Addr::new(10, 0, 0, 3),
                false,
                vec![(22, PortState::Filtered)],
            )),
        ]));
        assert_eq!(scan.probed, 3, "a silent host is still counted as probed");
        assert_eq!(scan.alive, 2);
        assert_eq!(
            scan.rows.iter().map(|row| row.ip).collect::<Vec<_>>(),
            vec![Ipv4Addr::new(10, 0, 0, 1), Ipv4Addr::new(10, 0, 0, 2)],
            "rows are IP ordered regardless of arrival order"
        );
    }

    #[test]
    fn a_late_name_fills_the_row_it_belongs_to() {
        let mut scan = scan_state();
        let ip = Ipv4Addr::new(10, 0, 0, 1);
        scan.apply_events(vec![HostScanEvent::Host(host_update(
            ip,
            true,
            vec![(22, PortState::Open)],
        ))]);
        assert_eq!(scan.rows[0].hostname, None);
        scan.apply_events(vec![
            HostScanEvent::HostName {
                ip,
                hostname: Some("build-01".to_string()),
            },
            HostScanEvent::HostName {
                ip: Ipv4Addr::new(10, 0, 0, 9),
                hostname: Some("elsewhere".to_string()),
            },
        ]);
        assert_eq!(scan.rows[0].hostname.as_deref(), Some("build-01"));
        assert_eq!(scan.rows.len(), 1, "an unknown address adds no row");
    }

    #[test]
    fn a_finished_standard_scan_stops_running_and_records_its_elapsed_time() {
        let mut scan = scan_state();
        scan.running = true;
        scan.started_at = Some(std::time::Instant::now());
        assert!(scan.apply_events(vec![HostScanEvent::Done { deep: false }]));
        assert!(!scan.running);
        assert!(scan.started_at.is_none());
    }

    fn port_scan_state() -> super::PortScanState {
        super::PortScanState::new(nyaterm_core::models::port_scan::PortScanSettings::default())
    }

    #[test]
    fn port_scan_counts_follow_a_port_reported_twice() {
        let mut scan = port_scan_state();
        scan.apply_events(vec![super::PortScanEvent::Ports {
            entries: vec![(22, PortState::Filtered), (80, PortState::Closed)],
        }]);
        assert_eq!((scan.open, scan.closed, scan.filtered), (0, 1, 1));
        assert!(scan.rows.is_empty());

        scan.apply_events(vec![super::PortScanEvent::Ports {
            entries: vec![(22, PortState::Open), (80, PortState::Closed)],
        }]);
        assert_eq!((scan.open, scan.closed, scan.filtered), (1, 1, 0));
        assert_eq!(scan.probed(), 2);
        assert_eq!(
            scan.rows.iter().map(|row| row.port).collect::<Vec<_>>(),
            vec![22]
        );
    }

    #[test]
    fn hidden_port_results_do_not_republish_the_rows() {
        let mut scan = port_scan_state();
        scan.apply_events(vec![super::PortScanEvent::Ports {
            entries: vec![(22, PortState::Open)],
        }]);
        let rows = Arc::clone(&scan.rows);

        scan.apply_events(vec![super::PortScanEvent::Ports {
            entries: vec![(23, PortState::Closed), (80, PortState::Filtered)],
        }]);
        assert_eq!((scan.open, scan.closed, scan.filtered), (1, 1, 1));
        assert!(Arc::ptr_eq(&rows, &scan.rows));

        scan.set_show_closed(true);
        assert_eq!(scan.rows.len(), 3);
    }

    fn ping_result(ip: &str, success: bool) -> super::PingResult {
        super::PingResult {
            ip: ip.to_string(),
            success,
            latency_ms: success.then_some(1),
            error: None,
        }
    }

    #[test]
    fn ping_counts_follow_the_latest_result_of_each_target() {
        let mut ping = super::PingState::default();
        assert!(ping.apply_events(vec![
            super::PingEvent::Result(ping_result("10.0.0.1", true)),
            super::PingEvent::Result(ping_result("10.0.0.2", false)),
        ]));
        assert_eq!((ping.reachable, ping.unreachable), (1, 1));

        // A continuous sweep reports the same targets again every round.
        ping.apply_events(vec![
            super::PingEvent::Result(ping_result("10.0.0.1", false)),
            super::PingEvent::Result(ping_result("10.0.0.2", false)),
        ]);
        assert_eq!((ping.reachable, ping.unreachable), (0, 2));
        assert_eq!(ping.results.len(), 2);
        assert!(!ping.apply_events(Vec::new()));
    }

    #[test]
    fn a_finished_ping_batch_stops_the_run() {
        let mut ping = super::PingState {
            running: true,
            started_at: Some(std::time::Instant::now()),
            ..Default::default()
        };
        assert!(ping.apply_events(vec![super::PingEvent::BatchDone(
            nyaterm_transport::ping::PingBatchDone { total: 1 },
        )]));
        assert!(!ping.running);
        assert!(ping.started_at.is_none());
    }

    #[test]
    fn port_scan_rows_show_only_open_ports_until_asked_for_more() {
        let mut scan = port_scan_state();
        assert!(scan.apply_events(vec![
            super::PortScanEvent::Resolved {
                host: Ipv4Addr::LOCALHOST,
                total: 3,
            },
            super::PortScanEvent::Ports {
                entries: vec![
                    (80, PortState::Filtered),
                    (23, PortState::Closed),
                    (22, PortState::Open),
                ],
            },
        ]));

        assert_eq!(scan.probed(), 3);
        assert_eq!((scan.open, scan.closed, scan.filtered), (1, 1, 1));
        assert_eq!(
            scan.rows.iter().map(|row| row.port).collect::<Vec<_>>(),
            vec![22],
            "closed and filtered ports stay hidden by default"
        );
        assert_eq!(scan.rows[0].service, Some("ssh"));
        assert_eq!(scan.target, Some(Ipv4Addr::LOCALHOST));

        scan.set_show_closed(true);
        assert_eq!(
            scan.rows.iter().map(|row| row.port).collect::<Vec<_>>(),
            vec![22, 23, 80],
            "rows stay ascending by port"
        );
        assert_eq!(scan.rows[2].service, Some("http"));
    }

    #[test]
    fn port_scan_done_and_failure_settle_the_run() {
        let mut scan = port_scan_state();
        scan.running = true;
        scan.started_at = Some(std::time::Instant::now());
        scan.apply_events(vec![super::PortScanEvent::Done {
            stopped: false,
            timed_out: false,
        }]);
        assert!(!scan.running);
        assert!(scan.started_at.is_none());
        assert_eq!(scan.last_error, None);
        assert!(!scan.timed_out);

        let mut scan = port_scan_state();
        scan.running = true;
        scan.apply_events(vec![super::PortScanEvent::Done {
            stopped: false,
            timed_out: true,
        }]);
        assert!(!scan.running);
        assert!(scan.timed_out, "an unfinished run says why it ended");

        let mut scan = port_scan_state();
        scan.running = true;
        scan.apply_events(vec![super::PortScanEvent::Failed {
            message: "cannot resolve host: nas.lan".into(),
        }]);
        assert!(!scan.running);
        assert_eq!(
            scan.last_error.as_deref(),
            Some("cannot resolve host: nas.lan")
        );
    }

    #[test]
    fn committing_a_preset_that_matches_the_defaults_drops_the_override() {
        use nyaterm_core::models::port_scan::PortScanGroupKind;

        let mut scan = port_scan_state();
        scan.begin_draft("web");
        scan.draft.as_mut().expect("draft opened").ports = vec![443, 8080];
        let saved = scan
            .commit_draft()
            .expect("commit is accepted")
            .expect("settings");
        assert_eq!(saved.group_overrides.get("web"), Some(&vec![443, 8080]));
        assert_eq!(scan.settings().group_ports("web"), vec![443, 8080]);

        scan.begin_draft("web");
        scan.draft.as_mut().expect("draft reopened").ports =
            PortScanGroupKind::Web.default_ports().to_vec();
        let saved = scan
            .commit_draft()
            .expect("commit is accepted")
            .expect("settings");
        assert!(
            !saved.group_overrides.contains_key("web"),
            "a list equal to the defaults keeps the shared preset"
        );
    }

    #[test]
    fn a_new_group_is_created_selected_and_persisted() {
        let mut scan = port_scan_state();
        scan.begin_new_draft();
        scan.set_draft_name("  Lab  ".to_string());
        scan.draft.as_mut().expect("draft opened").ports = vec![9000, 8000];
        let saved = scan
            .commit_draft()
            .expect("commit is accepted")
            .expect("settings");
        let created = saved.custom_groups.first().expect("the group is saved");
        assert_eq!(created.name, "Lab");
        assert_eq!(created.ports, vec![8000, 9000]);
        assert_eq!(scan.selected_group().user_name(), Some("Lab"));
        assert!(scan.selected_group().is_deletable());
        assert!(scan.draft.is_none());
    }

    #[test]
    fn a_rejected_new_group_keeps_the_editor_open() {
        let mut scan = port_scan_state();
        scan.begin_new_draft();
        scan.draft.as_mut().expect("draft opened").ports = vec![80];
        let error = scan
            .commit_draft()
            .expect_err("a nameless group is refused");
        assert_eq!(
            error,
            nyaterm_core::models::port_scan::PortScanGroupError::NameRequired
        );
        assert!(scan.draft.is_some(), "the user can fix the name");
        assert!(
            scan.settings().groups().len()
                == nyaterm_core::models::port_scan::PortScanGroupKind::ALL.len()
        );
    }

    #[test]
    fn deleting_a_group_removes_it_and_falls_back_to_the_common_preset() {
        let mut scan = port_scan_state();
        scan.begin_new_draft();
        scan.set_draft_name("lab".to_string());
        scan.draft.as_mut().expect("draft opened").ports = vec![80];
        scan.commit_draft().expect("commit is accepted");
        assert!(scan.selected_group().is_deletable());

        scan.begin_draft(scan.selected_group().id());
        let saved = scan.delete_draft_group().expect("the group is removed");
        assert!(saved.custom_groups.is_empty());
        assert_eq!(
            scan.selected_group().id(),
            nyaterm_core::models::port_scan::PortScanGroupKind::Common.id()
        );
    }

    #[test]
    fn only_editable_groups_open_an_editor() {
        let mut scan = port_scan_state();
        for id in ["all", "custom", "missing"] {
            scan.begin_draft(id);
            assert!(scan.draft.is_none(), "{id} must not open an editor");
        }
        scan.begin_draft("database");
        assert!(scan.draft.is_some());
    }

    #[test]
    fn delayed_settings_saves_cannot_revert_form_edits_or_newer_submissions() {
        let mut state = state();
        let saved = state.port_scan.settings().clone();
        let original = state.settings.port_scan.clone();
        let edits: [fn(&mut super::PortScanState); 7] = [
            |s| s.request_host("example.test"),
            |s| s.set_host_input("localhost".into()),
            |s| s.set_custom_input("42".into()),
            |s| s.set_show_closed(!s.show_closed()),
            |s| s.set_connect_timeout_ms(s.connect_timeout_ms() + 1),
            |s| s.set_concurrency(s.concurrency() + 1),
            |s| {
                s.advance_revision();
            },
        ];
        for edit in edits {
            let submitted = state.port_scan.advance_revision();
            edit(&mut state.port_scan);
            let edited = state.port_scan.settings().clone();
            assert!(!state.accept_saved_port_scan(saved.clone(), submitted));
            assert_eq!(state.port_scan.settings(), &edited);
            assert_eq!(state.settings.port_scan, original);
        }
    }

    #[test]
    fn a_stale_save_result_cannot_replace_newer_edits() {
        use nyaterm_core::models::port_scan::PortScanSettings;

        let mut state = state();
        state.port_scan.begin_draft("web");
        let stale_revision = state.port_scan.settings_revision;
        // A newer edit supersedes the save that is still in flight.
        state.port_scan.begin_draft("database");
        let current_revision = state.port_scan.settings_revision;
        assert_ne!(stale_revision, current_revision);

        let saved = PortScanSettings {
            group: "web".to_string(),
            ..Default::default()
        };
        assert!(!state.accept_saved_port_scan(saved.clone(), stale_revision));
        assert_eq!(
            state
                .port_scan
                .draft
                .as_ref()
                .and_then(|draft| draft.id.as_deref()),
            Some("database"),
            "the newer draft keeps the editor open"
        );

        assert!(state.accept_saved_port_scan(saved, current_revision));
        assert_eq!(state.port_scan.selected_group().id(), "web");
    }
}
