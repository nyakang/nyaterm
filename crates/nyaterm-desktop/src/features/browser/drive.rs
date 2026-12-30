//! Keeping each browser tab's helper in step with the layout.
//!
//! This runs from the same per-frame hook as the remote-desktop driver, but does
//! almost nothing per frame: it compares the desired surface state with what the
//! helper already knows and sends a command only when they differ. A page has its
//! own compositor, so unlike a remote framebuffer there is nothing to push while
//! it sits still — and a hidden tab sends nothing at all.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::StreamExt as _;
use gpui::{Context, Window};
use nyaterm_browser::{
    BrowserCommand, BrowserHelper, PROTOCOL_VERSION, PhysicalRect, SpawnOptions,
};
use nyaterm_i18n::t;
use nyaterm_ui::NyaDialogWindowExt as _;
use raw_window_handle::RawWindowHandle;

use crate::features::NyaTermApp;
use crate::features::browser::{BrowserFeature, BrowserTab};
use crate::models::{TerminalWindowNode, WorkspaceTabId};

/// Initial surface size used before the first layout pass reports real bounds.
const PLACEHOLDER_BOUNDS: PhysicalRect = PhysicalRect::new(0, 0, 1024, 720);

/// How long a tab may hold the page back while its sign-in answer is read.
///
/// The wait exists to avoid a `401`, not to hold the page hostage: a slow store
/// read must not leave the tab blank forever. Reaching this limit reports an
/// explicit failure; only a user retry may start another credential read.
const CREDENTIAL_WAIT_LIMIT: Duration = Duration::from_secs(5);

#[derive(Clone, PartialEq, Eq)]
struct SurfaceContext {
    active: Option<String>,
    visible: bool,
    obscured: bool,
    scale_milli: u32,
}

#[derive(Default)]
pub(super) struct SurfaceSchedule {
    context: Option<SurfaceContext>,
    serial: u64,
    pending: Option<(u64, bool)>,
}

impl SurfaceSchedule {
    fn request(&mut self, context: SurfaceContext, force: bool) -> Option<(u64, bool)> {
        let changed = self.context.as_ref() != Some(&context);
        let urgent = !context.visible || context.obscured;
        self.context = Some(context);
        if !changed && !force {
            return None;
        }
        if let Some((token, already_urgent)) = self.pending {
            if urgent && !already_urgent {
                self.pending = Some((token, true));
                return self.pending;
            }
            return None;
        }
        self.serial = self.serial.wrapping_add(1);
        self.pending = Some((self.serial, urgent));
        self.pending
    }

    fn complete(&mut self, token: u64) -> bool {
        if self.pending.is_some_and(|(pending, _)| pending == token) {
            self.pending = None;
            true
        } else {
            false
        }
    }
}

