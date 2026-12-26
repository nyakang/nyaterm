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
//! Keyboard arbitration is implemented by a WKWebView subclass: application
//! shortcuts are consumed before WebKit sees them and reported through the
//! normal event queue; every other key continues through the responder chain.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use block2::Block;
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSEvent, NSView, NSWindow};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{
    NSArray, NSError, NSKeyValueObservingOptions, NSObjectNSKeyValueObserverRegistration,
    NSProcessInfo, NSString, NSURL, NSURLAuthenticationChallenge, NSURLCredential,
    NSURLCredentialPersistence, NSURLProtectionSpace, NSURLRequest,
    NSURLSessionAuthChallengeDisposition,
};
use objc2_security::{SecCertificate, SecTrust};
use objc2_web_kit::{
    WKFindConfiguration, WKFindResult, WKNavigation, WKNavigationAction, WKNavigationActionPolicy,
    WKNavigationDelegate, WKNavigationResponse, WKNavigationResponsePolicy, WKWebView,
    WKWebViewConfiguration, WKWebsiteDataStore,
};

use crate::error as web_error;
use crate::macos_accelerators::MacAcceleratorPolicy;
use crate::process::EventQueue;
use crate::protocol::{BrowserCommand, BrowserEvent, PROTOCOL_VERSION, PhysicalRect};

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
    credentials: Mutex<Option<(zeroize::Zeroizing<String>, zeroize::Zeroizing<String>)>>,
    trusted: Mutex<nyaterm_native_protocol::browser::policy::CertificatePolicy>,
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

    impl NavigationDelegate {
        // Registered only for this host's WKWebView.title. WebKit can update
        // the title after didFinishNavigation, including via page scripts.
        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn title_changed(
            &self,
            _key_path: Option<&NSString>,
            webview: Option<&WKWebView>,
            _change: Option<&AnyObject>,
            _context: *mut std::ffi::c_void,
        ) {
            if let Some(title) = webview.and_then(webview_title) {
                self.ivars().shared.events.push(BrowserEvent::TitleChanged { title });
            }
        }
    }

    unsafe impl WKNavigationDelegate for NavigationDelegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        unsafe fn decide_policy(
            &self,
            _webview: &WKWebView,
            action: &WKNavigationAction,
            handler: &Block<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            let Some(url) = request_url(action).filter(|url| {
                nyaterm_native_protocol::browser::policy::Origin::parse(url).is_some()
            }) else {
                self.ivars()
                    .shared
                    .events
                    .push(BrowserEvent::ActionBlocked {
                        action: "non-HTTP navigation".into(),
                    });
                handler.call((WKNavigationActionPolicy::Cancel,));
                return;
            };
            if unsafe { action.targetFrame() }.is_some_and(|frame| unsafe { frame.isMainFrame() }) {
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
        unsafe fn did_commit(&self, webview: &WKWebView, _navigation: &WKNavigation) {
            let shared = &self.ivars().shared;
            if let Some(url) = webview_url(webview) {
                shared.events.push(BrowserEvent::UrlChanged { url });
            }
            push_history(shared, webview);
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        unsafe fn did_fail(&self, webview: &WKWebView, navigation: &WKNavigation, error: &NSError) {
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
            push_history(shared, webview);
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        unsafe fn process_did_terminate(&self, _webview: &WKWebView) {
            self.ivars()
                .shared
                .events
                .push(BrowserEvent::ProcessFailed {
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
    url.and_then(|url| url.absoluteString())
        .map(|s| s.to_string())
}

fn webview_url(webview: &WKWebView) -> Option<String> {
    let url: Option<Retained<NSURL>> = unsafe { msg_send![webview, URL] };
    url.and_then(|url| url.absoluteString())
        .map(|s| s.to_string())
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

/// The challenge itself is authoritative, including for frames and redirects.
fn challenge_origin(
    space: &NSURLProtectionSpace,
) -> Option<nyaterm_native_protocol::browser::policy::Origin> {
    if space.isProxy() {
        return None;
    }
    let scheme = space.protocol()?.to_string();
    let host = space.host().to_string();
    let host = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host
    };
    let port = space.port();
    let target = if port == 0 {
        format!("{scheme}://{host}")
    } else {
        format!("{scheme}://{host}:{port}")
    };
    nyaterm_native_protocol::browser::policy::Origin::parse(&target)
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
    let Some(target) = challenge_origin(&space) else {
        handler.call((
            Disposition::CancelAuthenticationChallenge,
            std::ptr::null_mut(),
        ));
        return;
    };

    // Server trust: decide with the stored acceptance, then continue with a
    // trust credential so the page loads past the appliance certificate.
    if method == "NSURLAuthenticationMethodServerTrust" {
        let trust: Option<Retained<SecTrust>> = unsafe { msg_send![&*space, serverTrust] };
        let Some(trust) = trust else {
            handler.call((Disposition::PerformDefaultHandling, std::ptr::null_mut()));
            return;
        };
        let evaluated = { unsafe { trust.evaluate_with_error(std::ptr::null_mut()) } };
        if evaluated {
            handler.call((Disposition::PerformDefaultHandling, std::ptr::null_mut()));
            return;
        }
        let origin = target;
        let fingerprint = leaf_fingerprint(&trust);
        let Some(fingerprint) = fingerprint else {
            handler.call((
                Disposition::CancelAuthenticationChallenge,
                std::ptr::null_mut(),
            ));
            return;
        };
        let accepted = (shared.allow_invalid_certificates
            && shared
                .origin
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|saved| saved.allows(origin.as_str())))
            || shared
                .trusted
                .lock()
                .unwrap()
                .allows(origin.as_str(), &fingerprint);
        if accepted {
            let credential: Retained<NSURLCredential> =
                unsafe { msg_send![NSURLCredential::class(), credentialForTrust: &*trust] };
            let ptr = Retained::as_ptr(&credential) as *mut NSURLCredential;
            handler.call((Disposition::UseCredential, ptr));
        } else {
            shared
                .trusted
                .lock()
                .unwrap()
                .reject(origin.as_str().to_string(), fingerprint.clone());
            shared.events.push(BrowserEvent::CertificateRejected {
                origin: origin.as_str().to_string(),
                fingerprint,
            });
            handler.call((
                Disposition::CancelAuthenticationChallenge,
                std::ptr::null_mut(),
            ));
        }
        return;
    }

    // HTTP authentication: Basic and Digest answer from the stored secret when
    // the challenge comes from the saved origin. Everything else — NTLM,
    // Negotiate, client certificates — is reported, never answered blindly.
    let matches_origin = shared
        .origin
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|origin| origin.allows(target.as_str()));
    let credentials = shared.credentials.lock().unwrap().clone();
    let answerable = matches!(
        method.as_str(),
        "NSURLAuthenticationMethodHTTPBasic" | "NSURLAuthenticationMethodHTTPDigest"
    ) && matches_origin
        && credentials.is_some()
        && challenge.previousFailureCount() < 2;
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
    handler.call((
        Disposition::CancelAuthenticationChallenge,
        std::ptr::null_mut(),
    ));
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
        let bytes =
            std::slice::from_raw_parts(data.byte_ptr().cast::<u8>(), data.length() as usize);
        Some(
            Sha256::digest(bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
        )
    }
}

pub(crate) fn os_major_version() -> i64 {
    NSProcessInfo::processInfo()
        .operatingSystemVersion()
        .majorVersion as i64
}

thread_local! {
    // Accessed exclusively on the main thread. Profile owns the lifetime;
    // restarting a host reuses cookies, closing the tab releases them.
    static DATA_STORES: RefCell<HashMap<PathBuf, Retained<WKWebsiteDataStore>>> = RefCell::new(HashMap::new());
}

fn data_store_for(profile: &Path, mtm: MainThreadMarker) -> Retained<WKWebsiteDataStore> {
    DATA_STORES.with(|stores| {
        stores
            .borrow_mut()
            .entry(profile.to_owned())
            .or_insert_with(|| unsafe { WKWebsiteDataStore::nonPersistentDataStore(mtm) })
            .clone()
    })
}

pub(crate) fn release_profile(profile: PathBuf) {
    DispatchQueue::main().exec_async(move || {
        DATA_STORES.with(|stores| {
            stores.borrow_mut().remove(&profile);
        });
    });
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
    let port =
        std::ffi::CString::new(port.to_string()).map_err(|_| "proxy port contained a NUL")?;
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

/// State owned by the keyboard-aware WKWebView subclass. All access is on the
/// main thread, alongside AppKit's responder callbacks.
struct WebKeyState {
    events: Arc<EventQueue>,
    accelerators: RefCell<MacAcceleratorPolicy>,
}

define_class!(
    #[unsafe(super(WKWebView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = WebKeyState]
    struct AcceleratorWebView;

    unsafe impl NSObjectProtocol for AcceleratorWebView {}

    impl AcceleratorWebView {
        // Command-key events reach performKeyEquivalent before keyDown. Both
        // entry points are required: handling only keyDown leaves main-menu
        // key equivalents free to consume Cmd+W/Cmd+T first.
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> objc2::runtime::Bool {
            if self.owns_keyboard() && take_event(self.ivars(), event) {
                return true.into();
            }
            unsafe { msg_send![super(self), performKeyEquivalent: event] }
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            if take_event(self.ivars(), event) {
                return;
            }
            unsafe { msg_send![super(self), keyDown: event] }
        }
    }
);

impl AcceleratorWebView {
    // AppKit can ask sibling views about key equivalents. Only the webview
    // containing the first responder may claim one or release its focus.
    fn owns_keyboard(&self) -> bool {
        self.window()
            .and_then(|window| window.firstResponder())
            .is_some_and(|responder| {
                responder
                    .downcast_ref::<NSView>()
                    .is_some_and(|view| view.isDescendantOf(self))
            })
    }

    fn set_accelerators(&self, keys: Vec<nyaterm_native_protocol::browser::Accelerator>) {
        self.ivars().accelerators.borrow_mut().replace(keys);
    }
}

/// Takes an application shortcut or lets WebKit handle the event.
fn take_event(state: &WebKeyState, event: &NSEvent) -> bool {
    let characters = event
        .charactersIgnoringModifiers()
        .map(|value| value.to_string());
    let taken = state.accelerators.borrow().take(
        event.keyCode(),
        characters.as_deref(),
        event.modifierFlags().0,
    );
    let Some((key, modifiers)) = taken else {
        return false;
    };
    state
        .events
        .push(BrowserEvent::AcceleratorKey { key, modifiers });
    true
}

/// All WebKit state, wrapped in a `MainThreadOnly` box so the worker thread
/// can refer to it across dispatch boundaries without ever moving a
/// `Retained`.
struct MainHost {
    parent: Retained<NSView>,
    webview: Retained<AcceleratorWebView>,
    delegate: Retained<NavigationDelegate>,
    shared: Arc<Shared>,
    scale_milli: core::cell::Cell<u32>,
}

impl Drop for MainHost {
    fn drop(&mut self) {
        // KVO does not own the observer. Unregister while both objects are
        // still retained, including when a host is closed during navigation.
        unsafe {
            self.webview
                .removeObserver_forKeyPath(&self.delegate, &NSString::from_str("title"));
        }
    }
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
        let _ = unsafe { self.webview.loadRequest(&request) };
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = MainHost]
    struct HostBox;

    unsafe impl NSObjectProtocol for HostBox {}
);

/// Owns a main-thread reference while the worker is queued or retiring. The
/// address is only dereferenced on AppKit's thread, including during Drop.
pub(crate) struct ParentLease(usize);

impl ParentLease {
    pub(crate) fn retain(pointer: u64) -> std::io::Result<Self> {
        MainThreadMarker::new()
            .ok_or_else(|| std::io::Error::other("WKWebView must be started on the main thread"))?;
        let parent = unsafe { Retained::retain(pointer as *mut NSView) }
            .ok_or_else(|| std::io::Error::other("WKWebView requires a parent view"))?;
        Ok(Self(Retained::into_raw(parent) as usize))
    }
}

impl Drop for ParentLease {
    fn drop(&mut self) {
        let pointer = self.0;
        let release = move || {
            drop(unsafe { Retained::from_raw(pointer as *mut NSView) });
        };
        if MainThreadMarker::new().is_some() {
            release();
        } else {
            DispatchQueue::main().exec_async(release);
        }
    }
}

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
            trusted: Mutex::new(Default::default()),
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
        } else if os_major_version() >= 14 {
            // A reused ephemeral store must not retain the previous route.
            let empty = NSArray::<AnyObject>::new();
            let _: () = msg_send![&*store, setProxyConfigurations: &*empty];
        }
        config.setWebsiteDataStore(&store);
        let frame = CGRect {
            origin: CGPoint::new(0.0, 0.0),
            size: CGSize::new(0.0, 0.0),
        };
        let webview = AcceleratorWebView::alloc(mtm).set_ivars(WebKeyState {
            events: shared.events.clone(),
            accelerators: RefCell::new(MacAcceleratorPolicy::default()),
        });
        let webview: Retained<AcceleratorWebView> =
            msg_send![super(webview), initWithFrame: frame, configuration: &*config];

        let delegate = NavigationDelegate::alloc(mtm).set_ivars(DelegateState {
            shared: shared.clone(),
            last_action: Mutex::new(None),
        });
        let delegate: Retained<NavigationDelegate> = { msg_send![super(delegate), init] };
        webview.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        webview.addObserver_forKeyPath_options_context(
            &delegate,
            &NSString::from_str("title"),
            NSKeyValueObservingOptions::New,
            std::ptr::null_mut(),
        );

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
                protocol,
            } => {
                if protocol != PROTOCOL_VERSION || shared.origin.lock().unwrap().is_some() {
                    shared.events.push(BrowserEvent::Fatal { code: "protocol".into(), message: "Invalid browser initialization".into() });
                    return;
                }
                host.scale_milli.set(scale_milli);
                host.webview.setFrame(host.frame(&rect));
                *shared.origin.lock().unwrap() =
                    nyaterm_native_protocol::browser::policy::Origin::parse(&origin_url);
                shared.events.push(BrowserEvent::Ready {
                    protocol: PROTOCOL_VERSION,
                    runtime: "WKWebView".into(),
                    capabilities: vec![
                        crate::protocol::capability::CERTIFICATE_EXCEPTION.into(),
                        crate::protocol::capability::FOCUS_RELEASE.into(),
                        crate::protocol::capability::ACCELERATOR_POLICY.into(),
                        crate::protocol::capability::LOGIN_FILL.into(),
                    ],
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
                let approved = shared.trusted.lock().unwrap().approve(origin, fingerprint);
                if approved {
                    let target = host.delegate.ivars().last_action.lock().unwrap().clone();
                    if let Some(target) = target { host.load(&target); }
                }
            }
            BrowserCommand::Back => { let _ = unsafe { host.webview.goBack() }; },
            BrowserCommand::Forward => { let _ = unsafe { host.webview.goForward() }; },
            BrowserCommand::Reload => { let _ = unsafe { host.webview.reload() }; },
            BrowserCommand::Stop => unsafe { msg_send![&*host.webview, stopLoading] },
            BrowserCommand::SetZoom { factor } => {
                let _: () = unsafe { msg_send![&*host.webview, setPageZoom: factor as f64] };
            }
            BrowserCommand::SetCredentials { username, password } => {
                // Empty strings clear: that hands the challenge back to the
                // engine, the same contract the WebView2 helper documents.
                *shared.credentials.lock().unwrap() = Some((zeroize::Zeroizing::new(username), zeroize::Zeroizing::new(password)))
                    .filter(|(user, secret)| !user.is_empty() || !secret.is_empty());
            }
            BrowserCommand::FillLogin {
                token,
                username,
                password,
                submit,
            } => {
                // The secret lives in the script string and is wiped with it.
                let username = zeroize::Zeroizing::new(username);
                let password = zeroize::Zeroizing::new(password);
                unsafe { perform_fill_login(host, token, &username, &password, submit) }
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
            BrowserCommand::Blur => {
                if host.webview.owns_keyboard() && let Some(window) = host.parent.window() {
                    let window: &NSWindow = unsafe { &*Retained::as_ptr(&window) };
                    // Hand the keyboard to the application's own view rather
                    // than clearing the responder. A window with no first
                    // responder receives no key events at all, so the pane the
                    // user clicked would stay deaf after the page let go; the
                    // content view is the view GPUI itself draws and reads keys
                    // from, which is what Windows restores through `SetFocus`
                    // on the root window.
                    window.makeFirstResponder(Some(&host.parent));
                }
            }
            BrowserCommand::SetAccelerators { keys } => host.webview.set_accelerators(keys),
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
        shared
            .events
            .push(BrowserEvent::FindResult { found: false });
        return;
    }
    let mtm = MainThreadMarker::new().expect("find runs on the main thread");
    let config = unsafe { WKFindConfiguration::new(mtm) };
    unsafe {
        config.setCaseSensitive(match_case);
        config.setBackwards(!forward);
    }
    let events = shared.events.clone();
    let block = block2::RcBlock::new(move |result: NonNull<WKFindResult>| unsafe {
        let found = result.as_ref().matchFound();
        events.push(BrowserEvent::FindResult { found });
    });
    let query = NSString::from_str(query);
    // Use the SDK binding so the selector and callback signature are checked
    // at compile time rather than first failing on a user's page search.
    unsafe {
        host.webview
            .findString_withConfiguration_completionHandler(&query, Some(&config), &block);
    }
}

/// Runs the one-shot login script in the page's main frame.
///
/// `evaluateJavaScript` runs in the main frame only, which is the frame the
/// application shows, and the completion handler is the only channel back: the
/// page never learns that a helper exists, so it cannot ask for the secret.
unsafe fn perform_fill_login(
    host: &MainHost,
    token: u64,
    username: &str,
    password: &str,
    submit: bool,
) {
    let script =
        nyaterm_native_protocol::browser::fill::fill_login_script(username, password, submit);
    // The secret lives in this string until WebKit has copied it.
    let script = zeroize::Zeroizing::new(script);
    let events = host.shared.events.clone();
    let block = block2::RcBlock::new(move |result: *mut AnyObject, error: *mut NSError| {
        let report = if error.is_null() && !result.is_null() {
            // A script that returns a string hands back an NSString; anything
            // else reads as text that `parse` will refuse.
            let text = unsafe { &*(result as *const NSString) }.to_string();
            nyaterm_native_protocol::browser::fill::FillReport::parse(&text)
        } else {
            nyaterm_native_protocol::browser::fill::FillReport::failed("script_error")
        };
        match report.error {
            Some(code) => events.push(BrowserEvent::LoginFillFailed { token, code }),
            None => events.push(BrowserEvent::LoginFilled {
                token,
                filled_username: report.filled_username,
                filled_password: report.filled_password,
                submitted: report.submitted,
            }),
        }
    });
    let source = NSString::from_str(script.as_str());
    unsafe {
        host.webview
            .evaluateJavaScript_completionHandler(&source, Some(&block));
    }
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

#[cfg(test)]
mod tests {
    use super::challenge_origin;
    use objc2::AnyThread;
    use objc2_foundation::{NSString, NSURLProtectionSpace};

    #[test]
    fn protection_space_binds_authentication_to_scheme_host_and_port() {
        for (scheme, host, port, expected) in [
            ("https", "device.test", 443, "https://device.test"),
            ("https", "device.test", 8443, "https://device.test:8443"),
            ("http", "device.test", 80, "http://device.test"),
            ("https", "::1", 443, "https://[::1]"),
        ] {
            let space = NSURLProtectionSpace::initWithHost_port_protocol_realm_authenticationMethod(
                NSURLProtectionSpace::alloc(),
                &NSString::from_str(host),
                port,
                Some(&NSString::from_str(scheme)),
                None,
                None,
            );
            let origin = challenge_origin(&space).expect("HTTP origin");
            assert!(origin.allows(expected));
            assert!(!origin.allows("https://attacker.test"));
        }
        let proxy = NSURLProtectionSpace::initWithProxyHost_port_type_realm_authenticationMethod(
            NSURLProtectionSpace::alloc(),
            &NSString::from_str("device.test"),
            443,
            Some(&NSString::from_str("https")),
            None,
            None,
        );
        assert!(challenge_origin(&proxy).is_none());
        // Foundation normalizes a nil protocol during initialization. Use an
        // explicit non-HTTP protocol to exercise rejection of unsupported origins.
        let unsupported =
            NSURLProtectionSpace::initWithHost_port_protocol_realm_authenticationMethod(
                NSURLProtectionSpace::alloc(),
                &NSString::from_str("device.test"),
                443,
                Some(&NSString::from_str("ftp")),
                None,
                None,
            );
        assert!(challenge_origin(&unsupported).is_none());
    }
}
