# Browser runtime

Windows and Linux use an independently installed Browser helper with IPC v2.
Linux packages target GNU x86_64/ARM64 with glibc 2.35; the native component
registry checks the exact target/runtime and the signed Browser catalog. GTK3,
WebKitGTK 4.1 (2.40+) and an X11 session are required. The executable's bounded
`--check-runtime` probe runs in a desktop blocking job before starting a page.

A compatible installed or explicit helper can run before a release is published.
A published component uses the existing installation workflow. If there is no
compatible published component, or the GTK/X11 runtime is missing, an unprotected
connection may open in the system browser with a warning. Saved authentication,
proxy/jump routes, signature errors, network errors and cancellation never trigger
this automatic fallback. The system browser does not inherit certificate settings.
The helper remains independently released; this change does not publish it or
change the pinned protocol revision.

Linux WebKitGTK currently uses system certificate trust. Its exception API applies
to a whole hostname across ports, so the helper deliberately refuses temporary
exceptions and the legacy allow-invalid setting. Install private CAs in the system
trust store. The helper README in `nyaterm-plugins` documents this limitation.

macOS embeds WKWebView on AppKit's main thread. Each Profile owns a separate
nonpersistent website data store, retained across that tab's host restarts and
released after its final host exits. No WebKit persistent store is created.
Authentication uses the challenge's protection space (scheme, host, effective
port), rejects proxy/unknown origins, and bounds rejected-password retries.
Certificate decisions bind the presented origin and fingerprint; legacy allowance
is restricted to the saved origin. Changing a restarted tab to a direct route
clears any previous data-store proxy configuration.

Validation includes transport HTTP relay regression tests, runtime preflight
classification, platform authentication tests, and `macos_host`, a native main-thread
WKWebView test covering find selectors, cookie retention across host restarts and
profile isolation. Run the latter on macOS with `cargo run -p nyaterm-browser
--example macos_host --locked`; a Linux cross-check cannot validate native WebKit.
No persisted configuration, credentials, backup or IPC data formats change.