impl NyaTermApp {
    /// Whether an overlay that paints in the window scene covers the page.
    ///
    /// The page is a native child window, so it sits above everything GPUI
    /// paints in the window scene. Every application overlay - menu, dialog,
    /// quick switch - is composed on the native overlay scope instead, where it
    /// covers the page by being above it and the page keeps its content. Only a
    /// surface still painted in the window scene has to be let through by
    /// hiding the page, which is what the scope-less fallback preserves.
    pub(in crate::features) fn overlay_covers_browser_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        #[cfg(windows)]
        if self.overlays_present_above_native(cx) {
            // Popups the native overlay cannot host - a select dropdown or a
            // picker painted in the window scene - still force the page aside.
            return nyaterm_ui::nya_popup_obscures_native_surface(window, cx);
        }
        self.overlays_own_browser_keyboard(window, cx)
    }

    /// Whether an overlay owns the workspace keyboard right now.
    ///
    /// An overlay that is up keeps keystrokes for itself, so the page hands the
    /// platform keyboard back even while it stays visible underneath.
    pub(in crate::features) fn overlays_own_browser_keyboard(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        nyaterm_ui::nya_popup_is_active(window, cx)
            || window.has_active_nya_dialog(cx)
            || self.root_overlay_visibility(cx).obscures_native_surface()
    }

    /// Root state changes and layout changes share one pending foreground drive.
    pub(in crate::features) fn schedule_browser_surface_sync(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.request_browser_surface_sync(window, false, cx);
    }

    pub(in crate::features) fn request_browser_surface_sync(
        &mut self,
        window: &mut Window,
        force: bool,
        cx: &mut Context<Self>,
    ) {
        if self.browser.is_empty()
            || self.browser.shutting_down
            || self
                .shell
                .main_window()
                .is_some_and(|main| gpui::AnyWindowHandle::from(main) != window.window_handle())
        {
            return;
        }
        let active = self.active_workspace_tab();
        let browser_active = self.browser.tabs().any(|(id, _)| {
            active.as_deref() == Some(WorkspaceTabId::Browser(id.clone()).layout_key().as_str())
        });
        let covered = self.overlay_covers_browser_page(window, cx);
        let context = SurfaceContext {
            active,
            visible: window.is_visible() && browser_active,
            obscured: covered,
            scale_milli: (window.scale_factor() * 1000.).round().clamp(100., 5000.) as u32,
        };
        let Some((token, urgent)) = self.browser.surface_schedule.request(context, force) else {
            return;
        };
        if urgent {
            // A minimized/hidden window may never deliver another display frame.
            let app = cx.weak_entity();
            window.defer(cx, move |window, cx| {
                let _ = app.update(cx, |app, cx| {
                    app.apply_browser_surface_sync(token, window, cx)
                });
            });
        } else {
            cx.on_next_frame(window, move |app, window, cx| {
                app.apply_browser_surface_sync(token, window, cx);
            });
        }
    }

    fn apply_browser_surface_sync(
        &mut self,
        token: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.browser.surface_schedule.complete(token) {
            return;
        }
        // Re-read overlay and tab state: a queued layout must never show a tab
        // that was closed, switched away from, or covered in the meantime.
        let covered = self.overlay_covers_browser_page(window, cx);
        if self.drive_browser_tabs(window, covered, cx) {
            cx.notify();
        }
    }
    pub(in crate::features) fn start_browser_event_drain(&mut self, cx: &mut Context<Self>) {
        let Some(mut wake_rx) = self.browser.take_wake_receiver() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            loop {
                // Arm before draining: an event enqueued in between must signal
                // rather than wait for the next one.
                let _ = this.update(cx, |this, _| this.browser.arm_event_wake());
                if this
                    .update(cx, |this, cx| this.drain_browser_events(cx))
                    .is_err()
                {
                    break;
                }
                if wake_rx.next().await.is_none() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Applies every queued helper event. Returns whether a repaint is needed.
    pub(in crate::features) fn drain_browser_events(&mut self, cx: &mut Context<Self>) -> bool {
        let mut dirty = false;
        let mut notice = None;
        for (_, tab) in self.browser.tabs_mut() {
            let Some(helper) = tab.helper.as_ref() else {
                continue;
            };
            // Drain first: holding the helper borrow across a mutation of the
            // tab would be a double borrow, and the events are already queued.
            let events = helper.drain_events();
            let closed = helper.is_closed();
            let evicted = helper.was_evicted();
            for event in events {
                // A shortcut the page took cannot be acted on here: this runs
                // inside a `&mut self` borrow and closing a tab or switching one
                // would re-enter it. The frame driver, which owns a window, does
                // it a moment later.
                if let nyaterm_browser::BrowserEvent::AcceleratorKey { key, modifiers } = event {
                    tab.pending_accelerators.push((key, modifiers));
                    dirty = true;
                    continue;
                }
                if let nyaterm_browser::BrowserEvent::ActionBlocked { action } = event {
                    notice = Some(t!("browser.actionBlocked", action = action).to_string());
                    dirty = true;
                    continue;
                }
                let fatal = event.is_fatal();
                dirty |= BrowserFeature::apply_event(tab, event);
                if fatal || tab.helper.is_none() {
                    break;
                }
            }
            // A helper whose pipes are gone will never report again. Drop the
            // handle so the next drive either restarts it or shows the error,
            // instead of queueing commands into a dead process.
            if closed {
                tab.helper = None;
                tab.initialized = false;
                tab.credentials_sent = false;
                tab.sync.forget();
                tab.evicted = evicted;
                if !evicted && tab.error.is_none() {
                    tab.error = Some(t!("browser.helperExited").to_string());
                }
                dirty = true;
            }
        }
        if let Some(notice) = notice {
            self.shell.set_status(notice);
        }
        if dirty {
            // The page may have redirected or been driven back; the address box
            // follows only when the user is not the one writing in it.
            self.sync_browser_addresses(cx);
            cx.notify();
        }
        dirty
    }

    /// Pushes every tab's current address into its address box.
    fn sync_browser_addresses(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<(String, String)> = self
            .browser
            .tabs()
            .map(|(id, tab)| (id.clone(), tab.url.clone()))
            .collect();
        for (id, url) in ids {
            self.sync_browser_address(&id, &url, cx);
        }
    }

    /// Workspace tab keys whose content is on screen right now.
    ///
    /// A split paints one tab per leaf and a zoomed pane paints only its own,
    /// so the focused tab is not the only one that has to be shown: a page in
    /// the pane the user is not typing into is still visible. A session tab the
    /// shell hides is not on screen even when it is its leaf's active tab.
    pub(in crate::features) fn displayed_workspace_tabs(&self) -> HashSet<String> {
        if self.shell.pane_focus_mode() {
            return self.active_workspace_tab().into_iter().collect();
        }
        let Some(root) = self.shell.terminal_window_tree_ref() else {
            return self.active_workspace_tab().into_iter().collect();
        };
        let mut keys = HashSet::new();
        collect_displayed_tab_keys(root, &mut keys);
        keys.retain(|key| match WorkspaceTabId::from_layout_key(key) {
            WorkspaceTabId::Session(id) => !self.shell.session_tab_is_hidden(&id),
            _ => true,
        });
        keys
    }

    /// Ensures every tab has a live helper and a correct viewport.
    ///
    /// Driven from the shared frame event on every platform that can parent a
    /// native webview. A Wayland build has no parent handle, so the call
    /// returns immediately there, but the driver stays type-checked.
    #[cfg_attr(
        not(any(windows, target_os = "macos", target_os = "linux")),
        allow(
            dead_code,
            reason = "platforms without native children never reach the surface driver"
        )
    )]
    pub(in crate::features) fn drive_browser_tabs(
        &mut self,
        window: &mut Window,
        obscured: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.browser.is_empty() || self.browser.shutting_down {
            return false;
        }
        // Native child windows are only supported on the main window, which is
        // the same rule the remote-desktop surfaces follow.
        if self
            .shell
            .main_window()
            .is_some_and(|main| gpui::AnyWindowHandle::from(main) != window.window_handle())
        {
            return false;
        }
        let Some(parent) = parent_window_handle(window) else {
            return false;
        };
        let scale_milli = (window.scale_factor() * 1000.).round().clamp(100., 5000.) as u32;
        let window_visible = window.is_visible() && !obscured;
        let active = self.active_workspace_tab();
        // A split paints one tab per pane, so being on screen is not the same
        // as being focused: the page in the pane the user is not typing into
        // still has to be shown.
        let displayed = self.displayed_workspace_tabs();
        // A dialog or a menu owns the keyboard while it is up, even when the
        // page stays visible underneath it on the overlay scope. Whether the
        // page is on screen and whether it takes keystrokes are two answers.
        let overlays_own_keyboard = self.overlays_own_browser_keyboard(window, cx);
        let wake = self.browser.wake_handle();
        let shutting_down = self.browser.shutting_down;
        // The live-page cap is a setting, so it is read once per frame and
        // handed to the supervisor at admission: raising it lets the next page
        // start without a restart, lowering it makes the extra ones queue.
        let live_budget = usize::from(self.settings.summary().browser_max_live_tabs).max(1);

        let ids: Vec<String> = self.browser.tabs().map(|(id, _)| id.clone()).collect();
        let mut dirty = false;
        let mut pending_commands = Vec::new();
        // Shortcuts taken from the page are acted on after the loop: switching
        // or closing a tab mutates the very map being iterated. The owning tab
        // travels with the key so the keyboard can be taken back from that page.
        let revision = crate::shortcuts::keymap_revision(cx);
        let mut shortcuts = Vec::new();
        for id in ids {
            let key = WorkspaceTabId::Browser(id.clone()).layout_key();
            let is_focused = active.as_deref() == Some(key.as_str());
            let visible = window_visible && displayed.contains(&key);
            let Some(tab) = self.browser.get_mut(&id) else {
                continue;
            };
            let now = Instant::now();
            if !is_focused {
                tab.focus_pending = false;
            }
            let pending = std::mem::take(&mut tab.pending_accelerators);
            if is_focused
                && visible
                && tab.visible
                && tab.error.is_none()
                && tab.helper.is_some()
                && (!tab.accelerator_policy_supported || tab.accelerators_revision == revision)
            {
                shortcuts.extend(
                    pending
                        .into_iter()
                        .map(|(key, modifiers)| (id.clone(), tab.instance, key, modifiers)),
                );
            }
            // Do not silently downgrade an unanswered credential read to an
            // unauthenticated navigation.
            if tab.credentials_pending
                && tab
                    .credentials_pending_since
                    .is_some_and(|since| now.duration_since(since) >= CREDENTIAL_WAIT_LIMIT)
            {
                tab.credentials_pending_since = None;
                tab.error = Some("Timed out reading browser credentials; retry to continue".into());
                dirty = true;
            }
            // A page starts only when its tab is on screen. Opening five
            // management pages at once must not start five browsers: the
            // unopened ones stay stopped until the user switches to them, and an
            // evicted one is simply one that was stopped the same way.
            let restart_allowed = visible;
            if tab.helper.is_none()
                && !shutting_down
                && tab.error.is_none()
                // A page that starts before its sign-in answer is known is a
                // page that paints `401`, then reloads once the secret lands.
                // Not starting it is the whole fix: the vault read finishes in
                // the time the helper would have spent creating its webview.
                && !tab.waits_for_credentials()
                // A configured proxy or jump host is resolved into a loopback
                // relay off the UI thread. Starting the helper before that
                // answer arrives would load the page without its route.
                && tab.proxy_ready()
                // macOS embeds in process and needs no helper component;
                // everywhere else the launch waits for the registry.
                && (tab.native.is_some() || cfg!(target_os = "macos"))
                && restart_allowed
            {
                match launch_helper(parent, &wake, &id, tab, live_budget) {
                    Ok(helper) => {
                        tab.helper = Some(helper);
                        tab.certificate = None;
                        tab.certificate_exception_supported = false;
                        tab.navigation = 0;
                        tab.initialized = false;
                        tab.credentials_sent = false;
                        // A new helper advertises its own capabilities.
                        tab.reset_login_fill();
                        tab.focus_release_supported = false;
                        tab.accelerator_policy_supported = false;
                        tab.accelerators_revision = u64::MAX;
                        tab.sync.forget();
                        tab.evicted = false;
                        // A new page has no keyboard until something focuses it.
                        tab.keyboard = false;
                        dirty = true;
                    }
                    Err(nyaterm_browser::HelperError::Budget) => {}
                    Err(message) => {
                        tab.error = Some(message.to_string());
                        dirty = true;
                    }
                }
            }
            if tab.helper.is_none() {
                continue;
            }
            // Answering a challenge needs the secret before the first request
            // leaves, so credentials go out ahead of `Initialize`.
            let credentials = (!tab.credentials_sent).then(|| {
                let stored = tab.credentials.clone();
                BrowserCommand::SetCredentials {
                    username: stored
                        .as_ref()
                        .map(|value| value.username.clone())
                        .unwrap_or_default(),
                    password: stored
                        .as_ref()
                        .map(|value| value.password.clone())
                        .unwrap_or_default(),
                }
            });
            let initialize = (!tab.initialized).then(|| BrowserCommand::Initialize {
                protocol: PROTOCOL_VERSION,
                url: tab.start_url.clone(),
                origin_url: tab.origin_url.clone(),
                rect: if tab.rect.is_empty() {
                    PLACEHOLDER_BOUNDS
                } else {
                    tab.rect
                },
                scale_milli,
            });
            // Zoom belongs to the controller, so a restarted helper needs it
            // again even when the user never touched the buttons this time.
            let zoom = initialize
                .as_ref()
                .filter(|_| tab.zoom_milli != 1000)
                .map(|_| BrowserCommand::SetZoom {
                    factor: tab.zoom_factor(),
                });
            // The helper owns the keyboard once the page is focused, so it has
            // to know which combinations belong to the application. Resend on
            // every keymap rebuild. An empty set is meaningful (hand every key
            // back to the page), but a helper that has not advertised the
            // capability never sees the foreign command.
            let accelerators = (tab.accelerator_policy_supported
                && tab.accelerators_revision != revision)
                .then(|| BrowserCommand::SetAccelerators {
                    keys: crate::shortcuts::browser_accelerators(cx),
                });
            // Event-driven: `plan_surface` returns `None` on every frame that
            // changed nothing, which is the whole point of not copying the
            // remote-desktop frame driver.
            let was_visible = tab.visible;
            let surface =
                BrowserFeature::plan_surface(tab, scale_milli, visible && tab.error.is_none(), now);
            dirty |= was_visible != tab.visible;
            // Whether the page should own the keyboard is a separate question
            // from whether it is on screen: two panes are visible at once and
            // exactly one of them takes keystrokes.
            let keyboard = next_page_keyboard(
                is_focused && !overlays_own_keyboard && tab.error.is_none(),
                tab.visible,
                tab.keyboard,
            );
            let had_keyboard = std::mem::replace(&mut tab.keyboard, keyboard);
            // A page that stops owning the keys must hand the platform keyboard
            // back before the pane in front of the user starts receiving them.
            let blur = tab.focus_release(had_keyboard, keyboard);
            // The host's handover is cross-thread and loses against a page that
            // keeps its container on screen: WebView2 hands the focus straight
            // back, so the pane the user just clicked stays deaf and the keys
            // keep landing in the page's own input. The application thread can
            // always move the keyboard to its own window, so it does that as
            // well instead of trusting the helper alone. macOS runs the page
            // in process and answers `Blur` on the main queue, so the same
            // synchronous move is what closes the window between a pane switch
            // and the next keystroke.
            #[cfg(any(windows, target_os = "macos"))]
            if had_keyboard && !keyboard {
                focus_browser_chrome(window);
            }
            let focus = tab.pending_focus_command();
            let commands: Vec<BrowserCommand> = blur
                .into_iter()
                .chain(credentials)
                .chain(initialize)
                .chain(accelerators)
                .chain(zoom)
                .chain(surface.into_iter().flat_map(|state| {
                    let bounds = BrowserCommand::SetBounds { rect: state.rect };
                    let visibility = BrowserCommand::SetVisible {
                        visible: state.visible,
                    };
                    // Preserve hide-before-resize even if the writer drains
                    // between these two nonblocking sends before coalescing.
                    if state.visible {
                        [bounds, visibility]
                    } else {
                        [visibility, bounds]
                    }
                }))
                .chain(focus)
                .collect();
            if commands.is_empty() {
                continue;
            }
            pending_commands.push((id, commands, surface, now));
        }
        #[cfg(windows)]
        {
            dirty |= self.sync_native_child_surface_scope(window, cx);
        }
        for (id, commands, surface, now) in pending_commands {
            let Some(tab) = self.browser.get_mut(&id) else {
                continue;
            };
            let Some(helper) = tab.helper.as_ref() else {
                continue;
            };
            let mut delivered = true;
            for command in commands {
                let credentials = matches!(command, BrowserCommand::SetCredentials { .. });
                let initialize = matches!(command, BrowserCommand::Initialize { .. });
                let policy = matches!(command, BrowserCommand::SetAccelerators { .. });
                let focus = matches!(command, BrowserCommand::Focus);
                if helper.send(command).is_err() {
                    delivered = false;
                    break;
                }
                if policy {
                    tab.accelerators_revision = revision;
                }
                if focus {
                    tab.focus_pending = false;
                }
                tab.credentials_sent |= credentials;
                tab.initialized |= initialize;
            }
            if delivered && let Some(surface) = surface {
                tab.sync.commit(surface, now);
            }
        }
        // A page with focus owns the keyboard, so these arrive here instead of
        // the keymap. Running the same actions keeps the shortcut behaving the
        // same whether a terminal or a web console is in front.
        for (id, instance, key, modifiers) in shortcuts {
            // Each action can switch tabs, open a modal, or replace the helper.
            // Recheck ownership even for consecutive keys in the same batch.
            if !window.is_visible()
                || obscured
                || !shortcut_source_is_active(&id, self.active_workspace_tab().as_deref())
                || revision != crate::shortcuts::keymap_revision(cx)
                || window.has_active_nya_dialog(cx)
                || nyaterm_ui::nya_popup_is_active(window, cx)
                || self.root_overlay_visibility(cx).blocks_workspace_focus()
            {
                continue;
            }
            let Some(tab) = self
                .browser
                .get(&id)
                .filter(|tab| tab.instance == instance && tab.visible && tab.helper.is_some())
            else {
                continue;
            };
            let legacy = !tab.accelerator_policy_supported;
            // The helper took this combination from the page because it is in
            // the application's owned set. Resolve it through the same keymap a
            // terminal key would use, so a rebound shortcut runs its configured
            // action here too. A combination unbound by a concurrent keymap
            // rebuild is dropped rather than guessed.
            if let Some(invocation) =
                crate::shortcuts::resolve_accelerator(key, modifiers, legacy, cx)
            {
                self.execute_shortcut_invocation(invocation, window, cx);
                // An in-place command (zoom, layout, etc.) leaves typing in
                // the page. Release only when the action actually takes focus.
                if !shortcut_source_is_active(&id, self.active_workspace_tab().as_deref())
                    || window.has_active_nya_dialog(cx)
                    || nyaterm_ui::nya_popup_is_active(window, cx)
                    || self.root_overlay_visibility(cx).blocks_workspace_focus()
                {
                    let active = self.active_workspace_tab();
                    self.browser.release_keyboards_except(active.as_deref());
                    focus_browser_chrome(window);
                    break;
                }
            }
        }
        if dirty {
            cx.notify();
        }
        dirty
    }
}

