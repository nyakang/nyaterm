use nyaterm_agent_client::acp::permissions::AgentPermissionRequest;
use nyaterm_core::ai::external_agents::{AcpPermissionView, profile_id};

use gpui::{Entity, Subscription};
use nyaterm_agent_client::acp::questions::{AgentQuestions, MAX_PENDING};
use nyaterm_ui::questionnaire::NyaQuestionnaireState;

use super::AiFeatureState;

pub(in crate::features::ai) struct PendingQuestions {
    pub request: AgentQuestions,
    pub state: Entity<NyaQuestionnaireState>,
    pub _subscription: Subscription,
}

#[derive(Clone)]
pub(in crate::features::ai) struct QuestionView {
    pub id: String,
    pub asynchronous: bool,
    pub state: Entity<NyaQuestionnaireState>,
}

impl AiFeatureState {
    pub(in crate::features) fn add_acp_approval(
        &mut self,
        job_id: u64,
        approval: AgentPermissionRequest,
    ) -> bool {
        self.chat
            .acp_approvals
            .retain(AgentPermissionRequest::is_pending);
        if job_id != self.chat.job_id
            || !self.chat.pending
            || profile_id(&self.chat.agent_kind) != Some(approval.view().profile_id.as_str())
            || !approval.is_pending()
            || self.chat.acp_approvals.len() >= 32
        {
            approval.respond(false);
            return false;
        }
        self.chat.acp_approvals.push(approval);
        true
    }

    pub(in crate::features) fn acp_approval_views(&self) -> Vec<AcpPermissionView> {
        self.chat
            .acp_approvals
            .iter()
            .filter(|request| request.is_pending())
            .map(|request| request.view().clone())
            .collect()
    }

    pub(in crate::features) fn respond_to_acp_approval(&mut self, id: &str, allow: bool) {
        let Some(index) = self
            .chat
            .acp_approvals
            .iter()
            .position(|request| request.view().id == id)
        else {
            return;
        };
        let request = self.chat.acp_approvals.remove(index);
        request.respond(
            allow
                && self.chat.pending
                && self
                    .chat
                    .cancel
                    .as_ref()
                    .is_some_and(|cancel| !cancel.load(std::sync::atomic::Ordering::Acquire))
                && profile_id(&self.chat.agent_kind) == Some(request.view().profile_id.as_str()),
        );
    }

    fn accepts_questions(&self, job_id: u64, request: &AgentQuestions) -> bool {
        job_id == self.chat.job_id
            && self.chat.pending
            && profile_id(&self.chat.agent_kind) == Some(request.profile_id())
            && self
                .chat
                .cancel
                .as_ref()
                .is_some_and(|flag| !flag.load(std::sync::atomic::Ordering::Acquire))
            && request.is_pending()
    }

    pub(in crate::features::ai) fn add_acp_questions(
        &mut self,
        job_id: u64,
        form: PendingQuestions,
    ) -> bool {
        self.chat
            .acp_questions
            .retain(|entry| entry.request.is_pending());
        if !self.accepts_questions(job_id, &form.request)
            || self.chat.acp_questions.len() >= MAX_PENDING
        {
            form.request.skip();
            return false;
        }
        // A blocking request can arrive while a background question is open.
        // Retain the earlier form and its draft until the blocking one is answered.
        let index = self
            .chat
            .acp_questions
            .partition_point(|entry| form.request.asynchronous() || !entry.request.asynchronous());
        self.chat.acp_questions.insert(index, form);
        true
    }

    pub(in crate::features::ai) fn acp_question_view(&self) -> Option<QuestionView> {
        let form = self
            .chat
            .acp_questions
            .iter()
            .find(|form| self.accepts_questions(self.chat.job_id, &form.request))?;
        Some(QuestionView {
            id: form.request.id().to_owned(),
            asynchronous: form.request.asynchronous(),
            state: form.state.clone(),
        })
    }

    pub(in crate::features::ai) fn answer_acp_questions(
        &mut self,
        id: &str,
        answers: &[(String, String)],
    ) -> bool {
        let Some(form) = self.chat.acp_questions.first() else {
            return false;
        };
        if form.request.id() != id
            || !self.accepts_questions(self.chat.job_id, &form.request)
            || !form.request.submit(answers)
        {
            return false;
        }
        self.chat.acp_questions.remove(0);
        true
    }

    pub(in crate::features::ai) fn close_acp_questions(&mut self, job_id: u64, id: &str) -> bool {
        if job_id != self.chat.job_id {
            return false;
        }
        let count = self.chat.acp_questions.len();
        self.chat
            .acp_questions
            .retain(|entry| entry.request.id() != id);
        self.chat.acp_questions.len() != count
    }

    pub(super) fn clear_acp_requests(&mut self) {
        for form in self.chat.acp_questions.drain(..) {
            form.request.skip();
        }
        for request in self.chat.acp_approvals.drain(..) {
            request.respond(false);
        }
    }
}
