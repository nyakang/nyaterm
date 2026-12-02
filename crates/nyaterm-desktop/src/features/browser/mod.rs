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
mod open;
#[cfg(test)]
mod retry_tests;
mod view;

pub(in crate::features) use credentials::BrowserCredentials;
pub(in crate::features) use drive::focus_browser_chrome;

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use futures::channel::mpsc::UnboundedReceiver;
use gpui::Entity;
use nyaterm_core::runtime::wake::{ANY_INTEREST, EventWake};
use nyaterm_ui::NyaInputState;

use nyaterm_browser::{
    BrowserEvent, BrowserHelper, DEFAULT_HEARTBEAT, PhysicalRect, SurfaceState, SurfaceSync,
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

/// How many embedded pages may stay live at the same time.
///
/// A live page is a WebView2 renderer process: 120–200 MB and its own message
/// loop, an order of magnitude more than a terminal. Four is enough for a few
/// management pages side by side, and beyond it the least recently used page is
/// stopped rather than opened, so a user who keeps opening tabs pays in seconds
/// of reload time instead of gigabytes.
pub(crate) const MAX_EMBEDDED_TABS: usize = 4;

/// Resident estimate for one live page, in megabytes.
///
/// Used only to label the usage panel: it is a budget number, not a measurement,
/// and the panel says so. Measuring per-page memory needs the helper to report
/// its process tree, which is a separate piece of work.
pub(crate) const TAB_FOOTPRINT_MB: u32 = 160;

/// Silent retries a refused authentication challenge gets before the failure
/// is shown.
///
/// Enough to absorb the two cases that resolve themselves — a redirect to
/// another port, and the first request leaving before the credentials reached
/// the helper — and few enough that a genuinely wrong password is reported
/// promptly instead of hammering the device.
pub(crate) const AUTH_RETRY_BUDGET: u8 = 2;

/// How long a refused challenge waits before the application asks again.
///
/// WebView2 reports a `401` as a failed navigation and then answers the
/// challenge with the credentials it was given, starting the same address again
/// a few milliseconds later. The retry below exists only for the case where the
/// runtime does *not* do that, so it has to sit out this lull: navigating at the
/// moment of the failure cancels the runtime's own attempt and reloads a page
/// that was already on its way.
pub(crate) const AUTH_RETRY_LULL: Duration = Duration::from_millis(600);

/// Silent retries a transient network failure gets.
///
/// An appliance console that starts its web service on demand resets the first
/// request after it has been quiet for a while; a later one is answered. Three
/// attempts cover a device that is waking up without making a machine that is
/// genuinely offline look like it is loading forever.
pub(crate) const TRANSIENT_RETRY_BUDGET: u8 = 3;

/// Pause before each transient retry, in order.
///
/// Retrying in the same frame would only repeat the reset, and a fixed pause is
/// either too short for a cold service or too long for a busy one. Growing the
/// wait keeps a quick recovery quick and still gives a slow device time.
pub(crate) const TRANSIENT_RETRY_DELAYS: [Duration; 3] = [
    Duration::from_millis(300),
    Duration::from_millis(900),
    Duration::from_millis(2000),
];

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
    static READY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    EMBEDDED_TAB_SURFACE
        && *READY.get_or_init(|| {
            nyaterm_browser::helper_available()
                && nyaterm_browser::runtime::webview2_runtime_available()
        })
}

/// Base directory of the per-tab WebView2 profiles.
///
/// One profile *per tab*, deliberately. WebView2 runs one browser process per
/// user data folder, so a folder shared by every tab also shares that process:
/// closing one tab shut the browser down under all the others, and every
/// surviving tab reported a dead page. Per-helper settings (proxy route,
/// certificate trust) only hold for the environment that created the process,
/// so sharing a folder silently merged those too. The cost is disk use and
/// first-load time per tab — bounded by the tab budget. It lives under
/// `LOCALAPPDATA` because WebView2 must be able to write it; keeping it beside
/// the executable is what breaks packaged installs.
fn profile_base() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("NyaTerm").join("browser")
}

