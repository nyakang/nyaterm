//! Opening, focusing and closing browser tabs.
//!
//! A browser tab is not a session: there is no transport, no credential handoff
//! and nothing to restore at startup. It behaves like a note or a file-manager
//! tab — a workspace tab with its own viewer — which is why it follows the same
//! layout path instead of the session start pipeline.

use gpui::{AppContext as _, Context};
use nyaterm_browser::{BrowserCommand, BrowserHelper};
use nyaterm_core::SavedConnection;
use nyaterm_core::browser::normalize_browser_url;
use nyaterm_store::StoreDomain;
use nyaterm_ui::{NyaInputEvent, NyaInputState};
use rust_i18n::t;

use crate::features::NyaTermApp;
use crate::features::browser::BrowserFeature;
use crate::features::browser::CredentialOutcome;
use crate::features::browser::MAX_EMBEDDED_TABS;
use crate::features::browser::credentials::{
    BrowserCredentials, browser_login_username, credentials_without_vault,
};
use crate::models::{NavItem, WorkspaceTabId};

impl NyaTermApp {
    /// Hands a helper to the blocking pool for teardown.
    ///
    /// `BrowserHelper::shutdown` waits for the webview's controller to close and
    /// its browser processes to exit — tens to hundreds of milliseconds that a
    /// close click must not spend frozen. The pool does the wait on a worker
    /// thread while the UI returns immediately; the tab's layout is already gone
    /// by the time the helper is dropped there, so nothing points at a window
    /// that is being torn down.
    pub(in crate::features) fn retire_browser_helper(
        &self,
        id: &str,
        helper: BrowserHelper,
        remove_profile: bool,
    ) {
        // The closure owns the helper, so `shutdown` runs on exactly one path:
        // on a worker thread when the pool takes the job, or synchronously here
        // (via the closure being dropped) when the pool is already shutting
        // down — which is application exit, where waiting is correct.
        let profile = BrowserFeature::profile_dir(id);
        let _ = self
            .blocking_jobs
            .submit_detached("browser-helper-retire", move |_| {
                drop(helper);
                // Only for a tab that is gone for good: a retry or eviction
                // reuses the same directory moments later, and deleting it
                // under a webview that is starting would pull its profile out
                // from under it. Evicted tabs get their space back at the
                // next startup sweep instead.
                if remove_profile {
                    // The processes are gone, so the cache is reclaimable.
                    // Best effort: a straggling handle only delays the space
                    // to the next sweep.
                    let _ = std::fs::remove_dir_all(profile);
                }
            });
    }

    /// Ensures a browser tab exists for this connection and gives it focus.
    ///
    /// Re-opening the same connection focuses its tab: two webviews on one
    /// management page would double both the memory cost and the login prompts.
    pub(in crate::features) fn open_browser_tab(
        &mut self,
        connection: &SavedConnection,
        url: &str,
        cx: &mut Context<Self>,
    ) {
        if self.browser.shutting_down {
            return;
        }
        let key = WorkspaceTabId::Browser(connection.id.clone()).layout_key();
        if self.browser.get(&connection.id).is_none() {
            let proxy = self.browser_proxy_for(connection);
            // The certificate policy is part of the connection, so a page that
            // was saved for an appliance console loads on the first try instead
            // of showing an error page the user has to retry past.
            let allow_invalid_certificates = connection.config.browser_allow_invalid_certificates();
            self.enforce_browser_budget(&connection.id, cx);
            self.browser.open(&connection.id, &connection.name, url);
            if let Some(tab) = self.browser.get_mut(&connection.id) {
                tab.proxy = proxy;
                tab.allow_invalid_certificates = allow_invalid_certificates;
            }
            self.install_browser_inputs(&connection.id, cx);
            // A jump host is an SSH connection, and an embedded page cannot use
            // one until a tunnel has been started and its port handed over.
            // Saying so is the difference between "not wired yet" and "my proxy
            // setting is broken".
            let network = connection.network.as_ref();
            if network
                .and_then(|network| network.proxy_id.as_deref())
                .is_none()
                && network
                    .and_then(|network| network.proxy_jump_id.as_ref())
                    .is_some()
            {
                self.shell
                    .set_status(t!("browser.jumpHostNotUsedForPages").to_string());
            }
        }
        // Web consoles sit behind an HTTP password prompt often enough that the
        // credentials belong to opening the tab, not to a separate step.
        self.resolve_browser_credentials(&connection.id, connection, cx);
        // The helper is spawned from the frame clock, not from this click: only
        // a layout pass knows where the viewport is. Without arming the clock
        // here, a browser-only window had no tick and the tab stayed empty.
        self.ensure_presentation_clock(cx);
        self.shell.show_workspace();
        if self.workspace_tab_ids().contains(&key) {
            self.activate_workspace_tab(&key, cx);
            return;
        }
        self.ensure_terminal_windows_root();
        if let Some(mut tree) = self.shell.terminal_window_tree() {
            let group = self
                .active_workspace_tab()
                .as_deref()
                .and_then(|active| tree.leaf_for_tab(active))
                .map(str::to_string)
                .or_else(|| tree.first_leaf_id());
            tree.ensure_tab(&key, group.as_deref());
            self.shell.restore_terminal_window_tree(Some(tree));
        }
        self.activate_workspace_tab(&key, cx);
        self.persist_open_tabs();
    }

