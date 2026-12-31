mod activation;
mod ai;
mod android;
mod app_state;
mod assets;
mod browser;
mod capability_runtime;
mod commands;
mod connections;
mod file_manager;
pub(crate) mod file_typeahead;
mod font_catalog;
mod formatting;
mod ftp;
mod inspector;
pub(crate) mod layout;
mod local_form;
mod mcp;
mod monitoring;
mod native_surface;
mod networktools;
mod notes;
mod pages;
mod panels;
mod path_completion;
mod perf;
pub(crate) mod plugins;
mod recording;
mod remote;
mod remote_desktop;
mod root;
mod runtime_jobs;
mod selects;
pub(crate) mod session;
mod settings;
pub(crate) mod shell;
pub(crate) mod sync;

pub(crate) fn cloud_sync_operation_lock() -> &'static std::sync::Mutex<()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    &LOCK
}
mod sync_input;

pub(crate) use mcp::approval_notifications::{
    McpApprovalNotificationEffect, parse_mcp_approval_notification_tag,
};
pub(crate) use sync::{AutoSyncResult, AutoSyncTrigger, run_auto_sync};
pub(crate) mod system_shutdown;
mod tab_transfer;
mod terminal;
#[cfg(test)]
pub(crate) mod test_support;
mod text_inputs;
mod tmux;
mod transfers;
mod translation;
mod tunnels;
pub(crate) mod update;
mod view_widgets;

pub(crate) fn init(cx: &mut gpui::App) {
    // gpui-kit has already installed its bindings. Capture that immutable
    // baseline before adding NyaTerm's rebuildable bindings and protections.
    crate::shortcuts::init(cx);
    init_protection_key_bindings(cx);
}

pub(crate) fn init_protection_key_bindings(cx: &mut gpui::App) {
    terminal::init_key_bindings(cx);
    remote_desktop::init_key_bindings(cx);
    view_widgets::init_child_window_key_bindings(cx);
    settings::init_key_bindings(cx);
}

pub(crate) use app_state::AppLifecycleEvent;
pub use app_state::NyaTermApp;
pub(crate) use app_state::NyaTermProcessEntities;
pub(crate) use app_state::NyaTermStoreClients;
pub(crate) use app_state::WorkspaceCloseSnapshot;
pub(in crate::features) use font_catalog::{
    FontAvailability, FontAvailabilityReason, FontCatalogEntry, FontCatalogKind,
    FontCatalogLoadState, FontCatalogPresentation, FontCatalogSnapshot, FontCatalogState,
    FontResolutionSource, FontResolutionStatus, font_names_fingerprint, normalize_font_family,
};
