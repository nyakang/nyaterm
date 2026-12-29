//! Browser connection runtime: one helper process and one webview per tab.
//!
//! Policy for a browser connection — URL normalization and how a requested open
//! mode resolves — lives in `nyaterm_core::browser`; the host lives in
//! `nyaterm-browser` / `nyaterm-browser-helper`. This module owns what only the
//! application can know: whether a tab can exist right now, what each tab is
//! showing, and when the helper must be told about layout.
//!
//! The state machine is deliberately plain — a map of tabs with no GPUI types —
//! so the interesting rules (an event updates exactly one tab, a hidden tab goes
//! quiet, a dead helper is reported once) can be tested without a window.

mod credentials;
mod drive;
mod fill;
mod open;
mod relay;
mod view;

pub(in crate::features) use credentials::BrowserCredentials;
pub(in crate::features) use drive::focus_browser_chrome;
pub(in crate::features) use fill::{FillGate, FillOutcome, FillState};

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use futures::channel::mpsc::UnboundedReceiver;
use gpui::Entity;
use nyaterm_core::runtime::wake::{ANY_INTEREST, EventWake};
use nyaterm_ui::NyaInputState;

use nyaterm_browser::{
    BrowserCommand, BrowserEvent, BrowserHelper, DEFAULT_HEARTBEAT, PhysicalRect, SurfaceState,
    SurfaceSync,
};
use nyaterm_core::browser::BrowserOpenMode;

use crate::models::WorkspaceTabId;

/// Icon used by the tab strip and by drag previews. Browser connections have no
/// dedicated glyph yet; these management pages are servers, which is exactly
/// what the server glyph already means in the connection list.
pub(crate) const BROWSER_TAB_ICON: &str = "icons/conn/browser.svg";

/// Whether the browser tab surface exists in this build.
///
/// Kept as a constant so the answer to "can we embed?" has exactly one place to
/// change, and one test that fails if it changes without the surface.
const EMBEDDED_TAB_SURFACE: bool = true;

/// How many embedded pages stay live when the setting says nothing.
///
/// A live page is a WebView2 renderer process: 120–200 MB and its own message
/// loop, an order of magnitude more than a terminal. Eight covers a few
/// management pages side by side, and beyond the budget the least recently used
/// page is stopped rather than opened, so a user who keeps opening tabs pays in
/// seconds of reload time instead of gigabytes.
///
/// This is only the fallback: the budget the user picks lives in
/// `AppSettingsSummary::browser_max_live_tabs`, and admission is enforced by
/// `nyaterm_browser::BrowserHelper`. The number here keeps the usage panel
/// honest when settings cannot be read.
pub(crate) const DEFAULT_BROWSER_LIVE_TABS: usize = 8;

/// Resident estimate for one live page, in megabytes.
///
/// Used only to label the usage panel: it is a budget number, not a measurement,
/// and the panel says so. Measuring per-page memory needs the helper to report
/// its process tree, which is a separate piece of work.
pub(crate) const TAB_FOOTPRINT_MB: u32 = 160;

/// Zoom bounds. The helper clamps too; keeping the numbers here means the
/// toolbar disables a button before it asks for a value the page will refuse.
pub(crate) const MIN_ZOOM_MILLI: u32 = 250;
pub(crate) const MAX_ZOOM_MILLI: u32 = 5000;

/// Whether opening an `embedded` connection here would really embed a page.
///
/// Cached: the editor asks on every paint, and the answer cannot change while
/// the process runs. Asking the registry each frame would be a syscall per
/// repaint for a value that is a property of the machine, not of the frame.
pub(crate) fn embedded_host_ready() -> bool {
    // macOS hosts WKWebView in process (the runtime ships with the OS);
    // Windows and Linux go through the helper executable, and the native
    // component registry resolves that at open time — a missing artifact
    // surfaces as a tab error there, not as a silently external open.
    EMBEDDED_TAB_SURFACE && cfg!(any(windows, target_os = "macos", target_os = "linux"))
}

/// Older v2 helpers omit capabilities. Only the original Windows and macOS
/// hosts supported session-scoped exceptions before capability negotiation.
fn supports_certificate_exception(capabilities: &[String]) -> bool {
    if capabilities.is_empty() {
        return cfg!(any(windows, target_os = "macos"));
    }
    capabilities
        .iter()
        .any(|name| name == nyaterm_browser::protocol::capability::CERTIFICATE_EXCEPTION)
}

