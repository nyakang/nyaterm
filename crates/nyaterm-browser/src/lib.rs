//! Contract between NyaTerm and its browser helper process.
//!
//! Three things live here and nowhere else, so that the application and the
//! helper cannot drift apart:
//!
//! - [`protocol`] — the framed command/event vocabulary.
//! - [`viewport`] — when the helper must be told about layout, which is an
//!   event-driven policy rather than a per-frame one.
//! - [`process`] — discovery, spawning, liveness and guaranteed reaping.
//! - [`runtime`] — whether this machine can host a page at all, asked before
//!   a helper is spawned rather than after it fails.
//! - [`error`] — names for page-load failures, so the application can explain
//!   them instead of echoing a runtime status.
//!
//! URL policy (normalization, scheme allow-list, `auto` open-mode resolution)
//! stays in `nyaterm_core::browser`: it is pure application policy and has to be
//! shared with the editor and with import paths that never start a helper.

pub mod error;
pub mod process;
pub mod protocol;
pub mod runtime;
pub mod viewport;

pub use error::{CERTIFICATE_STATUSES, UNKNOWN as UNKNOWN_WEB_ERROR, is_certificate_error, web_error_code};
pub use process::{BrowserHelper, HelperError, SpawnOptions, helper_available, resolve_helper_path};
pub use protocol::{
    BrowserCommand, BrowserEvent, FrameError, MAX_FRAME_BYTES, MAX_VIEWPORT_EDGE, PhysicalRect,
    PROTOCOL_VERSION, read_frame, write_frame,
};
pub use viewport::{DEFAULT_HEARTBEAT, SurfaceState, SurfaceSync};