fn shortcut_source_is_active(id: &str, active: Option<&str>) -> bool {
    active.and_then(WorkspaceTabId::browser_id) == Some(id)
}

/// Whether the page should own the platform keyboard after this layout pass.
///
/// A split shows two panes at once and exactly one of them takes keystrokes,
/// so focus — not visibility — decides. A minimised window
/// keeps whatever answer it had: nothing else can take the keys then, and
/// restoring the window must not need a click in the page.
fn next_page_keyboard(is_focused: bool, window_visible: bool, had_keyboard: bool) -> bool {
    is_focused && (window_visible || had_keyboard)
}

/// Collects the active tab of every leaf, which is what each pane paints.
fn collect_displayed_tab_keys(node: &TerminalWindowNode, keys: &mut HashSet<String>) {
    match node {
        TerminalWindowNode::Leaf { active_tab_id, .. } => {
            if let Some(id) = active_tab_id.as_deref() {
                keys.insert(id.to_string());
            }
        }
        TerminalWindowNode::Split { first, second, .. } => {
            collect_displayed_tab_keys(first, keys);
            collect_displayed_tab_keys(second, keys);
        }
    }
}

/// The parent handle a webview can be parented to, if this window exposes one
/// and the platform can host native children at all.
///
/// The meaning is per platform: a `HWND` for the WebView2 helper on Windows,
/// the content `NSView` pointer for an in-process WKWebView on macOS, and the
/// content X11 window id for the reparented webkit2gtk helper on Linux.
fn parent_window_handle(window: &Window) -> Option<u64> {
    if !nyaterm_core::browser::platform_supports_embedded(nyaterm_core::browser::host_platform()) {
        return None;
    }
    let handle = raw_window_handle::HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as u64),
        RawWindowHandle::AppKit(handle) => Some(handle.ns_view.as_ptr() as u64),
        // Xlib uses c_ulong, which is 32-bit on Windows and 64-bit on Linux.
        #[allow(clippy::unnecessary_cast)]
        RawWindowHandle::Xlib(handle) => Some(handle.window as u64),
        RawWindowHandle::Xcb(handle) => Some(u64::from(handle.window.get())),
        _ => None,
    }
}

