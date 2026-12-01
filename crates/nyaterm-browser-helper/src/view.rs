//! WebView2 controller lifecycle.
//!
//! Everything here runs on the helper's UI thread. The wrapper exists so the
//! message loop in [`crate::host`] never sees a raw COM pointer: suspend/resume,
//! visibility and bounds all funnel through one place, which is also where the
//! "hidden means suspended" rule is enforced.
//!
//! Suspension matters for the product, not for tidiness: an invisible WebView2
//! keeps timers, animations and video decoding alive, so a tab the user switched
//! away from would otherwise keep a core busy.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

use nyaterm_browser::{BrowserEvent, PhysicalRect};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::take_pwstr;
use webview2_com::{
    CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, DocumentTitleChangedEventHandler,
    AcceleratorKeyPressedEventHandler, BasicAuthenticationRequestedEventHandler,
    ExecuteScriptCompletedHandler,
    HistoryChangedEventHandler, NavigationCompletedEventHandler, NavigationStartingEventHandler,
    ProcessFailedEventHandler, ServerCertificateErrorDetectedEventHandler,
    SourceChangedEventHandler,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};
use windows::core::{BOOL, HSTRING, Interface as _, PCWSTR, PWSTR};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;

use crate::emitter::Emitter;

/// Page zoom bounds. Beyond these a management UI is either unreadable or a
/// single button fills the window; both are user mistakes worth refusing.
const MIN_ZOOM: f32 = 0.25;
const MAX_ZOOM: f32 = 5.0;

/// How many times one URL may be answered with the stored credentials before
/// the challenge is cancelled.
///
/// A wrong password produces another challenge for the same URL, and answering
/// it again with the same secret would loop forever — the navigation would never
/// finish and the tab would look frozen. Two attempts cover the ordinary
/// "the device asked twice" case and still stop on a rejection.
const MAX_AUTH_ATTEMPTS: u8 = 2;

/// Identity and secret for HTTP authentication challenges.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Credentials {
    pub username: String,
    pub password: String,
}

impl Credentials {
    fn is_empty(&self) -> bool {
        self.username.is_empty() && self.password.is_empty()
    }
}

/// Everything a view needs at creation time besides its window and geometry.
pub struct ViewOptions<'a> {
    /// WebView2 profile directory, created if missing.
    pub user_data: &'a Path,
    /// Environment-level proxy, for a connection bound to a tunnel.
    pub proxy: Option<&'a str>,
    /// Leave the developer tools reachable.
    pub devtools: bool,
    /// Accept a server certificate the platform trust store rejects.
    pub allow_invalid_certificates: bool,
}

/// One live webview, bound to one container window.
pub struct View {
    controller: ICoreWebView2Controller,
    webview: ICoreWebView2,
    runtime: String,
    scale_milli: u32,
    bounds: PhysicalRect,
    visible: bool,
    suspended: bool,
    /// Read by the authentication handler on every challenge, so it can change
    /// while the page is open.
    credentials: Arc<Mutex<Credentials>>,
    /// Attempts per URL for the current navigation, shared with the navigation
    /// handler that resets them.
    auth_attempts: Arc<Mutex<HashMap<String, u8>>>,
    /// Authorities the user actually navigated to.
    ///
    /// The connection's password is only ever offered to one of these. A page can
    /// embed a cross-origin resource that answers 401 on purpose, and answering
    /// that challenge would hand the device's password to a third party.
    page_hosts: Arc<Mutex<HashSet<String>>>,
}

