mod browser_open;
mod catalog;
mod connection_import_runtime;
mod connection_runtime;
mod custom_icons;
mod interaction;
pub(in crate::features) mod state;

pub(in crate::features) use connection_import_runtime::connection_import_notice_reason;
pub(in crate::features) use connection_runtime::{
    ConnectionEditorToggle, connection_kind_supports_test,
};
pub(in crate::features) use interaction::{ConnectionDragKind, ConnectionDropTarget};
pub(in crate::features) use state::{
    ConnectionFeatureFocus, ConnectionFeatureState, ConnectionListModelSnapshot,
};

#[cfg(test)]
pub(in crate::features) use nyaterm_connections_gpui::panel::interaction::ConnectionDropPosition;
