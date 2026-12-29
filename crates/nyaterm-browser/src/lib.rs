//! UI-independent browser supervisor, profile leases and viewport synchronization.
//! The independent native component owns WebView2 and the shared wire contract.

mod commands;
pub mod error;
#[cfg(target_os = "macos")]
mod host_macos;
// Only the in-process WKWebView host uses this, but the mapping is pure and is
// tested on every platform.
#[cfg(any(target_os = "macos", test))]
mod macos_accelerators;
pub mod process;
pub mod profile;
pub mod protocol;
pub mod runtime;
mod supervisor;
pub mod viewport;

pub use error::{
    CERTIFICATE_STATUSES, UNKNOWN as UNKNOWN_WEB_ERROR, is_certificate_error, web_error_code,
};
pub use process::{HelperError, SpawnOptions};
pub use protocol::{
    BrowserCommand, BrowserEvent, FrameError, MAX_FRAME_BYTES, MAX_VIEWPORT_EDGE, PROTOCOL_VERSION,
    PhysicalRect, read_frame, write_frame,
};
pub use supervisor::{BrowserHelper, DEFAULT_LIVE_BUDGET, MAX_LIVE_BUDGET};
pub use viewport::{DEFAULT_HEARTBEAT, SurfaceState, SurfaceSync};

/// The macOS version this process runs on, `0` elsewhere.
///
/// Proxy policy is a pure function of the platform and this number (macOS 14
/// added the per-data-store proxy configuration the loopback relay needs), so
/// the desktop asks here instead of guessing from `cfg!` alone.
#[cfg(target_os = "macos")]
pub fn macos_major_version() -> i64 {
    host_macos::os_major_version()
}

#[cfg(not(target_os = "macos"))]
pub fn macos_major_version() -> i64 {
    0
}