    /// Focuses a browser tab and hands keyboard focus to the page.
    pub(in crate::features) fn activate_browser_tab(&mut self, id: &str, cx: &mut Context<Self>) {
        let key = WorkspaceTabId::Browser(id.to_string()).layout_key();
        if let Some(tab) = self.browser.get_mut(id) {
            // Recency is what budget eviction orders by, so it has to follow the
            // user rather than the order tabs were opened in.
            tab.last_active = std::time::Instant::now();
            // An evicted page starts again on the next layout pass; clearing the
            // flag here is what asks for that, and it keeps the eviction reason
            // from outliving the eviction.
            tab.evicted = false;
        }
        self.session.clear_active_start_selection();
        self.shell.workspace.focused_group = self.shell.sync_terminal_windows_active_tab(&key);
        self.shell.set_pane_focus_mode(false);
        self.shell.navigation.selected_nav = NavItem::Workspace;
        self.shell.request_session_tab_scroll_into_view();
        self.close_action_link_menu(cx);
        // Typing must reach the page. Without this the keystrokes stay in a
        // terminal that is no longer visible, which reads as "the browser tab is
        // frozen".
        if let Some(tab) = self.browser.get(id)
            && let Some(helper) = tab.helper.as_ref()
        {
            let _ = helper.send(BrowserCommand::Focus);
        }
        cx.notify();
    }

    /// Closes a browser tab and its helper.
    ///
    /// The helper's teardown runs on a worker thread; dropping it here would
    /// block the UI while the webview's controller and browser processes wind
    /// down. The layout removal is what makes the tab disappear, and it is
    /// immediate.
    pub(in crate::features) fn close_browser_tab(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(mut tab) = self.browser.remove(id)
            && let Some(helper) = tab.helper.take()
        {
            // The tab is gone for good, so its profile can go with it.
            self.retire_browser_helper(id, helper, true);
        }
        let key = WorkspaceTabId::Browser(id.to_string()).layout_key();
        self.remove_browser_layout(&key, cx);
        cx.notify();
    }

    fn remove_browser_layout(&mut self, key: &str, cx: &mut Context<Self>) {
        let active = self.active_workspace_tab();
        if let Some(mut tree) = self.shell.terminal_window_tree() {
            self.shell
                .restore_terminal_window_tree(tree.remove_tab(key));
        }
        if active.as_deref() == Some(key) {
            if let Some(next) = self.workspace_tab_ids().first().cloned() {
                self.activate_workspace_tab(&next, cx);
            } else {
                self.shell.workspace.focused_group = None;
            }
        }
    }

