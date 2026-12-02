//! Command history/suggestion runtime and quick command runtime.

pub(in crate::features) mod automation;
mod command_runtime;
pub(in crate::features) mod completion_runtime;
mod quick_command_runtime;
mod runtime_state;
pub(in crate::features) mod staged;
pub(in crate::features) mod state;
pub(in crate::features) mod terminal_macros;
pub(in crate::features) mod terminal_scripts;

pub(in crate::features) use quick_command_runtime::{
    QUICK_COMMAND_COLOR_OPTIONS, quick_command_category_label,
    quick_command_sort_mode_from_setting, quick_command_view_mode_from_setting,
};
pub(in crate::features) use state::{
    CommandFeatureInit, CommandFeatureState, CompletionSessionTransfer, QuickCommandDropPosition,
    QuickCommandDropTarget, QuickCommandFeatureFocus,
};
