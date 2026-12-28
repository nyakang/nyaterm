//! One native window for automation, independent of the quick-command filters.

use gpui::FocusHandle;
use nyaterm_core::terminal_macro::TerminalMacro;
use nyaterm_ui::ChildWindowSlot;

mod drafts;
mod lifecycle;
mod window;

#[cfg(test)]
mod input_tests;
#[cfg(test)]
mod native_probe;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::features) enum AutomationPage {
    #[default]
    Library,
    MacroEditor,
    ScriptEditor,
    TriggerEditor,
    MacroVariables,
    MacroInput,
    ScriptBindings,
    Runs,
}

impl AutomationPage {
    fn is_editor(self) -> bool {
        matches!(
            self,
            Self::MacroEditor | Self::ScriptEditor | Self::TriggerEditor
        )
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::features) enum AutomationKind {
    #[default]
    All,
    Macros,
    Scripts,
    Triggers,
}

#[derive(Clone, PartialEq, Eq)]
pub(in crate::features) struct MacroPromptIdentity {
    pub run: u64,
    pub session: String,
    pub instance: u64,
    pub step: usize,
}

struct InputPresentation {
    identity: MacroPromptIdentity,
    return_page: Option<AutomationPage>,
}

enum DraftAction {
    Edit(Box<DraftEdit>),
    Record(String),
}

struct DraftEdit {
    document: TerminalMacro,
    expected: Option<TerminalMacro>,
}

pub(in crate::features) struct AutomationUiState {
    pub window: ChildWindowSlot,
    pub page: AutomationPage,
    pub search: String,
    pub category: String,
    pub kind: AutomationKind,
    restore_focus: Option<FocusHandle>,
    return_page: AutomationPage,
    input: Option<InputPresentation>,
    failed_prompt: Option<MacroPromptIdentity>,
    pending_action: Option<DraftAction>,
    action_generation: u64,
    saving_for_action: bool,
}

impl Default for AutomationUiState {
    fn default() -> Self {
        Self {
            window: ChildWindowSlot::default(),
            page: AutomationPage::Library,
            search: String::new(),
            category: "all".into(),
            kind: AutomationKind::All,
            restore_focus: None,
            return_page: AutomationPage::Library,
            input: None,
            failed_prompt: None,
            pending_action: None,
            action_generation: 0,
            saving_for_action: false,
        }
    }
}