/// The profile directory of one tab, derived from its id.
pub(crate) fn profile_dir_for(id: &str) -> PathBuf {
    profile_base().join(profile_dir_name(id))
}

/// A filesystem-safe directory name for a tab id.
///
/// Ids are generated here, but they round-trip through storage and layout
/// keys, so anything outside the safe set falls back to a hash of the whole
/// id — stable across runs, and never ambiguous with a safe id because the
/// fallback is hex.
fn profile_dir_name(id: &str) -> String {
    let safe: String = id
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    if safe.len() == id.len() && !safe.is_empty() && safe.len() <= 64 {
        safe
    } else {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(&id, &mut hasher);
        format!("tab-{:016x}", std::hash::Hasher::finish(&hasher))
    }
}

/// Deletes leftover per-tab profiles from earlier runs.
///
/// Runs once, when the browser feature is constructed: no helper exists yet,
/// so nothing can hold the directories open. A tab that was force-closed with
/// the process leaves its cache behind; without this sweep those accumulate.
fn sweep_stale_profiles() {
    let Ok(entries) = std::fs::read_dir(profile_base()) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// One embedded browser tab.
pub(crate) struct BrowserTab {
    /// Connection name, shown until the page reports a title.
    pub name: String,
    /// Address the connection opens; reload and "reset" return here.
    pub start_url: String,
    /// Address currently displayed.
    pub url: String,
    /// Document title reported by the page, if any.
    pub title: Option<String>,
    pub helper: Option<BrowserHelper>,
    pub sync: SurfaceSync,
    /// Last rectangle reported by the layout, in physical pixels.
    pub rect: PhysicalRect,
    /// Whether the tab is the visible one right now.
    pub visible: bool,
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
    /// Proxy this page goes through, resolved from the connection when the tab
    /// was opened. Passed to the helper at spawn time, so changing it means
    /// reopening the tab.
    pub proxy: Option<String>,
    /// Whether this page may load over a certificate the platform rejects.
    /// Also fixed at spawn time, because it is an environment-level decision of
    /// the helper; "retry" re-reads it from the connection.
    pub allow_invalid_certificates: bool,
    /// Identity and secret the page is signed in with, resolved from the
    /// connection. `None` means "the page has no credentials to answer with".
    pub credentials: Option<BrowserCredentials>,
    /// Whether the helper running now was given the credentials above. A new
    /// helper — restarted after eviction, a crash or a retry — starts `false`.
    pub credentials_sent: bool,
    /// Whether "what does this page sign in with" is still being answered.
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
    /// An authentication failure that arrived while `credentials_pending` was
    /// set. It becomes the tab error when the answer turns out to be "nothing
    /// usable", and is dropped when the answer is a secret.
    pub deferred_auth_error: Option<String>,
    /// How many more times a refused challenge may be retried without telling
    /// the user.
    ///
    /// A console answers `401` while its own redirect or its first request is
    /// still racing the credentials, and the retry succeeds. Showing that as a
    /// failure makes a working connection look broken, so the page gets a
    /// couple of silent attempts before the error is the answer.
    pub auth_retries_left: u8,
    /// Set when a refused challenge is about to be retried instead of shown.
    /// Consumed by the frame driver, which is the only place that can ask the
    /// page for the address again.
    pub auth_retry_pending: bool,
    /// Earliest moment the retry above may be acted on.
    ///
    /// A refused challenge is not the end of that load: the runtime answers it
    /// itself and starts the page again a moment later, and that attempt is the
    /// one that succeeds. Asking for the address at the instant of the failure
    /// throws the runtime's own attempt away and loads the page a second time,
    /// which is exactly the refresh a user sees between the first paint and the
    /// finished page. The wait is short, and any navigation the runtime starts
    /// in the meantime cancels the retry outright.
    pub auth_retry_at: Option<Instant>,
    /// Shortcut keystrokes the page took and the application still has to act
    /// on. Filled by the event drain, consumed by the frame driver.
    pub pending_accelerators: Vec<(u32, u32)>,
    /// Silent retries left for a transient network failure.
    pub net_retries_left: u8,
    /// Earliest moment a transient retry may be attempted.
    pub retry_not_before: Option<Instant>,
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
        Self {
            name,
            url: start_url.clone(),
            start_url,
            title: None,
            helper: None,
            sync: SurfaceSync::new(DEFAULT_HEARTBEAT),
            rect: PhysicalRect::default(),
            visible: false,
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
            allow_invalid_certificates: false,
            credentials: None,
            credentials_sent: false,
            credentials_pending: false,
            credentials_pending_since: None,
            deferred_auth_error: None,
            auth_retries_left: AUTH_RETRY_BUDGET,
            auth_retry_pending: false,
            auth_retry_at: None,
            pending_accelerators: Vec::new(),
            net_retries_left: TRANSIENT_RETRY_BUDGET,
            retry_not_before: None,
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
    /// Once the deadline passes the page is allowed to start, but the tab keeps
    /// `credentials_pending`: a challenge that arrives afterwards is still not
    /// a verdict, because the answer may be a moment away.
    pub fn waits_for_credentials(&self) -> bool {
        self.credentials_pending && self.credentials_pending_since.is_some()
    }

    /// Whether the retry scheduled after a refused challenge is due.
    ///
    /// Not due yet means the runtime is still expected to answer the challenge
    /// itself; asking for the page in that window is what turns one load into
    /// two. The answer is `false` once anything else has started loading,
    /// because that navigation is the retry.
    pub fn auth_retry_due(&self, now: Instant) -> bool {
        self.auth_retry_pending && self.auth_retry_at.is_none_or(|at| now >= at)
    }

    /// Records the answer to "what does this page sign in with".
    ///
    /// The three outcomes are the whole point: a secret that changed while the
    /// page was waiting for it means "ask again", no secret means the challenge
    /// that already failed is the real answer, and anything else is nothing to
    /// do. Keeping the decision here rather than in the click handler is what
    /// makes it testable without a window.
    pub fn settle_credentials(
        &mut self,
        credentials: Option<BrowserCredentials>,
    ) -> CredentialOutcome {
        self.credentials_pending = false;
        self.credentials_pending_since = None;
        let changed = self.credentials != credentials;
        self.credentials = credentials;
        if changed {
            self.credentials_sent = false;
        }
        let deferred = self.deferred_auth_error.take();
        if changed && self.credentials.is_some() {
            // Either a challenge already failed for lack of this secret, or the
            // tab is sitting on its error page from an earlier attempt.
            let reload = deferred.is_some()
                || self.error.as_deref() == Some(nyaterm_browser::error::AUTHENTICATION_REQUIRED);
            return if reload {
                CredentialOutcome::Reload
            } else {
                CredentialOutcome::Settled
            };
        }
        if let Some(error) = deferred {
            // The page asked, the answer was "nothing usable": that failure is
            // the tab's outcome, not a moment on the way to one.
            self.error = Some(error);
            self.loading = false;
        }
        CredentialOutcome::Settled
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

    /// Title for the tab strip and the window title.
    pub fn display_title(&self) -> &str {
        self.title
            .as_deref()
            .map(str::trim)
            .filter(|title| !title.is_empty())
            .unwrap_or(&self.name)
    }

    /// Whether the view can be shown, as opposed to merely existing.
    pub fn is_displayable(&self) -> bool {
        self.helper.is_some() && self.error.is_none() && !self.rect.is_empty()
    }
}

/// What a tab needs once its credentials are known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CredentialOutcome {
    /// The tab is up to date; the next frame decides what happens next.
    Settled,
    /// The page was refused for lack of this secret and has to be asked again.
    Reload,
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
}

impl Default for BrowserFeature {
    fn default() -> Self {
        // No helper exists at construction time, so nothing holds a profile
        // directory open and leftovers from earlier runs can go.
        sweep_stale_profiles();
        let (wake, wake_rx) = EventWake::new();
        Self {
            tabs: HashMap::new(),
            wake,
            wake_rx: Some(wake_rx),
            shutting_down: false,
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

    /// Puts a tab back after it was taken out for eviction.
    ///
    /// Eviction needs the tab's helper, which only `remove` can hand out, so the
    /// sequence is take, stop the page, put back.
    pub fn restore(&mut self, connection_id: String, tab: BrowserTab) {
        self.tabs.insert(connection_id, tab);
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
            BrowserEvent::Ready { .. } => {
                tab.error = None;
                true
            }
            BrowserEvent::BoundsApplied { .. } | BrowserEvent::Heartbeat => false,
            BrowserEvent::TitleChanged { title } => {
                if tab.title.as_deref() == Some(title.as_str()) {
                    return false;
                }
                tab.title = Some(title);
                true
            }
            BrowserEvent::UrlChanged { url } => {
                if tab.url == url {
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
            BrowserEvent::LoadingStarted { url } => {
                tab.loading = true;
                tab.progress = 0.15;
                tab.url = url;
                // Something is already on its way: the runtime answering the
                // challenge itself, a redirect, or the user asking for another
                // page. A retry scheduled before this would only replace it.
                tab.auth_retry_pending = false;
                tab.auth_retry_at = None;
                true
            }
            BrowserEvent::LoadingFinished { success, error, .. } => {
                tab.loading = false;
                tab.progress = if success { 1.0 } else { 0.0 };
                if success {
                    tab.error = None;
                    tab.deferred_auth_error = None;
                    // The page is in: the next refusal starts from a full
                    // budget again.
                    tab.auth_retries_left = AUTH_RETRY_BUDGET;
                    tab.auth_retry_pending = false;
                    tab.auth_retry_at = None;
                    tab.net_retries_left = TRANSIENT_RETRY_BUDGET;
                    tab.retry_not_before = None;
                    // The scheme answered the last load; keeping it would make
                    // the next, unrelated failure read as a domain logon.
                    tab.auth_scheme = None;
                } else {
                    let error = error.unwrap_or_else(|| "the page did not load".to_string());
                    // A challenge is not a verdict while the identity question
                    // is still open: the answer may be one store read away, and
                    // painting the error would flash a failure the user cannot
                    // act on.
                    if tab.credentials_pending
                        && error == nyaterm_browser::error::AUTHENTICATION_REQUIRED
                    {
                        // A second refusal after the deadline means the answer
                        // is not coming at all — that one has to be shown, or
                        // the tab would sit on "opening" forever.
                        if tab.deferred_auth_error.is_some() && !tab.waits_for_credentials() {
                            tab.error = Some(error);
                            tab.credentials_pending = false;
                            tab.credentials_pending_since = None;
                        } else {
                            tab.deferred_auth_error = Some(error);
                            tab.loading = true;
                        }
                    } else if tab.net_retries_left > 0
                        && nyaterm_browser::error::is_transient_failure(&error)
                    {
                        // A console whose web service starts on demand resets
                        // the first request and answers the second. Waiting a
                        // moment and asking again is what the user would do, so
                        // the tab does it for them.
                        let attempt = (TRANSIENT_RETRY_BUDGET - tab.net_retries_left) as usize;
                        tab.net_retries_left -= 1;
                        tab.retry_not_before = Some(
                            Instant::now()
                                + TRANSIENT_RETRY_DELAYS.get(attempt).copied().unwrap_or(
                                    TRANSIENT_RETRY_DELAYS[TRANSIENT_RETRY_DELAYS.len() - 1],
                                ),
                        );
                        tab.loading = true;
                    } else if tab.credentials.is_some()
                        && tab.auth_retries_left > 0
                        && error == nyaterm_browser::error::AUTHENTICATION_REQUIRED
                    {
                        // Credentials are in hand and the page is one load away:
                        // retry quietly instead of showing a failure that fixes
                        // itself a moment later.
                        tab.auth_retries_left -= 1;
                        tab.auth_retry_pending = true;
                        tab.auth_retry_at = Some(Instant::now() + AUTH_RETRY_LULL);
                        tab.loading = true;
                    } else {
                        tab.error = Some(error);
                    }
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
    pub fn usage(&self) -> BrowserUsage {
        let live = self
            .tabs
            .values()
            .filter(|tab| tab.helper.is_some() && !tab.evicted)
            .count();
        BrowserUsage {
            open: self.tabs.len(),
            live,
            stopped: self.tabs.len().saturating_sub(live),
            budget: MAX_EMBEDDED_TABS,
            estimated_mb: live as u32 * TAB_FOOTPRINT_MB,
        }
    }

    /// The hidden tab that has gone unused the longest, if any.
    ///
    /// Visible tabs are never candidates: stopping the page the user is looking
    /// at would be a visible regression, and the open path reports the budget
    /// instead.
    pub fn eviction_candidate(&self, active: Option<&str>) -> Option<String> {
        self.tabs
            .iter()
            .filter(|(id, tab)| Some(id.as_str()) != active && !tab.visible && !tab.evicted)
            .min_by_key(|(_, tab)| tab.last_active)
            .map(|(id, _)| id.clone())
    }

    /// Resolves the open mode for a connection on this machine.
    pub fn resolve_mode(requested: BrowserOpenMode) -> BrowserOpenMode {
        nyaterm_core::browser::resolve_open_mode(
            requested,
            nyaterm_core::browser::host_platform(),
            embedded_host_ready(),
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
        tab.sync.plan(desired, now)
    }

    /// Profile directory handed to one tab's helper.
    pub fn profile_dir(id: &str) -> PathBuf {
        profile_dir_for(id)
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
    use std::time::{Duration, Instant};

    use nyaterm_browser::{BrowserEvent, PhysicalRect};

    use super::{BrowserFeature, BrowserTab, profile_dir_for, profile_dir_name};
    use crate::models::WorkspaceTabId;

    /// One browser process per user data folder is what makes a per-tab
    /// profile mandatory: a shared folder ties every tab to one process.
    #[test]
    fn each_tab_gets_its_own_profile_directory() {
        assert_ne!(
            profile_dir_for("conn-a"),
            profile_dir_for("conn-b"),
            "two tabs sharing a folder would share the browser process"
        );
        // The same id must map to the same folder across restarts, or a
        // retry would not find the profile it just stopped using.
        assert_eq!(profile_dir_for("conn-a"), profile_dir_for("conn-a"));
    }

    #[test]
    fn a_profile_name_is_filesystem_safe_and_stable() {
        assert_eq!(profile_dir_name("conn-1_a"), "conn-1_a");
        // Anything odd falls back to a stable hash, never to an empty or
        // ambiguous name.
        let hashed = profile_dir_name("../etc passwd");
        assert!(hashed.starts_with("tab-"));
        assert_eq!(hashed, profile_dir_name("../etc passwd"));
        assert_eq!(profile_dir_name(""), profile_dir_name(""));
    }

    fn tab() -> BrowserTab {
        BrowserTab::new("switch".to_string(), "https://192.168.1.1/".to_string())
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
    fn a_page_title_wins_over_the_connection_name() {
        let mut tab = tab();
        assert_eq!(tab.display_title(), "switch");
        assert!(BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::TitleChanged {
                title: "  Switch 24  ".to_string()
            }
        ));
        assert_eq!(tab.display_title(), "Switch 24");
        // A blank title must not blank the tab.
        tab.title = Some("   ".to_string());
        assert_eq!(tab.display_title(), "switch");
    }

    #[test]
    fn a_failed_load_explains_itself_and_clears_on_the_next_good_one() {
        let mut tab = tab();
        let url = tab.url.clone();
        BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::LoadingFinished {
                url: url.clone(),
                success: false,
                error: Some("ERR_CONNECTION_REFUSED".to_string()),
            },
        );
        assert_eq!(tab.error.as_deref(), Some("ERR_CONNECTION_REFUSED"));
        BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::LoadingFinished {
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
        assert!(
            BrowserFeature::plan_surface(&mut tab, 1000, true, now).is_some(),
            "the first state is always sent"
        );
        assert!(
            BrowserFeature::plan_surface(&mut tab, 1000, false, now + Duration::from_millis(16))
                .is_some(),
            "hiding is a change"
        );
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
    fn a_challenge_while_the_identity_is_still_being_read_is_not_a_verdict() {
        let mut tab = tab();
        tab.credentials_pending = true;
        let url = tab.url.clone();
        BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::LoadingFinished {
                url,
                success: false,
                error: Some(nyaterm_browser::error::AUTHENTICATION_REQUIRED.to_string()),
            },
        );
        // The page asked before the vault answered. Painting that as an error
        // is what used to show a failure for a second and then reload.
        assert!(tab.error.is_none());
        assert!(tab.loading, "the tab still looks like it is opening");
        assert_eq!(
            tab.deferred_auth_error.as_deref(),
            Some(nyaterm_browser::error::AUTHENTICATION_REQUIRED)
        );
    }

    #[test]
    fn a_challenge_after_the_answer_is_known_is_reported_straight_away() {
        let mut tab = tab();
        tab.credentials_pending = false;
        BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::LoadingFinished {
                url: "https://192.168.1.1/".to_string(),
                success: false,
                error: Some(nyaterm_browser::error::AUTHENTICATION_REQUIRED.to_string()),
            },
        );
        assert_eq!(
            tab.error.as_deref(),
            Some(nyaterm_browser::error::AUTHENTICATION_REQUIRED)
        );
        assert!(tab.deferred_auth_error.is_none());
    }

    #[test]
    fn a_secret_that_arrives_after_the_challenge_asks_for_a_reload() {
        let mut tab = tab();
        tab.credentials_pending = true;
        BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::LoadingFinished {
                url: "https://192.168.1.1/".to_string(),
                success: false,
                error: Some(nyaterm_browser::error::AUTHENTICATION_REQUIRED.to_string()),
            },
        );
        assert_eq!(
            tab.settle_credentials(Some(super::BrowserCredentials {
                username: "admin".to_string(),
                password: "s3cret".to_string(),
            })),
            super::CredentialOutcome::Reload
        );
        assert!(!tab.credentials_pending);
        assert!(tab.deferred_auth_error.is_none(), "the reload consumes it");
        assert!(
            tab.error.is_none(),
            "the caller clears the page for a retry"
        );
    }

    #[test]
    fn a_challenge_with_nothing_to_answer_it_with_is_the_tabs_error() {
        let mut tab = tab();
        tab.credentials_pending = true;
        BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::LoadingFinished {
                url: "https://192.168.1.1/".to_string(),
                success: false,
                error: Some(nyaterm_browser::error::AUTHENTICATION_REQUIRED.to_string()),
            },
        );
        // The vault came back empty: the deferred failure is now the answer,
        // and the tab has to say so instead of spinning forever.
        assert_eq!(
            tab.settle_credentials(None),
            super::CredentialOutcome::Settled
        );
        assert!(!tab.credentials_pending);
        assert!(!tab.loading);
        assert_eq!(
            tab.error.as_deref(),
            Some(nyaterm_browser::error::AUTHENTICATION_REQUIRED)
        );
    }

    #[test]
    fn a_secret_that_changes_without_a_challenge_only_arms_the_next_request() {
        let mut tab = tab();
        assert_eq!(
            tab.settle_credentials(Some(super::BrowserCredentials {
                username: "admin".to_string(),
                password: "s3cret".to_string(),
            })),
            super::CredentialOutcome::Settled
        );
        assert!(!tab.credentials_sent, "the next frame has to send them");
        assert!(tab.error.is_none());
    }

    #[test]
    fn a_page_past_the_deadline_still_defers_its_first_challenge() {
        let mut tab = tab();
        tab.await_credentials();
        // The driver lets the page start once the deadline passes, but the tab
        // is still waiting for an answer — that is what keeps a slow vault read
        // from painting an error and then reloading over it.
        tab.credentials_pending_since = None;
        assert!(!tab.waits_for_credentials());
        assert!(tab.credentials_pending);
        BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::LoadingFinished {
                url: "https://192.168.1.1/".to_string(),
                success: false,
                error: Some(nyaterm_browser::error::AUTHENTICATION_REQUIRED.to_string()),
            },
        );
        assert!(tab.error.is_none());
        assert!(tab.deferred_auth_error.is_some());
    }

    #[test]
    fn a_second_challenge_past_the_deadline_is_reported() {
        let mut tab = tab();
        tab.await_credentials();
        tab.credentials_pending_since = None;
        let failure = || BrowserEvent::LoadingFinished {
            url: "https://192.168.1.1/".to_string(),
            success: false,
            error: Some(nyaterm_browser::error::AUTHENTICATION_REQUIRED.to_string()),
        };
        BrowserFeature::apply_event(&mut tab, failure());
        assert!(tab.error.is_none(), "the first refusal is still deferred");
        // Nothing arrived in the meantime: the tab cannot stay on "opening"
        // forever, so the second refusal is the answer.
        BrowserFeature::apply_event(&mut tab, failure());
        assert_eq!(
            tab.error.as_deref(),
            Some(nyaterm_browser::error::AUTHENTICATION_REQUIRED)
        );
        assert!(!tab.credentials_pending);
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
                url: "https://192.168.1.1/".to_string(),
                success: true,
                error: None,
            },
        );
        assert!(tab.auth_scheme.is_none());
    }

    #[test]
    fn a_refused_challenge_retries_quietly_before_it_is_reported() {
        let mut tab = tab();
        tab.settle_credentials(Some(super::BrowserCredentials {
            username: "admin".to_string(),
            password: "s3cret".to_string(),
        }));
        let failure = || BrowserEvent::LoadingFinished {
            url: "https://10.11.8.60/".to_string(),
            success: false,
            error: Some(nyaterm_browser::error::AUTHENTICATION_REQUIRED.to_string()),
        };

        // A console whose redirect races the credentials comes back as one
        // refused challenge; showing it would make a working login look broken.
        BrowserFeature::apply_event(&mut tab, failure());
        assert!(tab.error.is_none());
        assert!(tab.auth_retry_pending, "the driver has to ask again");
        assert!(tab.loading);
        assert_eq!(tab.auth_retries_left, 1);

        // The driver consumes the request and the page tries again.
        tab.auth_retry_pending = false;
        BrowserFeature::apply_event(&mut tab, failure());
        assert!(tab.error.is_none());
        assert_eq!(tab.auth_retries_left, 0);

        // Budget spent: now the refusal is the answer.
        tab.auth_retry_pending = false;
        BrowserFeature::apply_event(&mut tab, failure());
        assert_eq!(
            tab.error.as_deref(),
            Some(nyaterm_browser::error::AUTHENTICATION_REQUIRED)
        );
        assert!(!tab.auth_retry_pending);
    }

    #[test]
    fn a_good_load_restores_the_retry_budget() {
        let mut tab = tab();
        tab.settle_credentials(Some(super::BrowserCredentials {
            username: "admin".to_string(),
            password: "s3cret".to_string(),
        }));
        tab.auth_retries_left = 0;
        tab.auth_retry_pending = true;
        BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::LoadingFinished {
                url: "https://10.11.8.60/".to_string(),
                success: true,
                error: None,
            },
        );
        assert_eq!(tab.auth_retries_left, super::AUTH_RETRY_BUDGET);
        assert!(!tab.auth_retry_pending);
    }

    #[test]
    fn a_transient_network_failure_is_retried_instead_of_shown() {
        let mut tab = tab();
        let failure = |code: &str| BrowserEvent::LoadingFinished {
            url: "https://10.11.8.60/".to_string(),
            success: false,
            error: Some(code.to_string()),
        };
        // The console was asleep and reset the first request; the next one is
        // answered, so painting an error here would be wrong twice over.
        BrowserFeature::apply_event(&mut tab, failure("connection_reset"));
        assert!(tab.error.is_none());
        assert!(tab.retry_not_before.is_some(), "the retry waits a moment");
        assert!(tab.loading);
        assert_eq!(tab.net_retries_left, super::TRANSIENT_RETRY_BUDGET - 1);
    }

    #[test]
    fn a_failure_a_retry_cannot_fix_is_shown_at_once() {
        let mut tab = tab();
        BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::LoadingFinished {
                url: "https://10.11.8.60/".to_string(),
                success: false,
                error: Some("host_name_not_resolved".to_string()),
            },
        );
        assert_eq!(tab.error.as_deref(), Some("host_name_not_resolved"));
        assert!(tab.retry_not_before.is_none(), "no wait for a dead end");
    }

    #[test]
    fn network_retries_run_out() {
        let mut tab = tab();
        let failure = || BrowserEvent::LoadingFinished {
            url: "https://10.11.8.60/".to_string(),
            success: false,
            error: Some("cannot_connect".to_string()),
        };
        for _ in 0..super::TRANSIENT_RETRY_BUDGET {
            BrowserFeature::apply_event(&mut tab, failure());
            assert!(tab.error.is_none(), "still inside the budget");
            tab.retry_not_before = None; // the driver's wait elapsed
        }
        // Budget spent: a device that is really down is reported now.
        BrowserFeature::apply_event(&mut tab, failure());
        assert_eq!(tab.error.as_deref(), Some("cannot_connect"));
    }

    #[test]
    fn progress_follows_the_milestones_a_webview_reports() {
        let mut tab = tab();
        assert_eq!(tab.progress, 0.0);
        BrowserFeature::apply_event(
            &mut tab,
            BrowserEvent::LoadingStarted {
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
                url: "https://10.11.8.60/login".to_string(),
                success: true,
                error: None,
            },
        );
        assert!(!tab.loading);
        assert!((tab.progress - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn giving_up_on_the_answer_leaves_a_page_that_can_still_load() {
        let mut tab = tab();
        tab.await_credentials();
        assert!(tab.credentials_pending);
        assert!(
            tab.credentials_pending_since.is_some(),
            "the deadline needs a start"
        );
        // No answer arrived in time: the page opens without credentials rather
        // than never opening at all.
        assert_eq!(
            tab.settle_credentials(None),
            super::CredentialOutcome::Settled
        );
        assert!(!tab.credentials_pending);
        assert!(tab.credentials_pending_since.is_none());
        assert!(tab.error.is_none(), "nothing said the page failed");
    }

    #[test]
    fn the_budget_evicts_the_page_that_was_hidden_the_longest() {
        let mut feature = BrowserFeature::default();
        for id in ["a", "b", "c", "d"] {
            feature.open(id, id, "https://example.test/");
        }
        let base = Instant::now();
        for (index, id) in ["a", "b", "c", "d"].iter().enumerate() {
            let tab = feature.get_mut(id).expect("tab");
            tab.last_active = base + Duration::from_secs(index as u64);
            tab.visible = false;
        }
        // The visible tab is never a candidate, so the oldest hidden one goes.
        assert_eq!(feature.eviction_candidate(Some("a")).as_deref(), Some("b"));
        assert_eq!(feature.eviction_candidate(None).as_deref(), Some("a"));
    }

    #[test]
    fn usage_counts_pages_that_are_actually_running() {
        let mut feature = BrowserFeature::default();
        feature.open("a", "a", "https://example.test/");
        let usage = feature.usage();
        assert_eq!(usage.open, 1);
        assert_eq!(usage.live, 0, "no helper has started yet");
        assert_eq!(usage.budget, super::MAX_EMBEDDED_TABS);
        assert!(!usage.at_budget());
    }

    #[test]
    fn shutdown_marks_the_feature_so_no_helper_starts_afterwards() {
        let mut feature = BrowserFeature::default();
        feature.open("conn-1", "switch", "https://192.168.1.1/");
        feature.shutdown_all();
        assert!(feature.shutting_down);
        assert!(feature.is_empty());
    }
}
