use crate::features::NyaTermApp;
use crate::features::ai::state::PermissionEdit;
use crate::models::AiDetectedErrorState;
use crate::models::AiPreparedRequest;
use gpui::Context;
use gpui::Window;
use nyaterm_core::{AiAction, AiPermissionMode};
use nyaterm_i18n::t;

impl NyaTermApp {
    pub(in crate::features) fn dismiss_ai_detected_error(&mut self, cx: &mut Context<Self>) {
        self.ai.dismiss_detected_error();
        self.defer_ai_panel_snapshot_flush(cx);
    }

    pub(in crate::features) fn quote_ai_message_text(
        &mut self,
        text: String,
        cx: &mut Context<Self>,
    ) {
        self.ai.quote_message(text);
        self.defer_ai_panel_snapshot_flush(cx);
    }

    pub(in crate::features) fn clear_ai_quote(&mut self, cx: &mut Context<Self>) {
        self.ai.clear_quote();
        self.defer_ai_panel_snapshot_flush(cx);
    }

    pub(in crate::features) fn analyze_ai_detected_error(
        &mut self,
        detected: AiDetectedErrorState,
        cx: &mut Context<Self>,
    ) {
        if self.ai.chat_or_agent_is_running() {
            let message = t!("ai.status.requestAlreadyRunning").to_string();
            self.ai.set_chat_response_preview(message.clone());
            self.ai.set_panel_status(message);
            self.defer_ai_panel_snapshot_flush(cx);
            return;
        }
        let mut context = self.ai_terminal_context_for_session(Some(&detected.session_id));
        context.selected_text = detected.output.clone();
        let request = AiPreparedRequest {
            action: AiAction::AnalyzeError,
            context,
            source_label: "Detected terminal error".to_string(),
        };
        self.ai
            .prepare_detected_error_request(request, detected.session_id.clone());
        self.set_ai_prompt_draft("Analyze detected error", cx);
        self.start_ai_ask(cx);
    }

    pub(super) fn open_ai_delete_history_confirm(
        &mut self,
        session_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.ai.history_is_pending() || self.ai.ai_session_is_running(&session_id) {
            return;
        }
        self.open_confirm_dialog(
            (
                t!("ai.deleteHistoryTitle").to_string(),
                t!("ai.deleteHistoryDesc").to_string(),
                t!("ai.deleteSession").to_string(),
                true,
                move |app, _, cx| {
                    if app.ai.history_is_pending() || app.ai.ai_session_is_running(&session_id) {
                        return false;
                    }
                    app.delete_ai_session(session_id.clone(), cx);
                    true
                },
            ),
            window,
            cx,
        );
        cx.notify();
    }

    pub(in crate::features) fn open_ai_clear_history_confirm(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.ai.request_history_clear_confirm() {
            return;
        }
        self.open_confirm_dialog(
            (
                t!("ai.clearHistoryTitle").to_string(),
                t!("ai.clearHistoryDesc").to_string(),
                t!("ai.clearHistory").to_string(),
                true,
                |app, _, cx| app.confirm_ai_clear_history(cx),
            ),
            window,
            cx,
        );
        self.defer_ai_panel_snapshot_flush(cx);
        cx.notify();
    }

    pub(in crate::features) fn confirm_ai_clear_history(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.ai.confirm_history_clear() {
            return false;
        }
        self.clear_all_ai_history(cx);
        true
    }

    pub(super) fn select_profile_permissions(
        &mut self,
        change: PermissionEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.ai.can_edit_policy(&change.target) {
            return;
        }
        self.ai.close_execution_menu();
        self.defer_ai_panel_snapshot_flush(cx);
        if change.next.requires_confirmation(change.target.current) {
            let full = change.next.matching_preset() == Some(AiPermissionMode::FullAccess);
            let name = nyaterm_core::ai::external_agents::display_name(
                self.ai.settings_config(),
                &self.ai.chat_agent_kind(),
            );
            let (title, warning) = if full {
                (t!("ai.fullAccess.confirmTitle"), t!("ai.tools.fullWarning"))
            } else {
                (t!("ai.tools.custom"), t!("ai.tools.customWarning"))
            };
            self.open_confirm_dialog(
                (
                    format!("{title} · {name}"),
                    warning.to_string(),
                    t!("common.apply").to_string(),
                    true,
                    move |app, _, cx| {
                        app.save_profile_permissions(&change, true, cx);
                        true
                    },
                ),
                window,
                cx,
            );
        } else {
            self.save_profile_permissions(&change, false, cx);
            self.focus_text_input_if_present("ai.chat.prompt", window, cx);
        }
    }

    fn save_profile_permissions(
        &mut self,
        change: &PermissionEdit,
        confirmed: bool,
        cx: &mut Context<Self>,
    ) {
        let before = self.ai_header_presentation();
        if self.ai.apply_profile_permissions(change, confirmed) {
            self.persist_ai_settings_now(cx);
            self.notify_root_if_ai_header_changed(before, cx);
        }
    }

    pub(in crate::features) fn open_ai_auto_execution_confirm(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.ai.request_agent_auto_confirm() else {
            return;
        };
        let agent = nyaterm_core::ai::external_agents::display_name(
            self.ai.settings_config(),
            &self.ai.chat_agent_kind(),
        );
        self.open_confirm_dialog(
            (
                format!("{} · {agent}", t!("ai.autoExecutionConfirmTitle")),
                format!(
                    "{}\n\n{}",
                    t!("ai.autoExecutionConfirmDesc"),
                    t!("ai.fullAccess.confirmMessage")
                ),
                t!("ai.enableAutoExecution").to_string(),
                true,
                move |app, _, cx| {
                    let before = app.ai_header_presentation();
                    if app.ai.confirm_agent_auto_execution(&target) {
                        app.persist_ai_settings_now(cx);
                        app.notify_root_if_ai_header_changed(before, cx);
                    }
                    true
                },
            ),
            window,
            cx,
        );
        self.defer_ai_panel_snapshot_flush(cx);
        cx.notify();
    }
}
