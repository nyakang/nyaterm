//! Tunnel and proxy presentation components; transport jobs, editor input state, and store persistence remain with the caller.

pub mod common;
pub mod editor;
pub mod models;
pub mod page;
pub mod proxy;
pub mod sections;
pub mod tunnel;

pub use models::{
    NetworkGroupEditorState, NetworkProxyEditorField, NetworkProxyEditorState, NetworkTab,
    NetworkTunnelEditorField, NetworkTunnelEditorState, TunnelHealthStatus, TunnelRuntimeSnapshot,
};