/// One embedded browser tab.
pub(crate) struct BrowserTab {
    pub instance: uuid::Uuid,
    pub generation: u64,
    pub credential_generation: u64,
    pub navigation: u64,
    pub certificate: Option<(String, String)>,
    pub origin_url: String,
    pub profile: nyaterm_browser::profile::Profile,
    pub native: Option<nyaterm_core::plugins::native::NativeLaunch>,
    pub native_pending: bool,
    pub external_fallback_allowed: bool,
    /// Connection name. It names the tab; the page title is only a suffix,
    /// because a document title is whatever the page felt like saying.
    pub name: String,
    /// Address the connection opens; reload and "reset" return here.
    pub start_url: String,
    /// Address currently displayed.
    pub url: String,
    /// Document title reported by the page, if any. Never replaces the
    /// connection name: it is shown after it, or not at all.
    pub title: Option<String>,
    pub helper: Option<BrowserHelper>,
    pub sync: SurfaceSync,
    /// Last rectangle reported by the layout, in physical pixels.
    pub rect: PhysicalRect,
    /// Whether the tab is on screen right now.
    ///
    /// A split shows one tab per pane, so this is not the same as being the
    /// focused tab: a page in the pane the user is not typing into is still
    /// visible and still has to paint.
    pub visible: bool,
    /// Whether the page currently owns the platform keyboard.
    ///
    /// Distinct from `visible` for the same reason: two panes are on screen at
    /// once, and only one of them receives keystrokes.
    pub keyboard: bool,
    /// Explicit activation waits until the page has a visible native surface.
    pub focus_pending: bool,
    pub loading: bool,
    /// How much of the current load has finished, `0.0`..=`1.0`.
    ///
    /// WebView2 reports milestones rather than a percentage, so this is built
    /// from three of them: the navigation starting, the document being
    /// committed, and the load finishing. It is a progress *indicator*, not a
    /// measurement, and it is only ever shown while `loading` is set.
    pub progress: f32,
    pub can_back: bool,
    pub can_forward: bool,
    /// Why the page is not showing, if it is not. Cleared on a successful load.
    pub error: Option<String>,
    /// Whether `Initialize` has been sent to the helper that is running now.
    pub initialized: bool,
    /// Page zoom in thousandths (`1000` = 100%).
    pub zoom_milli: u32,
    /// Address bar text box, owned by the tab so focus and caret survive a
    /// repaint. `None` only before the tab was given a window context.
    pub address: Option<Entity<NyaInputState>>,
    /// What the address box currently shows. Compared against `url` so an
    /// incoming address update can fill the box without fighting the caret.
    pub address_shown: String,
    /// Find bar text box, created the first time the bar is shown.
    pub find_input: Option<Entity<NyaInputState>>,
    /// Whether the find bar is open.
    pub find_visible: bool,
    /// Last query searched in this page, so reopening the bar keeps it.
    pub find_query: String,
    /// Outcome of the last search step; `None` until a search has run.
    pub find_found: Option<bool>,
    /// Proxy endpoint passed to the helper at spawn time. With a configured
    /// proxy or jump host this is the loopback relay's `http://127.0.0.1:port`,
    /// never the upstream endpoint: credentials must not reach the engine.
    pub proxy: Option<String>,
    /// The relay owned by this tab. Dropping it cancels its listener and every
    /// live tunnel, so the route cannot outlive the page that asked for it.
    pub relay: Option<Arc<nyaterm_transport::browser_relay::BrowserRelay>>,
    /// Identity of the proxy configuration this tab was resolved against.
    /// `None` means the page needs no relay. A change means the tab has to be
    /// restarted, because the helper's proxy is an environment-level setting.
    pub proxy_fingerprint: Option<u64>,
    /// Whether the relay is still being resolved off the UI thread. The frame
    /// driver must not start a helper until the endpoint is known.
    pub relay_pending: bool,
    /// Guards the asynchronous relay callback against a tab that was closed,
    /// retried or reconfigured while the blocking job was running.
    pub relay_generation: u64,
    /// Whether resolving the relay for `proxy_fingerprint` failed. A failed tab
    /// stays settled so unrelated store replies do not retry the same broken
    /// route (and clear its error) until the fingerprint changes or the user
    /// explicitly retries.
    pub relay_failed: bool,
    /// Legacy certificate exception, scoped to the saved initial origin.
    /// Temporary acceptance instead binds a presented origin/fingerprint pair.
    pub allow_invalid_certificates: bool,
    /// Whether the running helper can accept a one-time certificate exception.
    /// Linux defaults to `false` until the helper advertises support.
    pub certificate_exception_supported: bool,
    /// Whether the running helper can take the keyboard focus back out of the
    /// page. A helper that does not advertise this keeps the Win32 focus in its
    /// webview after the tab is hidden, so the command must not be sent to it.
    pub focus_release_supported: bool,
    /// Whether the running helper accepts `SetAccelerators`. An older helper
    /// treats an unknown command as fatal, so the policy is only sent when the
    /// capability is advertised in `Ready`.
    pub accelerator_policy_supported: bool,
    /// Whether the running helper can write credentials into the page's own
    /// login form (`FillLogin`). Advertised by `Ready`; an older host has no way
    /// to run the script and would exit on the command, so the control stays
    /// disabled instead.
    pub login_fill_supported: bool,
    /// The last form fill this tab ran, and whether one is running now.
    pub fill: FillState,
    /// Identity of the fill a result must name before it may change state.
    pub fill_token: u64,
    /// The keymap revision last sent to the running helper. Keymap rebuilds
    /// bump the revision so a rebound shortcut reaches an already-open tab.
    pub accelerators_revision: u64,
    /// Identity and secret the page is signed in with, resolved from the
    /// connection. `None` means "the page has no credentials to answer with".
    pub credentials: Option<BrowserCredentials>,
    /// Whether the helper running now was given the credentials above. A new
    /// helper — restarted after eviction, a crash or a retry — starts `false`.
    pub credentials_sent: bool,
    /// Whether the pending credential read must finish before startup.
    ///
    /// A linked account's secret has to be decrypted off the main thread, so
    /// there is a window in which the answer is simply unknown. Starting the
    /// page inside it costs a failed navigation: the server answers `401`, the
    /// tab paints an error, and the credentials arrive a moment later and make
    /// it reload. Waiting the window out is cheaper than that round trip.
    pub credentials_pending: bool,
    /// When `credentials_pending` was set.
    ///
    /// A store read is not guaranteed to answer — a wedged worker thread would
    /// otherwise leave the tab unopenable with no error to show, which is worse
    /// than opening it without credentials.
    pub credentials_pending_since: Option<Instant>,
    /// Shortcut events are applied outside the event-drain borrow.
    pub pending_accelerators: Vec<(u32, u32)>,
    /// The scheme the server last asked for (`negotiate`, `ntlm`, ...).
    ///
    /// Kept so the failure can name the actual problem: a domain logon rejects
    /// a stored password no matter how correct it is, and telling the user to
    /// check it would send them in circles.
    pub auth_scheme: Option<String>,
    /// Whether the helper was stopped to stay inside the live-page budget. The
    /// page starts again the next time the tab is shown.
    pub evicted: bool,
    /// Last moment this tab was the visible one. Budget eviction takes the
    /// oldest of these, which is the tab the user is least likely to return to.
    pub last_active: Instant,
}

impl BrowserTab {
    fn new(name: String, start_url: String) -> Self {
        // A connection can be saved without a name. The address still identifies
        // the page, so the tab takes its host rather than showing a blank label.
        let name = if name.trim().is_empty() {
            nyaterm_core::browser::browser_url_host(&start_url)
                .unwrap_or("Browser")
                .to_string()
        } else {
            name
        };
        Self {
            instance: uuid::Uuid::new_v4(),
            generation: 0,
            credential_generation: 0,
            navigation: 0,
            certificate: None,
            origin_url: start_url.clone(),
            profile: nyaterm_browser::profile::Profile::new(),
            native: None,
            native_pending: false,
            external_fallback_allowed: false,
            name,
            url: start_url.clone(),
            start_url,
            title: None,
            helper: None,
            sync: SurfaceSync::new(DEFAULT_HEARTBEAT),
            rect: PhysicalRect::default(),
            visible: false,
            keyboard: false,
            focus_pending: false,
            loading: false,
            progress: 0.0,
            can_back: false,
            can_forward: false,
            error: None,
            initialized: false,
            zoom_milli: 1000,
            address: None,
            address_shown: String::new(),
            find_input: None,
            find_visible: false,
            find_query: String::new(),
            find_found: None,
            proxy: None,
            relay: None,
            proxy_fingerprint: None,
            relay_pending: false,
            relay_generation: 0,
            relay_failed: false,
            allow_invalid_certificates: false,
            certificate_exception_supported: false,
            focus_release_supported: false,
            accelerator_policy_supported: false,
            login_fill_supported: false,
            fill: FillState::Idle,
            fill_token: 0,
            accelerators_revision: u64::MAX,
            credentials: None,
            credentials_sent: false,
            credentials_pending: false,
            credentials_pending_since: None,
            pending_accelerators: Vec::new(),
            auth_scheme: None,
            evicted: false,
            last_active: Instant::now(),
        }
    }

