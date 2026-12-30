use std::rc::Rc;

use crate::features::ai::state::acp::{PendingQuestions, QuestionView};
use gpui::{Context, Entity, IntoElement, div, prelude::*, rgb};
use nyaterm_agent_client::acp::questions::AgentQuestions;
use nyaterm_core::ai::harness::{AgentRunStatus, AgentVerificationStatus};
use nyaterm_i18n::t;
use nyaterm_ui::NyaScrollable as _;
use nyaterm_ui::questionnaire::{
    NyaQuestionnaireEvent, NyaQuestionnaireItem, NyaQuestionnaireOption, NyaQuestionnaireState,
};

use super::texts::TextOwner;
use super::{AiPanel, AiPanelSnapshot};
use crate::features::NyaTermApp;
use crate::features::ai::state::harness::{NativeQuestionnaire, NativeRunView};

impl NyaTermApp {
    pub(in crate::features::ai) fn receive_acp_questions(
        &mut self,
        job_id: u64,
        request: AgentQuestions,
        cx: &mut Context<Self>,
    ) -> bool {
        let items = request
            .questions()
            .iter()
            .map(|question| NyaQuestionnaireItem {
                name: question.name.clone(),
                title: question.title.clone(),
                options: question
                    .choices
                    .iter()
                    .map(|choice| NyaQuestionnaireOption {
                        label: choice.label.clone(),
                        description: choice.description.clone(),
                    })
                    .collect(),
                required: !request.asynchronous(),
                allow_text: question.allows_text(),
            })
            .collect();
        let state =
            cx.new(|cx| NyaQuestionnaireState::new(items, t!("ai.harness.customAnswer"), cx));
        let id = request.id().to_owned();
        let subscription = cx.subscribe(&state, move |app, _, event, cx| {
            if let NyaQuestionnaireEvent::Submitted(answers) = event {
                app.answer_acp_questions(&id, answers, cx);
            }
        });
        self.ai.add_acp_questions(
            job_id,
            PendingQuestions {
                request,
                state,
                _subscription: subscription,
            },
        )
    }

    fn answer_acp_questions(
        &mut self,
        id: &str,
        answers: &[(String, String)],
        cx: &mut Context<Self>,
    ) {
        if self.ai.answer_acp_questions(id, answers) {
            self.defer_ai_panel_snapshot_flush(cx);
            cx.notify();
        }
    }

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
                options: question
                    .options
                    .clone()
                    .unwrap_or_default()
                    .into_iter()
                    .map(Into::into)
                    .collect(),
                required: true,
                allow_text: true,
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
    pub(super) fn acp_questions_card(
        &self,
        snapshot: &AiPanelSnapshot,
        view: &QuestionView,
    ) -> impl IntoElement {
        let app = self.app.clone();
        let id = view.id.clone();
        div()
            .id(("ai-codex-questions", view.state.entity_id()))
            .w_full()
            .min_w_0()
            .min_h_0()
            .max_h(gpui::relative(0.45))
            .child(nyaterm_ai_gpui::questionnaire::codex_questionnaire_card(
                snapshot.chrome.palette,
                &view.state,
                view.asynchronous,
                Rc::new(move |_, cx| {
                    let _ = app.update(cx, |app, cx| app.answer_acp_questions(&id, &[], cx));
                }),
            ))
            .overflow_y_scrollbar()
    }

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