    /// Shuts every browser down. Called from the application shutdown path so no
    /// webview outlives the window.
    pub(in crate::features) fn shutdown_browser_tabs(&mut self) {
        if self.browser.is_empty() {
            return;
        }
        // Collect the layout keys before the tabs are dropped, otherwise there is
        // nothing left to name the tabs that have to leave the strip.
        let keys = self.browser.tab_keys();
        self.browser.shutdown_all();
        if let Some(tree) = self.shell.terminal_window_tree() {
            let mut remaining = Some(tree);
            for key in keys {
                remaining = remaining.and_then(|mut node| node.remove_tab(&key));
            }
            self.shell.restore_terminal_window_tree(remaining);
        }
    }

    /// Creates the address and find boxes for a tab and routes their events.
    ///
    /// The boxes live on the tab instead of being rebuilt per frame: a text
    /// input owns the caret, the selection and the IME composition, so throwing
    /// it away on every repaint would make typing lose characters.
    fn install_browser_inputs(&mut self, id: &str, cx: &mut Context<Self>) {
        let address_seed = self
            .browser
            .get(id)
            .map(|tab| tab.url.clone())
            .unwrap_or_default();
        let address = cx.new(|cx| {
            NyaInputState::new(cx, address_seed.clone())
                .submit_on_enter(true)
                .placeholder(t!("browser.addressPlaceholder"))
        });
        let address_id = id.to_string();
        cx.subscribe(&address, move |app, _, event: &NyaInputEvent, cx| {
            let NyaInputEvent::Submitted(text) = event else {
                return;
            };
            app.navigate_browser_tab(&address_id, text, cx);
        })
        .detach();
        if let Some(tab) = self.browser.get_mut(id) {
            tab.address = Some(address);
            tab.address_shown = tab.url.clone();
        }
    }

    /// Replaces the page address after a navigation.
    ///
    /// The box is only rewritten when it still shows the address it was given:
    /// a user who is halfway through typing must not have the line replaced by a
    /// redirect that was already in flight.
    pub(in crate::features) fn sync_browser_address(
        &mut self,
        id: &str,
        url: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.browser.get_mut(id) else {
            return;
        };
        if tab.address_shown == url {
            return;
        }
        tab.address_shown = url.to_string();
        if let Some(address) = tab.address.clone() {
            address.update(cx, |input, cx| input.set_content_silent(url, cx));
        }
    }

    /// Navigates to what the user typed, or reports why it cannot be opened.
    pub(in crate::features) fn navigate_browser_tab(
        &mut self,
        id: &str,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        let normalized = match normalize_browser_url(text) {
            Ok(url) => url,
            Err(error) => {
                self.shell.set_status(
                    t!("browser.addressInvalid", error = error.to_string()).to_string(),
                );
                cx.notify();
                return;
            }
        };
        if let Some(tab) = self.browser.get_mut(id) {
            tab.start_url = normalized.clone();
            tab.address_shown = normalized.clone();
            tab.error = None;
            // Typing an address is the user's own retry; a scheduled one would
            // replace the page they just asked for.
            tab.auth_retry_pending = false;
            tab.auth_retry_at = None;
        }
        self.send_browser_command(id, BrowserCommand::Navigate { url: normalized }, cx);
    }

    /// Steps the page zoom and tells the helper.
    pub(in crate::features) fn zoom_browser_tab(
        &mut self,
        id: &str,
        step: i32,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.browser.get_mut(id) else {
            return;
        };
        let next = if step == 0 {
            1000
        } else {
            (tab.zoom_milli as i32 + step * 100).max(0) as u32
        };
        if !tab.set_zoom_milli(next) {
            return;
        }
        let factor = tab.zoom_factor();
        self.send_browser_command(id, BrowserCommand::SetZoom { factor }, cx);
    }