impl View {
    /// Creates the environment and controller, and attaches navigation events.
    pub fn create(
        window: HWND,
        options: ViewOptions<'_>,
        scale_milli: u32,
        bounds: PhysicalRect,
        emit: &Emitter,
    ) -> Result<Self, String> {
        let ViewOptions {
            user_data,
            proxy,
            devtools,
            allow_invalid_certificates,
        } = options;
        std::fs::create_dir_all(user_data).map_err(|error| {
            format!(
                "cannot create the browser profile directory ({}): {error}",
                user_data.display()
            )
        })?;
        let runtime = runtime_version();
        let environment = create_environment(user_data, proxy)?;
        let controller = create_controller(&environment, window)?;
        let webview = unsafe { controller.CoreWebView2() }
            .map_err(|error| format!("WebView2 did not expose a browser: {error}"))?;

        let mut view = Self {
            controller,
            webview,
            runtime,
            scale_milli,
            bounds,
            visible: true,
            suspended: false,
            credentials: Arc::new(Mutex::new(Credentials::default())),
            auth_attempts: Arc::new(Mutex::new(HashMap::new())),
            page_hosts: Arc::new(Mutex::new(HashSet::new())),
        };
        // A new tab is meant to be looked at, so it starts visible; the
        // application immediately corrects this if the tab is restored in the
        // background.
        view.apply_scale(scale_milli);
        view.apply_bounds(bounds);
        view.set_visible_now(true);
        view.configure_settings();
        if !devtools {
            view.restrict_settings();
        }
        view.attach_events(emit.clone())?;
        view.attach_authentication(emit.clone());
        view.attach_accelerator_keys(emit.clone());
        if allow_invalid_certificates {
            view.accept_untrusted_certificates();
        }
        Ok(view)
    }

    /// Sets what the next authentication challenge is answered with.
    ///
    /// Empty credentials mean "none": the challenge is then left to the
    /// webview, which shows its own dialog.
    pub fn set_credentials(&mut self, credentials: Credentials) {
        if let Ok(mut current) = self.credentials.lock() {
            *current = credentials;
        }
        // A new secret deserves a fresh attempt budget, otherwise a user who
        // corrects a password would be refused by the counter from the previous
        // one.
        if let Ok(mut attempts) = self.auth_attempts.lock() {
            attempts.clear();
        }
    }

    /// Answers HTTP authentication challenges with the credentials the
    /// application supplied.
    ///
    /// WebView2 raises this for Basic, Digest and NTLM, and for proxy
    /// authentication. The host here is a child window inside another
    /// application, so relying on WebView2's own challenge dialog is a promise
    /// this build cannot keep; answering the event is what makes an appliance
    /// console behind a password prompt usable at all.
    fn attach_authentication(&self, emit: Emitter) {
        let Ok(webview) = self.webview.cast::<ICoreWebView2_10>() else {
            eprintln!(
                "this WebView2 runtime has no authentication event; \
                 a page behind an HTTP password prompt will not open"
            );
            return;
        };
        let credentials = Arc::clone(&self.credentials);
        let attempts = Arc::clone(&self.auth_attempts);
        let page_hosts = Arc::clone(&self.page_hosts);
        // The page's current address decides whether an unfinished navigation is
        // still in flight, which is the one case a first load of a redirect
        // target has to be answered for.
        let page_webview = self.webview.clone();
        let mut token = 0;
        let handler =
            BasicAuthenticationRequestedEventHandler::create(Box::new(move |_sender, args| {
                let Some(args) = args else { return Ok(()) };
                // Naming the scheme is the difference between "check your
                // password" and "this device wants a domain logon, which a
                // password cannot provide". Reported before the credential
                // check, because it is true either way.
                let scheme = challenge_scheme(&read_challenge(&args));
                if !matches!(scheme.as_str(), "" | "basic" | "digest") {
                    emit.send(BrowserEvent::AuthScheme { scheme });
                }
                let stored = credentials
                    .lock()
                    .map(|current| current.clone())
                    .unwrap_or_default();
                // Nothing to answer with: leave the challenge to the webview so
                // its own dialog can appear instead of failing silently.
                if stored.is_empty() {
                    return Ok(());
                }
                let mut uri = PWSTR::null();
                let target = unsafe { args.Uri(&mut uri) }
                    .ok()
                    .map(|()| take_pwstr(uri))
                    .unwrap_or_default();
                // A challenge from another origin gets no answer: the secret
                // belongs to the console the user opened, not to whatever the
                // page decides to embed.
                if !self_owns(&page_hosts, &page_webview, &target) {
                    eprintln!("not answering an authentication challenge for {target}");
                    return Ok(());
                }
                let used = attempts
                    .lock()
                    .map(|mut seen| {
                        let count = seen.entry(target.clone()).or_insert(0);
                        *count += 1;
                        *count
                    })
                    .unwrap_or(1);
                if used > MAX_AUTH_ATTEMPTS {
                    // Answering again with the same rejected secret would loop
                    // until the navigation timed out.
                    eprintln!("the credentials for {target} were rejected; cancelling the challenge");
                    unsafe {
                        let _ = args.SetCancel(true);
                    }
                    return Ok(());
                }
                if let Ok(response) = unsafe { args.Response() } {
                    unsafe {
                        let _ = response.SetUserName(&HSTRING::from(stored.username.as_str()));
                        let _ = response.SetPassword(&HSTRING::from(stored.password.as_str()));
                    }
                }
                unsafe {
                    let _ = args.SetCancel(false);
                }
                Ok(())
            }));
        if let Err(error) = unsafe { webview.add_BasicAuthenticationRequested(&handler, &mut token) }
        {
            eprintln!("cannot answer authentication challenges: {error}");
        }
    }

