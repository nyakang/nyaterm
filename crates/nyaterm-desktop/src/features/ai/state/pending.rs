//! Read-only attention projections; requests remain owned by their originating jobs.

use nyaterm_core::ai::harness::AgentRunStatus;

use super::AiFeatureState;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::features) struct AiPendingScope {
    pub scope: String,
    pub ai_session_id: String,
    pub native_run_id: Option<String>,
    pub approvals: usize,
    pub questions: usize,
}

impl AiFeatureState {
    pub(in crate::features) fn pending_scope_candidates(&self) -> Vec<AiPendingScope> {
        let mut scopes = std::iter::once((self.active_scope_key.as_str(), &self.chat, &self.agent))
            .chain(
                self.inactive_scopes
                    .iter()
                    .map(|(scope, state)| (scope.as_str(), &state.chat, &state.agent)),
            )
            .filter_map(|(scope, chat, agent)| {
                let approvals = chat
                    .acp_approvals
                    .iter()
                    .filter(|request| request.is_pending())
                    .count();
                let native = agent.native.as_ref().filter(|native| {
                    !native.run.status.is_terminal() && !native.cancellation.is_cancelled()
                });
                let questions = native
                    .filter(|native| native.run.status == AgentRunStatus::WaitingForUser)
                    .map_or(0, |native| native.run.questions.len());
                let questions = questions
                    + chat
                        .acp_questions
                        .iter()
                        .filter(|form| form.request.is_pending())
                        .map(|form| form.request.questions().len())
                        .sum::<usize>();
                (approvals != 0 || questions != 0 || native.is_some()).then(|| AiPendingScope {
                    scope: scope.to_string(),
                    ai_session_id: chat.session_id.clone(),
                    native_run_id: native.map(|native| native.run.id.clone()),
                    approvals,
                    questions,
                })
            })
            .collect::<Vec<_>>();
        scopes.sort_by(|a, b| a.scope.cmp(&b.scope));
        scopes
    }
}