    /// Starts waiting for a sign-in answer that only the vault can give.
    pub fn await_credentials(&mut self) {
        self.credentials_pending = true;
        self.credentials_pending_since = Some(Instant::now());
    }

    /// Whether the page is still held back by an unanswered sign-in question.
    ///
    /// The driver reports a timeout explicitly rather than starting unauthenticated.
    pub fn waits_for_credentials(&self) -> bool {
        self.credentials_pending && self.credentials_pending_since.is_some()
    }

    /// Whether a helper may start with the proxy endpoint currently in `proxy`.
    ///
    /// A tab that needs a relay must have one attached; one that needs no relay
    /// can start immediately. Starting a helper while the relay is still being
    /// resolved would silently load the page without the configured route.
    pub fn proxy_ready(&self) -> bool {
        !self.relay_pending && (self.proxy_fingerprint.is_none() || self.relay.is_some())
    }

    pub fn settle_credentials(&mut self, credentials: Option<BrowserCredentials>) {
        self.credentials_pending = false;
        self.credentials_pending_since = None;
        if self.credentials != credentials {
            self.credentials_sent = false;
        }
        self.credentials = credentials;
    }

    /// Whether a page is running right now, as opposed to merely configured.
    ///
    /// The fill decision asks this instead of reaching for `helper` itself, so
    /// the rule can be tested without a helper process to point at.
    pub fn has_page(&self) -> bool {
        self.helper.is_some() && !self.evicted
    }

    /// Zoom as the factor the helper wants, `1.0` being 100%.
    pub fn zoom_factor(&self) -> f32 {
        self.zoom_milli as f32 / 1000.
    }

    /// Applies a zoom step, clamped to the range the helper will accept.
    pub fn set_zoom_milli(&mut self, milli: u32) -> bool {
        let milli = milli.clamp(MIN_ZOOM_MILLI, MAX_ZOOM_MILLI);
        if self.zoom_milli == milli {
            return false;
        }
        self.zoom_milli = milli;
        true
    }

    /// Label for the tab strip, the window header and the menus.
    ///
    /// The connection names the tab: a document title is whatever the page chose
    /// to say, and a console that reports "Loading…" or an empty string would
    /// leave two connections indistinguishable in the strip. The page title is
    /// therefore only a suffix, kept for the tabs where it adds information.
    pub fn display_title(&self) -> String {
        match self.page_title() {
            Some(title) => format!("{} - {}", self.name, title),
            None => self.name.clone(),
        }
    }

    /// The page's own document title, when it says something the connection name
    /// does not already.
    pub fn page_title(&self) -> Option<&str> {
        self.title
            .as_deref()
            .map(str::trim)
            .filter(|title| !title.is_empty())
            .filter(|title| !title.eq_ignore_ascii_case(self.name.trim()))
    }

    /// Address an external browser should receive for this tab.
    ///
    /// A failed navigation can leave `url` empty. The saved origin and the
    /// start URL still identify the page the user asked for, so they are the
    /// fallbacks instead of launching a browser with no address.
    pub fn external_target(&self) -> Option<&str> {
        [
            self.url.as_str(),
            self.origin_url.as_str(),
            self.start_url.as_str(),
        ]
        .into_iter()
        .find(|url| !url.trim().is_empty())
    }

    /// Whether the failure banner should offer a one-time certificate
    /// exception. The view also requires a live helper.
    pub fn offers_certificate_exception(&self) -> bool {
        self.certificate.is_some()
            && self
                .error
                .as_deref()
                .is_some_and(nyaterm_browser::error::is_certificate_error)
            && self.certificate_exception_supported
    }

    /// Whether the view can be shown, as opposed to merely existing.
    #[cfg(any(windows, test))]
    pub fn is_displayable(&self) -> bool {
        self.helper.is_some() && self.error.is_none() && !self.rect.is_empty()
    }

    /// The driver appends this after bounds and visibility and clears the
    /// request only after the command has been accepted by the helper.
    fn pending_focus_command(&self) -> Option<BrowserCommand> {
        (self.focus_pending && self.keyboard && self.visible && !self.rect.is_empty())
            .then_some(BrowserCommand::Focus)
    }

    /// The focus release owed now that the page has stopped owning the keys.
    ///
    /// A webview is a real native child window, so the page holds the platform
    /// keyboard focus while it is on screen — `Focus` puts it there and a click
    /// in the page does too — and neither hiding the view nor focusing another
    /// pane takes it back. The pane that has the keyboard then receives no
    /// keystrokes at all, which reads as "typing stopped working". The release
    /// is therefore keyed to the page losing the keyboard rather than to who
    /// last asked for it.
    ///
    /// `had_keyboard` is the state before this frame's layout pass, which is
    /// what makes the release happen once per switch instead of on every frame.
    /// Minimising preserves ownership, while a modal overlay takes it back.
    /// Only helpers advertising `focus_release` understand the command.
    pub fn focus_release(&self, had_keyboard: bool, has_keyboard: bool) -> Option<BrowserCommand> {
        (had_keyboard && !has_keyboard && self.focus_release_supported)
            .then_some(BrowserCommand::Blur)
    }
}

/// Every open browser tab, keyed by connection id.
pub(crate) struct BrowserFeature {
    tabs: HashMap<String, BrowserTab>,
    /// Cross-thread wake for helper events; the reader thread only touches an
    /// atomic and an unbounded channel here.
    wake: EventWake,
    /// Taken once by the event-drain task.
    wake_rx: Option<UnboundedReceiver<()>>,
    /// Set once the shell starts shutting down: no new helpers are started, so a
    /// page cannot keep the process alive on the way out.
    pub shutting_down: bool,
    surface_schedule: drive::SurfaceSchedule,
}

impl Default for BrowserFeature {
    fn default() -> Self {
        let (wake, wake_rx) = EventWake::new();
        Self {
            tabs: HashMap::new(),
            wake,
            wake_rx: Some(wake_rx),
            shutting_down: false,
            surface_schedule: drive::SurfaceSchedule::default(),
        }
    }
}

impl BrowserFeature {
    /// Hands the wake receiver to the drain task. Only the first call succeeds.
    pub fn take_wake_receiver(&mut self) -> Option<UnboundedReceiver<()>> {
        self.wake_rx.take()
    }

    /// Declares interest in the next event. Must happen before draining.
    pub fn arm_event_wake(&self) {
        self.wake.arm(ANY_INTEREST);
    }