fn launch_helper(
    parent: u64,
    wake: &nyaterm_core::runtime::wake::EventWake,
    id: &str,
    tab: &BrowserTab,
    live_budget: usize,
) -> Result<BrowserHelper, nyaterm_browser::HelperError> {
    let _ = id;
    // Per-tab spawn options, shared by every host: one profile per tab (a
    // shared user data folder would tie all tabs to one browser process, and
    // the environment-level proxy and certificate flags only hold for the
    // process that created it), the connection's route, and its trust policy.
    let options = SpawnOptions {
        parent,
        user_data_dir: tab.profile.path().to_path_buf(),
        proxy: tab.proxy.clone(),
        allow_invalid_certificates: tab.allow_invalid_certificates,
        label: tab.name.clone(),
    };
    // macOS embeds WKWebView in process: an NSView cannot cross a process
    // boundary, so there is no helper executable and no native component —
    // only the profile and its lease carry over.
    #[cfg(target_os = "macos")]
    let helper = BrowserHelper::spawn_in_process_with_budget(
        options,
        Some(tab.profile.clone()),
        tab.native
            .as_ref()
            .map(|launch| launch.lease.clone())
            .unwrap_or_else(|| Arc::new(())),
        live_budget,
    )?;
    // Windows (WebView2 helper) and Linux (webkit2gtk helper) go through the
    // executable the native component registry resolved.
    #[cfg(not(target_os = "macos"))]
    let helper = {
        let launch = tab
            .native
            .as_ref()
            .ok_or(nyaterm_browser::HelperError::Closed)?;
        BrowserHelper::spawn_managed_with_budget(
            &launch.executable,
            options,
            Some(tab.profile.clone()),
            launch.lease.clone(),
            live_budget,
        )?
    };
    let wake = wake.clone();
    helper.set_waker(Arc::new(move || {
        wake.signal(nyaterm_core::runtime::wake::ANY_INTEREST);
    }));
    Ok(helper)
}

