//! In-process WKWebView host for macOS.
//!
//! An NSView cannot be shared between processes, so the helper executable
//! architecture (a WebView2 child window on Windows, a webkit2gtk window
//! reparented over X11 on Linux) does not translate: the webview has to live
//! inside the application process. This module keeps the same wire contract —
//! the same [`BrowserCommand`] stream in, the same [`BrowserEvent`] stream
//! out — so the supervisor, the profile lease, the tab budget and the frame
//! driver do not care which engine answered.
//!
//! Threading: WebKit objects must only be touched from the main thread, which
//! GPUI already owns. The supervisor worker thread stays off the main thread
//! and runs every command through `dispatch_get_main_queue` with
//! `exec_sync`, which keeps command application ordered without extra state.
//! Delegate callbacks fire on the main thread and push events straight into
//! the shared queue. A wedged main run loop therefore surfaces as watchdog
//! silence exactly like a wedged helper process would.
//!
//! Not ported: `AcceleratorKey` (macOS shortcut conventions differ, and the
//! application menu keeps working through the responder chain while the page
//! is focused).

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use block2::Block;
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSView, NSWindow};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{
    NSArray, NSError, NSProcessInfo, NSString, NSURL, NSURLAuthenticationChallenge, NSURLCredential,
    NSURLCredentialPersistence, NSURLRequest, NSURLSessionAuthChallengeDisposition, NSUUID,
};
use objc2_security::{SecCertificate, SecTrust};
use objc2_web_kit::{
    WKFindConfiguration, WKNavigation, WKNavigationAction, WKNavigationActionPolicy,
    WKNavigationDelegate, WKNavigationResponse, WKNavigationResponsePolicy, WKWebView,
    WKWebViewConfiguration, WKWebsiteDataStore,
};

use crate::error as web_error;
use crate::process::EventQueue;
use crate::protocol::{
    BrowserCommand, BrowserEvent, PhysicalRect, PROTOCOL_VERSION,
};

// Network failure names the shared vocabulary spells out only inside
// `ALL_CODES`; local aliases keep the mapping below readable.
const TIMEOUT: &str = "timeout";
const HOST_NAME_NOT_RESOLVED: &str = "host_name_not_resolved";
const CANNOT_CONNECT: &str = "cannot_connect";
const DISCONNECTED: &str = "disconnected";
const REDIRECT_FAILED: &str = "redirect_failed";
const SERVER_UNREACHABLE: &str = "server_unreachable";
const UNEXPECTED_ERROR: &str = "unexpected_error";

/// Everything the main thread and the worker thread share. The delegate reads
/// this on the main thread; the worker writes credentials and trust decisions
/// before dispatching commands.
struct Shared {
    events: Arc<EventQueue>,
    credentials: Mutex<Option<(String, String)>>,
    trusted: Mutex<HashSet<(String, String)>>,
    allow_invalid_certificates: bool,
    /// The saved connection origin. A challenge from anywhere else is never
    /// answered with the stored secret — the same rule the WebView2 helper
    /// applies, because a rogue frame must not harvest the vault secret.
    origin: Mutex<Option<nyaterm_native_protocol::browser::policy::Origin>>,
    navigation: AtomicU64,
}

