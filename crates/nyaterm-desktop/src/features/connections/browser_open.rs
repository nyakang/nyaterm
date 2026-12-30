use gpui::Context;
use nyaterm_core::SavedConnection;
use nyaterm_core::browser::{BrowserOpenMode, browser_url_host, normalize_browser_url};
use nyaterm_i18n::t;

use crate::features::NyaTermApp;
use crate::features::browser::BrowserFeature;
use crate::features::runtime_jobs::await_blocking_job;
use crate::features::session::SavedConnectionStartOptions;

enum ExternalBrowserNotice {
    None,
    LimitedSettings,
    UnsupportedProxy,
}

impl NyaTermApp {
    /// Opens a browser connection, embedded or external, as the policy decides.
    ///
    /// No session is created either way: a browser connection has no transport,
    /// no credential handoff and nothing to restore. The embedded route adds a
    /// workspace tab that owns a helper process; the external route hands the URL
    /// to the system browser and returns immediately.
    ///
    /// `last_used_at` is deliberately left alone here; the caller owns list
    /// ordering concerns.
    pub(in crate::features) fn open_browser_connection(
        &mut self,
        connection: &SavedConnection,
        options: &SavedConnectionStartOptions,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(raw) = connection.config.browser_url() else {
            return false;
        };
        // The stored value was validated on save, but it can also arrive from an
        // import or a newer build, so the open path checks it again rather than
        // trusting the database.
        let normalized = match normalize_browser_url(raw) {
            Ok(url) => url,
            Err(error) => {
                self.report_browser_open_failure(connection, &error.to_string(), options, cx);
                return true;
            }
        };
        let requested = match &connection.config {
            nyaterm_core::ConnectionType::Browser { open_mode, .. } => {
                BrowserOpenMode::from_stored(open_mode)
            }
            _ => BrowserOpenMode::Auto,
        };
        // Any saved proxy or jump reference counts: a platform without a
        // per-webview proxy API cannot apply either, so the answer is still
        // "the system browser", and the connection must not be refused by a
        // validation that only makes sense for an embedded page.
        let proxy_configured = connection
            .network
            .as_ref()
            .is_some_and(|network| network.proxy_id.is_some() || network.proxy_jump_id.is_some());
        let (resolved, proxy_fallback) =
            BrowserFeature::resolve_mode_with_proxy(requested, proxy_configured);
        if resolved == BrowserOpenMode::Embedded {
            // The helper applies authentication, proxy and certificate trust on
            // the connection's behalf, so their configuration has to be sound.
            if let Some(message) = self.browser_configuration_error(connection) {
                self.report_browser_open_failure(connection, &message, options, cx);
                return true;
            }
            self.open_browser_embedded(connection, &normalized, options, cx);
            return true;
        }
        // The system browser answers its own authentication prompts, shows its
        // own certificate warning and reaches the address directly, so a
        // connection with auth, proxy or trust settings still opens — those
        // settings just cannot follow the page out there. That is a
        // degradation worth reporting, not a reason to refuse the open: the
        // address bar of the app is not the only way to reach a device, and a
        // hard block turned "open in browser" into a dead end for exactly the
        // connections that carry saved credentials.
        let limited = connection
            .network
            .as_ref()
            .is_some_and(|n| n.proxy_id.is_some() || n.proxy_jump_id.is_some())
            || connection
                .auth
                .as_ref()
                .is_some_and(|auth| auth.mode != "none")
            || connection.config.browser_allow_invalid_certificates()
            || connection
                .config
                .browser_username()
                .is_some_and(|name| !name.is_empty());
        // Shell launching must not run on the UI thread. `ShellExecuteW` waits
        // for the shell to resolve the association — and it pumps messages while
        // it does, so a queued GPUI event can run *inside* the application borrow
        // this click handler already holds, which aborts the process. The mstsc
        // path has always gone through the blocking pool for the same reason.
        let host = browser_url_host(&normalized)
            .unwrap_or(normalized.as_str())
            .to_string();
        let notice = if proxy_fallback {
            ExternalBrowserNotice::UnsupportedProxy
        } else if limited {
            ExternalBrowserNotice::LimitedSettings
        } else {
            ExternalBrowserNotice::None
        };
        let name = connection.name.clone();
        let request_id = options.request_id.clone();
        let url = normalized.clone();
        let task = self.blocking_jobs.submit_task("browser-open", move |_| {
            crate::platform::external::open_url(&url)
        });
        cx.spawn(async move |this, cx| {
            let result = match await_blocking_job(task).await {
                Ok(result) => result,
                Err(error) => Err(error),
            };
            let _ = this.update(cx, |this, cx| {
                this.finish_browser_open(request_id, name, host, notice, result, cx);
            });
        })
        .detach();
        true
    }

