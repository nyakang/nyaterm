//! Built-in network tools: panel state, event pump and configuration windows.
//!
//! Every event carries the service that produced it. Transfer notifications are
//! attributed with that service's short name, and each tracing event carries a
//! `service` field so the shared log can be filtered per service.
//!
//! Shared form widgets and identifiers live under `common`. Services own their
//! field rules and layout, and `save` coordinates persistence and restarts.

mod common;
mod config;
mod ftp;
pub(in crate::features) mod host_scan;
mod http;
mod ntp;
mod panel;
mod ping;
mod port_scan;
mod save;
mod ssh;
mod state;
mod telnet;
mod tftp;
mod window;

use host_scan::view::open_host_scan_window_now;
use ping::view::open_ping_window_now;
use port_scan::view::open_port_scan_window_now;

use std::sync::Arc;
use std::time::Duration;

use gpui::Context;
use nyaterm_core::models::networktools::NetworkToolsSettings;
use nyaterm_core::models::port_scan::PortScanSettings;
use nyaterm_i18n::t;
use nyaterm_store::StoreDomain;
use nyaterm_transport::host_scan::HostScanConfig;
use nyaterm_transport::networktools::{
    NetworkToolEvent, NetworkToolKind, TransferDirection, TransferOutcome,
};
use nyaterm_transport::ping::PingSweepConfig;
use nyaterm_ui::NyaWindowHandle;
use nyaterm_ui::notification::NyaNotificationKind;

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
            NetworkToolKind::Ssh => {
                tracing::event!(
                    target: "nyaterm::networktools::ssh",
                    $level,
                    $($fields)*
                )
            }
            NetworkToolKind::Telnet => {
                tracing::event!(
                    target: "nyaterm::networktools::telnet",
                    $level,
                    $($fields)*
                )
            }
            NetworkToolKind::Ntp => {
                tracing::event!(
                    target: "nyaterm::networktools::ntp",
                    $level,
                    $($fields)*
                )
            }
        }
    };
}

