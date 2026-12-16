//! Built-in network tools: panel state, event pump and configuration windows.
//!
//! Every event carries the service that produced it. Transfer notifications are
//! attributed with that service's short name, and each tracing event carries a
//! `service` field so the shared log can be filtered per service.
//!
//! Shared form widgets and identifiers live under `common`. Services own their
//! field rules and layout, and `save` coordinates persistence and restarts.

mod common;
mod ftp;
mod host_scan;
mod http;
pub mod panel;
pub mod ping;
mod port_scan;
mod save;
mod state;
mod tftp;
mod window;

use host_scan::view::open_host_scan_window_now;
use ping::view::open_ping_window_now;
use port_scan::view::open_port_scan_window_now;

use std::net::Ipv4Addr;
use std::time::Duration;

use gpui::{AnyElement, Context};
use nyaterm_core::models::networktools::NetworkToolsSettings;
use nyaterm_core::models::port_scan::PortScanSettings;
use nyaterm_store::StoreDomain;
use nyaterm_transport::host_scan::HostScanConfig;
use nyaterm_transport::networktools::{
    NetworkToolEvent, NetworkToolKind, TransferDirection, TransferOutcome,
};
use nyaterm_transport::ping::{PingEvent, PingSweepConfig, PingSweepRunner};
use nyaterm_ui::notification::NyaNotificationKind;
use rust_i18n::t;

use crate::features::NyaTermApp;
use crate::features::networktools::common::ids;
use nyaterm_transport::networktools::runtime::RuntimeCommand;

pub(in crate::features) use state::NetworkToolsFeatureState;

const PUMP_INTERVAL: Duration = Duration::from_millis(200);
/// Tracing requires a constant target per callsite, so each service maps to its
/// own target here. Events use the shared diagnostics sink and retain a service
/// field for filtering. Log only runtime identifiers and counters; filenames,
/// peer addresses and free-form errors stay in the interactive UI.
macro_rules! networktools_log {
    ($kind:expr, $level:expr, $($fields:tt)*) => {
        match $kind {
            NetworkToolKind::Tftp => {
                tracing::event!(
                    target: "nyaterm::networktools::tftp",
                    $level,
                    $($fields)*
                )
            }
            NetworkToolKind::Ftp => {
                tracing::event!(
                    target: "nyaterm::networktools::ftp",
                    $level,
                    $($fields)*
                )
            }
            NetworkToolKind::Http => {
                tracing::event!(
                    target: "nyaterm::networktools::http",
                    $level,
                    $($fields)*
                )
            }
        }
    };
}