    /// A clone for a helper's reader thread.
    pub fn wake_handle(&self) -> EventWake {
        self.wake.clone()
    }

    pub fn tabs(&self) -> impl Iterator<Item = (&String, &BrowserTab)> {
        self.tabs.iter()
    }

    pub fn tabs_mut(&mut self) -> impl Iterator<Item = (&String, &mut BrowserTab)> {
        self.tabs.iter_mut()
    }

    pub fn get(&self, id: &str) -> Option<&BrowserTab> {
        self.tabs.get(id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut BrowserTab> {
        self.tabs.get_mut(id)
    }

    /// Rewrites every tab label from a name source keyed by connection id.
    ///
    /// A tab is named after the connection that opened it, and a connection can
    /// be renamed while its page is open. Without this the strip would keep the
    /// name the tab was born with until the page was closed and opened again.
    /// Returns whether any label changed, which is when the caller has a frame
    /// to publish.
    pub fn sync_names(&mut self, name_of: impl Fn(&str) -> Option<String>) -> bool {
        let mut changed = false;
        for (id, tab) in self.tabs.iter_mut() {
            let Some(name) = name_of(id) else { continue };
            // An empty name is a catalog gap, not a rename: the label the tab
            // already has identifies it better than nothing would.
            if name.trim().is_empty() || tab.name == name {
                continue;
            }
            tab.name = name;
            changed = true;
        }
        changed
    }

    /// Takes the platform keyboard back from every page except `keep`.
    ///
    /// A press the application receives proves the keyboard belongs to the
    /// application, not to a page: the webview never forwards its own presses.
    /// Without this a page that took the keyboard with a click in its own input
    /// box keeps it while another pane looks focused, so that pane receives
    /// nothing and every keystroke lands in the page. Returns whether any page
    /// had to give it back, which is when the caller has state to publish.
    pub fn release_keyboards_except(&mut self, active_key: Option<&str>) -> bool {
        let keep = active_key.and_then(WorkspaceTabId::browser_id);
        let mut released = false;
        for (id, tab) in self.tabs.iter_mut() {
            if Some(id.as_str()) == keep {
                continue;
            }
            tab.focus_pending = false;
            if !tab.keyboard {
                continue;
            }
            tab.keyboard = false;
            released = true;
            // A helper that did not advertise `focus_release` may treat an
            // unknown command as fatal, so it is never sent one.
            if tab.focus_release_supported
                && let Some(helper) = tab.helper.as_ref()
            {
                let _ = helper.send(BrowserCommand::Blur);
            }
        }
        released
    }

    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    /// Layout keys of every open tab, for tab-tree reconciliation.
    pub fn tab_keys(&self) -> Vec<String> {
        self.tabs
            .keys()
            .map(|id| WorkspaceTabId::Browser(id.clone()).layout_key())
            .collect()
    }

    /// Whether any tab currently needs the native child-window presentation
    /// scope. False when every tab is hidden or failed, which is what lets the
    /// scope be dropped instead of staying on top of every window.
    #[cfg(any(windows, test))]
    pub fn native_surface_needed(&self) -> bool {
        self.tabs
            .values()
            .any(|tab| tab.visible && tab.is_displayable())
    }

    /// Opens the tab for a connection. `None` when one is already open, so the
    /// caller focuses the existing tab instead of replacing state that is
    /// already loading a page.
    pub fn open(&mut self, connection_id: &str, name: &str, url: &str) -> Option<&mut BrowserTab> {
        if self.tabs.contains_key(connection_id) {
            return None;
        }
        self.tabs.insert(
            connection_id.to_string(),
            BrowserTab::new(name.to_string(), url.to_string()),
        );
        self.tabs.get_mut(connection_id)
    }

    /// Removes a tab so its helper can be shut down by the caller.
    pub fn remove(&mut self, connection_id: &str) -> Option<BrowserTab> {
        self.tabs.remove(connection_id)
    }

    /// Shuts every helper down. Called before the process exits so no webview
    /// outlives the window that hosted it.
    pub fn shutdown_all(&mut self) {
        self.shutting_down = true;
        for (_, mut tab) in self.tabs.drain() {
            if let Some(mut helper) = tab.helper.take() {
                helper.shutdown();
            }
        }
    }

    /// Applies one helper event to one tab. Returns whether anything visible
    /// changed, so the caller only repaints when it has to.
    pub fn apply_event(tab: &mut BrowserTab, event: BrowserEvent) -> bool {
        match event {
            BrowserEvent::Ready {
                protocol,
                capabilities,
                ..
            } => {
                tab.certificate = None;
                tab.certificate_exception_supported = false;
                if protocol != nyaterm_browser::PROTOCOL_VERSION {
                    tab.error = Some("Browser component protocol mismatch".into());
                    if let Some(mut helper) = tab.helper.take() {
                        helper.shutdown();
                    }
                    return true;
                }
                // A helper that started is the moment its capabilities are
                // known, so every negotiated feature is read from `Ready` rather
                // than assumed from the platform.
                tab.certificate_exception_supported = supports_certificate_exception(&capabilities);
                tab.focus_release_supported = capabilities.iter().any(|capability| {
                    capability == nyaterm_browser::protocol::capability::FOCUS_RELEASE
                });
                tab.accelerator_policy_supported = capabilities.iter().any(|capability| {
                    capability == nyaterm_browser::protocol::capability::ACCELERATOR_POLICY
                });
                tab.login_fill_supported = capabilities.iter().any(|capability| {
                    capability == nyaterm_browser::protocol::capability::LOGIN_FILL
                });
                // A restarted helper starts with no fill in flight; an answer
                // from the previous one would name a token this tab no longer
                // waits for.
                tab.fill = FillState::Idle;
                tab.error = None;
                true
            }
            BrowserEvent::CertificateRejected {
                origin,
                fingerprint,
            } => {
                tab.certificate = Some((origin, fingerprint));
                tab.error = Some(nyaterm_browser::error::CERTIFICATE_INVALID.into());
                tab.loading = false;
                tab.progress = 0.0;
                true
            }
            BrowserEvent::ActionBlocked { .. } => false,
            BrowserEvent::BoundsApplied { .. } | BrowserEvent::Heartbeat => false,
            BrowserEvent::TitleChanged { title } => {
                if tab.title.as_deref() == Some(title.as_str()) {
                    return false;
                }
                tab.title = Some(title);
                true
            }
            BrowserEvent::UrlChanged { url } => {
                // A failed load can report an empty URI. Keeping the last known
                // address is what lets the toolbar, retry and external open
                // still name the page the user asked for.
                if url.is_empty() || tab.url == url {
                    return false;
                }
                tab.url = url;
                // The document was committed: the page has something to show
                // even though its subresources are still arriving.
                if tab.loading {
                    tab.progress = tab.progress.max(0.7);
                }
                true
            }
            BrowserEvent::LoadingStarted { url, navigation } => {
                if navigation < tab.navigation {
                    return false;
                }
                tab.navigation = navigation;
                tab.certificate = None;
                tab.loading = true;
                tab.error = None;
                tab.progress = 0.15;
                // A new document has no fill: any answer still owed belongs to
                // the page that is going away.
                tab.fill = FillState::Idle;
                if !url.is_empty() {
                    tab.url = url;
                }
                true
            }
            BrowserEvent::LoadingFinished {
                navigation,
                success,
                error,
                ..
            } => {
                if navigation != tab.navigation {
                    return false;
                }
                tab.loading = false;
                tab.progress = if success { 1.0 } else { 0.0 };
                tab.error = if success {
                    tab.certificate = None;
                    None
                } else if tab.certificate.is_some() {
                    Some(nyaterm_browser::error::CERTIFICATE_INVALID.into())
                } else {
                    Some(error.unwrap_or_else(|| "unknown".into()))
                };
                if success {
                    tab.auth_scheme = None;
                }
                true
            }
            BrowserEvent::HistoryChanged {
                can_back,
                can_forward,
            } => {
                if tab.can_back == can_back && tab.can_forward == can_forward {
                    return false;
                }
                tab.can_back = can_back;
                tab.can_forward = can_forward;
                true
            }
            BrowserEvent::ProcessFailed { reason } => {
                tab.error = Some(reason.clone());
                tab.loading = false;
                // The history belonged to the webview that just died, so the
                // back and forward buttons have nowhere to go.
                tab.can_back = false;
                tab.can_forward = false;
                // A browser or sandbox process cannot be brought back from
                // here: the environment is gone, and only a new helper can
                // paint again. Releasing it now keeps `usage()` honest and lets
                // the retry start from a clean process instead of talking to a
                // dead controller.
                if nyaterm_browser::error::is_fatal_process_failure(&reason)
                    && let Some(mut helper) = tab.helper.take()
                {
                    helper.shutdown();
                    tab.initialized = false;
                    tab.credentials_sent = false;
                    tab.sync.forget();
                }
                true
            }
            BrowserEvent::Fatal { message, .. } => {
                tab.error = Some(message);
                tab.loading = false;
                true
            }
            BrowserEvent::FindResult { found } => {
                tab.find_found = Some(found);
                true
            }
            BrowserEvent::LoginFilled {
                token,
                filled_password,
                ..
            } => {
                if !fill::accepts(tab, token) {
                    return false;
                }
                tab.fill = FillState::Settled {
                    outcome: if filled_password {
                        FillOutcome::Filled
                    } else {
                        FillOutcome::Failed
                    },
                    at: Instant::now(),
                };
                true
            }
            BrowserEvent::LoginFillFailed { token, code } => {
                if !fill::accepts(tab, token) {
                    return false;
                }
                tab.fill = FillState::Settled {
                    outcome: if code == "no_login_form" {
                        FillOutcome::NoForm
                    } else {
                        FillOutcome::Failed
                    },
                    at: Instant::now(),
                };
                true
            }
            BrowserEvent::AuthScheme { scheme } => {
                if tab.auth_scheme.as_deref() == Some(scheme.as_str()) {
                    return false;
                }
                tab.auth_scheme = Some(scheme);
                true
            }
            BrowserEvent::Suspended { .. }
            | BrowserEvent::Pong { .. }
            | BrowserEvent::AcceleratorKey { .. } => false,
        }
    }

    /// Counts for the usage panel.
    ///
    /// The budget is owned by the settings, so it is passed in rather than read
    /// from a constant: the panel has to agree with the admission decision the
    /// next launch will make.
    pub fn usage(&self, budget: usize) -> BrowserUsage {
        let live = self
            .tabs
            .values()
            .filter(|tab| tab.helper.is_some() && !tab.evicted)
            .count();
        BrowserUsage {
            open: self.tabs.len(),
            live,
            stopped: self.tabs.len().saturating_sub(live),
            budget: budget.max(1),
            estimated_mb: live as u32 * TAB_FOOTPRINT_MB,
        }
    }

    /// Resolves the open mode for a connection on this machine, plus whether
    /// the proxy is the reason the page has to open in the system browser.
    ///
    /// A connection with no proxy takes the plain `resolve_open_mode` path
    /// inside the policy layer, so this one entry point serves both cases.
    pub fn resolve_mode_with_proxy(
        requested: BrowserOpenMode,
        proxy_configured: bool,
    ) -> (BrowserOpenMode, bool) {
        nyaterm_core::browser::resolve_proxied_open_mode(
            requested,
            nyaterm_core::browser::host_platform(),
            embedded_host_ready(),
            proxy_configured,
            nyaterm_browser::macos_major_version(),
        )
    }

    /// The surface state a tab should be in, and whether it is time to say so.
    ///
    /// The answer comes from [`SurfaceSync`]: on change, on resume, and never
    /// while hidden. This is the whole reason a background tab costs nothing.
    pub fn plan_surface(
        tab: &mut BrowserTab,
        scale_milli: u32,
        visible: bool,
        now: Instant,
    ) -> Option<SurfaceState> {
        tab.visible = visible;
        let desired = if visible {
            SurfaceState {
                rect: tab.rect,
                scale_milli,
                visible: true,
            }
        } else {
            SurfaceState::hidden(scale_milli)
        };
        tab.sync.pending(desired, now)
    }
}

/// What the usage panel shows about the embedded pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BrowserUsage {
    /// Tabs the strip shows.
    pub open: usize,
    /// Tabs with a running page.
    pub live: usize,
    /// Tabs whose page was stopped to respect the budget.
    pub stopped: usize,
    /// Live pages allowed at once.
    pub budget: usize,
    /// Estimated resident memory of the live pages, in megabytes.
    pub estimated_mb: u32,
}

impl BrowserUsage {
    /// Whether the budget is fully spent, which is what the toolbar badge warns
    /// about before the next tab has to stop a page.
    pub fn at_budget(&self) -> bool {
        self.live >= self.budget
    }
}

#[cfg(test)]
mod tests {
    use crate::features::browser::{BrowserFeature, BrowserTab};
    use nyaterm_browser::BrowserEvent;
    #[test]
    fn a_late_navigation_completion_cannot_replace_the_current_page() {
        let mut tab = BrowserTab::new("test".into(), "https://example.test/".into());
        BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::LoadingStarted {
                navigation: 2,
                url: "https://example.test/new".into(),
            },
        );
        assert!(!BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::LoadingFinished {
                navigation: 1,
                url: "https://example.test/old".into(),
                success: false,
                error: Some("cannot_connect".into())
            }
        ));
        assert!(tab.loading);
        assert!(tab.error.is_none());
    }
    #[test]
    fn connection_reopen_and_other_workspaces_have_distinct_profiles() {
        let mut first = BrowserFeature::default();
        let mut second = BrowserFeature::default();
        let a = first.open("same", "test", "https://example.test/").unwrap();
        let path = a.profile.path().to_path_buf();
        let instance = a.instance;
        let b = second
            .open("same", "test", "https://example.test/")
            .unwrap();
        assert_ne!(path, b.profile.path());
        first.remove("same");
        assert_ne!(
            instance,
            first
                .open("same", "test", "https://example.test/")
                .unwrap()
                .instance
        );
    }

    #[test]
    fn an_empty_url_change_keeps_the_address_the_page_started_at() {
        let mut tab = BrowserTab::new("test".into(), "https://10.11.5.69/".into());
        BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::LoadingStarted {
                navigation: 1,
                url: "https://10.11.5.69/".into(),
            },
        );
        assert!(!BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::UrlChanged { url: String::new() }
        ));
        assert_eq!(tab.url, "https://10.11.5.69/");
    }

    #[test]
    fn certificate_exceptions_follow_the_engine_not_the_failure_alone() {
        let mut tab = BrowserTab::new("test".into(), "https://10.11.5.69/".into());
        tab.certificate = Some(("https://10.11.5.69".into(), "fingerprint".into()));
        tab.error = Some(nyaterm_browser::error::CERTIFICATE_INVALID.into());

        tab.certificate_exception_supported = true;
        assert!(tab.offers_certificate_exception());
        tab.certificate_exception_supported = false;
        assert!(!tab.offers_certificate_exception());

        tab.certificate_exception_supported = true;
        tab.error = Some("cannot_connect".into());
        assert!(!tab.offers_certificate_exception());
        tab.error = Some(nyaterm_browser::error::CERTIFICATE_INVALID.into());
        tab.certificate = None;
        assert!(!tab.offers_certificate_exception());
    }

    #[test]
    fn ready_replaces_certificate_authority_and_clears_the_previous_challenge() {
        let mut tab = BrowserTab::new("test".into(), "https://device.test/".into());
        for (capabilities, expected) in [
            (
                vec![nyaterm_browser::protocol::capability::CERTIFICATE_EXCEPTION.into()],
                true,
            ),
            (vec!["unknown".into()], false),
            (vec![], cfg!(any(windows, target_os = "macos"))),
        ] {
            tab.certificate = Some(("https://device.test".into(), "old".into()));
            assert!(BrowserFeature::apply_event(
                &mut tab,
                BrowserEvent::Ready {
                    protocol: nyaterm_browser::PROTOCOL_VERSION,
                    runtime: "test".into(),
                    scale_milli: 1000,
                    capabilities,
                }
            ));
            assert_eq!(tab.certificate_exception_supported, expected);
            assert!(tab.certificate.is_none());
        }
    }

    #[test]
    fn only_a_helper_that_advertises_focus_release_is_asked_to_blur() {
        let mut tab = BrowserTab::new("test".into(), "https://10.11.5.69/".into());
        assert!(!tab.focus_release_supported);
        for (capabilities, expected) in [
            (Vec::new(), false),
            (
                vec![nyaterm_browser::protocol::capability::FOCUS_RELEASE.to_string()],
                true,
            ),
        ] {
            BrowserFeature::apply_event(
                &mut tab,
                BrowserEvent::Ready {
                    protocol: nyaterm_browser::PROTOCOL_VERSION,
                    runtime: "test".into(),
                    scale_milli: 1000,
                    capabilities,
                },
            );
            assert_eq!(tab.focus_release_supported, expected);
        }
    }

    #[test]
    fn accelerator_policy_is_only_sent_to_a_helper_that_advertises_it() {
        let mut tab = BrowserTab::new("test".into(), "https://10.11.5.69/".into());
        assert!(!tab.accelerator_policy_supported);
        for (capabilities, expected) in [
            (Vec::new(), false),
            (
                vec![nyaterm_browser::protocol::capability::ACCELERATOR_POLICY.to_string()],
                true,
            ),
        ] {
            BrowserFeature::apply_event(
                &mut tab,
                BrowserEvent::Ready {
                    protocol: nyaterm_browser::PROTOCOL_VERSION,
                    runtime: "test".into(),
                    scale_milli: 1000,
                    capabilities,
                },
            );
            assert_eq!(tab.accelerator_policy_supported, expected);
        }
    }

    #[test]
    fn a_pane_that_stops_taking_keys_releases_the_keyboard_once() {
        use nyaterm_browser::BrowserCommand;

        let mut tab = BrowserTab::new("test".into(), "https://10.11.5.69/".into());
        tab.focus_release_supported = true;

        // A pane the user is typing into owns the keyboard: the page needs it.
        assert_eq!(tab.focus_release(true, true), None);

        // In a split the page can stay on screen while the keys move to the
        // other pane, and a click in the page also takes the keyboard, so the
        // release cannot depend on the application having sent `Focus` itself.
        assert_eq!(tab.focus_release(true, false), Some(BrowserCommand::Blur));
        // Once released there is nothing left to release on the following frames.
        assert_eq!(tab.focus_release(false, false), None);

        // A pane that never had the keyboard never had anything to release.
        assert_eq!(tab.focus_release(false, false), None);
    }

    #[test]
    fn a_helper_without_focus_release_is_never_sent_the_command() {
        let mut tab = BrowserTab::new("test".into(), "https://10.11.5.69/".into());
        assert!(!tab.focus_release_supported);

        // An older helper treats an unknown command as fatal, so a pane that goes
        // away is simply not released.
        tab.visible = false;
        assert_eq!(tab.focus_release(true, false), None);
    }
}