    pub fn runtime(&self) -> &str {
        &self.runtime
    }

    /// Resizes the page surface. The container window is moved by the caller;
    /// this only tells the controller how much of it the page owns.
    pub fn apply_bounds(&mut self, rect: PhysicalRect) {
        let rect = rect.sanitized();
        self.bounds = rect;
        let rectangle = RECT {
            left: 0,
            top: 0,
            right: rect.width.max(0),
            bottom: rect.height.max(0),
        };
        unsafe {
            let _ = self.controller.SetBounds(rectangle);
        }
    }

    pub fn set_scale(&mut self, scale_milli: u32) {
        if self.scale_milli == scale_milli {
            return;
        }
        self.scale_milli = scale_milli;
        self.apply_scale(scale_milli);
    }

    fn apply_scale(&self, scale_milli: u32) {
        let factor = f64::from(scale_milli) / 1000.0;
        // Rasterization scale lives on the second controller revision; older
        // runtimes simply keep the system default, which is still correct, just
        // blurrier on a scaled display.
        if let Ok(controller) = self.controller.cast::<ICoreWebView2Controller3>() {
            unsafe {
                let _ = controller.SetRasterizationScale(factor);
            }
        }
    }

    /// Shows or hides the page, suspending rendering resources while hidden.
    pub fn set_visible(&mut self, visible: bool) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        self.set_visible_now(visible);
        self.set_suspended(!visible);
    }

    fn set_visible_now(&self, visible: bool) {
        unsafe {
            let _ = self.controller.SetIsVisible(visible);
        }
    }

    /// Releases or rebuilds rendering resources without tearing the page down.
    pub fn set_suspended(&mut self, suspended: bool) {
        if self.suspended == suspended {
            return;
        }
        self.suspended = suspended;
        // Older runtimes lack the suspend API; falling back to plain visibility
        // still stops the compositor, which is the part that costs CPU.
        let Ok(webview3) = self.webview.cast::<ICoreWebView2_3>() else {
            return;
        };
        unsafe {
            if suspended {
                let _ = webview3.TrySuspend(None::<&ICoreWebView2TrySuspendCompletedHandler>);
            } else {
                let _ = webview3.Resume();
            }
        }
    }

    pub fn navigate(&self, url: &str) -> Result<(), String> {
        self.remember_page_host(url);
        unsafe { self.webview.Navigate(&HSTRING::from(url)) }
            .map_err(|error| format!("cannot open {url}: {error}"))
    }

    /// Records the host of a page the user asked for.
    fn remember_page_host(&self, url: &str) {
        if let Some(host) = url_host(url)
            && let Ok(mut hosts) = self.page_hosts.lock()
        {
            hosts.insert(host.to_ascii_lowercase());
        }
    }

    pub fn go_back(&self) {
        unsafe {
            let _ = self.webview.GoBack();
        }
    }

    pub fn go_forward(&self) {
        unsafe {
            let _ = self.webview.GoForward();
        }
    }

    pub fn reload(&self) {
        unsafe {
            let _ = self.webview.Reload();
        }
    }

    pub fn stop(&self) {
        unsafe {
            let _ = self.webview.Stop();
        }
    }

    pub fn set_zoom(&self, factor: f32) {
        let factor = factor.clamp(MIN_ZOOM, MAX_ZOOM) as f64;
        unsafe {
            let _ = self.controller.SetZoomFactor(factor);
        }
    }

    /// Steps the page search and reports whether it landed on a match.
    ///
    /// `window.find` is the only search primitive a page exposes without a
    /// find-bar UI of its own; WebView2's native `Find` API needs a newer
    /// runtime than the one this host accepts, and a missing runtime must not
    /// turn into a missing feature.
    pub fn find(
        &self,
        query: &str,
        forward: bool,
        match_case: bool,
        emit: &Emitter,
    ) -> Result<(), String> {
        if query.is_empty() {
            return self.find_stop();
        }
        // Arguments: text, case sensitive, backwards, wrap around, whole word.
        let script = format!(
            "String(window.find({}, {}, {}, true, false))",
            js_string(query),
            if match_case { "true" } else { "false" },
            if forward { "false" } else { "true" },
        );
        let done = emit.clone();
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |error, result| {
            if error.is_ok() {
                // The script returns a JS string, so the callback hands back its
                // JSON encoding: `"true"` rather than a boolean.
                done.send(BrowserEvent::FindResult {
                    found: result.contains("true"),
                });
            }
            Ok(())
        }));
        unsafe { self.webview.ExecuteScript(&HSTRING::from(script), &handler) }
            .map_err(|error| format!("cannot search the page: {error}"))
    }

    /// Clears a previous search highlight by collapsing the selection.
    pub fn find_stop(&self) -> Result<(), String> {
        let script = "window.getSelection()?.removeAllRanges()";
        unsafe {
            self.webview
                .ExecuteScript(&HSTRING::from(script), &ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(()))))
        }
        .map_err(|error| format!("cannot clear the page search: {error}"))
    }

    pub fn focus(&self, window: HWND) {
        unsafe {
            let _ = SetFocus(Some(window));
            let _ = self
                .controller
                .MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        }
    }

    /// Closes the controller. WebView2 keeps browser processes alive until this
    /// runs, which is the whole reason a tab that "closed" can still show up in
    /// the task manager.
    pub fn close(&mut self) {
        unsafe {
            let _ = self.controller.Close();
        }
        self.suspended = true;
    }

    /// Settings every view gets, whatever the debug flags say.
    fn configure_settings(&self) {
        let Ok(settings) = (unsafe { self.webview.Settings() }) else {
            return;
        };
        unsafe {
            // A failed load normally paints WebView2's own "can't reach this
            // page" document. When the application retries — which it does for
            // a console that was asleep, and for a challenge it could not answer
            // yet — that document is replaced a moment later, and the user sees
            // the page reload by itself. The application draws its own failures,
            // so the built-in page only ever appears as a flicker.
            let _ = settings.SetIsBuiltInErrorPageEnabled(false);
        }
    }

    fn restrict_settings(&self) {
        let Ok(settings) = (unsafe { self.webview.Settings() }) else {
            return;
        };
        unsafe {
            let _ = settings.SetAreDevToolsEnabled(false);
        }
    }

    /// Forwards the combinations the application owns while a page has focus.
    ///
    /// A webview is a child window with its own keyboard handling, so a
    /// keystroke that reaches it never reaches the application: without this,
    /// `Ctrl+Tab` does nothing and `Ctrl+W` closes nothing, and the only way out
    /// of a page is the mouse. Only the combinations the application defines are
    /// taken — typing, IME and the page's own shortcuts must pass through.
    fn attach_accelerator_keys(&self, emit: Emitter) {
        let mut token = 0;
        let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_sender, args| {
            let Some(args) = args else { return Ok(()) };
            let mut key = 0u32;
            if unsafe { args.VirtualKey(&mut key) }.is_err() {
                return Ok(());
            }
            let mut modifiers = 0;
            unsafe {
                // The key is being pressed, so the modifiers are down right now.
                if GetKeyState(VK_CONTROL.0 as i32) < 0 {
                    modifiers |= nyaterm_browser::protocol::modifier::CTRL;
                }
                if GetKeyState(VK_SHIFT.0 as i32) < 0 {
                    modifiers |= nyaterm_browser::protocol::modifier::SHIFT;
                }
                if GetKeyState(VK_MENU.0 as i32) < 0 {
                    modifiers |= nyaterm_browser::protocol::modifier::ALT;
                }
            }
            if !application_accelerator(key, modifiers) {
                return Ok(());
            }
            // Taken, so the page never sees it: a console page would otherwise
            // open its own tab or swallow the keystroke entirely.
            unsafe {
                let _ = args.SetHandled(true);
            }
            emit.send(BrowserEvent::AcceleratorKey { key, modifiers });
            Ok(())
        }));
        if let Err(error) =
            unsafe { self.controller.add_AcceleratorKeyPressed(&handler, &mut token) }
        {
            eprintln!("cannot forward application shortcuts: {error}");
        }
    }

    /// Accepts the certificates this webview would otherwise refuse.
    ///
    /// `ServerCertificateErrorDetected` is the documented hook: it fires before
    /// the navigation is committed, and answering `ALWAYS_ALLOW` turns what
    /// would be a blank error page into the login screen of a device that only
    /// ever shipped a self-signed certificate. Best effort by design — a runtime
    /// predating WebView2 1.0.1466 has no such event, and the page then fails
    /// exactly as it would have without the setting.
    fn accept_untrusted_certificates(&self) {
        let Ok(webview) = self.webview.cast::<ICoreWebView2_14>() else {
            eprintln!(
                "this WebView2 runtime has no certificate-error event; \\
                 the page may still refuse an untrusted certificate"
            );
            return;
        };
        let mut token = 0;
        let handler =
            ServerCertificateErrorDetectedEventHandler::create(Box::new(|_sender, args| {
                let Some(args) = args else { return Ok(()) };
                let mut status = COREWEBVIEW2_WEB_ERROR_STATUS(0);
                let code = unsafe { args.ErrorStatus(&mut status) }
                    .ok()
                    .map(|()| nyaterm_browser::web_error_code(status.0))
                    .unwrap_or("certificate");
                let mut uri = PWSTR::null();
                let target = unsafe { args.RequestUri(&mut uri) }
                    .ok()
                    .map(|()| take_pwstr(uri))
                    .unwrap_or_default();
                // Worth a log line: this is the one place a certificate check is
                // deliberately skipped, so the record says where and why.
                eprintln!("accepting an untrusted certificate ({code}) for {target}");
                unsafe {
                    let _ = args.SetAction(
                        COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_ALWAYS_ALLOW,
                    );
                }
                Ok(())
            }));
        if let Err(error) = unsafe { webview.add_ServerCertificateErrorDetected(&handler, &mut token) }
        {
            eprintln!("cannot observe certificate errors: {error}");
        }
    }

    fn attach_events(&mut self, emit: Emitter) -> Result<(), String> {
        let mut token = 0;
        let title_emit = emit.clone();
        let handler = DocumentTitleChangedEventHandler::create(Box::new(move |sender, _args| {
            if let Some(sender) = sender {
                let mut title = PWSTR::null();
                if unsafe { sender.DocumentTitle(&mut title) }.is_ok() {
                    title_emit.send(BrowserEvent::TitleChanged {
                        title: take_pwstr(title),
                    });
                }
            }
            Ok(())
        }));
        unsafe { self.webview.add_DocumentTitleChanged(&handler, &mut token) }
            .map_err(|error| format!("cannot observe page titles: {error}"))?;

        let mut token = 0;
        let source_emit = emit.clone();
        // A page that redirected, or that the user navigated inside, is a page
        // whose own requests may challenge: remember where it landed.
        let source_hosts = Arc::clone(&self.page_hosts);
        let handler = SourceChangedEventHandler::create(Box::new(move |sender, _args| {
            if let Some(url) = sender.as_ref().and_then(page_source) {
                if let Some(host) = url_host(&url)
                    && let Ok(mut hosts) = source_hosts.lock()
                {
                    hosts.insert(host.to_ascii_lowercase());
                }
                source_emit.send(BrowserEvent::UrlChanged { url });
            }
            Ok(())
        }));
        unsafe { self.webview.add_SourceChanged(&handler, &mut token) }
            .map_err(|error| format!("cannot observe page addresses: {error}"))?;

        let mut token = 0;
        let starting_emit = emit.clone();
        // A navigation starts a new attempt budget: the counter only exists to
        // stop an answer loop inside one page load, not to lock a user out of a
        // page they navigate back to.
        let starting_attempts = Arc::clone(&self.auth_attempts);
        let handler = NavigationStartingEventHandler::create(Box::new(move |_sender, args| {
            let url = args
                .and_then(|args| {
                    let mut uri = PWSTR::null();
                    unsafe { args.Uri(&mut uri) }.ok().map(|()| uri)
                })
                .map(take_pwstr)
                .unwrap_or_default();
            if let Ok(mut attempts) = starting_attempts.lock() {
                attempts.clear();
            }
            starting_emit.send(BrowserEvent::LoadingStarted { url });
            Ok(())
        }));
        unsafe { self.webview.add_NavigationStarting(&handler, &mut token) }
            .map_err(|error| format!("cannot observe navigation: {error}"))?;

        let mut token = 0;
        let finished_emit = emit.clone();
        let handler = NavigationCompletedEventHandler::create(Box::new(move |sender, args| {
            let url = sender.as_ref().and_then(page_source).unwrap_or_default();
            let (success, error) = match args {
                Some(args) => {
                    let mut flag = BOOL(0);
                    let success = unsafe { args.IsSuccess(&mut flag) }.is_ok() && flag.as_bool();
                    // A named failure the application can explain, rather
                    // than the runtime's numeric status.
                    let error = if success {
                        None
                    } else {
                        let mut status = COREWEBVIEW2_WEB_ERROR_STATUS(0);
                        unsafe { args.WebErrorStatus(&mut status) }
                            .ok()
                            .map(|()| nyaterm_browser::web_error_code(status.0).to_string())
                    };
                    (success, error)
                }
                None => (false, None),
            };
            finished_emit.send(BrowserEvent::LoadingFinished { url, success, error });
            Ok(())
        }));
        unsafe { self.webview.add_NavigationCompleted(&handler, &mut token) }
            .map_err(|error| format!("cannot observe navigation results: {error}"))?;

        let mut token = 0;
        let history_emit = emit.clone();
        let handler = HistoryChangedEventHandler::create(Box::new(move |sender, _args| {
            if let Some(sender) = sender {
                let mut back = BOOL(0);
                let mut forward = BOOL(0);
                let can_back = unsafe { sender.CanGoBack(&mut back) }.is_ok() && back.as_bool();
                let can_forward =
                    unsafe { sender.CanGoForward(&mut forward) }.is_ok() && forward.as_bool();
                history_emit.send(BrowserEvent::HistoryChanged {
                    can_back,
                    can_forward,
                });
            }
            Ok(())
        }));
        unsafe { self.webview.add_HistoryChanged(&handler, &mut token) }
            .map_err(|error| format!("cannot observe page history: {error}"))?;

        let mut token = 0;
        let failed_emit = emit;
        let handler = ProcessFailedEventHandler::create(Box::new(move |_sender, args| {
            let reason = match args {
                Some(args) => {
                    let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND(0);
                    unsafe { args.ProcessFailedKind(&mut kind) }
                        .ok()
                        // A name rather than the enum's debug form: the
                        // application localizes these, and
                        // `COREWEBVIEW2_PROCESS_FAILED_KIND(0)` is not a
                        // sentence anybody can act on.
                        .map(|()| nyaterm_browser::error::process_failed_code(kind.0 as i32))
                        .unwrap_or(nyaterm_browser::error::UNKNOWN_PROCESS_EXITED)
                }
                None => nyaterm_browser::error::UNKNOWN_PROCESS_EXITED,
            };
            failed_emit.send(BrowserEvent::ProcessFailed {
                reason: reason.to_string(),
            });
            Ok(())
        }));
        unsafe { self.webview.add_ProcessFailed(&handler, &mut token) }
            .map_err(|error| format!("cannot observe page failures: {error}"))?;

        Ok(())
    }
}