    /// Opens or closes the find bar, focusing it when it appears.
    pub(in crate::features) fn toggle_browser_find(&mut self, id: &str, cx: &mut Context<Self>) {
        let query_seed = self
            .browser
            .get(id)
            .map(|tab| tab.find_query.clone())
            .unwrap_or_default();
        let Some(tab) = self.browser.get_mut(id) else {
            return;
        };
        if tab.find_visible {
            tab.find_visible = false;
            self.send_browser_command(id, BrowserCommand::FindStop, cx);
            return;
        }
        tab.find_visible = true;
        tab.find_found = None;
        if tab.find_input.is_none() {
            let find = cx.new(|cx| {
                NyaInputState::new(cx, query_seed)
                    .submit_on_enter(true)
                    .placeholder(t!("browser.findPlaceholder"))
            });
            let find_id = id.to_string();
            cx.subscribe(&find, move |app, _, event: &NyaInputEvent, cx| {
                if let NyaInputEvent::Submitted(text) = event {
                    app.find_in_browser_tab(&find_id, text, true, cx);
                }
            })
            .detach();
            if let Some(tab) = self.browser.get_mut(id) {
                tab.find_input = Some(find);
            }
        }
        cx.notify();
    }

    /// Runs one search step in the page.
    pub(in crate::features) fn find_in_browser_tab(
        &mut self,
        id: &str,
        query: &str,
        forward: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.browser.get_mut(id) else {
            return;
        };
        if query.is_empty() {
            tab.find_found = None;
            self.send_browser_command(id, BrowserCommand::FindStop, cx);
            return;
        }
        tab.find_query = query.to_string();
        self.send_browser_command(
            id,
            BrowserCommand::Find {
                query: query.to_string(),
                forward,
                match_case: false,
            },
            cx,
        );
    }

    /// Stops the least recently used page when the budget is already spent.
    ///
    /// Eviction keeps the tab: only the helper goes away, so the strip, the
    /// address and the search box survive and the page reloads on return.
    fn enforce_browser_budget(&mut self, opening: &str, cx: &mut Context<Self>) {
        let active = self.active_workspace_tab();
        let active_id =
            active
                .as_deref()
                .and_then(|key| match WorkspaceTabId::from_layout_key(key) {
                    WorkspaceTabId::Browser(id) => Some(id),
                    _ => None,
                });
        if self.browser.usage().open < MAX_EMBEDDED_TABS {
            return;
        }
        let Some(victim) = self.browser.eviction_candidate(active_id.as_deref()) else {
            // Every other page is on screen; the new tab still opens and the
            // budget is exceeded rather than shutting something the user sees.
            return;
        };
        if victim == opening {
            return;
        }
        if let Some(mut tab) = self.browser.remove(&victim) {
            if let Some(helper) = tab.helper.take() {
                self.retire_browser_helper(&victim, helper, false);
            }
            tab.helper = None;
            tab.initialized = false;
            tab.evicted = true;
            tab.sync.forget();
            self.browser.restore(victim, tab);
        }
        self.shell
            .set_status(t!("browser.budgetEvicted").to_string());
        cx.notify();
    }

    /// The proxy a browser connection is bound to, if any.
    ///
    /// The same entry that routes an SSH or SPICE session routes the page, so a
    /// management UI on a private network needs no second configuration. The URL
    /// stays untouched: Chromium sends the origin-form request through the proxy,
    /// which is what keeps a proxied page's own links inside the tunnel.
    pub(in crate::features) fn browser_proxy_for(
        &self,
        connection: &SavedConnection,
    ) -> Option<String> {
        let proxy_id = connection.network.as_ref()?.proxy_id.as_deref()?;
        let proxy = self
            .tunnel_state
            .proxies()
            .iter()
            .find(|proxy| proxy.id == proxy_id)?;
        let scheme = match proxy.protocol.as_str() {
            "socks5" | "socks5h" => "socks5",
            "socks4" => "socks4",
            _ => "http",
        };
        Some(format!("{scheme}://{}:{}", proxy.host, proxy.port))
    }

