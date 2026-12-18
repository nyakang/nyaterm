//! Browser helper IPC is versioned with the independently released component.
pub use nyaterm_native_protocol::browser::{
    BrowserCommand, BrowserEvent, FrameError, MAX_FRAME_BYTES, MAX_VIEWPORT_EDGE, PROTOCOL_VERSION,
    PhysicalRect, capability, encode_frame, modifier, read_frame, write_frame,
};