/// Delegate state.
struct DelegateState {
    shared: Arc<Shared>,
    /// The address of the most recent navigation action. Provisional
    /// navigation carries no URL, so `LoadingStarted` reports this one.
    last_action: Mutex<Option<String>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DelegateState]
    struct NavigationDelegate;

    unsafe impl NSObjectProtocol for NavigationDelegate {}

    unsafe impl WKNavigationDelegate for NavigationDelegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        unsafe fn decide_policy(
            &self,
            _webview: &WKWebView,
            action: &WKNavigationAction,
            handler: &Block<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            if let Some(url) = request_url(action) {
                *self.ivars().last_action.lock().unwrap() = Some(url);
            }
            handler.call((WKNavigationActionPolicy::Allow,));
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        unsafe fn decide_response_policy(
            &self,
            _webview: &WKWebView,
            _response: &WKNavigationResponse,
            handler: &Block<dyn Fn(WKNavigationResponsePolicy)>,
        ) {
            handler.call((WKNavigationResponsePolicy::Allow,));
        }

        #[unsafe(method(webView:didStartProvisionalNavigation:))]
        unsafe fn did_start(&self, webview: &WKWebView, _navigation: &WKNavigation) {
            let shared = &self.ivars().shared;
            let url = self.ivars().last_action.lock().unwrap().clone();
            let navigation = shared.navigation.fetch_add(1, Ordering::AcqRel) + 1;
            shared.events.push(BrowserEvent::LoadingStarted {
                url: url.unwrap_or_default(),
                navigation,
            });
            push_history(shared, webview);
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        unsafe fn did_commit(&self, webview: &WKWebView, navigation: &WKNavigation) {
            let shared = &self.ivars().shared;
            let navigation_id = shared.navigation.load(Ordering::Acquire).max(1);
            if let Some(url) = webview_url(webview) {
                shared.events.push(BrowserEvent::UrlChanged { url });
            }
            shared.events.push(BrowserEvent::LoadingFinished {
                navigation: navigation_id,
                url: webview_url(webview).unwrap_or_default(),
                success: true,
                error: None,
            });
            push_history(shared, webview);
            if let Some(title) = webview_title(webview) {
                shared.events.push(BrowserEvent::TitleChanged { title });
            }
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        unsafe fn did_fail(
            &self,
            webview: &WKWebView,
            navigation: &WKNavigation,
            error: &NSError,
        ) {
            let shared = &self.ivars().shared;
            shared.events.push(BrowserEvent::LoadingFinished {
                navigation: shared.navigation.load(Ordering::Acquire).max(1),
                url: webview_url(webview).unwrap_or_default(),
                success: false,
                error: Some(map_error(error)),
            });
            push_history(shared, webview);
            let _ = navigation;
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        unsafe fn did_fail_provisional(
            &self,
            _webview: &WKWebView,
            _navigation: &WKNavigation,
            error: &NSError,
        ) {
            let shared = &self.ivars().shared;
            shared.events.push(BrowserEvent::LoadingFinished {
                navigation: shared.navigation.load(Ordering::Acquire).max(1),
                url: self
                    .ivars()
                    .last_action
                    .lock()
                    .unwrap()
                    .clone()
                    .unwrap_or_default(),
                success: false,
                error: Some(map_error(error)),
            });
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        unsafe fn did_finish(&self, webview: &WKWebView, _navigation: &WKNavigation) {
            let shared = &self.ivars().shared;
            let url = webview_url(webview).unwrap_or_default();
            shared.events.push(BrowserEvent::LoadingFinished {
                navigation: shared.navigation.load(Ordering::Acquire).max(1),
                url: url.clone(),
                success: true,
                error: None,
            });
            if let Some(title) = webview_title(webview) {
                shared.events.push(BrowserEvent::TitleChanged { title });
            }
            push_history(shared, webview);
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        unsafe fn process_did_terminate(&self, _webview: &WKWebView) {
            self.ivars().shared.events.push(BrowserEvent::ProcessFailed {
                reason: web_error::RENDER_PROCESS_EXITED.to_string(),
            });
        }

        #[unsafe(method(webView:didReceiveAuthenticationChallenge:completionHandler:))]
        unsafe fn did_receive_challenge(
            &self,
            _webview: &WKWebView,
            challenge: &NSURLAuthenticationChallenge,
            handler: &Block<dyn Fn(NSURLSessionAuthChallengeDisposition, *mut NSURLCredential)>,
        ) {
            unsafe { answer_challenge(self.ivars(), challenge, handler) };
        }
    }
);

fn request_url(action: &WKNavigationAction) -> Option<String> {
    let request: Retained<NSURLRequest> = unsafe { msg_send![action, request] };
    let url: Option<Retained<NSURL>> = unsafe { msg_send![&request, URL] };
    url.and_then(|url| url.absoluteString()).map(|s| s.to_string())
}

fn webview_url(webview: &WKWebView) -> Option<String> {
    let url: Option<Retained<NSURL>> = unsafe { msg_send![webview, URL] };
    url.and_then(|url| url.absoluteString()).map(|s| s.to_string())
}

fn webview_title(webview: &WKWebView) -> Option<String> {
    let title: Option<Retained<NSString>> = unsafe { msg_send![webview, title] };
    title.map(|title| title.to_string())
}

fn push_history(shared: &Arc<Shared>, webview: &WKWebView) {
    let can_back: bool = unsafe { msg_send![webview, canGoBack] };
    let can_forward: bool = unsafe { msg_send![webview, canGoForward] };
    shared.events.push(BrowserEvent::HistoryChanged {
        can_back,
        can_forward,
    });
}

/// Maps a WebKit navigation failure onto the shared error vocabulary, so the
/// desktop's failure copy and transient-retry policy behave identically to
/// Windows.
fn map_error(error: &NSError) -> String {
    let domain = error.domain().to_string();
    let code = error.code();
    if domain == "NSURLErrorDomain" {
        match code {
            -1001 => TIMEOUT,
            -1003 | -1006 => HOST_NAME_NOT_RESOLVED,
            -1004 => CANNOT_CONNECT,
            -1005 => DISCONNECTED,
            -1007 => REDIRECT_FAILED,
            -1009 => SERVER_UNREACHABLE,
            // The user cancelled our auth answer, or the challenge was
            // rejected: from the page's point of view this is a missing
            // credential, not a mystery.
            -1012 => web_error::AUTHENTICATION_REQUIRED,
            -1206..=-1200 => web_error::CERTIFICATE_INVALID,
            _ => UNEXPECTED_ERROR,
        }
        .to_string()
    } else {
        web_error::UNKNOWN.to_string()
    }
}

/// Answers one authentication challenge, mirroring the WebView2 helper:
/// stored credentials go only to the saved origin, server-trust failures
/// become a certificate decision, and schemes a password cannot answer are
/// reported instead of failing mysteriously.
unsafe fn answer_challenge(
    state: &DelegateState,
    challenge: &NSURLAuthenticationChallenge,
    handler: &Block<dyn Fn(NSURLSessionAuthChallengeDisposition, *mut NSURLCredential)>,
) {
    use NSURLSessionAuthChallengeDisposition as Disposition;

    let shared = &state.shared;
    let space = challenge.protectionSpace();
    let method = space.authenticationMethod().to_string();

    // Server trust: decide with the stored acceptance, then continue with a
    // trust credential so the page loads past the appliance certificate.
    if method == "NSURLAuthenticationMethodServerTrust" {
        let trust: Option<Retained<SecTrust>> = unsafe { msg_send![&*space, serverTrust] };
        let Some(trust) = trust else {
            handler.call((Disposition::PerformDefaultHandling, std::ptr::null_mut()));
            return;
        };
        let evaluated = {
            let mut error: *mut objc2_core_foundation::CFError = std::ptr::null_mut();
            unsafe { trust.evaluate_with_error(&mut error) }
        };
        if evaluated {
            handler.call((Disposition::PerformDefaultHandling, std::ptr::null_mut()));
            return;
        }
        let origin = shared.origin.lock().unwrap().clone();
        let fingerprint = leaf_fingerprint(&trust);
        let (Some(origin), Some(fingerprint)) = (origin, fingerprint) else {
            handler.call((Disposition::CancelAuthenticationChallenge, std::ptr::null_mut()));
            return;
        };
        let accepted = shared.allow_invalid_certificates
            || shared
                .trusted
                .lock()
                .unwrap()
                .contains(&(origin.as_str().to_string(), fingerprint.clone()));
        if accepted {
            let credential: Retained<NSURLCredential> =
                unsafe { msg_send![NSURLCredential::class(), credentialForTrust: &*trust] };
            let ptr = Retained::as_ptr(&credential) as *mut NSURLCredential;
            handler.call((Disposition::UseCredential, ptr));
        } else {
            shared.events.push(BrowserEvent::CertificateRejected {
                origin: origin.as_str().to_string(),
                fingerprint,
            });
            handler.call((Disposition::CancelAuthenticationChallenge, std::ptr::null_mut()));
        }
        return;
    }

    // HTTP authentication: Basic and Digest answer from the stored secret when
    // the challenge comes from the saved origin. Everything else — NTLM,
    // Negotiate, client certificates — is reported, never answered blindly.
    let target = state.last_action.lock().unwrap().clone();
    let matches_origin = shared
        .origin
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|origin| target.as_deref().is_some_and(|t| origin.allows(t)));
    let credentials = shared.credentials.lock().unwrap().clone();
    let answerable = matches!(
        method.as_str(),
        "NSURLAuthenticationMethodHTTPBasic" | "NSURLAuthenticationMethodHTTPDigest"
    ) && matches_origin
        && credentials.is_some();
    if answerable {
        let (user, password) = credentials.unwrap();
        let credential = NSURLCredential::credentialWithUser_password_persistence(
            &NSString::from_str(&user),
            &NSString::from_str(&password),
            NSURLCredentialPersistence::ForSession,
        );
        let ptr = Retained::as_ptr(&credential) as *mut NSURLCredential;
        handler.call((Disposition::UseCredential, ptr));
        return;
    }
    if matches!(
        method.as_str(),
        "NSURLAuthenticationMethodNTLM" | "NSURLAuthenticationMethodNegotiate"
    ) {
        shared.events.push(BrowserEvent::AuthScheme {
            scheme: method
                .trim_start_matches("NSURLAuthenticationMethod")
                .to_string(),
        });
    }
    // No stored answer: cancel so the navigation fails with an authentication
    // error instead of silently hanging the load.
    handler.call((Disposition::CancelAuthenticationChallenge, std::ptr::null_mut()));
}

/// SHA-256 of the leaf certificate's DER encoding — the same fingerprint the
/// WebView2 helper reports and the desktop compares.
fn leaf_fingerprint(trust: &SecTrust) -> Option<String> {
    use sha2::{Digest, Sha256};

    unsafe {
        let chain = trust.certificate_chain()?;
        let leaf = chain.value_at_index(0).cast::<SecCertificate>();
        let leaf: &SecCertificate = leaf.as_ref()?;
        let data = leaf.data();
        let bytes = std::slice::from_raw_parts(data.byte_ptr().cast::<u8>(), data.length() as usize);
        Some(
            Sha256::digest(bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
        )
    }
}

pub(crate) fn os_major_version() -> i64 {
    NSProcessInfo::processInfo().operatingSystemVersion().majorVersion as i64
}

/// Per-tab persistence, keyed by the profile directory this spawn was given.
/// Custom data stores exist from macOS 14; older systems get a non-persistent
/// store, which still works, it only forgets cookies between restarts.
fn data_store_for(profile: &std::path::Path, mtm: MainThreadMarker) -> Retained<WKWebsiteDataStore> {
    use sha2::{Digest, Sha256};
    if os_major_version() < 14 {
        return unsafe { WKWebsiteDataStore::nonPersistentDataStore(mtm) };
    }
    let digest = Sha256::digest(profile.to_string_lossy().as_bytes());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let identifier = NSUUID::from_bytes(bytes);
    unsafe { WKWebsiteDataStore::dataStoreForIdentifier(&identifier, mtm) }
}

// The Network.framework C API behind `WKWebsiteDataStore.proxyConfigurations`
// (macOS 14+). WebKit's property takes an array of these configuration
// objects, and each is a Core Foundation object following the create rule, so
// every pointer returned here is released through a `Retained`.
#[link(name = "Network", kind = "framework")]
unsafe extern "C" {
    fn nw_endpoint_create_host(
        hostname: *const std::ffi::c_char,
        port: *const std::ffi::c_char,
    ) -> *mut AnyObject;
    /// A `NULL` TLS option list means the proxy itself is reached over
    /// cleartext HTTP — which is exactly what the loopback relay is.
    fn nw_proxy_config_create_http_connect(
        proxy_endpoint: *mut AnyObject,
        proxy_tls_options: *mut AnyObject,
    ) -> *mut AnyObject;
}

/// Routes the page through the tab's loopback relay via the per-data-store
/// proxy configuration macOS 14 added to `WKWebsiteDataStore`.
///
/// The relay address is the only proxy the engine is ever told about: no
/// credentials, no upstream endpoint, no command. Older systems have no such
/// API, and the desktop refuses to open a proxied connection embedded there —
/// so reaching this function with a proxy on one is a wiring bug that fails
/// the tab rather than loading the page directly.
fn apply_webview_proxy(store: &WKWebsiteDataStore, proxy: &str) -> Result<(), String> {
    if os_major_version() < 14 {
        return Err(format!(
            "this macOS ({}) cannot route an embedded page through a proxy",
            os_major_version()
        ));
    }
    let (host, port) = crate::process::parse_relay_endpoint(proxy)?;
    let host = std::ffi::CString::new(host).map_err(|_| "proxy host contained a NUL")?;
    let port = std::ffi::CString::new(port.to_string())
        .map_err(|_| "proxy port contained a NUL")?;
    unsafe {
        let endpoint = nw_endpoint_create_host(host.as_ptr(), port.as_ptr());
        if endpoint.is_null() {
            return Err(format!("the relay endpoint {host:?}:{port:?} was rejected"));
        }
        let endpoint = Retained::from_raw(endpoint.cast::<AnyObject>())
            .ok_or("the relay endpoint was a null object")?;
        let config = nw_proxy_config_create_http_connect(
            Retained::as_ptr(&endpoint) as *mut AnyObject,
            std::ptr::null_mut(),
        );
        if config.is_null() {
            return Err("the relay proxy configuration could not be built".into());
        }
        let config = Retained::from_raw(config.cast::<AnyObject>())
            .ok_or("the relay proxy configuration was a null object")?;
        let array = NSArray::arrayWithObject(&*config);
        let _: () = msg_send![store, setProxyConfigurations: &*array];
        // `endpoint` and `config` release their create-rule references here;
        // the array and the data store hold their own retains.
    }
    Ok(())
}

/// All WebKit state, wrapped in a `MainThreadOnly` box so the worker thread
/// can refer to it across dispatch boundaries without ever moving a
/// `Retained`.
struct MainHost {
    parent: Retained<NSView>,
    webview: Retained<WKWebView>,
    #[allow(dead_code)]
    delegate: Retained<ProtocolObject<dyn WKNavigationDelegate>>,
    shared: Arc<Shared>,
    scale_milli: core::cell::Cell<u32>,
}

impl MainHost {
    /// The webview frame for one viewport rectangle, in points and with the
    /// parent's coordinate system resolved (AppKit is bottom-left unless the
    /// view is flipped).
    fn frame(&self, rect: &PhysicalRect) -> CGRect {
        let scale = (self.scale_milli.get() as f64 / 1000.0).max(0.1);
        let parent_frame = self.parent.frame();
        let width = rect.width as f64 / scale;
        let height = rect.height as f64 / scale;
        let x = rect.x as f64 / scale;
        let y = rect.y as f64 / scale;
        let y = if self.parent.isFlipped() {
            y
        } else {
            parent_frame.size.height - y - height
        };
        CGRect {
            origin: CGPoint::new(x, y),
            size: CGSize::new(width, height),
        }
    }

    fn load(&self, url: &str) {
        let target = NSString::from_str(url);
        let parsed: Option<Retained<NSURL>> =
            unsafe { msg_send![NSURL::class(), URLWithString: &*target] };
        let Some(url) = parsed else {
            self.shared.events.push(BrowserEvent::LoadingFinished {
                navigation: self.shared.navigation.load(Ordering::Acquire),
                url: url.to_string(),
                success: false,
                error: Some(web_error::UNKNOWN.to_string()),
            });
            return;
        };
        let request = NSURLRequest::requestWithURL(&url);
        let _: () = unsafe { msg_send![&*self.webview, loadRequest: &*request] };
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = MainHost]
    struct HostBox;

    unsafe impl NSObjectProtocol for HostBox {}
);

/// Creates the webview on the main thread and returns the pointer the worker
/// thread keeps across dispatch boundaries.
///
/// Called with `exec_sync` before the worker loop starts: the frame driver
/// only starts pages for visible tabs, so the main run loop is pumping here.
pub(crate) fn create(options: &crate::process::SpawnOptions, events: Arc<EventQueue>) -> usize {
    let mut result: Option<Result<usize, String>> = None;
    let events_for_main = events.clone();
    DispatchQueue::main().exec_sync(|| {
        result = Some(unsafe { create_on_main(options, events_for_main) });
    });
    let result = result.expect("exec_sync always runs the closure");
    match result {
        Ok(pointer) => pointer,
        Err(message) => {
            events.push(BrowserEvent::Fatal {
                code: "webview".into(),
                message,
            });
            0
        }
    }
}

unsafe fn create_on_main(
    options: &crate::process::SpawnOptions,
    events: Arc<EventQueue>,
) -> Result<usize, String> {
    unsafe {
    let mtm = MainThreadMarker::new().ok_or("the main thread marker was unavailable")?;
    let parent: Retained<NSView> = Retained::retain(options.parent as *mut NSView)
        .ok_or("the parent view handle was not a live NSView")?;
    if options.parent == 0 {
        return Err("an in-process webview needs a parent view".into());
    }

    let shared = Arc::new(Shared {
        events,
        credentials: Mutex::new(None),
        trusted: Mutex::new(HashSet::new()),
        allow_invalid_certificates: options.allow_invalid_certificates,
        origin: Mutex::new(None),
        navigation: AtomicU64::new(0),
    });

    let config = WKWebViewConfiguration::new(mtm);
    let store = data_store_for(&options.user_data_dir, mtm);
    if let Some(proxy) = options.proxy.as_deref().filter(|p| !p.trim().is_empty()) {
        // Failing here reports a fatal tab error instead of loading the page
        // without its route — a direct connection is never an acceptable
        // answer to "this page was configured to use a proxy".
        apply_webview_proxy(&store, proxy)?;
    }
    config.setWebsiteDataStore(&store);
    let frame = CGRect {
        origin: CGPoint::new(0.0, 0.0),
        size: CGSize::new(0.0, 0.0),
    };
    let webview =
        WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), frame, &config);

    let delegate = NavigationDelegate::alloc(mtm).set_ivars(DelegateState {
        shared: shared.clone(),
        last_action: Mutex::new(None),
    });
    let delegate: Retained<NavigationDelegate> = { msg_send![super(delegate), init] };
    let delegate: Retained<ProtocolObject<dyn WKNavigationDelegate>> =
        Retained::cast_unchecked(delegate);
    webview.setNavigationDelegate(Some(&delegate));

    // A child webview is positioned over the owner's scene but starts hidden:
    // the frame driver reveals it only once the tab claims visibility, and a
    // hidden webview must not activate the application.
    webview.setHidden(true);
    parent.addSubview(&webview);

    let host = MainHost {
        parent,
        webview,
        delegate,
        shared,
        scale_milli: core::cell::Cell::new(1000),
    };
    let boxed = HostBox::alloc(mtm).set_ivars(host);
    let boxed: Retained<HostBox> = { msg_send![super(boxed), init] };
    Ok(Retained::into_raw(boxed) as usize)
    }
}

/// Applies one command on the main thread.
///
/// Called with `exec_sync` from the supervisor worker, so command order is
/// the order the application sent. A failure inside WebKit surfaces as a
/// fatal event, which retires the tab the same way a dead helper would.
pub(crate) fn apply(host_pointer: usize, command: BrowserCommand) {
    DispatchQueue::main().exec_sync(move || {
        let Some(host) = (unsafe { Retained::retain(host_pointer as *mut HostBox) }) else {
            return;
        };
        let host = host.ivars();
        let shared = &host.shared;
        match command {
            BrowserCommand::Initialize {
                url,
                origin_url,
                rect,
                scale_milli,
                ..
            } => {
                host.scale_milli.set(scale_milli);
                host.webview.setFrame(host.frame(&rect));
                *shared.origin.lock().unwrap() =
                    nyaterm_native_protocol::browser::policy::Origin::parse(&origin_url);
                shared.events.push(BrowserEvent::Ready {
                    protocol: PROTOCOL_VERSION,
                    runtime: "WKWebView".into(),
                    scale_milli,
                });
                host.load(&url);
            }
            BrowserCommand::SetBounds { rect } => {
                host.webview.setFrame(host.frame(&rect));
                shared.events.push(BrowserEvent::BoundsApplied { rect });
            }
            BrowserCommand::SetVisible { visible } => {
                host.webview.setHidden(!visible);
            }
            BrowserCommand::SetSuspended { .. } => {
                // WebKit suspends rendering of offscreen views on its own;
                // there is no per-view suspend switch to forward, so this is
                // accepted and dropped.
            }
            BrowserCommand::Navigate { url } => host.load(&url),
            BrowserCommand::TrustCertificate { origin, fingerprint } => {
                shared.trusted.lock().unwrap().insert((origin, fingerprint));
            }
            BrowserCommand::Back => unsafe { msg_send![&*host.webview, goBack] },
            BrowserCommand::Forward => unsafe { msg_send![&*host.webview, goForward] },
            BrowserCommand::Reload => unsafe { msg_send![&*host.webview, reload] },
            BrowserCommand::Stop => unsafe { msg_send![&*host.webview, stopLoading] },
            BrowserCommand::SetZoom { factor } => {
                let _: () = unsafe { msg_send![&*host.webview, setPageZoom: factor as f64] };
            }
            BrowserCommand::SetCredentials { username, password } => {
                // Empty strings clear: that hands the challenge back to the
                // engine, the same contract the WebView2 helper documents.
                *shared.credentials.lock().unwrap() = Some((username, password))
                    .filter(|(user, secret)| !user.is_empty() || !secret.is_empty());
            }
            BrowserCommand::Find {
                query,
                forward,
                match_case,
            } => unsafe { perform_find(host, &query, forward, match_case) },
            BrowserCommand::FindStop => {
                let script = NSString::from_str("window.getSelection().removeAllRanges()");
                let _: () = unsafe {
                    msg_send![&*host.webview, evaluateJavaScript: &*script, completionHandler: std::ptr::null_mut::<*mut objc2::runtime::NSObject>()]
                };
            }
            BrowserCommand::Focus => {
                if let Some(window) = host.parent.window() {
                    let window: &NSWindow = unsafe { &*Retained::as_ptr(&window) };
                    window.makeFirstResponder(Some(&host.webview));
                }
            }
            BrowserCommand::Ping { seq } => {
                shared.events.push(BrowserEvent::Pong { seq });
            }
            BrowserCommand::Shutdown => {
                // The worker stops its loop and calls `dispose`; nothing to
                // ask the webview here.
            }
        }
    });
}

/// Find in page is macOS 13+; on older systems the bar honestly reports "no
/// matches" instead of pretending.
unsafe fn perform_find(host: &MainHost, query: &str, forward: bool, match_case: bool) {
    let shared = &host.shared;
    if query.is_empty() || os_major_version() < 13 {
        shared.events.push(BrowserEvent::FindResult { found: false });
        return;
    }
    let mtm = MainThreadMarker::new().expect("find runs on the main thread");
    let config = unsafe { WKFindConfiguration::new(mtm) };
    unsafe {
        config.setCaseSensitive(match_case);
        let _: () = msg_send![&*config, setForward: forward];
    }
    let events = shared.events.clone();
    let block = block2::RcBlock::new(move |result: *mut objc2_web_kit::WKFindResult| unsafe {
        let found = !result.is_null() && {
            let count: i64 = msg_send![result, matchCount];
            count > 0
        };
        events.push(BrowserEvent::FindResult { found });
    });
    let query = NSString::from_str(query);
    let _: () = unsafe {
        msg_send![
            &*host.webview,
            find: &*query,
            configuration: &*config,
            completionHandler: &*block
        ]
    };
}

/// Tears the webview down on the main thread. Called with `exec_sync` while
/// the worker is stopping, so the pointer is never reused afterwards.
pub(crate) fn dispose(host_pointer: usize) {
    if host_pointer == 0 {
        return;
    }
    DispatchQueue::main().exec_sync(move || {
        let host = unsafe { Retained::from_raw(host_pointer as *mut HostBox) };
        if let Some(host) = host {
            let ivars = host.ivars();
            unsafe { ivars.webview.stopLoading() };
            ivars.webview.removeFromSuperview();
            // Dropping the box releases the webview and the delegate.
            drop(host);
        }
    });
}
