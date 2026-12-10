//! Staged owner-thread controller. Preparing/committing an operation is pure;
//! only `NativeRdpOperation::run` calls the system control.
use std::{
    cell::Cell,
    collections::VecDeque,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

use nyaterm_remote_desktop::activex::{
    NativeRdpConnectionEvent, NativeRdpDisconnectInfo, NativeRdpRect, NativeRdpSessionDetails,
};
use nyaterm_remote_desktop::{RdpDisplayMode, RdpError, RdpErrorKind, RdpSessionConfig};

use crate::display::DisplayUpdates;
use crate::lifecycle::{NativeRdpLifecycle, NativeRdpPhase};
use crate::native::NativeOperationLease;
use crate::{HostStatus, NativeRdpError, NativeRdpEventKind, NativeRdpHost, Viewport};

static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

/// A reconnect-based resize replaces the whole session, so it must never run
/// while the user is still looking at a freshly established desktop. The panel
/// layout also keeps settling for a moment after logon, which is exactly when a
/// spurious reconnect would fire.
const LOGON_SETTLE: Duration = Duration::from_secs(5);

/// A connect or auto-reconnect that never reaches a usable transport is
/// declared lost instead of waiting for an event that may never arrive.
const NATIVE_CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// The watchdog only protects transport establishment. Authentication dialogs
/// belong to the user, who may take arbitrarily long to answer them.
fn native_connection_watchdog_expired(
    phase: NativeRdpPhase,
    authentication_prompt_open: bool,
    elapsed: Duration,
) -> bool {
    !authentication_prompt_open
        && matches!(
            phase,
            NativeRdpPhase::Connecting | NativeRdpPhase::Reconnecting
        )
        && elapsed >= NATIVE_CONNECT_TIMEOUT
}

/// A reconnect is only considered to have applied a size when the server
/// reports it back within this many pixels. Display control rounds nothing, so
/// the window only covers odd/even pixel differences on the wire.
const SIZE_TOLERANCE: u32 = 2;

#[derive(Clone, Copy)]
struct Presentation {
    parent: usize,
    rect: NativeRdpRect,
    visible: bool,
    local_input: bool,
    restore_focus: bool,
    closing: bool,
    /// A manual refit requested while no runtime was committed; consumed by
    /// the next drive to retry dynamic resize after a previous failure.
    refit: bool,
}

pub struct NativeRdpControl {
    generation: u64,
    cancelled: Rc<Cell<bool>>,
    operating: Rc<Cell<bool>>,
    runtime: Option<Runtime>,
    desired: Presentation,
    focus_requested: Cell<bool>,
    refit_requested: Cell<bool>,
    events: VecDeque<NativeRdpConnectionEvent>,
    details: NativeRdpSessionDetails,
    details_changed: bool,
}

struct Runtime {
    parent: usize,
    generation: u64,
    config: Option<RdpSessionConfig>,
    host: Option<NativeRdpHost>,
    lifecycle: NativeRdpLifecycle,
    display: DisplayUpdates,
    fit: bool,
    dynamic_unsupported: bool,
    /// The size a reconnect-based resize was last issued for. The control
    /// raises OnAutoReconnecting/OnAutoReconnected for it; the guard keeps a
    /// still-failing fast path from reconnecting in a loop for the same size.
    reconnect_resize: Option<(u32, u32)>,
    /// Set once the fast path (UpdateSessionDisplaySettings) has exhausted
    /// its retries in this session. The rejection is deterministic for
    /// servers without a display-control channel, so later sizes skip the
    /// retry ladder and reconnect directly instead of burning ~4s first.
    fast_resize_dead: bool,
    /// A reconnect-based resize is in flight for this size and its outcome is
    /// still unverified, with the instant it was issued. Verification compares
    /// the desktop size the server reports after the reconnect.
    reconnect_verify: Option<(u32, u32, Instant)>,
    /// Set once a reconnect was issued and the server came back at its old
    /// desktop size anyway (hosts such as Windows Server 2008 R2 keep the
    /// session resolution); no further reconnect is attempted for the session.
    reconnect_forbidden: bool,
    local_input: bool,
    unattended: bool,
    /// When the current connect/reconnect attempt began.
    attempt_started: Instant,
    /// A system authentication dialog is waiting for the user. A slow logon is
    /// not evidence that the transport died.
    authentication_prompt_open: bool,
    events: VecDeque<NativeRdpConnectionEvent>,
    details: NativeRdpSessionDetails,
    last_native_status: Option<(HostStatus, NativeRdpPhase, bool, bool)>,
}

pub struct NativeRdpOperation {
    runtime: Runtime,
    presentation: Presentation,
    focus: bool,
    cancelled: Rc<Cell<bool>>,
    lease: NativeOperationLease,
}

pub struct NativeRdpCompleted {
    runtime: Runtime,
    // Drop the runtime (retiring its host) before releasing the operation lease.
    lease: NativeOperationLease,
}

impl NativeRdpControl {
    /// Records an initialization request; does not call Win32 or COM.
    pub fn create(
        parent: isize,
        rect: NativeRdpRect,
        config: &RdpSessionConfig,
    ) -> Result<Self, String> {
        Self::create_with_dialogs(parent, rect, config, false)
    }

    /// Like [`Self::create`], but suppresses every optional system dialog. Only
    /// an unattended connection test uses this.
    pub fn create_unattended(
        parent: isize,
        rect: NativeRdpRect,
        config: &RdpSessionConfig,
    ) -> Result<Self, String> {
        Self::create_with_dialogs(parent, rect, config, true)
    }

    fn create_with_dialogs(
        parent: isize,
        rect: NativeRdpRect,
        config: &RdpSessionConfig,
        unattended: bool,
    ) -> Result<Self, String> {
        let mut config = config.clone();
        config.normalize_backend_settings();
        nyaterm_remote_desktop::activex::validate_start(&config, rect)
            .map_err(|error| error.to_string())?;
        if parent == 0 {
            return Err("Invalid native RDP parent window".into());
        }
        let generation = NEXT_GENERATION.fetch_add(1, Ordering::Relaxed);
        let fit = config.display.mode == RdpDisplayMode::FitWindow;
        Ok(Self {
            generation,
            cancelled: Rc::new(Cell::new(false)),
            operating: Rc::new(Cell::new(false)),
            runtime: Some(Runtime {
                parent: parent as usize,
                generation,
                config: Some(config.clone()),
                host: None,
                lifecycle: NativeRdpLifecycle::new(generation),
                display: DisplayUpdates::new(generation),
                fit,
                dynamic_unsupported: false,
                reconnect_resize: None,
                fast_resize_dead: false,
                reconnect_verify: None,
                reconnect_forbidden: false,
                local_input: false,
                unattended,
                attempt_started: Instant::now(),
                authentication_prompt_open: false,
                events: VecDeque::new(),
                details: NativeRdpSessionDetails::default(),
                last_native_status: None,
            }),
            desired: Presentation {
                parent: parent as usize,
                rect,
                visible: false,
                local_input: false,
                restore_focus: false,
                closing: false,
                refit: false,
            },
            focus_requested: Cell::new(false),
            refit_requested: Cell::new(false),
            events: VecDeque::new(),
            details: NativeRdpSessionDetails::default(),
            details_changed: false,
        })
    }

    /// Change the top-level window that hosts the ActiveX child. Applied on the
    /// next drive; an in-flight operation picks it up when it is committed.
    pub fn set_parent(&mut self, parent: usize) {
        if parent != 0 {
            self.desired.parent = parent;
        }
    }
    pub fn set_bounds(&mut self, rect: NativeRdpRect) {
        if rect.validate().is_ok() {
            self.desired.rect = rect;
        }
    }
    pub fn set_visible(&mut self, visible: bool) {
        self.desired.visible = visible;
    }
    pub fn set_local_input(&mut self, blocked: bool, restore_focus: bool) {
        self.desired.local_input = blocked;
        self.desired.restore_focus = restore_focus;
    }
    pub fn focus(&self) {
        self.focus_requested.set(true);
    }

    /// Requests that dynamic resize be attempted again even if it previously
    /// failed and was latched off. Pure state: no Win32 or COM work, safe to
    /// call on the UI thread at any time. If an operation is currently running
    /// (no committed runtime), the retry is stored and applied by the next
    /// drive.
    pub fn retry_dynamic_resize(&mut self) {
        self.refit_requested.set(true);
    }
    pub fn session_details(&self) -> NativeRdpSessionDetails {
        self.details.clone()
    }
    pub fn take_details_changed(&mut self) -> bool {
        std::mem::take(&mut self.details_changed)
    }
    pub fn poll_connection(&mut self) -> Option<NativeRdpConnectionEvent> {
        self.events.pop_front()
    }

    pub fn take_operation(&mut self) -> Option<NativeRdpOperation> {
        let mut runtime = self.runtime.take()?;
        // Creation must use the latest requested host too, not the one from
        // when this control was first constructed.
        runtime.parent = self.desired.parent;
        let mut presentation = self.desired;
        presentation.refit = self.refit_requested.replace(false);
        Some(NativeRdpOperation {
            runtime,
            presentation,
            focus: self.focus_requested.replace(false),
            cancelled: self.cancelled.clone(),
            lease: NativeOperationLease::new(self.operating.clone()),
        })
    }

    /// Returns false for a result from an old/cancelled generation. Dropping the
    /// result retires its host on the creating thread without touching COM here.
    pub fn commit(&mut self, mut result: NativeRdpCompleted) -> bool {
        if result.runtime.generation != self.generation
            || self.cancelled.get()
            || self.runtime.is_some()
        {
            return false;
        }
        self.events.append(&mut result.runtime.events);
        self.details_changed |= self.details != result.runtime.details;
        self.details = result.runtime.details.clone();
        self.runtime = Some(result.runtime);
        drop(result.lease);
        true
    }

    pub fn request_shutdown(&mut self) {
        self.desired.closing = true;
        self.desired.visible = false;
        if self.runtime.is_none() {
            // An extracted operation can be running inside COM's message pump.
            self.cancelled.set(true);
        }
    }
    pub fn is_closed(&self) -> bool {
        !self.operating.get()
            && (self
                .runtime
                .as_ref()
                .is_some_and(|runtime| runtime.lifecycle.phase() == NativeRdpPhase::Closed)
                || (self.desired.closing && self.runtime.is_none()))
    }
}

impl Drop for NativeRdpControl {
    fn drop(&mut self) {
        self.cancelled.set(true);
    }
}

impl NativeRdpOperation {
    /// Run on the creating UI/STA thread, after releasing every GPUI borrow.
    pub fn run(mut self) -> NativeRdpCompleted {
        if self.cancelled.get() {
            self.runtime.config = None;
            self.runtime.host = None;
            self.runtime.display.reconnecting();
            self.runtime.lifecycle.closed();
        } else if let Err(error) =
            self.runtime
                .drive(self.presentation, self.focus, &self.cancelled)
        {
            self.runtime
                .events
                .push_back(NativeRdpConnectionEvent::Failed(RdpError::new(
                    RdpErrorKind::Session,
                    error.to_string(),
                )));
            self.runtime.host = None;
            self.runtime.config = None;
            self.runtime.display.reconnecting();
            self.runtime.lifecycle.closed();
        }
        NativeRdpCompleted {
            runtime: self.runtime,
            lease: self.lease,
        }
    }
}

impl Runtime {
    fn drive(
        &mut self,
        presentation: Presentation,
        focus: bool,
        cancelled: &Cell<bool>,
    ) -> Result<(), NativeRdpError> {
        let now = Instant::now();
        if presentation.closing {
            self.lifecycle.begin_close(now);
            self.config = None;
        }
        if let Some(config) = self.config.take() {
            let created = if self.unattended {
                unsafe { NativeRdpHost::create_unattended(self.parent, self.generation, &config) }
            } else {
                unsafe { NativeRdpHost::create(self.parent, self.generation, &config) }
            };
            match created {
                Ok(host) => self.host = Some(host),
                Err(error) => {
                    self.events
                        .push_back(NativeRdpConnectionEvent::Failed(RdpError::new(
                            RdpErrorKind::Unsupported,
                            error.to_string(),
                        )));
                    self.lifecycle.closed();
                    return Ok(());
                }
            }
            if cancelled.get() {
                self.host = None;
                self.lifecycle.closed();
                return Ok(());
            }
            if let Some(host) = self.host.as_mut() {
                let capabilities = host.capabilities()?;
                self.details.version = Some(capabilities.version);
                host.smart_sizing(!self.fit)?;
                // Size the control before Connect can pump a system dialog.
                // It remains hidden until the transport can show a logon surface.
                let rect = presentation.rect;
                host.viewport(
                    Viewport {
                        x: rect.x,
                        y: rect.y,
                        width: rect.width,
                        height: rect.height,
                        scale: rect.scale_percent,
                    },
                    false,
                )?;
                tracing::info!(
                    generation = self.generation,
                    "Windows RDP Connect requested"
                );
                host.start()?;
                tracing::info!(generation = self.generation, "Windows RDP Connect returned");
            }
        }
        if cancelled.get() {
            self.host = None;
            self.lifecycle.closed();
            return Ok(());
        }
        let Some(host) = self.host.as_mut() else {
            if presentation.closing {
                self.lifecycle.closed();
            }
            return Ok(());
        };
        if !presentation.closing && self.parent != presentation.parent {
            host.reparent(presentation.parent)?;
            self.parent = presentation.parent;
        }
        let mut focus_surface = false;
        for _ in 0..256 {
            let Some(event) = host.poll()? else {
                break;
            };
            // Only typed event names and numeric codes; never connection data.
            tracing::info!(generation = self.generation, event = ?event.kind, "Windows RDP control event");
            if !self.lifecycle.apply(event) {
                continue;
            }
            match event.kind {
                NativeRdpEventKind::Connected
                | NativeRdpEventKind::LoginComplete
                | NativeRdpEventKind::Reconnected => {
                    self.attempt_started = now;
                    self.authentication_prompt_open = false;
                }
                NativeRdpEventKind::Connecting | NativeRdpEventKind::Reconnecting => {
                    // Each new attempt gets its own budget.
                    self.attempt_started = now;
                }
                NativeRdpEventKind::AuthenticationWarningDisplayed => {
                    self.authentication_prompt_open = true;
                }
                NativeRdpEventKind::AuthenticationWarningDismissed => {
                    self.authentication_prompt_open = false;
                    // The user just answered; the transport budget restarts.
                    self.attempt_started = now;
                }
                _ => {}
            }
            focus_surface |=
                apply_connection_event(event.kind, now, &mut self.display, &mut self.events);
        }
        // A dead transport often produces no event at all -- for example when
        // the machine slept and the server dropped the socket silently.
        if native_connection_watchdog_expired(
            self.lifecycle.phase(),
            self.authentication_prompt_open,
            now.saturating_duration_since(self.attempt_started),
        ) {
            tracing::warn!(
                generation = self.generation,
                phase = ?self.lifecycle.phase(),
                "Windows RDP connection watchdog expired"
            );
            self.events
                .push_back(NativeRdpConnectionEvent::Failed(RdpError::new(
                    RdpErrorKind::Timeout,
                    "The remote desktop connection timed out.",
                )));
            self.host = None;
            self.config = None;
            self.display.reconnecting();
            self.lifecycle.closed();
            return Ok(());
        }
        if presentation.closing {
            self.display.reconnecting();
            let wait = host.request_close()?;
            if !wait || self.lifecycle.may_destroy(now) {
                let host = self.host.take().expect("live close host");
                if let Err((host, _error)) = host.try_destroy() {
                    drop(host);
                }
                self.lifecycle.closed();
            }
            return Ok(());
        }
        publish_surface_usability(&mut self.display, self.unattended, &mut self.events, now);
        let rect = presentation.rect;
        prepare_display(
            &mut self.display,
            rect,
            self.fit,
            presentation.refit,
            &mut self.dynamic_unsupported,
            &mut self.fast_resize_dead,
            now,
        );
        if self.fit && !self.dynamic_unsupported {
            // Read after applying events: a reconnect/login in this drive must
            // restart the grace period. A manual request survives every retry.
            let reconnect_allowed = !self.reconnect_forbidden
                && self.reconnect_verify.is_none()
                && (self.display.manual_retry_pending() || logon_settled(&self.display, now));
            if self.fast_resize_dead && self.display.is_ready() {
                // The fast path never succeeded in this session and the
                // rejection is deterministic, so skip the retry ladder and
                // reconnect straight away for any size not yet applied. The
                // debounce still applies, so a window drag settles first.
                if self.display.is_due(now)
                    && let Some((width, height)) = self.display.unapplied_size()
                {
                    if self.reconnect_resize == Some((width, height)) {
                        // Already handed to the fallback; the verification
                        // below decides whether it worked.
                        self.display.mark_applied();
                    } else if reconnect_allowed {
                        match host.reconnect(width, height) {
                            Ok(()) => {
                                tracing::info!(
                                    width,
                                    height,
                                    "Windows RDP reconnecting to apply the requested desktop size"
                                );
                                self.reconnect_resize = Some((width, height));
                                self.reconnect_verify = Some((width, height, now));
                                self.display.mark_applied();
                                return Ok(());
                            }
                            Err(reconnect_error) => {
                                tracing::warn!(
                                    hresult = format!("0x{:08X}", reconnect_error.hresult as u32),
                                    operation = reconnect_error.operation,
                                    "Windows RDP reconnect resize failed"
                                );
                                self.display.mark_applied();
                            }
                        }
                    } else {
                        // Nothing left to try for this size: keep the desktop
                        // scaled to the window instead of looping.
                        tracing::info!(
                            width,
                            height,
                            forbidden = self.reconnect_forbidden,
                            "Windows RDP resize fallback suppressed; the desktop stays scaled"
                        );
                        self.display.mark_applied();
                        host.smart_sizing(true)?;
                    }
                }
            } else if let Some(request) = self.display.take_due(now) {
                let result = host.resize(request.width, request.height, request.scale);
                if let Err(error) = result.as_ref() {
                    tracing::warn!(
                        width = request.width,
                        height = request.height,
                        scale = request.scale,
                        hresult = format!("0x{:08X}", error.hresult as u32),
                        operation = error.operation,
                        "Windows RDP dynamic resize call failed"
                    );
                }
                if self.display.complete(request, result.is_ok(), now) {
                    let error = match result.as_ref() {
                        Err(error) => error,
                        Ok(()) => unreachable!("exhaustion is only reported for failed calls"),
                    };
                    // The rejection is deterministic for this session: later
                    // sizes skip the retry ladder and go straight to the
                    // fallback.
                    self.fast_resize_dead = true;
                    self.details.dynamic_resize_available = Some(false);
                    // Servers without a display-control channel still accept a
                    // session reconnect at the requested size, but not all of
                    // them do. One reconnect per size; the verification pass
                    // latches the ones that ignore it.
                    let mut reconnect_issued = false;
                    if reconnect_allowed
                        && self.reconnect_resize != Some((request.width, request.height))
                    {
                        match host.reconnect(request.width, request.height) {
                            Ok(()) => {
                                tracing::info!(
                                    width = request.width,
                                    height = request.height,
                                    "Windows RDP reconnecting to apply the requested desktop size"
                                );
                                self.reconnect_resize = Some((request.width, request.height));
                                self.reconnect_verify = Some((request.width, request.height, now));
                                reconnect_issued = true;
                            }
                            Err(reconnect_error) => {
                                tracing::warn!(
                                    hresult = format!("0x{:08X}", reconnect_error.hresult as u32),
                                    operation = reconnect_error.operation,
                                    "Windows RDP reconnect resize failed"
                                );
                                self.dynamic_unsupported = true;
                            }
                        }
                    } else if self.reconnect_forbidden {
                        self.dynamic_unsupported = true;
                    }
                    if reconnect_issued {
                        self.display.mark_applied();
                        return Ok(());
                    }
                    // No fallback: keep the session usable by scaling the
                    // remote desktop into the panel, as before the
                    // display-control path existed. A grace-period deferral
                    // leaves dynamic resize armed for the next real size.
                    self.display.mark_applied();
                    host.smart_sizing(true)?;
                    self.details.status_text = Some(
                        "This host did not accept the requested resolution, so the desktop is scaled to the window instead of being resized.".into(),
                    );
                    tracing::warn!(
                        width = request.width,
                        height = request.height,
                        hresult = format!("0x{:08X}", error.hresult as u32),
                        deferred = !reconnect_allowed,
                        "Windows RDP cannot resize this session; scaling the desktop to the window"
                    );
                } else if result.is_ok() {
                    host.smart_sizing(false)?;
                    self.details.dynamic_resize_available = Some(true);
                    self.details.status_text = None;
                }
            }
        }
        let status = host.status()?;
        let visible = presentation.visible
            && self.lifecycle.can_present(status.drawing_ready != 0)
            && !cancelled.get();
        let native_status = (
            status,
            self.lifecycle.phase(),
            presentation.visible,
            visible,
        );
        if self.last_native_status != Some(native_status) {
            tracing::info!(
                generation = self.generation,
                connected = status.connected,
                drawing_ready = status.drawing_ready,
                desktop_width = status.width,
                desktop_height = status.height,
                surface_width = status.surface_width,
                surface_height = status.surface_height,
                surface_visible = status.surface_visible,
                requested_visible = presentation.visible,
                allowed_visible = visible,
                phase = ?self.lifecycle.phase(),
                "Windows RDP control status"
            );
            self.last_native_status = Some(native_status);
        }
        self.details.desktop_width = Some(status.width);
        self.details.desktop_height = Some(status.height);
        self.details.color_depth = Some(status.color_depth);
        self.details.cipher_strength = Some(status.cipher_strength);
        // A reconnect only counts as a resize once the server reports the
        // requested desktop back. Hosts that keep their session resolution
        // (pre-8.1 servers such as Windows Server 2008 R2) return at the old
        // size and must never be reconnected again for a size request.
        if let Some((width, height, issued_at)) = self.reconnect_verify
            && self.display.is_ready()
            && self
                .display
                .logon_completed_at()
                .is_some_and(|since| since > issued_at)
        {
            self.reconnect_verify = None;
            if size_matches(status.width, width) && size_matches(status.height, height) {
                tracing::info!(
                    width,
                    height,
                    "Windows RDP reconnect applied the requested desktop size"
                );
            } else {
                tracing::warn!(
                    requested_width = width,
                    requested_height = height,
                    desktop_width = status.width,
                    desktop_height = status.height,
                    "Windows RDP reconnect kept the previous desktop size; disabling the resize fallback for this session"
                );
                self.reconnect_forbidden = true;
                self.dynamic_unsupported = true;
                self.display.mark_applied();
                host.smart_sizing(true)?;
                self.details.status_text = Some(
                    "This host keeps the same desktop resolution after reconnecting, so the desktop is scaled to the window instead of being resized.".into(),
                );
            }
        }
        host.viewport(
            Viewport {
                x: rect.x,
                y: rect.y,
                width: rect.width,
                height: rect.height,
                scale: rect.scale_percent,
            },
            visible,
        )?;
        if presentation.local_input && !self.local_input {
            host.focus(false)?;
        }
        if visible
            && !presentation.local_input
            && (focus || focus_surface || (self.local_input && presentation.restore_focus))
        {
            host.focus(true)?;
        }
        self.local_input = presentation.local_input;
        Ok(())
    }
}

fn publish_surface_usability(
    display: &mut DisplayUpdates,
    unattended: bool,
    events: &mut VecDeque<NativeRdpConnectionEvent>,
    now: Instant,
) {
    if !unattended && display.promote_surface(now) {
        events.push_back(NativeRdpConnectionEvent::SurfaceUsable);
    }
}

fn prepare_display(
    display: &mut DisplayUpdates,
    rect: NativeRdpRect,
    fit: bool,
    refit: bool,
    dynamic_unsupported: &mut bool,
    fast_resize_dead: &mut bool,
    now: Instant,
) {
    if !fit {
        return;
    }
    if refit {
        *dynamic_unsupported = false;
        *fast_resize_dead = false;
    }
    if !*dynamic_unsupported {
        display.observe(
            rect.width as u32,
            rect.height as u32,
            rect.scale_percent,
            now,
        );
        if refit {
            display.retry(now);
        }
    }
}

fn logon_settled(display: &DisplayUpdates, now: Instant) -> bool {
    display
        .logon_completed_at()
        .is_some_and(|since| now.saturating_duration_since(since) >= LOGON_SETTLE)
}

/// Whether a desktop size reported by the server matches the one a resize
/// requested, allowing for odd/even rounding on the wire.
fn size_matches(actual: u32, requested: u32) -> bool {
    actual.abs_diff(requested) <= SIZE_TOLERANCE
}

// OnConnected only makes the remote logon surface available. Session observers,
// including probes, must wait for OnLoginComplete before treating it as a login.
fn apply_connection_event(
    kind: NativeRdpEventKind,
    now: Instant,
    display: &mut DisplayUpdates,
    events: &mut VecDeque<NativeRdpConnectionEvent>,
) -> bool {
    let mut focus_surface = false;
    match kind {
        NativeRdpEventKind::Connected => {
            focus_surface = true;
            // The surface is usable now, but OnConnected can expose a logon
            // screen before authentication and servers such as xrdp never
            // raise OnLoginComplete. SurfaceReady lets the UI dismiss the
            // connecting overlay while only OnLoginComplete below reports a
            // successful session to observers such as probes.
            display.surface_ready(now);
            events.push_back(NativeRdpConnectionEvent::SurfaceReady);
        }
        NativeRdpEventKind::LoginComplete | NativeRdpEventKind::Reconnected => {
            display.login_complete(now);
            focus_surface = true;
            events.push_back(NativeRdpConnectionEvent::Connected);
        }
        NativeRdpEventKind::Reconnecting => {
            display.reconnecting();
            events.push_back(NativeRdpConnectionEvent::Reconnecting);
        }
        NativeRdpEventKind::Disconnected { basic, extended } => {
            display.reconnecting();
            events.push_back(NativeRdpConnectionEvent::Disconnected(
                NativeRdpDisconnectInfo {
                    basic_reason: Some(basic),
                    extended_reason: Some(extended),
                    description: None,
                },
            ));
        }
        NativeRdpEventKind::Fatal { code } => {
            display.reconnecting();
            events.push_back(NativeRdpConnectionEvent::Failed(RdpError::new(
                RdpErrorKind::Session,
                format!("Windows RDP control failed (0x{:08X})", code as u32),
            )));
        }
        NativeRdpEventKind::FullscreenToggle => {
            events.push_back(NativeRdpConnectionEvent::ToggleFullscreen);
        }
        _ => {}
    }
    focus_surface
}

#[cfg(test)]
mod tests {
    use super::{NATIVE_CONNECT_TIMEOUT, native_connection_watchdog_expired};
    use crate::NativeRdpControl;
    use crate::lifecycle::NativeRdpPhase;
    use nyaterm_remote_desktop::{RdpSessionConfig, activex::NativeRdpRect};
    use std::time::Duration;

    #[test]
    fn watchdog_only_ends_an_unproductive_transport_attempt() {
        assert!(native_connection_watchdog_expired(
            NativeRdpPhase::Connecting,
            false,
            NATIVE_CONNECT_TIMEOUT
        ));
        assert!(native_connection_watchdog_expired(
            NativeRdpPhase::Reconnecting,
            false,
            NATIVE_CONNECT_TIMEOUT + Duration::from_secs(1)
        ));
        assert!(!native_connection_watchdog_expired(
            NativeRdpPhase::Connecting,
            true,
            NATIVE_CONNECT_TIMEOUT * 10
        ));
        assert!(!native_connection_watchdog_expired(
            NativeRdpPhase::Connected,
            false,
            NATIVE_CONNECT_TIMEOUT * 10
        ));
        assert!(!native_connection_watchdog_expired(
            NativeRdpPhase::Connecting,
            false,
            NATIVE_CONNECT_TIMEOUT - Duration::from_secs(1)
        ));
    }

    fn control() -> NativeRdpControl {
        let config: RdpSessionConfig = serde_json::from_value(serde_json::json!({
            "backend":"windows", "windows_authentication":"system", "name":"fixture", "host":"example.invalid",
            "port":3389,"username":"","domain":"","password":null,"use_nla":true,"certificate_policy":"strict",
            "display":{"mode":"fit_window","width":800,"height":600,"color_depth":32},
            "clipboard":{"mode":"disabled"},"reconnect":{"enabled":false,"max_attempts":0}
        })).unwrap();
        NativeRdpControl::create(
            1,
            NativeRdpRect {
                width: 800,
                height: 600,
                scale_percent: 100,
                ..Default::default()
            },
            &config,
        )
        .unwrap()
    }

    #[test]
    fn transport_connection_does_not_report_login_success() {
        use crate::NativeRdpEventKind;
        use nyaterm_remote_desktop::activex::NativeRdpConnectionEvent;
        use std::time::Instant;
        let mut control = control();
        let runtime = control.runtime.as_mut().unwrap();
        let now = Instant::now();
        super::apply_connection_event(
            NativeRdpEventKind::Connected,
            now,
            &mut runtime.display,
            &mut runtime.events,
        );
        assert_eq!(
            runtime.events.pop_front(),
            Some(NativeRdpConnectionEvent::SurfaceReady),
            "the transport connection must surface the desktop without reporting a login"
        );
        assert!(runtime.events.is_empty());
        super::apply_connection_event(
            NativeRdpEventKind::Disconnected {
                basic: 1,
                extended: 0,
            },
            now,
            &mut runtime.display,
            &mut runtime.events,
        );
        assert!(matches!(
            runtime.events.pop_front(),
            Some(NativeRdpConnectionEvent::Disconnected(_))
        ));
        assert!(runtime.events.is_empty());
        super::apply_connection_event(
            NativeRdpEventKind::LoginComplete,
            now,
            &mut runtime.display,
            &mut runtime.events,
        );
        assert_eq!(
            runtime.events.pop_front(),
            Some(NativeRdpConnectionEvent::Connected)
        );
    }

    #[test]
    fn a_pending_host_change_reaches_initial_creation() {
        let mut control = control();
        control.set_parent(7);
        let operation = control.take_operation().unwrap();
        assert_eq!(operation.runtime.parent, 7);
        // Do not run it: an invalid HWND is only used to check propagation.
        drop(operation);
    }

    #[test]
    fn cancelled_initialization_does_not_create_a_control_or_connect() {
        let mut control = control();
        let operation = control.take_operation().unwrap();
        drop(control);
        let completed = operation.run();
        assert!(completed.runtime.host.is_none());
        assert!(completed.runtime.config.is_none());
    }

    #[test]
    fn close_before_initialization_is_idempotent_and_performs_no_native_work() {
        let mut control = control();
        control.request_shutdown();
        control.request_shutdown();
        let completed = control.take_operation().unwrap().run();
        assert!(completed.runtime.host.is_none());
        assert!(control.commit(completed));
        assert!(control.is_closed());
    }

    #[test]
    fn shutdown_during_an_extracted_operation_waits_and_cancels_initialization() {
        let mut control = control();
        let baseline = crate::retired_count();
        let operation = control.take_operation().unwrap();
        assert_eq!(crate::retired_count(), baseline + 1);
        control.request_shutdown();
        assert!(!control.is_closed());
        let result = operation.run();
        assert!(result.runtime.host.is_none());
        assert!(!control.is_closed());
        assert!(!control.commit(result));
        assert!(control.is_closed());
        assert_eq!(crate::retired_count(), baseline);
    }

    #[test]
    fn staged_manual_refit_rearms_fast_resize_without_clearing_reconnect_protection() {
        use std::time::Instant;
        for in_flight in [false, true] {
            let mut control = control();
            let mut operation = if in_flight {
                Some(control.take_operation().unwrap())
            } else {
                None
            };
            control.retry_dynamic_resize();
            if let Some(operation) = operation.take() {
                control.commit(super::NativeRdpCompleted {
                    runtime: operation.runtime,
                    lease: operation.lease,
                });
            }
            let mut operation = control.take_operation().unwrap();
            let runtime = &mut operation.runtime;
            let now = Instant::now();
            runtime.display.login_complete(now);
            runtime.dynamic_unsupported = true;
            runtime.fast_resize_dead = true;
            runtime.reconnect_forbidden = true;
            super::prepare_display(
                &mut runtime.display,
                operation.presentation.rect,
                true,
                operation.presentation.refit,
                &mut runtime.dynamic_unsupported,
                &mut runtime.fast_resize_dead,
                now,
            );
            assert!(!runtime.dynamic_unsupported);
            assert!(!runtime.fast_resize_dead);
            assert!(runtime.reconnect_forbidden);
            assert!(runtime.display.manual_retry_pending());
            assert!(runtime.display.take_due(now).is_some());
        }
    }

    #[test]
    fn surface_fallback_and_terminal_events_keep_display_and_ui_events_in_step() {
        use crate::NativeRdpEventKind;
        use nyaterm_remote_desktop::activex::NativeRdpConnectionEvent;
        use std::time::{Duration, Instant};
        let mut control = control();
        let runtime = control.runtime.as_mut().unwrap();
        let now = Instant::now();
        runtime.display.observe(1200, 800, 100, now);
        super::apply_connection_event(
            NativeRdpEventKind::Connected,
            now,
            &mut runtime.display,
            &mut runtime.events,
        );
        assert_eq!(
            runtime.events.pop_front(),
            Some(NativeRdpConnectionEvent::SurfaceReady)
        );
        super::publish_surface_usability(
            &mut runtime.display,
            true,
            &mut runtime.events,
            now + Duration::from_secs(15),
        );
        assert!(runtime.events.is_empty());
        assert!(!runtime.display.is_ready());
        super::publish_surface_usability(
            &mut runtime.display,
            false,
            &mut runtime.events,
            now + Duration::from_secs(15),
        );
        assert_eq!(
            runtime.events.pop_front(),
            Some(NativeRdpConnectionEvent::SurfaceUsable)
        );
        super::publish_surface_usability(
            &mut runtime.display,
            false,
            &mut runtime.events,
            now + Duration::from_secs(60),
        );
        assert!(runtime.events.is_empty());
        assert!(
            runtime
                .display
                .take_due(now + Duration::from_secs(15))
                .is_some()
        );
        assert!(!super::logon_settled(
            &runtime.display,
            now + Duration::from_secs(60)
        ));
        super::apply_connection_event(
            NativeRdpEventKind::Reconnecting,
            now,
            &mut runtime.display,
            &mut runtime.events,
        );
        super::apply_connection_event(
            NativeRdpEventKind::Connected,
            now,
            &mut runtime.display,
            &mut runtime.events,
        );
        super::apply_connection_event(
            NativeRdpEventKind::Fatal { code: 1 },
            now,
            &mut runtime.display,
            &mut runtime.events,
        );
        assert!(
            !runtime
                .display
                .promote_surface(now + Duration::from_secs(60))
        );
        assert!(!runtime.display.is_ready());
    }

    #[test]
    fn manual_refit_is_staged_even_with_a_committed_runtime() {
        let mut control = control();
        control.runtime.as_mut().unwrap().dynamic_unsupported = true;
        control.retry_dynamic_resize();
        assert!(control.refit_requested.get());
        let operation = control.take_operation().unwrap();
        assert!(operation.presentation.refit);
        assert!(!control.refit_requested.get());
    }

    #[test]
    fn a_retry_requested_while_an_operation_is_in_flight_is_stored_for_the_next_drive() {
        let mut control = control();
        let operation = control.take_operation().unwrap();
        // The runtime is extracted; the request must be stored, not dropped.
        control.retry_dynamic_resize();
        assert!(control.refit_requested.get());
        drop(operation);
    }

    #[test]
    fn a_reconnect_is_not_allowed_right_after_logon() {
        use std::time::{Duration, Instant};
        let mut control = control();
        let now = Instant::now();
        let runtime = control.runtime.as_mut().unwrap();
        assert!(!super::logon_settled(&runtime.display, now), "no logon yet");
        runtime.display.login_complete(now);
        // A size request that fails while the logon is still settling must not
        // be turned into a reconnect.
        assert!(!super::logon_settled(
            &runtime.display,
            now + Duration::from_secs(1)
        ));
        assert!(!super::logon_settled(
            &runtime.display,
            now + super::LOGON_SETTLE - Duration::from_millis(1)
        ));
        assert!(super::logon_settled(
            &runtime.display,
            now + super::LOGON_SETTLE
        ));
        // A reconnect starts a new logon, so its own grace period restarts.
        runtime.display.reconnecting();
        assert!(!super::logon_settled(
            &runtime.display,
            now + Duration::from_secs(60)
        ));
        runtime
            .display
            .login_complete(now + Duration::from_secs(30));
        assert!(!super::logon_settled(
            &runtime.display,
            now + Duration::from_secs(31)
        ));
    }

    #[test]
    fn only_a_desktop_size_within_rounding_counts_as_applied() {
        assert!(super::size_matches(2022, 2022));
        assert!(super::size_matches(2023, 2022));
        assert!(!super::size_matches(1024, 2022));
        // The old session size of a host that ignores the reconnect request.
        assert!(!super::size_matches(1178, 1444));
    }

    #[test]
    fn old_generation_cannot_commit_into_a_replacement() {
        let mut old = control();
        let operation = old.take_operation().unwrap();
        drop(old);
        let completed = operation.run();
        let mut replacement = control();
        let pending = replacement.take_operation().unwrap();
        assert!(!replacement.commit(completed));
        drop(replacement);
        drop(pending.run());
    }
}
