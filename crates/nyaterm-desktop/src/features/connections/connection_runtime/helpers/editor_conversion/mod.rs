//! Protocol conversion preserves the existing editor and saved-data contracts.
mod android;
mod auth;
mod browser;
mod ftp;
mod remote_desktop;
mod restore;
mod save;
mod ssh;
mod terminal;
mod values;

pub(in crate::features::connections::connection_runtime) use restore::connection_editor_from_saved;
pub(in crate::features::connections::connection_runtime) use save::build_saved_connection_from_editor;