/// Address of the page, read through the out-parameter getter WebView2 exposes.
fn page_source(webview: &ICoreWebView2) -> Option<String> {
    let mut source = PWSTR::null();
    unsafe { webview.Source(&mut source) }.ok()?;
    Some(take_pwstr(source))
}

/// Installed runtime version, for logs and for the editor's "degraded" notice.
fn runtime_version() -> String {
    let mut version = PWSTR::null();
    match unsafe { GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), &mut version) } {
        Ok(()) => take_pwstr(version),
        Err(_) => String::new(),
    }
}

fn create_environment(
    user_data: &Path,
    proxy: Option<&str>,
) -> Result<ICoreWebView2Environment, String> {
    let options = CoreWebView2EnvironmentOptions::default();
    if let Some(proxy) = proxy {
        // Environment-level: every page in this helper uses the tunnel, which is
        // exactly what a per-connection proxy needs and what a shared browser
        // process could not express.
        unsafe {
            options.set_additional_browser_arguments(format!("--proxy-server={proxy}"));
        }
    }
    let options: ICoreWebView2EnvironmentOptions = options.into();
    let folder = HSTRING::from(user_data.to_string_lossy().to_string());
    let (sender, receiver) = std::sync::mpsc::channel();
    CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe {
            CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &folder, &options, &handler)
                .map_err(webview2_com::Error::WindowsError)
        }),
        Box::new(move |error, environment| {
            error?;
            let environment = environment
                .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER))?;
            let _ = sender.send(environment);
            Ok(())
        }),
    )
    .map_err(describe_webview2_error)?;
    receiver
        .recv()
        .map_err(|_| "the WebView2 environment was never delivered".to_string())
}

