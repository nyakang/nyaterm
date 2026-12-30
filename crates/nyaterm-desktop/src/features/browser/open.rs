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
use nyaterm_i18n::t;
use nyaterm_store::StoreDomain;
use nyaterm_ui::{NyaInputEvent, NyaInputState};

use crate::features::NyaTermApp;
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
        let _ = (id, remove_profile);
        drop(helper); // The supervisor owns reaping and holds the profile lease.
    }

    /// Keeps every open page named after its connection.
    ///
    /// The catalog is the authority on a connection's name; a tab only caches it
    /// so a strip paint needs no lookup. A rename has to reach the tabs that
    /// already exist, otherwise the strip keeps the old name until the page is
    /// reopened. The tab id is the connection id, so the lookup is exact.
    pub(in crate::features) fn sync_browser_tab_names(&mut self, cx: &mut Context<Self>) {
        if self.browser.is_empty() {
            return;
        }
        let catalog = &self.connection_state;
        let changed = self
            .browser
            .sync_names(|id| catalog.connection_by_id(id).map(|conn| conn.name.clone()));
        if changed {
            cx.notify();
        }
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
            // The certificate policy is part of the connection, so a page that
            // was saved for an appliance console loads on the first try instead
            // of showing an error page the user has to retry past.
            let allow_invalid_certificates = connection.config.browser_allow_invalid_certificates();
            self.browser.open(&connection.id, &connection.name, url);
            if let Some(tab) = self.browser.get_mut(&connection.id) {
                tab.allow_invalid_certificates = allow_invalid_certificates;
                // An unavailable engine may fall back only before any protected
                // connection has started. Never bypass a route or auth failure.
                tab.external_fallback_allowed = !connection
                    .network
                    .as_ref()
                    .is_some_and(|n| n.proxy_id.is_some() || n.proxy_jump_id.is_some())
                    && !connection.auth.as_ref().is_some_and(|a| a.mode != "none")
                    && !connection
                        .config
                        .browser_username()
                        .is_some_and(|u| !u.is_empty());
            }
            self.install_browser_inputs(&connection.id, cx);
            // A configured proxy or jump host becomes a private loopback relay.
            // The helper waits for it: starting the page before the route is
            // known would load it directly, silently ignoring the setting.
            self.prepare_browser_proxy(&connection.id, connection, false, cx);
        }
        // Web consoles sit behind an HTTP password prompt often enough that the
        // credentials belong to opening the tab, not to a separate step.
        if self
            .browser
            .get(&connection.id)
            .is_some_and(|tab| tab.helper.is_none())
        {
            self.resolve_browser_credentials(&connection.id, connection, cx);
        }
        // macOS embeds WKWebView in process: there is no helper component to
        // resolve, and asking the registry would report a missing artifact.
        if !cfg!(target_os = "macos") {
            self.request_browser_component(&connection.id, cx);
        }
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

    pub(in crate::features) fn request_browser_component(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.browser.get_mut(id) else {
            return;
        };
        if tab.native.is_some() || tab.native_pending {
            return;
        }
        tab.native_pending = true;
        let instance = tab.instance;
        let valid_id = id.to_string();
        let target = id.to_string();
        self.ensure_native_component(
            nyaterm_core::plugins::native::NativeComponentId::Browser,
            move |app| {
                app.browser
                    .get(&valid_id)
                    .is_some_and(|tab| tab.instance == instance)
            },
            move |app, result, cx| {
                let Some(tab) = app
                    .browser
                    .get_mut(&target)
                    .filter(|tab| tab.instance == instance)
                else {
                    return;
                };
                tab.native_pending = false;
                match result {
                    Ok(launch) if !cfg!(target_os = "linux") => tab.native = Some(launch),
                    Ok(launch) => {
                        tab.native_pending = true;
                        let task = app.blocking_jobs.submit_task("browser-runtime-probe", move |_| {
                            (nyaterm_browser::runtime::probe(&launch.executable), launch)
                        });
                        cx.spawn(async move |this, cx| {
                            let result = crate::features::runtime_jobs::await_blocking_job(task).await;
                            let _ = this.update(cx, |app, cx| {
                                let Some(tab) = app.browser.get_mut(&target).filter(|tab| tab.instance == instance) else { return; };
                                tab.native_pending = false;
                                match result {
                                    Ok((nyaterm_browser::runtime::Availability::Ready, launch)) => tab.native = Some(launch),
                                    Ok((nyaterm_browser::runtime::Availability::MissingRuntime, _)) => app.browser_runtime_unavailable(&target, cx),
                                    _ => tab.error = Some("Browser helper is incompatible or did not answer the runtime probe".into()),
                                }
                                cx.notify();
                            });
                        }).detach();
                    }
                    Err(error) if cfg!(target_os = "linux") && component_is_unavailable(error.code) => app.browser_runtime_unavailable(&target, cx),
                    Err(error) => tab.error = Some(error.to_string()),
                }
                cx.notify();
            },
            cx,
        );
    }

    fn browser_runtime_unavailable(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(tab) = self.browser.get_mut(id) else {
            return;
        };
        if tab.error.is_some() {
            return;
        }
        if !tab.external_fallback_allowed
            || tab.relay_failed
            || tab.proxy_fingerprint.is_some()
            || tab.credentials_pending
            || tab.credentials.is_some()
        {
            tab.error = Some("Embedded browser is unavailable; install a compatible Browser component and GTK3/WebKitGTK 4.1 runtime".into());
            return;
        }
        let instance = tab.instance;
        let url = tab.start_url.clone();
        tab.native_pending = true;
        let id = id.to_string();
        let task = self
            .blocking_jobs
            .submit_task("browser-external-fallback", move |_| {
                crate::platform::external::open_url(&url)
            });
        cx.spawn(async move |this, cx| {
            let result = crate::features::runtime_jobs::await_blocking_job(task).await;
            let _ = this.update(cx, |app, cx| {
                let Some(tab) = app.browser.get_mut(&id).filter(|tab| tab.instance == instance) else { return; };
                tab.native_pending = false;
                match result {
                    Ok(Ok(())) => {
                        app.close_browser_tab(&id, cx);
                        let message = "Embedded browser is unavailable on this system; opened in the system browser. NyaTerm certificate settings do not apply.".to_string();
                        app.shell.set_status(message.clone());
                        app.notify_operation("browser-connection", nyaterm_ui::notification::NyaNotificationKind::Warning, message, cx);
                    }
                    Ok(Err(error)) | Err(error) => tab.error = Some(error),
                }
                cx.notify();
            });
        }).detach();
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
        self.request_browser_focus(id);
        cx.notify();
    }

    pub(in crate::features) fn request_browser_focus(&mut self, id: &str) -> bool {
        let Some(tab) = self.browser.get_mut(id) else {
            return false;
        };
        tab.focus_pending = true;
        tab.helper.is_some()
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
        let instance = self.browser.get(id).map(|tab| tab.instance);
        cx.subscribe(&address, move |app, _, event: &NyaInputEvent, cx| {
            let NyaInputEvent::Submitted(text) = event else {
                return;
            };
            if app.browser.get(&address_id).map(|tab| tab.instance) == instance {
                app.navigate_browser_tab(&address_id, text, cx);
            }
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
    /// redirect that was already in flight. An empty address is never written:
    /// a failed load reports one, and the box must keep the page the user was
    /// trying to reach.
    pub(in crate::features) fn sync_browser_address(
        &mut self,
        id: &str,
        url: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.browser.get_mut(id) else {
            return;
        };
        if url.is_empty() || tab.address_shown == url {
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
            let instance = self.browser.get(id).map(|tab| tab.instance);
            cx.subscribe(&find, move |app, _, event: &NyaInputEvent, cx| {
                if let NyaInputEvent::Submitted(text) = event
                    && app.browser.get(&find_id).map(|tab| tab.instance) == instance
                {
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
        let Some(tab) = self.browser.get_mut(id) else {
            return;
        };
        if tab.helper.is_none()
            && let Some(url) = connection.config.browser_url()
            && let Ok(url) = normalize_browser_url(url)
        {
            tab.origin_url = url;
        }
        tab.credential_generation = tab.credential_generation.wrapping_add(1);
        let token = (tab.instance, tab.generation, tab.credential_generation);
        if connection
            .auth
            .as_ref()
            .is_none_or(|auth| auth.mode != "password")
        {
            self.apply_browser_credentials(id, None, cx);
            return;
        }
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
        if connection
            .auth
            .as_ref()
            .is_some_and(|auth| !crate::features::browser::credentials::uses_account_password(auth))
        {
            self.apply_browser_credentials(id, None, cx);
            if let Some(tab) = self.browser.get_mut(id) {
                tab.error = Some(t!("browser.credentialsUnavailable").to_string());
            }
            return;
        }
        let Some(account_id) = account_id else {
            self.apply_browser_credentials(id, None, cx);
            return;
        };
        // Reuse the direct-password username rule while the account secret is
        // read off-thread. When following the account, its decrypted non-empty
        // username takes precedence over this catalog/connection fallback.
        let initial_username = browser_login_username(connection, account_username.as_deref());
        let follow_account = connection
            .auth
            .as_ref()
            .is_some_and(|auth| auth.follows_account_username());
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
                if !this.browser.get(&callback_target).is_some_and(|tab| {
                    (tab.instance, tab.generation, tab.credential_generation) == token
                }) {
                    return;
                }
                let mut username = initial_username;
                let password = match event.outcome {
                    Ok(Some(entry)) => {
                        if follow_account && !entry.username.trim().is_empty() {
                            username = entry.username.trim().to_string();
                        }
                        entry
                            .password
                            .map(|secret| secret.expose_secret().to_string())
                            .filter(|password| !password.is_empty())
                    }
                    // A missing or unreadable secret is the same answer as "no
                    // credentials": the page keeps its own prompt.
                    Ok(None) | Err(_) => None,
                };
                let credentials = password
                    .filter(|_| !username.is_empty())
                    .map(|password| BrowserCredentials { username, password });
                let unavailable = credentials.is_none();
                this.apply_browser_credentials(&callback_target, credentials, cx);
                if unavailable && let Some(tab) = this.browser.get_mut(&callback_target) {
                    tab.error = Some(t!("browser.credentialsUnavailable").to_string());
                }
            },
            cx,
        );
        if !queued {
            // Submission failure cannot authorize unauthenticated startup.
            self.apply_browser_credentials(&target, None, cx);
            if let Some(tab) = self.browser.get_mut(&target) {
                tab.error = Some(t!("browser.credentialsUnavailable").to_string());
            }
        }
    }

    /// Hands the tab the credentials it should answer with.
    ///
    /// The helper receives the answer on the next frame. No navigation is
    /// retried automatically when a credential read completes.
    fn apply_browser_credentials(
        &mut self,
        id: &str,
        credentials: Option<BrowserCredentials>,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.browser.get_mut(id) {
            tab.settle_credentials(credentials);
        }
        self.ensure_presentation_clock(cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests;

fn component_is_unavailable(code: nyaterm_core::plugins::ErrorCode) -> bool {
    matches!(
        code,
        nyaterm_core::plugins::ErrorCode::Incompatible
            | nyaterm_core::plugins::ErrorCode::NativeCatalogUnavailable
    )
}

#[cfg(test)]
mod availability_tests {
    use super::component_is_unavailable;
    use nyaterm_core::plugins::ErrorCode;

    #[test]
    fn verification_network_and_user_cancellation_never_allow_external_fallback() {
        for code in [
            ErrorCode::InvalidManifest,
            ErrorCode::PermissionDenied,
            ErrorCode::NativeNetwork,
            ErrorCode::Io,
            ErrorCode::Cancelled,
            ErrorCode::Disabled,
            ErrorCode::NotFound,
        ] {
            assert!(!component_is_unavailable(code));
        }
        assert!(component_is_unavailable(ErrorCode::Incompatible));
        assert!(component_is_unavailable(
            ErrorCode::NativeCatalogUnavailable
        ));
    }
}
