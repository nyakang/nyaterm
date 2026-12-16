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

use gpui::Task;
use nyaterm_core::models::host_scan::host_scan_ports;
use nyaterm_core::models::networktools::{
    FtpSettings, HttpSettings, NetworkToolsSettings, TftpSettings,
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
use nyaterm_transport::ping::{PingResult, PingSweepConfig, PingSweepRunner};
use nyaterm_transport::port_scan::{
    PortScanConfig, PortScanEvent, PortScanRunner, recommended_concurrency,
};
use nyaterm_transport::tcp_probe::PortState;
use nyaterm_ui::{ChildWindowSlot, NyaWindowHandle};

use super::common::form::BindOption;
use nyaterm_transport::networktools::runtime::{
    NetworkToolsRuntime, RuntimeCommand, RuntimeResult, RuntimeSnapshot, ServiceSnapshot,
};

const EVENT_CHANNEL_CAPACITY: usize = 4096;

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

/// Editable snapshot of one service, keyed by that service in the draft maps.
#[derive(Clone)]
pub(in crate::features) enum NetworkToolDraft {
    Tftp(TftpSettings),
    Ftp(FtpSettings),
    Http(HttpSettings),
}

impl NetworkToolDraft {
    pub(super) fn kind(&self) -> NetworkToolKind {
        match self {
            Self::Tftp(_) => NetworkToolKind::Tftp,
            Self::Ftp(_) => NetworkToolKind::Ftp,
            Self::Http(_) => NetworkToolKind::Http,
        }
    }

    pub(super) fn apply(self, settings: &mut NetworkToolsSettings) {
        match self {
            Self::Tftp(draft) => settings.tftp = draft,
            Self::Ftp(draft) => settings.ftp = draft,
            Self::Http(draft) => settings.http = draft,
        }
    }

    /// The directory this draft serves. Every card renders the same field, so
    /// the window's probe does not need a per-service branch.
    fn root_dir(&self) -> &str {
        match self {
            Self::Tftp(draft) => &draft.root_dir,
            Self::Ftp(draft) => &draft.root_dir,
            Self::Http(draft) => &draft.root_dir,
        }
    }

    fn bind_address(&self) -> &str {
        match self {
            Self::Tftp(draft) => &draft.bind_address,
            Self::Ftp(draft) => &draft.bind_address,
            Self::Http(draft) => &draft.bind_address,
        }
    }

    fn set_root_dir(&mut self, value: String) {
        match self {
            Self::Tftp(draft) => draft.root_dir = value,
            Self::Ftp(draft) => draft.root_dir = value,
            Self::Http(draft) => draft.root_dir = value,
        }
    }

    fn set_bind_address(&mut self, value: String) {
        match self {
            Self::Tftp(draft) => draft.bind_address = value,
            Self::Ftp(draft) => draft.bind_address = value,
            Self::Http(draft) => draft.bind_address = value,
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
#[derive(Default)]
pub struct PingState {
    pub window: ChildWindowSlot,
    pub runner: Option<PingSweepRunner>,
    pub targets: Vec<String>,
    pub results: HashMap<String, PingResult>,
    pub continuous: bool,
    pub running: bool,
    /// Duration of the current (or last) sweep. Refreshed on every pump tick
    /// while the sweep runs, including inside a continuous round.
    pub last_elapsed_ms: u64,
    pub config: PingSweepConfig,
    /// Start of the current sweep, so the elapsed clock keeps moving while the
    /// run is still in flight instead of jumping to its value at the end.
    started_at: Option<Instant>,
}

impl PingState {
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
    pub fn finish_open(&mut self, handle: nyaterm_ui::NyaWindowHandle) {
        self.window.finish_open(handle);
    }
    /// Start the elapsed clock for a fresh sweep.
    pub fn start_clock(&mut self) {
        start_elapsed_clock(&mut self.started_at, &mut self.last_elapsed_ms);
    }
    /// Advance the header clock while the sweep runs.
    pub fn tick_elapsed(&mut self) -> bool {
        tick_elapsed_clock(self.running, self.started_at, &mut self.last_elapsed_ms)
    }
    /// Freeze the clock at the run's final duration.
    pub fn finish_clock(&mut self) {
        settle_elapsed_clock(&mut self.started_at, &mut self.last_elapsed_ms);
    }
    /// Ask the current runner to wind down; the worker stops at its next check.
    pub fn stop_runner(&self) {
        if let Some(runner) = self.runner.as_ref() {
            runner.stop();
        }
    }
    pub fn close(&mut self) {
        self.window.cancel_open();
        self.window = ChildWindowSlot::default();
        self.stop_runner();
        self.runner = None;
        self.running = false;
        self.finish_clock();
    }
}

impl Clone for PingState {
    fn clone(&self) -> Self {
        Self {
            window: self.window, // ChildWindowSlot is Copy
            runner: None,        // never clone the live runner
            targets: self.targets.clone(),
            results: self.results.clone(),
            continuous: self.continuous,
            running: self.running,
            last_elapsed_ms: self.last_elapsed_ms,
            config: self.config.clone(),
            started_at: self.started_at,
        }
    }
}

/// One host in the scan table.
///
/// Only hosts that answered become rows. The protocol columns are the ports the
/// scan probed; everything a deep scan finds beyond them is collected in
/// `other_ports`, which stays `None` until a deep scan has actually run.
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
    /// Open ports a deep scan found that are not protocol columns.
    pub other_ports: Option<Vec<u16>>,
    /// `Some((probed, total))` while this host's deep scan is in flight.
    pub deep_progress: Option<(u32, u32)>,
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
            other_ports: None,
            deep_progress: None,
            rtt_ms: update.rtt_ms,
            mac_pending: update.mac.is_none(),
            name_pending: update.alive && name_expected,
            ports_pending: !update.complete,
        }
    }

    /// Fold a later message about a host that already has a row: the partial
    /// announcement of a live host, or the final result that completes it.
    ///
    /// Everything a deep scan and the resolvers own is preserved, so a running
    /// deep scan or an answered name is never undone by a port result.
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

    pub fn port_state(&self, port: u16) -> Option<PortState> {
        self.ports
            .iter()
            .find(|(probed, _)| *probed == port)
            .map(|(_, state)| *state)
    }

    /// Fold a deep scan result into this row. A protocol port that the deep scan
    /// found open wins over the earlier filtered state; everything else is an
    /// "other port".
    fn merge_deep(&mut self, update: &HostScanHostUpdate) {
        let mut others = self.other_ports.take().unwrap_or_default();
        for (port, state) in update.ports.iter() {
            if !state.is_open() {
                continue;
            }
            if let Some(entry) = self.ports.iter_mut().find(|(probed, _)| probed == port) {
                entry.1 = PortState::Open;
            } else if !others.contains(port) {
                others.push(*port);
            }
        }
        others.sort_unstable();
        // A finished deep scan is recorded even when it found nothing, so the
        // cell can tell "not scanned" from "scanned, nothing extra".
        self.other_ports = Some(others);
        self.deep_progress = None;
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
    runner: Option<HostScanRunner>,
    deep_runner: Option<HostScanRunner>,
    /// Every probed host, keyed for a stable IP order. Rows are the alive subset.
    pending: BTreeMap<Ipv4Addr, HostScanRow>,
    /// Alive rows in IP order; only the `Arc` is cloned when rendering.
    pub rows: Arc<[HostScanRow]>,
    pub targets: Vec<String>,
    pub config: HostScanConfig,
    pub running: bool,
    /// The host a deep scan is currently running for.
    pub deep_ip: Option<Ipv4Addr>,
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
        self.target_request_seq = self.target_request_seq.wrapping_add(1);
        self.target_request = Some((self.target_request_seq, ip.to_string()));
        self.targets = vec![ip.to_string()];
    }

    /// Advance the elapsed clock while the standard scan runs.
    pub fn tick_elapsed(&mut self) -> bool {
        tick_elapsed_clock(self.running, self.started_at, &mut self.elapsed_ms)
    }

    /// The live standard runner, for the event pump to drain.
    pub fn runner(&self) -> Option<&HostScanRunner> {
        self.runner.as_ref()
    }

    /// The live deep-scan runner, for the event pump to drain.
    pub fn deep_runner(&self) -> Option<&HostScanRunner> {
        self.deep_runner.as_ref()
    }

    /// Start a standard scan. Any previous run is stopped first, so only one
    /// standard runner exists at a time.
    pub fn start(&mut self, targets: Vec<String>, config: HostScanConfig) -> Result<(), String> {
        self.stop();
        let ports = host_scan_ports()
            .iter()
            .map(|(port, _)| *port)
            .collect::<Vec<_>>();
        let runner = HostScanRunner::start(targets.clone(), ports, config.clone(), false)?;
        self.targets = targets;
        self.config = config;
        self.pending.clear();
        self.rows = Arc::from(Vec::new());
        self.probed = 0;
        self.alive = 0;
        self.last_error = None;
        start_elapsed_clock(&mut self.started_at, &mut self.elapsed_ms);
        self.runner = Some(runner);
        self.running = true;
        Ok(())
    }

    /// Stop the standard scan. Dropping the runner joins its workers, which
    /// leave at their next task boundary, so this blocks for at most one probe
    /// timeout.
    pub fn stop(&mut self) {
        if let Some(runner) = self.runner.as_ref() {
            runner.stop();
        }
        self.running = false;
        settle_elapsed_clock(&mut self.started_at, &mut self.elapsed_ms);
        self.runner = None;
    }

    /// Scan every port of one host that is already in the table.
    ///
    /// This is a separate run because it is slow, on demand and per row; its
    /// results merge into the same row instead of replacing it.
    pub fn start_deep(&mut self, ip: Ipv4Addr, config: HostScanConfig) -> Result<(), String> {
        self.stop_deep();
        let config = HostScanConfig {
            // A deep scan is about ports: no ICMP, no names, and the widest
            // pool with the shortest timeout so a full range stays bounded.
            ping: false,
            resolve_names: false,
            concurrency: HostScanConfig::MAX_CONCURRENCY,
            connect_timeout_ms: 300,
            ..config
        }
        .sanitized();
        let ports = (1..=u16::MAX).collect::<Vec<_>>();
        let runner = HostScanRunner::start(vec![ip.to_string()], ports, config, true)?;
        self.deep_runner = Some(runner);
        self.deep_ip = Some(ip);
        if let Some(row) = self.pending.get_mut(&ip) {
            row.deep_progress = Some((0, u32::from(u16::MAX)));
        }
        self.rebuild_rows();
        Ok(())
    }

    pub fn stop_deep(&mut self) {
        if let Some(runner) = self.deep_runner.as_ref() {
            runner.stop();
        }
        self.deep_runner = None;
        if let Some(ip) = self.deep_ip.take()
            && let Some(row) = self.pending.get_mut(&ip)
        {
            row.deep_progress = None;
        }
        self.rebuild_rows();
    }

    /// Fold a batch of runner events into the table. Returns whether anything
    /// changed, so the caller can skip a repaint.
    pub fn apply_events(&mut self, events: Vec<HostScanEvent>) -> bool {
        if events.is_empty() {
            return false;
        }
        let name_expected = self.config.resolve_names;
        for event in events {
            match event {
                HostScanEvent::Host(update) => {
                    let ip = update.ip;
                    if update.deep {
                        if let Some(row) = self.pending.get_mut(&ip) {
                            row.merge_deep(&update);
                        }
                    } else if let Some(row) = self.pending.get_mut(&ip) {
                        row.merge_scan(&update);
                    } else {
                        self.pending
                            .insert(ip, HostScanRow::from_update(&update, name_expected));
                    }
                }
                HostScanEvent::HostName { ip, hostname } => {
                    if let Some(row) = self.pending.get_mut(&ip) {
                        if row.hostname.is_none() {
                            row.hostname = hostname;
                        }
                        // A negative answer is an answer: the cell stops being
                        // pending even though it still shows a dash.
                        row.name_pending = false;
                    }
                }
                HostScanEvent::Neighbor { ip, mac } => {
                    // The system only learns a neighbour address after it
                    // answered an ARP request, so this is both the host's MAC
                    // and proof it exists — the row may not have been projected
                    // at all when its ports and ICMP stayed silent.
                    if let Some(row) = self.pending.get_mut(&ip) {
                        row.alive = true;
                        row.mac = Some(mac);
                        row.mac_pending = false;
                    }
                }
                HostScanEvent::Progress {
                    ip, probed, total, ..
                } => {
                    if let Some(row) = self.pending.get_mut(&ip) {
                        row.deep_progress = Some((probed, total));
                    }
                }
                HostScanEvent::Done { deep } => {
                    if deep {
                        self.deep_runner = None;
                        self.deep_ip = None;
                        // The deep run is over, so no row may keep claiming
                        // progress: a stale marker reads as a scan still running.
                        for row in self.pending.values_mut() {
                            row.deep_progress = None;
                        }
                    } else {
                        self.runner = None;
                        self.running = false;
                        settle_elapsed_clock(&mut self.started_at, &mut self.elapsed_ms);
                        // Whatever has not arrived by now never will: the run has
                        // ended and its channel is about to be dropped. Leaving a
                        // cell pending forever would claim a scan is still going.
                        for row in self.pending.values_mut() {
                            row.mac_pending = false;
                            row.name_pending = false;
                            row.ports_pending = false;
                        }
                    }
                }
            }
        }
        self.rebuild_rows();
        true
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

    /// Close the window and stop both runs.
    pub fn close(&mut self) {
        self.window.cancel_open();
        self.window = ChildWindowSlot::default();
        self.stop();
        self.stop_deep();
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
    runner: Option<PortScanRunner>,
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
        self.runner.as_ref()
    }

    /// Fill the host field with an address chosen elsewhere in the app.
    pub fn request_host(&mut self, host: &str) {
        self.host_request_seq = self.host_request_seq.wrapping_add(1);
        self.host_request = Some((self.host_request_seq, host.to_string()));
        self.settings.last_host = host.to_string();
    }

    /// Advance the elapsed clock while the scan runs, so the header duration is
    /// live instead of frozen at zero until the run ends.
    pub fn tick_elapsed(&mut self) -> bool {
        if !self.running {
            return false;
        }
        let Some(started) = self.started_at else {
            return false;
        };
        let elapsed = started.elapsed().as_millis() as u64;
        if elapsed == self.elapsed_ms {
            return false;
        }
        self.elapsed_ms = elapsed;
        true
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
        self.settings_revision = self.settings_revision.wrapping_add(1);
    }

    pub fn custom_input(&self) -> &str {
        &self.settings.custom_input
    }

    pub fn set_custom_input(&mut self, value: String) {
        self.settings.custom_input = value;
    }

    pub fn show_closed(&self) -> bool {
        self.settings.show_closed
    }

    pub fn set_show_closed(&mut self, value: bool) {
        self.settings.show_closed = value;
        self.rebuild_rows();
    }

    pub fn connect_timeout_ms(&self) -> u64 {
        self.settings.connect_timeout_ms
    }

    pub fn set_connect_timeout_ms(&mut self, value: u64) {
        self.settings.connect_timeout_ms = value;
    }

    pub fn concurrency(&self) -> u32 {
        self.settings.concurrency
    }

    pub fn set_concurrency(&mut self, value: u32) {
        self.settings.concurrency = value;
    }

    pub fn host_input(&self) -> &str {
        &self.settings.last_host
    }

    pub fn set_host_input(&mut self, value: String) {
        self.settings.last_host = value;
    }

    pub fn probed(&self) -> usize {
        self.states.len()
    }

    /// Start scanning the saved host with the selected group's ports. Any
    /// previous run is stopped first, so only one runner exists at a time.
    pub fn start(&mut self) -> Result<(), String> {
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
        self.target = None;
        self.last_error = None;
        start_elapsed_clock(&mut self.started_at, &mut self.elapsed_ms);
        self.runner = Some(runner);
        self.running = true;
        Ok(())
    }

    /// Stop the run. Dropping the runner joins its workers, which leave at
    /// their next task boundary, so this blocks for at most one probe timeout.
    pub fn stop(&mut self) {
        if let Some(runner) = self.runner.as_ref() {
            runner.stop();
        }
        self.running = false;
        settle_elapsed_clock(&mut self.started_at, &mut self.elapsed_ms);
        self.runner = None;
    }

    /// Open the editor for a group, seeded with the ports it scans now.
    pub fn begin_draft(&mut self, id: &str) {
        let Some(group) = self.settings.group(id) else {
            return;
        };
        if !group.is_editable() {
            return;
        }
        self.settings_revision = self.settings_revision.wrapping_add(1);
        self.draft = Some(PortScanDraft {
            id: Some(id.to_string()),
            name: group.user_name().unwrap_or_default().to_string(),
            ports: self.settings.group_ports(id),
        });
    }

    /// Open the editor for a group that does not exist yet.
    pub fn begin_new_draft(&mut self) {
        self.settings_revision = self.settings_revision.wrapping_add(1);
        self.draft = Some(PortScanDraft {
            id: None,
            name: String::new(),
            ports: Vec::new(),
        });
    }

    pub fn set_draft_name(&mut self, name: String) {
        if let Some(draft) = self.draft.as_mut() {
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
                self.settings_revision = self.settings_revision.wrapping_add(1);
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
        self.settings_revision = self.settings_revision.wrapping_add(1);
        Some(self.settings.clone())
    }

    /// Fold a batch of runner events into the table. Returns whether anything
    /// changed, so the caller can skip a repaint.
    pub fn apply_events(&mut self, events: Vec<PortScanEvent>) -> bool {
        if events.is_empty() {
            return false;
        }
        for event in events {
            match event {
                PortScanEvent::Resolved { host, total } => {
                    self.target = Some(host);
                    self.total = total;
                }
                PortScanEvent::Ports { entries } => {
                    for (port, state) in entries {
                        self.states.insert(port, state);
                    }
                }
                PortScanEvent::Done { .. } => {
                    self.runner = None;
                    self.running = false;
                    settle_elapsed_clock(&mut self.started_at, &mut self.elapsed_ms);
                }
                PortScanEvent::Failed { message } => {
                    self.runner = None;
                    self.running = false;
                    self.last_error = Some(message);
                    settle_elapsed_clock(&mut self.started_at, &mut self.elapsed_ms);
                }
            }
        }
        self.rebuild_rows();
        true
    }

    /// Republish the counts and the filtered rows.
    fn rebuild_rows(&mut self) {
        self.open = 0;
        self.closed = 0;
        self.filtered = 0;
        for state in self.states.values() {
            match state {
                PortState::Open => self.open += 1,
                PortState::Closed => self.closed += 1,
                PortState::Filtered => self.filtered += 1,
            }
        }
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
    statuses: HashMap<NetworkToolKind, NetworkToolStatus>,
    generations: HashMap<NetworkToolKind, u64>,
    pending_operations: HashSet<NetworkToolKind>,
    config_revisions: HashMap<NetworkToolKind, u64>,
    close_after_restart: HashMap<NetworkToolKind, u64>,
    events: Option<Receiver<NetworkToolEvent>>,
    pub(in crate::features) pump: Option<Task<()>>,
    transfers: HashMap<NetworkToolKind, Vec<TransferSnapshot>>,
    /// Enumerated once when a configuration window opens; rendering only reads
    /// this snapshot and never touches the network stack.
    bind_options: HashMap<NetworkToolKind, Vec<BindOption>>,
    /// Last directory existence/readability probe, with the exact path it was
    /// taken for so an edited path does not inherit a stale error.
    root_dir_probes: HashMap<NetworkToolKind, (String, bool)>,
    status_messages: HashMap<NetworkToolKind, String>,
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
        self.settings.port_scan = settings.clone();
        if self.port_scan.settings_revision != revision {
            return false;
        }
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

    pub(super) fn refresh_runtime_snapshot(&mut self) -> bool {
        let Some(snapshot) = self
            .runtime
            .as_ref()
            .and_then(NetworkToolsRuntime::take_snapshot)
        else {
            return false;
        };
        self.apply_runtime_snapshot(snapshot);
        true
    }

    fn apply_runtime_snapshot(&mut self, snapshot: RuntimeSnapshot) {
        for (
            kind,
            ServiceSnapshot {
                generation,
                status,
                transfers,
            },
        ) in snapshot.services
        {
            if generation < self.generations.get(&kind).copied().unwrap_or(0) {
                continue;
            }
            self.generations.insert(kind, generation);
            self.statuses.insert(kind, status);
            self.transfers.insert(kind, transfers);
        }
    }

    pub(super) fn accept_event(&mut self, event: &NetworkToolEvent) -> bool {
        let (kind, generation) = event.service();
        let current = self.generations.entry(kind).or_default();
        if generation < *current {
            return false;
        }
        if generation > *current {
            *current = generation;
            self.transfers.remove(&kind);
        }
        true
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

    pub(in crate::features) fn take_shutdown(&mut self) -> Option<std::thread::JoinHandle<()>> {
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

    pub(in crate::features) fn take_events(&self) -> Vec<NetworkToolEvent> {
        let Some(receiver) = self.events.as_ref() else {
            return Vec::new();
        };
        let mut events = Vec::new();
        events.extend(receiver.try_iter().take(256));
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
    use nyaterm_core::models::networktools::{NetworkToolsSettings, TftpSettings};
    use nyaterm_transport::host_scan::{HostScanEvent, HostScanHostUpdate};
    use nyaterm_transport::networktools::{NetworkToolKind, TransferDirection, TransferSnapshot};
    use nyaterm_transport::tcp_probe::PortState;
    use std::net::Ipv4Addr;

    use super::NetworkToolsFeatureState;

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
        for kind in [NetworkToolKind::Http, NetworkToolKind::Ftp] {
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
        let old = nyaterm_transport::networktools::NetworkToolEvent::Stopped {
            kind,
            generation: 1,
        };
        assert!(!state.accept_event(&old));
        let mut stale = super::RuntimeSnapshot::default();
        stale.services.insert(
            kind,
            super::ServiceSnapshot {
                generation: 1,
                status: nyaterm_transport::networktools::NetworkToolStatus::default(),
                transfers: Vec::new(),
            },
        );
        state.apply_runtime_snapshot(stale);
        assert!(state.is_running(kind));
        assert_eq!(state.transfers(kind)[0].id, 8);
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
        for done in [0, 8, 16] {
            let mut snapshot = super::RuntimeSnapshot::default();
            let mut transfer = TransferSnapshot::new(
                1,
                1,
                TransferDirection::Upload,
                "progress.bin".into(),
                "peer".into(),
                None,
            );
            transfer.done = done;
            snapshot.services.insert(
                kind,
                super::ServiceSnapshot {
                    generation: 1,
                    status: nyaterm_transport::networktools::NetworkToolStatus::default(),
                    transfers: vec![transfer],
                },
            );
            state.apply_runtime_snapshot(snapshot);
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
        state.apply_runtime_snapshot(snapshot);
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

        // The same entry reported twice changes nothing.
        let unchanged = scan.apply_events(vec![HostScanEvent::Neighbor {
            ip,
            mac: "AA:BB:CC:DD:EE:FF".to_string(),
        }]);
        assert!(unchanged);
        assert_eq!(scan.rows.len(), 1);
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
    fn a_deep_scan_lights_up_protocol_columns_and_collects_other_ports() {
        let mut scan = scan_state();
        let ip = Ipv4Addr::new(10, 0, 0, 1);
        scan.apply_events(vec![HostScanEvent::Host(host_update(
            ip,
            true,
            vec![(22, PortState::Filtered), (23, PortState::Filtered)],
        ))]);
        scan.apply_events(vec![HostScanEvent::Host(HostScanHostUpdate {
            deep: true,
            ports: vec![
                (22, PortState::Open),
                (443, PortState::Open),
                (8080, PortState::Open),
            ],
            ..host_update(ip, true, Vec::new())
        })]);

        let row = &scan.rows[0];
        assert_eq!(row.port_state(22), Some(PortState::Open));
        assert_eq!(row.port_state(23), Some(PortState::Filtered));
        assert_eq!(
            row.other_ports.as_deref(),
            Some([443u16, 8080].as_slice()),
            "protocol ports stay in their column and the rest are collected"
        );
        assert_eq!(row.deep_progress, None, "a finished detail clears progress");
    }

    #[test]
    fn deep_scan_progress_and_completion_clear_the_running_marker() {
        let mut scan = scan_state();
        let ip = Ipv4Addr::new(10, 0, 0, 1);
        scan.apply_events(vec![HostScanEvent::Host(host_update(
            ip,
            true,
            vec![(22, PortState::Open)],
        ))]);
        scan.apply_events(vec![HostScanEvent::Progress {
            ip,
            probed: 2048,
            total: 65_535,
            open_ports: 1,
        }]);
        assert_eq!(scan.rows[0].deep_progress, Some((2048, 65_535)));
        scan.apply_events(vec![HostScanEvent::Done { deep: true }]);
        assert_eq!(scan.rows[0].deep_progress, None);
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
        scan.apply_events(vec![super::PortScanEvent::Done { stopped: false }]);
        assert!(!scan.running);
        assert!(scan.started_at.is_none());
        assert_eq!(scan.last_error, None);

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

        scan.begin_draft(&scan.selected_group().id().to_string());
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
    fn a_stale_save_result_cannot_replace_newer_edits() {
        use nyaterm_core::models::port_scan::PortScanSettings;

        let mut state = state();
        state.port_scan.begin_draft("web");
        let stale_revision = state.port_scan.settings_revision;
        // A newer edit supersedes the save that is still in flight.
        state.port_scan.begin_draft("database");
        let current_revision = state.port_scan.settings_revision;
        assert_ne!(stale_revision, current_revision);

        let mut saved = PortScanSettings::default();
        saved.group = "web".to_string();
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