    /// Works out what the page answers an HTTP authentication challenge with.
    ///
    /// A secret stored on the connection is used straight away; a linked saved
    /// account is read from the vault, because the in-memory catalog keeps
    /// passwords encrypted and a store read must not run on this thread.
    pub(in crate::features) fn resolve_browser_credentials(
        &mut self,
        id: &str,
        connection: &SavedConnection,
        cx: &mut Context<Self>,
    ) {
        let account_id = connection
            .auth
            .as_ref()
            .and_then(|auth| auth.saved_account_id())
            .map(str::to_string);
        let account_username = account_id
            .as_deref()
            .and_then(|account_id| {
                self.security
                    .passwords()
                    .iter()
                    .find(|entry| entry.id == account_id)
            })
            .map(|entry| entry.username.clone());
        if let Some(credentials) =
            credentials_without_vault(connection, account_username.as_deref())
        {
            self.apply_browser_credentials(id, Some(credentials), cx);
            return;
        }
        let Some(account_id) = account_id else {
            self.apply_browser_credentials(id, None, cx);
            return;
        };
        // The connection named no secret of its own, so the account's is the
        // only candidate — and only the vault can decrypt it.
        //
        // The identity has to come from the same place as the secret. Pairing
        // the connection's username with the account's password is a mismatch
        // the server can only answer with `401`, and it looks exactly like a
        // wrong password from here — which is why the account's username wins
        // whenever its password is the one being used.
        let username = account_username
            .as_deref()
            .map(str::trim)
            .filter(|username| !username.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| browser_login_username(connection, None));
        let target = id.to_string();
        let callback_target = target.clone();
        // Marked before the request so a frame cannot start the page in
        // between; the answer clears it either way.
        if let Some(tab) = self.browser.get_mut(id) {
            tab.await_credentials();
        }
        let queued = self.submit_store_request(
            0,
            nyaterm_store::store_request(StoreDomain::Security, move |store| {
                store.load_decrypted_password_by_id(&account_id)
            }),
            move |this, event, cx| {
                let password = match event.outcome {
                    Ok(Some(entry)) => entry
                        .password
                        .map(|secret| secret.expose_secret().to_string())
                        .filter(|password| !password.is_empty()),
                    // A missing or unreadable secret is the same answer as "no
                    // credentials": the page keeps its own prompt.
                    Ok(None) | Err(_) => None,
                };
                let credentials =
                    password.map(|password| BrowserCredentials { username, password });
                this.apply_browser_credentials(&callback_target, credentials, cx);
            },
            cx,
        );
        if !queued {
            // The request never reached the store, so no reply is coming. The
            // tab has to be allowed to start without credentials instead of
            // waiting on an answer that was never asked for.
            self.apply_browser_credentials(&target, None, cx);
        }
    }

    /// Hands the tab the credentials it should answer with.
    ///
    /// The helper is told on the next frame, so this only records the answer —
    /// plus asks for the page again when a challenge already failed for want of
    /// it, which is the case when the secret came from the vault.
    fn apply_browser_credentials(
        &mut self,
        id: &str,
        credentials: Option<BrowserCredentials>,
        cx: &mut Context<Self>,
    ) {
        let reload = {
            let Some(tab) = self.browser.get_mut(id) else {
                return;
            };
            match tab.settle_credentials(credentials) {
                CredentialOutcome::Reload => {
                    tab.error = None;
                    tab.loading = true;
                    // The address is about to be asked for again with the secret
                    // in hand; a retry left over from the failure that made this
                    // necessary would only ask a second time.
                    tab.auth_retry_pending = false;
                    tab.auth_retry_at = None;
                    Some(tab.url.clone())
                }
                CredentialOutcome::Settled => None,
            }
        };
        // A frame clock has to be ticking for the tab to be started or reloaded;
        // the tab may have outlived the one that opened it.
        self.ensure_presentation_clock(cx);
        let Some(url) = reload else {
            cx.notify();
            return;
        };
        // The failed navigation left an error page behind; asking for the
        // address again is what presents the challenge a second time, now with
        // an answer ready.
        self.send_browser_command(id, BrowserCommand::Navigate { url }, cx);
    }
}