impl NyaTermApp {
    /// Start the 200 ms event pump once. The task is owned by the feature so it
    /// is cancelled with the application state.
    pub(in crate::features) fn ensure_networktools_pump(&mut self, cx: &mut Context<Self>) {
        if self.networktools.pump.is_some() {
            return;
        }
        self.networktools.pump = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PUMP_INTERVAL).await;
                if this
                    .update(cx, |this, cx| this.drain_networktools_events(cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    fn drain_networktools_events(&mut self, cx: &mut Context<Self>) {
        // The worker publishes the corresponding snapshot before each result.
        // Collect results first so finishing an operation sees that snapshot.
        let results = self.networktools.take_runtime_results();
        let snapshot_changed = self.networktools.refresh_runtime_snapshot();
        let events = self.networktools.take_events();
        let changed = snapshot_changed || !events.is_empty() || !results.is_empty();
        for event in events {
            self.apply_networktools_event(event, cx);
        }
        for result in results {
            self.networktools.finish_operation(result.kind);
            let close = self.networktools.take_close_on_restart(result.kind);
            match result.result {
                Ok(()) => {
                    self.networktools.set_status_message(result.kind, None);
                    if close {
                        self.end_networktools_config_session(result.kind, false, cx);
                    }
                }
                Err(message) => self.networktools_operation_failed(result.kind, message, cx),
            }
        }
        // Ping sweep events share the same PUMP_INTERVAL for consistent UI updates.
        let ping_changed = self.drain_ping_events(cx);
        let scan_changed = self.drain_host_scan_events();
        let port_scan_changed = self.drain_port_scan_events();
        if changed || ping_changed || scan_changed || port_scan_changed {
            cx.notify();
        }
    }

    fn drain_port_scan_events(&mut self) -> bool {
        let state = &mut self.networktools.port_scan;
        let events = state
            .runner()
            .map(|runner| runner.take_events())
            .unwrap_or_default();
        let changed = state.apply_events(events);
        // Keep the header clock moving even on a tick with no port results.
        state.tick_elapsed() || changed
    }

    fn drain_host_scan_events(&mut self) -> bool {
        let state = &mut self.networktools.host_scan;
        // Drain both runs before folding: a `Done` event retires its runner, so
        // the events must be collected while both are still borrowable.
        let mut events = Vec::new();
        if let Some(runner) = state.runner() {
            events.extend(runner.take_events());
        }
        if let Some(runner) = state.deep_runner() {
            events.extend(runner.take_events());
        }
        let changed = state.apply_events(events);
        // Keep the header clock moving even on a tick with no host results.
        state.tick_elapsed() || changed
    }

    fn drain_ping_events(&mut self, _cx: &mut Context<Self>) -> bool {
        let state = &mut self.networktools.ping;
        let mut changed = state.tick_elapsed();
        let Some(runner) = state.runner.as_ref() else {
            return changed;
        };
        let events = runner.take_events();
        for event in events {
            match event {
                PingEvent::Result(r) => {
                    state.results.insert(r.ip.clone(), r);
                    changed = true;
                }
                // The header clock is driven from the run start; a finished
                // round must not pull it back to that round's duration.
                PingEvent::RoundDone(_) => {}
                PingEvent::BatchDone(_) => {
                    state.running = false;
                    state.runner = None;
                    state.finish_clock();
                    changed = true;
                }
            }
        }
        changed
    }

    /// Open the Ping Sweep child window; reopen if it was closed.
    pub(in crate::features) fn open_ping_window(&mut self, cx: &mut Context<Self>) {
        self.ensure_networktools_pump(cx);

        // Already open: raise it to front. The deferred entry point owns the
        // raise so this call does not re-enter App while self is borrowed.
        if self.networktools.ping.is_open() {
            let app = cx.entity();
            cx.defer(move |cx| open_ping_window_now(app, cx));
            return;
        }
        // Refuses while another open is still in flight.
        if !self.networktools.ping.begin_open() {
            return;
        }

        let app = cx.entity();
        cx.defer(move |cx| open_ping_window_now(app, cx));
    }

    /// Start a ping sweep in the background.
    pub(in crate::features) fn begin_ping_sweep(
        &mut self,
        targets: Vec<String>,
        config: PingSweepConfig,
        continuous: bool,
        cx: &mut Context<Self>,
    ) {
        self.ensure_networktools_pump(cx);
        let state = &mut self.networktools.ping;
        // Store the clamped values so the window shows exactly what the worker runs.
        let config = config.sanitized();

        // Stop any previous runner before replacing it.
        state.stop_runner();

        match PingSweepRunner::start(targets.clone(), config.clone(), continuous) {
            Ok(runner) => {
                state.targets = targets;
                state.results.clear();
                state.config = config;
                state.continuous = continuous;
                state.running = true;
                state.runner = Some(runner);
                state.start_clock();
            }
            Err(e) => {
                tracing::warn!("ping sweep start failed: {e}");
            }
        }
        cx.notify();
    }

    /// Stop a running ping sweep.
    pub(in crate::features) fn stop_ping_sweep(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.networktools.ping;
        state.stop_runner();
        state.running = false;
        state.finish_clock();
        cx.notify();
    }

    /// Open the network scan child window; raise it if it is already open.
    pub(in crate::features) fn open_host_scan_window(&mut self, cx: &mut Context<Self>) {
        self.ensure_networktools_pump(cx);

        if self.networktools.host_scan.is_open() {
            let app = cx.entity();
            cx.defer(move |cx| open_host_scan_window_now(app, cx));
            return;
        }
        if !self.networktools.host_scan.begin_open() {
            return;
        }

        let app = cx.entity();
        cx.defer(move |cx| open_host_scan_window_now(app, cx));
    }

    /// Start a network scan in the background.
    pub(in crate::features) fn begin_host_scan(
        &mut self,
        targets: Vec<String>,
        config: HostScanConfig,
        cx: &mut Context<Self>,
    ) {
        self.ensure_networktools_pump(cx);
        match self.networktools.host_scan.start(targets, config) {
            Ok(()) => self.networktools.host_scan.last_error = None,
            Err(error) => self.networktools.host_scan.last_error = Some(error),
        }
        cx.notify();
    }

    pub(in crate::features) fn stop_host_scan(&mut self, cx: &mut Context<Self>) {
        self.networktools.host_scan.stop();
        cx.notify();
    }

    /// Scan every port of one row's host. Slow, on demand and confirmed by the
    /// caller before it reaches here.
    pub(in crate::features) fn begin_host_deep_scan(
        &mut self,
        ip: Ipv4Addr,
        cx: &mut Context<Self>,
    ) {
        self.ensure_networktools_pump(cx);
        let config = self.networktools.host_scan.config.clone();
        match self.networktools.host_scan.start_deep(ip, config) {
            Ok(()) => self.networktools.host_scan.last_error = None,
            Err(error) => self.networktools.host_scan.last_error = Some(error),
        }
        cx.notify();
    }

    pub(in crate::features) fn stop_host_deep_scan(&mut self, cx: &mut Context<Self>) {
        self.networktools.host_scan.stop_deep();
        cx.notify();
    }

    /// Open the port scan child window; raise it if it is already open.
    pub(in crate::features) fn open_port_scan_window(&mut self, cx: &mut Context<Self>) {
        self.ensure_networktools_pump(cx);

        if self.networktools.port_scan.is_open() {
            let app = cx.entity();
            cx.defer(move |cx| open_port_scan_window_now(app, cx));
            return;
        }
        if !self.networktools.port_scan.begin_open() {
            return;
        }

        let app = cx.entity();
        cx.defer(move |cx| open_port_scan_window_now(app, cx));
    }

    /// Open the network scan for one host seen by the ping sweep: fill its
    /// target draft and start scanning right away. The window is raised when it
    /// is already open, and the request reaches it through the state snapshot.
    pub(in crate::features) fn open_host_scan_for(&mut self, ip: &str, cx: &mut Context<Self>) {
        self.networktools.host_scan.request_target(ip);
        self.open_host_scan_window(cx);
        let config = self.networktools.host_scan.config.clone().sanitized();
        self.begin_host_scan(vec![ip.to_string()], config, cx);
    }

    /// Open the port scan for one host seen by the ping sweep and fill its host
    /// field. The scan itself waits for the user's port group choice.
    pub(in crate::features) fn open_port_scan_for(&mut self, ip: &str, cx: &mut Context<Self>) {
        self.networktools.port_scan.request_host(ip);
        self.open_port_scan_window(cx);
        // Wake an already-open window so it applies the request; a window that
        // opens later seeds its field from the saved host instead.
        cx.notify();
    }

    /// Start the port scan the window is configured for. The host, group and
    /// parameters are also written back to storage, so reopening the tool
    /// returns to the same scan.
    pub(in crate::features) fn begin_port_scan(&mut self, cx: &mut Context<Self>) {
        self.ensure_networktools_pump(cx);
        match self.networktools.port_scan.start() {
            Ok(()) => {
                self.networktools.port_scan.last_error = None;
                let settings = self.networktools.port_scan.settings().clone();
                self.persist_port_scan_settings(settings, cx);
            }
            Err(error) => self.networktools.port_scan.last_error = Some(error),
        }
        cx.notify();
    }

    pub(in crate::features) fn stop_port_scan(&mut self, cx: &mut Context<Self>) {
        self.networktools.port_scan.stop();
        cx.notify();
    }

    /// Persist the catalogue edits and the scan parameters.
    pub(in crate::features) fn persist_port_scan_settings(
        &mut self,
        next: PortScanSettings,
        cx: &mut Context<Self>,
    ) {
        let revision = self.networktools.port_scan.settings_revision;
        let queued = self.submit_store_request(
            0,
            nyaterm_store::store_mutation(StoreDomain::Settings, move |store| {
                store.update_networktools_settings(|settings| settings.port_scan = next)
            }),
            move |this, event, cx| this.apply_port_scan_save_result(revision, event.outcome, cx),
            cx,
        );
        if !queued {
            self.networktools.port_scan.last_error =
                Some(t!("networktools.common.status.saveFailed").to_string());
            cx.notify();
        }
    }

    fn apply_port_scan_save_result(
        &mut self,
        revision: u64,
        outcome: Result<NetworkToolsSettings, nyaterm_store::StoreOperationError>,
        cx: &mut Context<Self>,
    ) {
        match outcome {
            Ok(settings) => {
                self.networktools
                    .accept_saved_port_scan(settings.port_scan, revision);
            }
            Err(error) => {
                self.networktools.port_scan.last_error = Some(format!(
                    "{}: {error}",
                    t!("networktools.common.status.saveFailed")
                ));
            }
        }
        cx.notify();
    }

    fn apply_networktools_event(&mut self, event: NetworkToolEvent, cx: &mut Context<Self>) {
        // Old instances still get lifecycle logs, but cannot mutate the current
        // service's status or transfer rows after a restart.
        let current = self.networktools.accept_event(&event);
        // Started and Stopped can arrive after a subsequent save failed.
        // Only the operation result should clear the current error.
        match event {
            NetworkToolEvent::Started {
                kind,
                generation,
                addr,
            } => {
                networktools_log!(
                    kind,
                    tracing::Level::INFO,
                    service = kind.log_name(),
                    generation,
                    port = addr.port(),
                    ipv6 = addr.is_ipv6(),
                    "listening"
                );
            }
            NetworkToolEvent::Stopped { kind, generation } => {
                networktools_log!(
                    kind,
                    tracing::Level::INFO,
                    service = kind.log_name(),
                    generation,
                    "stopped"
                );
            }
            NetworkToolEvent::TransferStarted {
                kind,
                generation,
                id,
                direction,
                file,
                total,
                ..
            } => {
                let message = t!(
                    "networktools.common.transfer.started",
                    service = service_label(kind),
                    file = file.clone()
                )
                .to_string();
                self.notify_background_operation(
                    ids::transfer_notification(kind, id),
                    NyaNotificationKind::Success,
                    message,
                    cx,
                );
                networktools_log!(
                    kind,
                    tracing::Level::INFO,
                    service = kind.log_name(),
                    generation,
                    transfer_id = id,
                    total = ?total,
                    direction = direction_marker(direction),
                    "transfer started"
                );
            }
            NetworkToolEvent::TransferFinished {
                kind,
                generation,
                id,
                file,
                outcome,
                ..
            } => {
                match outcome {
                    TransferOutcome::Completed { bytes } => {
                        let message = t!(
                            "networktools.common.transfer.finished",
                            service = service_label(kind),
                            file = file.clone(),
                            size = panel::format_bytes(bytes)
                        )
                        .to_string();
                        self.notify_background_operation(
                            ids::transfer_notification(kind, id),
                            NyaNotificationKind::Success,
                            message,
                            cx,
                        );
                        networktools_log!(
                            kind,
                            tracing::Level::INFO,
                            service = kind.log_name(),
                            generation,
                            transfer_id = id,
                            bytes,
                            "transfer finished"
                        );
                    }
                    TransferOutcome::Failed { message } => {
                        // Keep detailed errors in the notification: peer-provided
                        // messages can contain user data and must not enter diagnostics.
                        let reason = if message.trim().is_empty() {
                            t!("networktools.common.transfer.failedUnknown").to_string()
                        } else {
                            message.clone()
                        };
                        let text = t!(
                            "networktools.common.transfer.failed",
                            service = service_label(kind),
                            file = file.clone(),
                            message = reason.clone()
                        )
                        .to_string();
                        self.notify_background_operation(
                            ids::transfer_notification(kind, id),
                            NyaNotificationKind::Error,
                            text.clone(),
                            cx,
                        );
                        networktools_log!(
                            kind,
                            tracing::Level::ERROR,
                            service = kind.log_name(),
                            generation,
                            transfer_id = id,
                            "transfer failed"
                        );
                    }
                }
            }
            NetworkToolEvent::Request {
                kind,
                generation,
                request,
            } => {
                networktools_log!(
                    kind,
                    tracing::Level::INFO,
                    service = kind.log_name(),
                    generation,
                    status = request.status,
                    bytes = request.bytes,
                    duration_ms = request.duration_ms,
                    "request"
                );
            }
            NetworkToolEvent::Failed {
                kind,
                generation,
                message,
            } => {
                if current {
                    self.networktools
                        .set_status_message(kind, Some(message.clone()));
                }
                let text = t!(
                    "networktools.common.status.serviceFailed",
                    service = service_label(kind),
                    message = message.clone()
                )
                .to_string();
                if current && !self.networktools.is_busy(kind) {
                    self.notify_background_operation(
                        ids::status_notification(kind),
                        NyaNotificationKind::Error,
                        text,
                        cx,
                    );
                }
                networktools_log!(
                    kind,
                    tracing::Level::ERROR,
                    service = kind.log_name(),
                    generation,
                    "service failed"
                );
            }
        }
    }

    /// Render one service's configuration form in its own window.
    pub(in crate::features) fn networktools_config_window_view(
        &mut self,
        kind: NetworkToolKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match kind {
            NetworkToolKind::Tftp => self.tftp_config_window_view(cx),
            NetworkToolKind::Ftp => self.ftp_config_window_view(cx),
            NetworkToolKind::Http => self.http_config_window_view(cx),
        }
    }

    /// Validate, persist and (when running) restart one service's configuration.
    pub(in crate::features) fn save_networktools_config(
        &mut self,
        kind: NetworkToolKind,
        cx: &mut Context<Self>,
    ) {
        match kind {
            NetworkToolKind::Tftp => self.save_tftp_config(cx),
            NetworkToolKind::Ftp => self.save_ftp_config(cx),
            NetworkToolKind::Http => self.save_http_config(cx),
        }
    }
}

fn direction_marker(direction: TransferDirection) -> &'static str {
    match direction {
        TransferDirection::Download => "download",
        TransferDirection::Upload => "upload",
    }
}

/// Short service label used to attribute notifications and logs.
fn service_label(kind: NetworkToolKind) -> String {
    t!(kind.short_name_key()).to_string()
}

/// Default service directory: the user's Downloads folder, falling back to the
/// desktop and then the working directory.
pub(in crate::features) fn default_networktools_share_dir() -> Option<std::path::PathBuf> {
    dirs::download_dir()
        .or_else(dirs::desktop_dir)
        .or_else(|| std::env::current_dir().ok())
}

impl NyaTermApp {
    /// Runtime commands are serialized by the background owner. Repeated clicks
    /// stay disabled until the matching result has been consumed.
    pub(in crate::features) fn toggle_networktools_service(
        &mut self,
        kind: NetworkToolKind,
        cx: &mut Context<Self>,
    ) {
        self.ensure_networktools_pump(cx);
        if !self.networktools.begin_operation(kind) {
            return;
        }
        let command = if self.networktools.is_running(kind) {
            RuntimeCommand::Stop(kind)
        } else {
            RuntimeCommand::Start(kind, self.networktools_runtime_settings())
        };
        if let Err(message) = self.networktools.submit(command) {
            self.networktools.finish_operation(kind);
            self.networktools_operation_failed(kind, message, cx);
        }
        cx.notify();
    }

