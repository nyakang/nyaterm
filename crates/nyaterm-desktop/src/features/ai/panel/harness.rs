use std::rc::Rc;

use gpui::{Context, Entity, IntoElement, div, prelude::*, rgb};
use nyaterm_core::ai::harness::{AgentRunStatus, AgentVerificationStatus};
use nyaterm_ui::questionnaire::{
    NyaQuestionnaireEvent, NyaQuestionnaireItem, NyaQuestionnaireState,
};
use rust_i18n::t;

use super::texts::TextOwner;
use super::{AiPanel, AiPanelSnapshot};
use crate::features::NyaTermApp;
use crate::features::ai::state::harness::{NativeQuestionnaire, NativeRunView};

impl NyaTermApp {
    pub(super) fn prepare_native_questionnaire(
        &mut self,
        view: Option<&NativeRunView>,
        cx: &mut Context<Self>,
    ) -> Option<Entity<NyaQuestionnaireState>> {
        let view = view.filter(|view| view.status == AgentRunStatus::WaitingForUser)?;
        let call_id = view.call_id.clone()?;
        if let Some(state) = self.ai.native_questionnaire() {
            return Some(state);
        }
        let items = view
            .questions
            .iter()
            .map(|question| NyaQuestionnaireItem {
                name: question.id.clone(),
                title: question.question.clone(),
                options: question.options.clone().unwrap_or_default(),
            })
            .collect();
        let state =
            cx.new(|cx| NyaQuestionnaireState::new(items, t!("ai.harness.customAnswer"), cx));
        let run_id = view.run_id.clone();
        let subscription = cx.subscribe(&state, move |app, _, event, cx| {
            if let NyaQuestionnaireEvent::Submitted(answers) = event {
                app.submit_native_agent_answers(&run_id, &call_id, answers, cx);
            }
        });
        self.ai.set_native_questionnaire(NativeQuestionnaire {
            state: state.clone(),
            _subscription: subscription,
        });
        Some(state)
    }
}

impl AiPanel {
    pub(super) fn native_run_card(
        &self,
        snapshot: &AiPanelSnapshot,
        view: NativeRunView,
        history: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = snapshot.chrome.palette;
        let mut card = div()
            .id("ai-native-run")
            .debug_selector(|| "ai-native-run".into())
            .w_full()
            .min_w_0()
            .p_2()
            .gap_2()
            .flex()
            .flex_col()
            .border_b_1()
            .border_color(rgb(palette.border))
            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS);
        if history && let Some(verification) = &view.verification {
            let label = match verification.status {
                AgentVerificationStatus::Verified => t!("ai.harness.verified"),
                AgentVerificationStatus::Unverified => t!("ai.harness.unverified"),
                AgentVerificationStatus::Blocked => t!("ai.harness.blocked"),
            };
            card = card.child(div().child(label).child(self.selectable_text(
                TextOwner::Run(view.run_id.clone()),
                "verification",
                false,
                cx,
            )));
        }
        if view.status == AgentRunStatus::WaitingForUser
            && let Some(state) = &snapshot.native_questionnaire
            && let Some(call_id) = view.call_id
        {
            let app = self.app.clone();
            card = card.child(nyaterm_ai_gpui::questionnaire::native_questionnaire_card(
                palette,
                state,
                Rc::new(move |window, cx| {
                    let _ = app.update(cx, |app, cx| {
                        if !app.ai.native_question_matches(&view.run_id, &call_id) {
                            return;
                        }
                        app.cancel_ai_chat(cx);
                        app.focus_text_input_if_present("ai.chat.prompt", window, cx);
                    });
                }),
            ));
        }
        card
    }
}