fn create_controller(
    environment: &ICoreWebView2Environment,
    window: HWND,
) -> Result<ICoreWebView2Controller, String> {
    let (sender, receiver) = std::sync::mpsc::channel();
    let environment = environment.clone();
    CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe {
            environment
                .CreateCoreWebView2Controller(window, &handler)
                .map_err(webview2_com::Error::WindowsError)
        }),
        Box::new(move |error, controller| {
            error?;
            let controller = controller
                .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER))?;
            let _ = sender.send(controller);
            Ok(())
        }),
    )
    .map_err(describe_webview2_error)?;
    receiver
        .recv()
        .map_err(|_| "the WebView2 controller was never delivered".to_string())
}

/// Turns the WebView2 failure into something a user can act on.
///
/// The overwhelmingly common cause is a missing Evergreen runtime on a Windows
/// 10 machine that never installed Edge, so it is named explicitly instead of
/// surfacing as a bare `HRESULT`.
fn describe_webview2_error(error: webview2_com::Error) -> String {
    let text = error.to_string();
    if text.contains("0x8007") || text.to_lowercase().contains("class not registered") {
        return format!(
            "the WebView2 runtime is missing or damaged ({text}); install the Microsoft Edge WebView2 Evergreen Runtime"
        );
    }
    format!("WebView2 could not start: {text}")
}

