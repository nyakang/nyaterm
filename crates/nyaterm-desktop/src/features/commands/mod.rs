//! Command history/suggestion runtime and quick command runtime.

pub(in crate::features) mod automation;
mod category_panel;
mod command_runtime;
pub(in crate::features) mod completion_runtime;
pub(in crate::features) mod history_panel;
mod quick_command_runtime;
mod runtime_state;
pub(in crate::features) mod staged;
pub(in crate::features) mod state;
pub(in crate::features) mod terminal_macros;
pub(in crate::features) mod terminal_scripts;
pub(in crate::features) mod terminal_triggers;
mod variable_panel;

pub(in crate::features) use quick_command_runtime::{
    QUICK_COMMAND_COLOR_OPTIONS, quick_command_sort_mode_from_setting,
    quick_command_view_mode_from_setting,
};
pub(in crate::features) use state::{
    CommandFeatureInit, CommandFeatureState, CompletionSessionTransfer, QuickCommandDropPosition,
    QuickCommandDropTarget,
};

use crate::features::NyaTermApp;
impl NyaTermApp {
    pub(in crate::features) fn refresh_command_shortcuts(&mut self) {
        let keys = self.settings.summary().keybindings.clone();
        let commands = self.commands.quick_commands().to_vec();
        let macros = self.commands.macros.catalog.clone();
        self.commands
            .shortcut_registry
            .rebuild(&commands, &macros, &keys);
        if self.commands.shortcut_registry.disabled_count() > 0 {
            self.shell
                .set_status("Some command shortcuts were disabled due to conflicts".to_string());
        }
    }
    pub(in crate::features) fn replace_terminal_macro_catalog(
        &mut self,
        catalog: nyaterm_core::terminal_macro::MacroCatalog,
    ) {
        self.commands.macros.catalog = catalog;
        self.refresh_command_shortcuts();
        self.reconcile_terminal_triggers();
    }
}
