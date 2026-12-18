//! Browser helper IPC is versioned with the independently released component.
pub use nyaterm_native_protocol::browser::{
    Accelerator, BrowserCommand, BrowserEvent, FrameError, MAX_FRAME_BYTES, MAX_VIEWPORT_EDGE,
    PROTOCOL_VERSION, PhysicalRect, capability, encode_frame, modifier, read_frame,
    vk_for_key_name, write_frame,
};