/// Whether the application owns this keystroke while a page has focus.
///
/// A pure function so the decision is testable without a webview. Only `Ctrl`
/// combinations with no `Alt` are taken: `Alt` belongs to menus and to the page,
/// and anything without `Ctrl` is either typing or a page shortcut.
fn application_accelerator(key: u32, modifiers: u32) -> bool {
    use nyaterm_browser::protocol::modifier;
    if modifiers & modifier::CTRL == 0 || modifiers & modifier::ALT != 0 {
        return false;
    }
    // VK_TAB, VK_W.
    matches!(key, 0x09 | 0x57)
}

/// The `WWW-Authenticate` value the server sent with this challenge.
fn read_challenge(args: &ICoreWebView2BasicAuthenticationRequestedEventArgs) -> String {
    let mut challenge = PWSTR::null();
    unsafe { args.Challenge(&mut challenge) }
        .ok()
        .map(|()| take_pwstr(challenge))
        .unwrap_or_default()
}

/// The first scheme token of a `WWW-Authenticate` challenge.
///
/// `Basic realm="x"` becomes `basic`. A server may offer several schemes in one
/// header; the first is the one the browser will try, and the only one worth
/// reporting when it cannot be answered with a password.
fn challenge_scheme(challenge: &str) -> String {
    challenge
        .split(|character: char| character.is_whitespace() || character == ',')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

/// Whether a challenge target belongs to the page the user opened.
///
/// True when its authority is one this view was navigated to, and also while
/// nothing is committed yet — that is the first request of the page, which is
/// the case every console login starts from.
fn self_owns(hosts: &Mutex<HashSet<String>>, webview: &ICoreWebView2, target: &str) -> bool {
    let Some(host) = url_host(target).map(str::to_ascii_lowercase) else {
        return false;
    };
    if hosts
        .lock()
        .map(|hosts| hosts.contains(&host))
        .unwrap_or(false)
    {
        return true;
    }
    let mut source = PWSTR::null();
    let committed = unsafe { webview.Source(&mut source) }
        .ok()
        .map(|()| take_pwstr(source))
        .unwrap_or_default();
    url_host(&committed).is_none()
}

/// Host of an absolute URL, without userinfo or port.
///
/// The port is dropped on purpose. A console that redirects from `:443` to
/// `:8443` is still the device the user opened, and treating the new port as a
/// foreign origin would leave its challenge unanswered — which reaches the user
/// as "the server refused your password", the one explanation that is wrong.
fn url_host(url: &str) -> Option<&str> {
    let authority = url_authority(url)?;
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, rest)| rest);
    match host_port.rsplit_once(':') {
        // A bracketed IPv6 literal keeps its colons; only a numeric tail is a
        // port.
        Some((host, port))
            if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) =>
        {
            (!host.is_empty()).then_some(host)
        }
        _ => (!host_port.is_empty()).then_some(host_port),
    }
}

