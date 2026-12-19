//! GPUI presentation crate for NyaTerm.

mod action_links;
mod ai_runtime;
mod i18n;
mod image_presentation;
mod send_command;
mod shortcuts;
mod temporary_ssh_link;
#[cfg(test)]
mod test_support;
mod thread_owner;
mod window_chrome;

pub mod app_shell;
pub mod blocking_jobs;
pub mod entities;
pub mod features;
pub mod http;
pub mod models;
pub mod platform;
pub mod terminal;
pub mod theme;
pub mod widgets;

use nyaterm_i18n::SharedCatalogBackend;

// Keep the existing t! call syntax, using one shared catalog through the public backend API.
rust_i18n::i18n!(
    "i18n-bridge",
    fallback = "en",
    backend = SharedCatalogBackend
);

/// Preload the shared catalog before any window renders.
pub fn preload_i18n() -> Result<(), String> {
    nyaterm_i18n::preload()
}

pub use app_shell::{
    AppShell, AppShellStartup, DesktopController, DesktopControllerGlobal, MainWindowPlacement,
};

pub fn init(cx: &mut gpui::App) {
    // Loading and recovery can render before the saved language is available.
    i18n::apply_locale(&i18n::detect_system_locale());
    platform::init_system_shutdown(cx);
    app_shell::init(cx);
    features::init(cx);
    app_shell::android_shutdown::init(cx);
    #[cfg(windows)]
    cx.on_app_quit(|cx| {
        let tasks = if platform::system_shutdown_ending() {
            let controller = cx
                .try_global::<DesktopControllerGlobal>()
                .map(|global| global.0.clone());
            controller
                .map(|controller| {
                    controller.update(cx, |controller, cx| {
                        controller.prepare_system_shutdown(cx)
                    })
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        async move {
            for task in tasks {
                task.await;
            }
        }
    })
    .detach();
}

/// Runs the detached portable updater helper before normal application startup.
pub fn run_update_helper_if_requested() -> bool {
    features::update::install::run_update_helper_if_requested()
}