#[cfg(test)]
mod preserved_tests {
    use crate::features::browser::{BrowserFeature, BrowserTab};
    use crate::models::WorkspaceTabId;
    use nyaterm_browser::{BrowserEvent, PhysicalRect};
    use std::time::{Duration, Instant};
    fn tab() -> BrowserTab {
        let mut tab = BrowserTab::new("switch".to_string(), "https://192.168.1.1/".to_string());
        tab.navigation = 1;
        tab
    }

    #[test]
    fn focus_waits_for_a_visible_sized_page_and_is_cancelled_on_switch() {
        let mut feature = BrowserFeature::default();
        let page = feature.open("one", "one", "https://example.org/").unwrap();
        page.focus_pending = true;
        page.keyboard = true;
        assert_eq!(page.pending_focus_command(), None);
        page.visible = true;
        assert_eq!(page.pending_focus_command(), None);
        page.rect = PhysicalRect::new(0, 0, 640, 480);
        assert_eq!(
            page.pending_focus_command(),
            Some(nyaterm_browser::BrowserCommand::Focus)
        );
        page.visible = false;
        assert_eq!(page.pending_focus_command(), None);
        feature.release_keyboards_except(Some("terminal"));
        assert!(!feature.get("one").unwrap().focus_pending);
    }

    #[test]
    fn a_press_elsewhere_takes_the_keyboard_back_from_a_page() {
        let mut feature = BrowserFeature::default();
        feature.open("one", "one", "https://10.11.5.69/");
        feature.open("two", "two", "https://10.11.5.70/");
        feature.get_mut("one").unwrap().keyboard = true;
        feature.get_mut("two").unwrap().keyboard = false;

        // The focused pane's page keeps the keyboard.
        assert!(
            !feature.release_keyboards_except(Some(
                &WorkspaceTabId::Browser("one".into()).layout_key()
            ))
        );
        assert!(feature.get("one").unwrap().keyboard);

        // A press anywhere else belongs to the application, which a page never
        // forwards, so the page in the other pane has to let go.
        assert!(
            feature.release_keyboards_except(Some(
                &WorkspaceTabId::Browser("two".into()).layout_key()
            ))
        );
        assert!(!feature.get("one").unwrap().keyboard);
        // Releasing twice is not a second change to publish.
        assert!(
            !feature.release_keyboards_except(Some(
                &WorkspaceTabId::Browser("two".into()).layout_key()
            ))
        );
    }