    pub(in crate::features) fn browser_configuration_error(
        &self,
        connection: &SavedConnection,
    ) -> Option<String> {
        if connection
            .auth
            .as_ref()
            .is_some_and(|auth| !matches!(auth.mode.as_str(), "none" | "password"))
        {
            return Some("Browser supports HTTP password authentication only".into());
        }
        // Authenticated proxies, ProxyCommand and SSH jump hosts are all routed
        // through the tab's loopback relay, so none of them is a configuration
        // error anymore. Only an entry that cannot be resolved or dialed at all
        // is rejected here; the relay's own startup errors are shown on the tab.
        if let Some(id) = connection
            .network
            .as_ref()
            .and_then(|n| n.proxy_id.as_deref())
        {
            let Some(proxy) = self.tunnel_state.proxies().iter().find(|p| p.id == id) else {
                return Some("Configured browser proxy no longer exists".into());
            };
            if let Err(error) = nyaterm_core::browser::browser_proxy_routable(proxy) {
                return Some(error.to_string());
            }
        }
        None
    }

    /// Applies the outcome of handing an address to the system browser.
    ///
    /// The notice distinguishes settings that cannot follow the page from an
    /// unsupported proxy that forced the external open.
    fn finish_browser_open(
        &mut self,
        request_id: Option<String>,
        name: String,
        host: String,
        notice: ExternalBrowserNotice,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => {
                // The browser is the result, so the pending start request has
                // done its job: drop it, or its "connecting" entry never leaves
                // the tab strip.
                if let Some(request_id) = request_id.as_ref() {
                    self.session.complete_start_preparation(request_id);
                }
                self.settle_session_start_tab_placements_if_idle();
                let warning = match notice {
                    ExternalBrowserNotice::None => None,
                    ExternalBrowserNotice::LimitedSettings => {
                        Some(t!("connection.browserExternalLimited").to_string())
                    }
                    ExternalBrowserNotice::UnsupportedProxy => {
                        Some(t!("connection.browserProxyExternalFallback").to_string())
                    }
                };
                if let Some(message) = warning {
                    self.shell.set_status(message.clone());
                    self.notify_operation(
                        "browser-connection",
                        nyaterm_ui::notification::NyaNotificationKind::Warning,
                        message,
                        cx,
                    );
                } else {
                    self.shell
                        .set_status(t!("connection.browserOpened", host = host).to_string());
                }
            }
            Err(error) => {
                let message = t!(
                    "connection.browserOpenFailed",
                    name = name.as_str(),
                    error = error
                )
                .to_string();
                self.shell.set_status(message.clone());
                self.notify_operation(
                    "browser-connection",
                    nyaterm_ui::notification::NyaNotificationKind::Error,
                    message,
                    cx,
                );
            }
        }
        cx.notify();
    }

    /// Opens the connection inside a NyaTerm tab.
    ///
    /// The helper itself starts on the next layout pass, because only then is the
    /// parent window handle available; this call only creates the tab and starts
    /// the event drain that turns helper messages into repaints.
    fn open_browser_embedded(
        &mut self,
        connection: &SavedConnection,
        url: &str,
        options: &SavedConnectionStartOptions,
        cx: &mut Context<Self>,
    ) {
        if let Some(request_id) = options.request_id.as_ref() {
            self.session.complete_start_preparation(request_id);
        }
        self.open_browser_tab(connection, url, cx);
        self.start_browser_event_drain(cx);
        self.settle_session_start_tab_placements_if_idle();
        self.shell.set_status(
            t!("connection.browserOpened", host = connection.name.as_str()).to_string(),
        );
        cx.notify();
    }

    fn report_browser_open_failure(
        &mut self,
        connection: &SavedConnection,
        error: &str,
        options: &SavedConnectionStartOptions,
        cx: &mut Context<Self>,
    ) {
        let message = t!(
            "connection.browserOpenFailed",
            name = connection.name.as_str(),
            error = error
        )
        .to_string();
        self.fail_start_preparation(options, message.clone(), cx);
        self.shell.set_status(message.clone());
        self.notify_operation(
            "browser-connection",
            nyaterm_ui::notification::NyaNotificationKind::Error,
            message,
            cx,
        );
        cx.notify();
    }
}
