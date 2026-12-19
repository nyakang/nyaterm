//! Browser helper IPC is versioned with the independently released component.
pub use nyaterm_native_protocol::browser::{
    Accelerator, BrowserCommand, BrowserEvent, FrameError, MAX_FRAME_BYTES, MAX_VIEWPORT_EDGE,
    PROTOCOL_VERSION, PhysicalRect, capability, encode_frame, modifier, read_frame, write_frame,
};

// Shift+equal may arrive from AppKit as a literal plus.
pub fn vk_for_key_name(key: &str) -> Option<u32> {
    nyaterm_native_protocol::browser::vk_for_key_name(if key == "+" { "equal" } else { key })
}