    #[test]
    fn a_browser_tab_round_trips_through_its_layout_key() {
        let key = WorkspaceTabId::Browser("conn-1".to_string()).layout_key();
        assert_eq!(
            WorkspaceTabId::from_layout_key(&key),
            WorkspaceTabId::Browser("conn-1".to_string())
        );
        // Must not be mistaken for a terminal session: session keys reach the
        // transport layer and would look like a missing connection there.
        assert!(!WorkspaceTabId::from_layout_key(&key).is_session());
        assert!(matches!(
            WorkspaceTabId::from_layout_key(&key),
            WorkspaceTabId::Browser(_)
        ));
    }
    #[test]
    fn opening_the_same_connection_twice_does_not_replace_the_running_page() {
        let mut feature = BrowserFeature::default();
        assert!(
            feature
                .open("conn-1", "switch", "https://192.168.1.1/")
                .is_some()
        );
        assert!(
            feature
                .open("conn-1", "switch", "https://192.168.1.1/")
                .is_none()
        );
        assert_eq!(feature.tabs().count(), 1);
    }
    #[test]
    fn the_connection_names_the_tab_and_the_page_title_follows_it() {
        let mut tab = tab();
        assert_eq!(tab.display_title(), "switch");
        assert!(BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::TitleChanged {
                title: "  Switch 24  ".to_string()
            }
        ));
        assert_eq!(tab.display_title(), "switch - Switch 24");
        // A page that only repeats the connection name adds nothing.
        tab.title = Some("switch".to_string());
        assert_eq!(tab.display_title(), "switch");
        // A blank title must not leave a dangling separator.
        tab.title = Some("   ".to_string());
        assert_eq!(tab.display_title(), "switch");
    }
    #[test]
    fn an_unnamed_connection_is_named_after_its_address() {
        let tab = BrowserTab::new(String::new(), "https://192.168.1.1/ui".to_string());
        assert_eq!(tab.display_title(), "192.168.1.1");
    }
    #[test]
    fn renaming_a_connection_reaches_an_open_tab() {
        let mut feature = BrowserFeature::default();
        assert!(
            feature
                .open("conn-1", "switch", "https://192.168.1.1/")
                .is_some()
        );
        assert!(feature.sync_names(
            |id| (id == "conn-1").then(|| "Switch 24 console".to_string())
        ));
        assert_eq!(
            feature.get("conn-1").unwrap().display_title(),
            "Switch 24 console"
        );
        // The same name again is not a frame to publish.
        assert!(!feature.sync_names(
            |id| (id == "conn-1").then(|| "Switch 24 console".to_string())
        ));
        // A connection gone from the catalog keeps the name its tab already has:
        // an empty label would identify the page worse than a stale one.
        assert!(!feature.sync_names(|_| None));
        assert_eq!(
            feature.get("conn-1").unwrap().display_title(),
            "Switch 24 console"
        );
    }
    #[test]
    fn a_failed_load_explains_itself_and_clears_on_the_next_good_one() {
        let mut tab = tab();
        let url = tab.url.clone();
        BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::LoadingFinished {
                navigation: 1,
                url: url.clone(),
                success: false,
                error: Some("ERR_CONNECTION_REFUSED".to_string()),
            },
        );
        assert_eq!(tab.error.as_deref(), Some("ERR_CONNECTION_REFUSED"));
        BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::LoadingFinished {
                navigation: 1,
                url,
                success: true,
                error: None,
            },
        );
        assert!(tab.error.is_none());
    }
    #[test]
    fn a_fatal_helper_event_becomes_the_tab_error_instead_of_a_blank_page() {
        let mut tab = tab();
        assert!(BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::Fatal {
                code: "webview_init".to_string(),
                message: "the WebView2 runtime is missing".to_string(),
            }
        ));
        assert_eq!(
            tab.error.as_deref(),
            Some("the WebView2 runtime is missing")
        );
    }
    #[test]
    fn a_hidden_tab_is_told_once_and_then_stays_silent() {
        let mut tab = tab();
        tab.rect = PhysicalRect::new(10, 20, 800, 600);
        let now = Instant::now();
        let shown = BrowserFeature::plan_surface(&mut tab, 1000, true, now).unwrap();
        tab.sync.commit(shown, now);
        let hidden_at = now + Duration::from_millis(16);
        let hidden = BrowserFeature::plan_surface(&mut tab, 1000, false, hidden_at).unwrap();
        tab.sync.commit(hidden, hidden_at);
        assert!(
            BrowserFeature::plan_surface(&mut tab, 1000, false, now + Duration::from_secs(30))
                .is_none(),
            "a hidden tab must not keep the frame loop busy"
        );
    }
    #[test]
    fn the_native_scope_is_released_when_every_tab_is_hidden() {
        let mut feature = BrowserFeature::default();
        feature.open("conn-1", "switch", "https://192.168.1.1/");
        {
            let tab = feature.get_mut("conn-1").expect("tab");
            tab.rect = PhysicalRect::new(0, 0, 800, 600);
            tab.visible = true;
        }
        // A tab whose helper never started has nothing to show.
        assert!(!feature.native_surface_needed());
        if let Some(tab) = feature.get_mut("conn-1") {
            tab.visible = false;
        }
        assert!(!feature.native_surface_needed());
    }
    #[test]
    fn zoom_steps_stay_inside_the_range_the_helper_accepts() {
        let mut tab = tab();
        assert_eq!(tab.zoom_milli, 1000);
        assert_eq!(tab.zoom_factor(), 1.0);
        assert!(tab.set_zoom_milli(99_000));
        assert_eq!(tab.zoom_milli, super::MAX_ZOOM_MILLI);
        assert!(!tab.set_zoom_milli(99_000), "no change means no command");
        assert!(tab.set_zoom_milli(0));
        assert_eq!(tab.zoom_milli, super::MIN_ZOOM_MILLI);
    }
    #[test]
    fn a_search_result_reaches_the_tab() {
        let mut tab = tab();
        assert_eq!(tab.find_found, None);
        assert!(BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::FindResult { found: false }
        ));
        assert_eq!(tab.find_found, Some(false));
    }
    #[test]
    fn authentication_failure_is_reported_without_an_automatic_retry() {
        let mut tab = tab();
        BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::LoadingFinished {
                navigation: 1,
                url: "https://192.168.1.1/".into(),
                success: false,
                error: Some(nyaterm_browser::error::AUTHENTICATION_REQUIRED.into()),
            },
        );
        assert_eq!(
            tab.error.as_deref(),
            Some(nyaterm_browser::error::AUTHENTICATION_REQUIRED)
        );
        assert!(!tab.loading);
        assert!(!tab.credentials_pending);
    }
    #[test]
    fn certificate_challenge_survives_cancellation_and_clears_on_navigation() {
        let mut tab = tab();
        BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::CertificateRejected {
                origin: "https://192.168.1.1".into(),
                fingerprint: "presented-fingerprint".into(),
            },
        );
        BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::LoadingFinished {
                navigation: 1,
                url: tab_url(),
                success: false,
                error: Some("operation_canceled".into()),
            },
        );
        assert_eq!(
            tab.error.as_deref(),
            Some(nyaterm_browser::error::CERTIFICATE_INVALID)
        );
        assert!(tab.certificate.is_some());
        BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::LoadingStarted {
                navigation: 2,
                url: tab_url(),
            },
        );
        assert!(tab.certificate.is_none());
        assert!(tab.error.is_none());
    }
    fn tab_url() -> String {
        "https://192.168.1.1/".into()
    }
    #[test]
    fn the_scheme_the_server_asked_for_lasts_until_a_page_loads() {
        let mut tab = tab();
        assert!(BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::AuthScheme {
                scheme: "negotiate".to_string()
            }
        ));
        assert_eq!(tab.auth_scheme.as_deref(), Some("negotiate"));
        assert!(
            !BrowserFeature::apply_event(
                &mut tab,
                BrowserEvent::AuthScheme {
                    scheme: "negotiate".to_string()
                }
            ),
            "asking twice changes nothing"
        );
        // A good load clears it, or the next unrelated failure would read as a
        // domain logon.
        BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::LoadingFinished {
                navigation: 1,
                url: "https://192.168.1.1/".to_string(),
                success: true,
                error: None,
            },
        );
        assert!(tab.auth_scheme.is_none());
    }
    #[test]
    fn progress_follows_the_milestones_a_webview_reports() {
        let mut tab = tab();
        assert_eq!(tab.progress, 0.0);
        BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::LoadingStarted {
                navigation: 1,
                url: "https://10.11.8.60/".to_string(),
            },
        );
        assert!(tab.loading);
        assert!((tab.progress - 0.15).abs() < f32::EPSILON);
        // The address changing means the document committed: something is on
        // screen even though images and scripts are still arriving.
        BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::UrlChanged {
                url: "https://10.11.8.60/login".to_string(),
            },
        );
        assert!((tab.progress - 0.7).abs() < f32::EPSILON);
        BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::LoadingFinished {
                navigation: 1,
                url: "https://10.11.8.60/login".to_string(),
                success: true,
                error: None,
            },
        );
        assert!(!tab.loading);
        assert!((tab.progress - 1.0).abs() < f32::EPSILON);
    }
    #[test]
    fn usage_counts_pages_that_are_actually_running() {
        let mut feature = BrowserFeature::default();
        feature.open("a", "a", "https://example.test/");
        let usage = feature.usage(super::DEFAULT_BROWSER_LIVE_TABS);
        assert_eq!(usage.open, 1);
        assert_eq!(usage.live, 0, "no helper has started yet");
        assert_eq!(usage.budget, super::DEFAULT_BROWSER_LIVE_TABS);
        assert!(!usage.at_budget());
        // The panel must report whatever budget the settings hold, so lowering
        // the setting shows the tab as over budget before the next launch.
        assert_eq!(feature.usage(2).budget, 2);
        assert_eq!(
            usage.at_budget(),
            usage.live >= usage.budget,
            "the badge and the supervisor must agree on the same comparison"
        );
    }
    #[test]
    fn shutdown_marks_the_feature_so_no_helper_starts_afterwards() {
        let mut feature = BrowserFeature::default();
        feature.open("conn-1", "switch", "https://192.168.1.1/");
        feature.shutdown_all();
        assert!(feature.shutting_down);
        assert!(feature.is_empty());
    }

    #[test]
    fn a_helper_waits_for_its_relay_and_never_loads_past_a_failed_one() {
        let mut tab = tab();
        // No proxy configured: nothing to wait for.
        assert!(tab.proxy_ready());

        tab.proxy_fingerprint = Some(7);
        tab.relay_pending = true;
        assert!(!tab.proxy_ready(), "the route is still being resolved");

        tab.relay_pending = false;
        tab.relay_failed = true;
        assert!(
            !tab.proxy_ready(),
            "a failed relay must not silently load the page directly"
        );

        // Only a real relay clears the gate. Using a dummy upstream keeps this
        // a pure state-machine test: starting it binds a loopback port.
        tab.relay_failed = false;
        tab.relay = Some(
            nyaterm_transport::browser_relay::BrowserRelay::start(
                nyaterm_transport::browser_relay::BrowserRelayConfig {
                    proxy: Some(nyaterm_transport::SshProxyConfig {
                        protocol: "http".into(),
                        host: "127.0.0.1".into(),
                        port: 9,
                        command: None,
                        username: None,
                        password: None,
                    }),
                    jump: None,
                },
            )
            .expect("a relay with an upstream route starts"),
        );
        assert!(tab.proxy_ready());
        tab.relay.as_ref().expect("relay").close();
    }
}
