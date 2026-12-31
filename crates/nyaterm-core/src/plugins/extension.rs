//! Shared extension host protocol, also available to SDK guests.
pub use nyaterm_plugin_api::protocol::{
    Authorization, Capability, Contributions, Grant, HostRequest, PanelElement, PermissionResult,
    Scope, SessionHandle, TaskEvent, TerminalCursor, TerminalPattern, TerminalReadResult,
    TerminalReadStatus,
};