/// Takes keyboard focus back from the page's native child window.
///
/// The webview is a real native view, so the platform delivers keystrokes to it
/// even after GPUI focuses one of its own inputs. Without this, typing an
/// address or a search term lands in the page and the field looks broken.
pub(in crate::features) fn focus_browser_chrome(window: &Window) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;

        if let Some(parent) = parent_window_handle(window) {
            unsafe {
                SetFocus(parent as *mut std::ffi::c_void);
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        // The page is a subview of this window rather than a separate process,
        // so the keyboard comes back synchronously: making the content view the
        // first responder is the macOS form of `SetFocus`. A click in the
        // page's input box takes the responder without the application seeing a
        // press, so the bookkeeping that gates the protocol `Blur` can be
        // behind reality and must not be the only path here.
        if let Some(parent) = parent_window_handle(window) {
            focus_application_view(parent);
        }
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        let _ = window;
    }
}

/// Claims the window's keyboard for the application's own view.
#[cfg(target_os = "macos")]
fn focus_application_view(ns_view: u64) {
    use objc2_app_kit::{NSResponder, NSView};

    if objc2::MainThreadMarker::new().is_none() {
        return;
    }
    // SAFETY: the handle is the live content view reported by
    // `RawWindowHandle::AppKit` for this window, and AppKit runs on the main
    // thread, which the marker above just confirmed.
    let view: &NSView = unsafe { &*(ns_view as *const NSView) };
    let Some(window) = view.window() else {
        return;
    };
    window.makeFirstResponder(Some(view as &NSResponder));
}

