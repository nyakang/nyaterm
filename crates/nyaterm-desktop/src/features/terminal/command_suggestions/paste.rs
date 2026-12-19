//! Immutable input checkpoint shared by suggestion fill and paste review.

use gpui::Context;
use nyaterm_core::completion::types::{CompletionMode, CompletionScope};
use nyaterm_terminal::TerminalSnapshot;
use std::sync::Arc;

use super::state::CommandSuggestionState;
use crate::features::NyaTermApp;

pub(in crate::features::terminal) struct SuggestionPasteContext {
    pub(in crate::features::terminal) session_id: String,
    mode: CompletionMode,
    input_version: u64,
    sync_revision: u64,
    completion_revision: u64,
    scope: Option<CompletionScope>,
}

impl SuggestionPasteContext {
    pub(super) fn from_popup(popup: &CommandSuggestionState) -> Self {
        Self {
            session_id: popup.session_id.clone(),
            mode: popup.mode,
            input_version: popup.input_version,
            sync_revision: popup.sync_revision,
            completion_revision: popup.completion_revision,
            scope: popup.scope.clone(),
        }
    }
}

impl NyaTermApp {
    pub(in crate::features::terminal) fn validate_command_suggestion_input(
        &mut self,
        context: &SuggestionPasteContext,
        cx: &mut Context<Self>,
    ) -> Result<Arc<TerminalSnapshot>, &'static str> {
        if context.scope.as_ref().is_some_and(|scope| {
            *scope != self.command_suggestion_context(&context.session_id).scope
                || self.commands.completion_runtime().revision() != context.completion_revision
        }) {
            return Err("Completion context changed; select a current suggestion");
        }
        if !self.command_suggestion_mode_allowed(&context.session_id, context.mode)
            || self.sync_input.revision() != context.sync_revision
        {
            return Err("Cannot safely fill this suggestion in the current terminal state");
        }
        self.validate_terminal_input_checkpoint(&context.session_id, context.input_version, cx)
    }
}
