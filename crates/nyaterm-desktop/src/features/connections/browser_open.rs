use gpui::Context;
use nyaterm_core::SavedConnection;
use nyaterm_core::browser::{BrowserOpenMode, browser_url_host, normalize_browser_url};
use rust_i18n::t;

use crate::features::NyaTermApp;
use crate::features::browser::BrowserFeature;
use crate::features::runtime_jobs::await_blocking_job;
use crate::features::session::SavedConnectionStartOptions;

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
        if let Some(message) = self.browser_configuration_error(connection) {
            self.report_browser_open_failure(connection, &message, options, cx);
            return true;
        }
        if requested == BrowserOpenMode::Embedded && !cfg!(windows) {
            self.report_browser_open_failure(
                connection,
                "Embedded browser requires Windows",
                options,
                cx,
            );
            return true;
        }
        if BrowserFeature::resolve_mode(requested) == BrowserOpenMode::Embedded {
            self.open_browser_embedded(connection, &normalized, options, cx);
            return true;
        }
        if connection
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
                .is_some_and(|name| !name.is_empty())
        {
            self.report_browser_open_failure(connection, "External browser cannot apply connection authentication, proxy or certificate settings", options, cx);
            return true;
        }
        // Shell launching must not run on the UI thread. `ShellExecuteW` waits
        // for the shell to resolve the association — and it pumps messages while
        // it does, so a queued GPUI event can run *inside* the application borrow
        // this click handler already holds, which aborts the process. The mstsc
        // path has always gone through the blocking pool for the same reason.
        let host = browser_url_host(&normalized)
            .unwrap_or(normalized.as_str())
            .to_string();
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
                this.finish_browser_open(request_id, name, host, result, cx);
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
        if connection
            .network
            .as_ref()
            .is_some_and(|n| n.proxy_jump_id.is_some())
        {
            return Some("Browser SSH jump routing is not supported".into());
        }
        if let Some(id) = connection
            .network
            .as_ref()
            .and_then(|n| n.proxy_id.as_deref())
        {
            let Some(proxy) = self.tunnel_state.proxies().iter().find(|p| p.id == id) else {
                return Some("Configured browser proxy no longer exists".into());
            };
            if proxy.password.is_some()
                || proxy.password_id.is_some()
                || proxy.username.as_ref().is_some_and(|v| !v.is_empty())
                || proxy.command.is_some()
            {
                return Some(
                    "Authenticated or command-based browser proxies are not supported".into(),
                );
            }
            if !matches!(
                proxy.protocol.as_str(),
                "socks5" | "socks5h" | "socks4" | "http" | "https"
            ) {
                return Some("Unsupported browser proxy protocol".into());
            }
        }
        None
    }

    /// Applies the outcome of handing an address to the system browser.
    fn finish_browser_open(
        &mut self,
        request_id: Option<String>,
        name: String,
        host: String,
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
                self.shell
                    .set_status(t!("connection.browserOpened", host = host).to_string());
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