#[cfg(test)]
mod scheduling_tests {
    use crate::features::browser::drive::{SurfaceContext, SurfaceSchedule, next_page_keyboard};

    fn visible() -> SurfaceContext {
        SurfaceContext {
            active: Some("browser-a".into()),
            visible: true,
            obscured: false,
            scale_milli: 1000,
        }
    }

    #[test]
    fn queued_shortcuts_cannot_follow_a_tab_switch() {
        use crate::models::WorkspaceTabId;
        let key = WorkspaceTabId::Browser("source".into()).layout_key();
        assert!(super::shortcut_source_is_active("source", Some(&key)));
        for other in [
            WorkspaceTabId::Browser("other".into()),
            WorkspaceTabId::Session("source".into()),
        ] {
            assert!(!super::shortcut_source_is_active(
                "source",
                Some(&other.layout_key())
            ));
        }
        assert!(!super::shortcut_source_is_active("source", None));
    }

    #[test]
    fn only_the_focused_pane_owns_the_keyboard() {
        // The focused pane with a window on screen takes the keys.
        assert!(next_page_keyboard(true, true, false));
        // A split keeps the other pane on screen without the keys.
        assert!(!next_page_keyboard(false, true, true));
        assert!(!next_page_keyboard(false, true, false));
    }

    #[test]
    fn a_minimised_window_keeps_the_keyboard_in_its_page() {
        // Minimising hides the pane while the page stays focused. Nothing else
        // can take the keys during that time, and restoring the window must keep
        // typing in the page instead of requiring a click.
        assert!(next_page_keyboard(true, false, true));
        // A page that never had the keyboard does not gain it from being hidden.
        assert!(!next_page_keyboard(true, false, false));
    }

    #[test]
    fn geometry_bursts_share_one_frame_and_idle_renders_schedule_nothing() {
        let mut schedule = SurfaceSchedule::default();
        let (token, urgent) = schedule.request(visible(), false).unwrap();
        assert!(!urgent);
        for _ in 0..1000 {
            assert!(schedule.request(visible(), true).is_none());
        }
        assert!(schedule.complete(token));
        assert!(schedule.request(visible(), false).is_none());
        assert!(schedule.request(visible(), true).is_some());
    }

    #[test]
    fn hiding_promotes_pending_geometry_without_waiting_for_a_hidden_window_frame() {
        let mut schedule = SurfaceSchedule::default();
        let (token, _) = schedule.request(visible(), false).unwrap();
        let hidden = SurfaceContext {
            visible: false,
            ..visible()
        };
        assert_eq!(schedule.request(hidden, false), Some((token, true)));
        assert!(schedule.complete(token));
        let (restored, _) = schedule.request(visible(), false).unwrap();
        assert!(
            !schedule.complete(token),
            "late old frame cannot consume the new request"
        );
        assert!(schedule.complete(restored));
    }
}
