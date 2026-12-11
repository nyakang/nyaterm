mod action_layouts;
pub(in crate::features::pages::settings) mod appearance;
pub(in crate::features::pages::settings) mod connection_types;
mod data_directory;
mod general;
mod interaction;
mod keybindings;
mod layout;
mod system_theme;
mod window_background;
#[cfg(any(target_os = "linux", test))]
mod window_decorations;

pub(in crate::features::pages::settings) mod theme_designer;

pub(super) mod startup;
