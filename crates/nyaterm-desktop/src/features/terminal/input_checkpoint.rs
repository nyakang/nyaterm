//! Live shell evidence shared by completion and history fill.

use crate::features::NyaTermApp;
use gpui::Context;
use nyaterm_core::terminal::editing::EditPhase;
use nyaterm_terminal::{TerminalSnapshot, editing::resolve_input};
use std::sync::Arc;

pub(super) struct HistoryPasteContext {
    pub(super) session_id: String,
    instance: Option<u64>,
    input_version: Option<u64>,
}

impl NyaTermApp {
    pub(super) fn history_paste_context(
        &mut self,
        session_id: &str,
        cx: &mut Context<Self>,
    ) -> HistoryPasteContext {
        self.reconcile_shell_editing(session_id, cx);
        HistoryPasteContext {
            session_id: session_id.to_owned(),
            instance: self.session.input_instance(session_id),
            input_version: self
                .terminal
                .editing
                .sessions
                .get(session_id)
                .map(|state| state.model.version),
        }
    }

    pub(super) fn history_paste_target_available(&self, context: &HistoryPasteContext) -> bool {
        context.instance.is_some()
            && self.session.input_instance(&context.session_id) == context.instance
            && self.session.active_id() == Some(context.session_id.as_str())
            && !self.security.screen_locked()
            && !self.active_terminal_input_blocked()
            && !self.automation_owns_terminal(&context.session_id)
            && !self
                .mcp
                .capabilities
                .terminal_executions
                .busy(&context.session_id)
            && !self.active_terminal_uses_alternate_screen()
            && !self.is_credential_prompt_input_mode()
            && self.active_terminal_display_offset() == 0
            && !self
                .terminal_protocol_state_for_session(&context.session_id)
                .mouse_reporting
    }

    pub(super) fn validate_history_paste_input(
        &mut self,
        context: &HistoryPasteContext,
        cx: &mut Context<Self>,
    ) -> Result<Arc<TerminalSnapshot>, &'static str> {
        if !self.history_paste_target_available(context) {
            return Err("History target changed or is unavailable; reopen the command");
        }
        self.validate_terminal_input_checkpoint(
            &context.session_id,
            context
                .input_version
                .ok_or("Wait for the terminal to confirm the input")?,
            cx,
        )
    }

    pub(super) fn validate_terminal_input_checkpoint(
        &mut self,
        session_id: &str,
        input_version: u64,
        cx: &mut Context<Self>,
    ) -> Result<Arc<TerminalSnapshot>, &'static str> {
        self.reconcile_shell_editing(session_id, cx);
        let snapshot = self.terminal_snapshot_for_session(Some(session_id), 0);
        let Some(state) = self.terminal.editing.sessions.get(session_id) else {
            return Err("Wait for the terminal to confirm the input");
        };
        if state.awaiting_snapshot
            || state.model.phase != EditPhase::Ready
            || state.model.version != input_version
            || state.mapping.is_none()
            || resolve_input(
                &snapshot,
                &state.model.input.value,
                state.model.input.cursor,
            )
            .as_ref()
                != state.mapping.as_ref()
        {
            return Err("Input changed or is not confirmed; select the command again");
        }
        Ok(snapshot)
    }
}
