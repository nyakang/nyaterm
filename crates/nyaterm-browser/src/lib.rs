//! UI-independent browser supervisor, profile leases and viewport synchronization.
//! The independent native component owns WebView2 and the shared wire contract.

mod commands;
pub mod error;
#[cfg(target_os = "macos")]
mod host_macos;
pub mod process;
pub mod profile;
pub mod protocol;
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
pub use supervisor::BrowserHelper;
pub use viewport::{DEFAULT_HEARTBEAT, SurfaceState, SurfaceSync};