impl NyaTermApp {
    /// Share one timer across active services and diagnostics.
    fn ensure_networktools_pump(&mut self, cx: &mut Context<Self>) {
        if self.networktools.pump.is_some() {
            return;
        }
        self.networktools.pump = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PUMP_INTERVAL).await;
                let Ok((windows, keep_running)) = this.update(cx, |this, cx| {
                    let (windows, keep_running) = this.drain_networktools_events(cx);
                    if !keep_running {
                        this.networktools.pump.take();
                    }
                    (windows, keep_running)
                }) else {
                    break;
                };
                // Refreshed after the update returns, so no window is entered
                // while the application state is still borrowed.
                for window in windows.into_iter().flatten() {
                    let _ = window.update(cx, |_, window, _| window.refresh());
                }
                if !keep_running {
                    break;
                }
            }
        }));
    }

    /// Fold everything the workers published since the last tick.
    ///
    /// Returns the scan windows whose content changed. A scan only feeds its
    /// own window, so that window is repainted directly instead of notifying
    /// the application entity, which would redraw the main workspace five
    /// times a second for the whole length of a sweep.
    fn drain_networktools_events(
        &mut self,
        cx: &mut Context<Self>,
    ) -> ([Option<NyaWindowHandle>; 3], bool) {
        // The worker publishes the corresponding snapshot before each result.
        // Collect results first so finishing an operation sees that snapshot.
        let results = self.networktools.take_runtime_results();
        let snapshot_changed = self.networktools.refresh_runtime_snapshot();
        let events = self.networktools.take_events();
        let events_drained = events.len();
        let mut changed = snapshot_changed || !results.is_empty();
        for event in events {
            changed |= self.apply_networktools_event(event, cx);
        }
        for result in results {
            self.networktools.finish_operation(result.kind);
            let close = self.networktools.take_close_on_restart(result.kind);
            match result.result {
                Ok(()) => {
                    self.networktools.set_status_message(result.kind, None);
                    if close {
                        self.end_networktools_config_session(result.kind, cx);
                    }
                }
                Err(message) => self.networktools_operation_failed(result.kind, message, cx),
            }
        }
        if changed {
            self.sync_networktool_status(cx);
            cx.notify();
        }
        // The scans share the same PUMP_INTERVAL for consistent UI updates.
        let tools = &mut self.networktools;
        let windows = [
            Self::drain_ping_events(&mut tools.ping).then(|| tools.ping.window.handle()),
            Self::drain_host_scan_events(&mut tools.host_scan)
                .then(|| tools.host_scan.window.handle()),
            Self::drain_port_scan_events(&mut tools.port_scan)
                .then(|| tools.port_scan.window.handle()),
        ]
        .map(Option::flatten);
        (windows, tools.needs_pump(events_drained))
    }

    fn drain_port_scan_events(state: &mut state::PortScanState) -> bool {
        let events = state
            .runner()
            .map(|runner| runner.take_events())
            .unwrap_or_default();
        let changed = state.apply_events(events);
        // Keep the header clock moving even on a tick with no port results.
        state.tick_elapsed() || changed
    }

    fn drain_host_scan_events(state: &mut state::HostScanState) -> bool {
        let (events, disconnected) = state
            .runner()
            .map(|runner| runner.drain_events())
            .unwrap_or_default();
        let mut changed = state.apply_events(events);
        if disconnected {
            changed |= state.running;
            state.stop();
        }
        // Keep the header clock moving even on a tick with no host results.
        state.tick_elapsed() || changed
    }

    fn drain_ping_events(state: &mut state::PingState) -> bool {
        let events = state
            .runner()
            .map(|runner| runner.take_events())
            .unwrap_or_default();
        let changed = state.apply_events(events);
        // Keep the header clock moving even on a tick with no results.
        state.tick_elapsed() || changed
    }

    /// Open the Ping Sweep child window; reopen if it was closed.
    pub(in crate::features) fn open_ping_window(&mut self, cx: &mut Context<Self>) {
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

    /// Open the ping sweep on a target chosen from a terminal link: fill its
    /// drawer and start the sweep right away, like a scan started inside the
    /// tool. The target may be a network (`10.0.0.0/24`), and a sweep pings
    /// hosts, so the network is expanded the same way the drawer expands it.
    pub(in crate::features) fn open_ping_for(&mut self, target: &str, cx: &mut Context<Self>) {
        let Some(targets) = ping_link_targets(target) else {
            return;
        };
        self.networktools.ping.request_target(target);
        self.open_ping_window(cx);
        let config = self.networktools.ping.config.clone().sanitized();
        self.begin_ping_sweep(targets.into(), config, false, cx);
    }

    /// Start a ping sweep in the background. A refused request is recorded on
    /// the state, where the window shows it.
    pub(in crate::features) fn begin_ping_sweep(
        &mut self,
        targets: Arc<[String]>,
        config: PingSweepConfig,
        continuous: bool,
        cx: &mut Context<Self>,
    ) {
        self.ensure_networktools_pump(cx);
        let cleanup = self.networktools.cleanup(cx);
        self.networktools
            .ping
            .start(targets, config, continuous, cleanup);
        self.networktools.ping.updates.controls(cx);
    }

    /// Stop a running ping sweep.
    pub(in crate::features) fn stop_ping_sweep(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.networktools.ping;
        state.stop_runner();
        self.networktools.ping.updates.controls(cx);
    }

    /// Open the network scan child window; raise it if it is already open.
    pub(in crate::features) fn open_host_scan_window(&mut self, cx: &mut Context<Self>) {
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
        let cleanup = self.networktools.cleanup(cx);
        match self.networktools.host_scan.start(targets, config, cleanup) {
            Ok(()) => self.networktools.host_scan.last_error = None,
            Err(error) => self.networktools.host_scan.last_error = Some(error),
        }
        self.networktools.host_scan.updates.controls(cx);
    }

    pub(in crate::features) fn stop_host_scan(&mut self, cx: &mut Context<Self>) {
        self.networktools.host_scan.stop();
        self.networktools.host_scan.updates.controls(cx);
    }

    /// Open the port scan child window; raise it if it is already open.
    pub(in crate::features) fn open_port_scan_window(&mut self, cx: &mut Context<Self>) {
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

    /// Open the host scan on a whole network chosen from a terminal link.
    ///
    /// The runner takes one host per target, so the network is expanded first;
    /// the drawer then shows every host it will scan instead of an unreadable
    /// CIDR, and the scan starts right away.
    pub(in crate::features) fn open_host_scan_for_network(
        &mut self,
        network: &str,
        cx: &mut Context<Self>,
    ) {
        let Ok(targets) = nyaterm_transport::ping::parse_targets(network) else {
            return;
        };
        if targets.is_empty() {
            return;
        }
        self.networktools.host_scan.request_targets(&targets);
        self.open_host_scan_window(cx);
        let config = self.networktools.host_scan.config.clone().sanitized();
        self.begin_host_scan(targets, config, cx);
    }

    /// Open the port scan for one host seen by the ping sweep and fill its host
    /// field. The scan itself waits for the user's port group choice.
    pub(in crate::features) fn open_port_scan_for(&mut self, ip: &str, cx: &mut Context<Self>) {
        self.networktools.port_scan.request_host(ip);
        self.open_port_scan_window(cx);
        // Wake an already-open window so it applies the request; a window that
        // opens later seeds its field from the saved host instead.
        self.networktools.port_scan.updates.controls(cx);
    }

    /// Start the port scan the window is configured for. The host, group and
    /// parameters are also written back to storage, so reopening the tool
    /// returns to the same scan.
    pub(in crate::features) fn begin_port_scan(&mut self, cx: &mut Context<Self>) {
        self.ensure_networktools_pump(cx);
        let cleanup = self.networktools.cleanup(cx);
        match self.networktools.port_scan.start(cleanup) {
            Ok(()) => {
                self.networktools.port_scan.last_error = None;
                let settings = self.networktools.port_scan.settings().clone();
                self.persist_port_scan_settings(settings, cx);
            }
            Err(error) => self.networktools.port_scan.last_error = Some(error),
        }
        self.networktools.port_scan.updates.controls(cx);
    }

    pub(in crate::features) fn stop_port_scan(&mut self, cx: &mut Context<Self>) {
        self.networktools.port_scan.stop();
        self.networktools.port_scan.updates.controls(cx);
    }

    /// Persist the catalogue edits and the scan parameters.
    pub(in crate::features) fn persist_port_scan_settings(
        &mut self,
        next: PortScanSettings,
        cx: &mut Context<Self>,
    ) {
        let revision = self.networktools.port_scan.advance_revision();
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
            self.networktools.port_scan.updates.controls(cx);
        }
    }

    fn apply_port_scan_save_result(
        &mut self,
        revision: u64,
        outcome: Result<NetworkToolsSettings, nyaterm_store::StoreOperationError>,
        cx: &mut Context<Self>,
    ) {
        if revision != self.networktools.port_scan.settings_revision {
            return;
        }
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
        self.networktools.port_scan.updates.controls(cx);
    }

    fn apply_networktools_event(
        &mut self,
        event: NetworkToolEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        // Old instances still get lifecycle logs, but cannot mutate the current
        // service's status or transfer rows after a restart.
        let (current, cleared_transfers) = self.networktools.accept_event(&event);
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
                return cleared_transfers;
            }
            NetworkToolEvent::Stopped { kind, generation } => {
                networktools_log!(
                    kind,
                    tracing::Level::INFO,
                    service = kind.log_name(),
                    generation,
                    "stopped"
                );
                return cleared_transfers;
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
                return cleared_transfers;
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
            NetworkToolEvent::HostKey {
                kind,
                generation,
                fingerprint,
            } => {
                if current {
                    self.networktools
                        .set_host_key_fingerprint(kind, fingerprint.clone());
                }
                networktools_log!(
                    kind,
                    tracing::Level::INFO,
                    service = kind.log_name(),
                    generation,
                    "host key ready"
                );
            }
        }
        current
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
        self.sync_networktool_status(cx);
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
        // The SSH listener keeps its host key on this device, under the
        // application's configuration directory, unless the user named a path.
        if settings.ssh.host_key_path.trim().is_empty() {
            settings.ssh.host_key_path = self
                .runtime
                .config_dir()
                .join("networktools")
                .join("ssh_host_ed25519")
                .display()
                .to_string();
        }
        // A shell-only listener still needs a working directory; the transport
        // falls back to the home directory when no shared directory is set.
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

/// Targets a link start pings. A sweep pings hosts, so a network link is
/// expanded exactly the way the drawer expands its own input; an unreadable or
/// empty list starts nothing.
pub(in crate::features) fn ping_link_targets(target: &str) -> Option<Vec<String>> {
    let targets = nyaterm_transport::ping::parse_targets(target).ok()?;
    (!targets.is_empty()).then_some(targets)
}

#[cfg(test)]
mod descriptor_tests {
    use nyaterm_i18n::t;
    use nyaterm_transport::networktools::NetworkToolKind;

    #[gpui::test]
    fn diagnostic_windows_ignore_unrelated_notifications_and_detach_on_close(
        cx: &mut gpui::TestAppContext,
    ) {
        use super::{
            host_scan::view::HostScanWindow, ping::view::PingWindow,
            port_scan::view::PortScanWindow,
        };
        use crate::features::test_support::app_with_visible_local_session;
        use gpui::AppContext as _;
        use nyaterm_core::test_support::TestTempDir;
        use nyaterm_ui::child_window::shell::ChildWindowChrome;
        use std::{cell::Cell, rc::Rc};

        let root = TestTempDir::new("nyaterm-diagnostic-windows");
        let app = app_with_visible_local_session(cx, root.path(), "local");
        app.update(cx, |app, cx| app.sync_component_theme(cx));
        let ping = cx.new(|cx| PingWindow::new(app.clone(), ChildWindowChrome::Window, cx));
        let host = cx.new(|cx| HostScanWindow::new(app.clone(), ChildWindowChrome::Window, cx));
        let ports = cx.new(|cx| PortScanWindow::new(app.clone(), ChildWindowChrome::Window, cx));
        cx.run_until_parked();
        let calls = Rc::new(Cell::new(0));
        let seen = calls.clone();
        let _ports = cx.update(|cx| cx.observe(&ports, move |_, _| seen.set(seen.get() + 1)));
        let ping_guard =
            cx.update(|cx| cx.observe(&ping, |_, _| panic!("unexpected ping refresh")));
        let host_guard =
            cx.update(|cx| cx.observe(&host, |_, _| panic!("unexpected host refresh")));
        app.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(calls.get(), 0);
        let _workspace =
            cx.update(|cx| cx.observe(&app, |_, _| panic!("control change refreshed workspace")));
        app.update(cx, |app, cx| {
            app.networktools.port_scan.updates.controls(cx)
        });
        cx.run_until_parked();
        assert_eq!(calls.get(), 1);
        drop((ping_guard, host_guard));
        app.update(cx, |app, cx| app.sync_networktool_appearance(cx));
        cx.run_until_parked();
        assert_eq!(calls.get(), 2);
        app.update(cx, |app, cx| {
            app.networktools.port_scan.close();
            app.networktools.sync_connection_labels(cx);
        });
        cx.run_until_parked();
        assert_eq!(calls.get(), 2);
        drop(_workspace);
        let reopened = cx.new(|cx| PortScanWindow::new(app.clone(), ChildWindowChrome::Window, cx));
        let seen = calls.clone();
        let _reopened = cx.update(|cx| cx.observe(&reopened, move |_, _| seen.set(seen.get() + 1)));
        app.update(cx, |app, cx| {
            app.apply_loaded_sessions(Default::default(), cx)
        });
        cx.run_until_parked();
        assert_eq!(calls.get(), 3);
    }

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

    #[test]
    fn a_network_link_pings_every_host_in_it() {
        let targets = super::ping_link_targets("10.11.1.0/24").expect("network expands");
        assert_eq!(targets.len(), 254);
        assert_eq!(targets.first().map(String::as_str), Some("10.11.1.1"));
        assert_eq!(targets.last().map(String::as_str), Some("10.11.1.254"));
        assert!(!targets.iter().any(|target| target.contains('/')));
    }

    #[test]
    fn a_single_address_link_stays_one_target() {
        assert_eq!(
            super::ping_link_targets("10.0.0.5"),
            Some(vec!["10.0.0.5".to_string()])
        );
        // A host name is one target, an unreadable one starts nothing.
        assert_eq!(
            super::ping_link_targets("nas.lan"),
            Some(vec!["nas.lan".to_string()])
        );
        assert_eq!(super::ping_link_targets("10.0.0.0/33"), None);
        assert_eq!(super::ping_link_targets(""), None);
    }
}