    fn networktools_runtime_settings(
        &self,
    ) -> nyaterm_core::models::networktools::NetworkToolsSettings {
        let mut settings = self.networktools.settings().clone();
        if settings.tftp.root_dir.trim().is_empty()
            && let Some(directory) = default_networktools_share_dir()
        {
            settings.tftp.root_dir = directory.display().to_string();
        }
        settings
    }

    fn networktools_operation_failed(
        &mut self,
        kind: NetworkToolKind,
        message: String,
        cx: &mut Context<Self>,
    ) {
        self.networktools
            .set_status_message(kind, Some(message.clone()));
        let text = t!(
            "networktools.common.status.serviceFailed",
            service = service_label(kind),
            message = message
        )
        .to_string();
        self.notify_background_operation(
            ids::status_notification(kind),
            NyaNotificationKind::Error,
            text,
            cx,
        );
    }
}

#[cfg(test)]
mod descriptor_tests {
    use nyaterm_transport::networktools::NetworkToolKind;
    use rust_i18n::t;

    #[test]
    fn every_service_descriptor_resolves_in_the_catalog() {
        for kind in NetworkToolKind::ALL {
            for key in [
                kind.name_key(),
                kind.short_name_key(),
                kind.description_key(),
            ] {
                assert_ne!(
                    t!(key).to_string(),
                    key,
                    "missing locale key {key} for {}",
                    kind.log_name()
                );
            }
        }
    }
}