/// `host[:port]` of an absolute URL, lowercased by the caller.
fn url_authority(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    (!authority.is_empty()).then_some(authority)
}

/// Quotes a string as a JavaScript literal.
///
/// Only the escapes that actually change meaning are emitted: the script is
/// built on the helper thread and must survive a page title containing quotes,
/// backslashes or a newline without becoming a syntax error.
fn js_string(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for ch in text.chars() {
        match ch {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            ch if (ch as u32) < 0x20 => quoted.push(' '),
            ch => quoted.push(ch),
        }
    }
    quoted.push('"');
    quoted
}

#[cfg(test)]
mod tests {
    use super::{application_accelerator, url_authority, url_host};

    #[test]
    fn an_authority_is_the_host_and_port_a_challenge_can_belong_to() {
        assert_eq!(
            url_authority("https://10.11.8.60/login?next=/x"),
            Some("10.11.8.60")
        );
        assert_eq!(
            url_authority("http://console.lan:8080/"),
            Some("console.lan:8080")
        );
        // Nothing to compare against: an address that is not absolute cannot
        // belong to a page, and an empty authority would match anything.
        assert_eq!(url_authority("about:blank"), None);
        assert_eq!(url_authority("https:///path"), None);
    }

    #[test]
    fn only_the_combinations_the_application_defines_are_taken() {
        use nyaterm_browser::protocol::modifier::{ALT, CTRL, SHIFT};

        // VK_TAB with and without shift: next and previous tab.
        assert!(application_accelerator(0x09, CTRL));
        assert!(application_accelerator(0x09, CTRL | SHIFT));
        // VK_W: close the tab the user is looking at.
        assert!(application_accelerator(0x57, CTRL));

        // Everything else has to reach the page: typing, the page's own
        // shortcuts, and Alt combinations that belong to menus.
        assert!(!application_accelerator(0x09, 0));
        assert!(!application_accelerator(0x57, ALT));
        assert!(!application_accelerator(0x57, CTRL | ALT));
        assert!(!application_accelerator(0x41, CTRL), "Ctrl+A stays with the page");
        assert!(!application_accelerator(0x52, CTRL), "Ctrl+R reloads nobody's tab");
    }

    #[test]
    fn a_redirect_to_another_port_is_still_the_same_device() {
        // The console the user opened, before and after it redirects.
        assert_eq!(url_host("https://10.11.8.60/"), Some("10.11.8.60"));
        assert_eq!(
            url_host("https://10.11.8.60:8443/login"),
            Some("10.11.8.60"),
            "a different port is the same device, and its challenge must be answered"
        );
        assert_eq!(url_host("http://10.11.8.60:8080/"), Some("10.11.8.60"));
        // Userinfo never becomes part of the identity being compared.
        assert_eq!(
            url_host("https://admin@10.11.8.60/"),
            Some("10.11.8.60")
        );
        // A real third party stays a third party.
        assert_eq!(url_host("https://cdn.example.test/x"), Some("cdn.example.test"));
        // A bracketed IPv6 literal is not a host with a port.
        assert_eq!(url_host("https://[::1]:8443/"), Some("[::1]"));
        assert_eq!(url_host("about:blank"), None);
    }
}
