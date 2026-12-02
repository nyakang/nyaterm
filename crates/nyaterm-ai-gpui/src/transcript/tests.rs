use super::{
    AiAgentStepPresentation, AiTranscriptRow, AiTranscriptUpdate, TranscriptIndex,
    TranscriptInvalidation, TranscriptView,
};
use crate::presentation::{AiAgentStepView, AiResponsePhase};
use nyaterm_core::ai::{AiAgentStepStatus, AiCommandCard, AiMessage, AiMessageRole, RiskLevel};
use std::sync::Arc;

#[derive(Clone, Default)]
struct Fixture {
    index: Arc<TranscriptIndex>,
    current_ai_session_id: String,
    owner_terminal_id: Option<String>,
    owner_connection_id: Option<String>,
    messages: Arc<[Arc<AiMessage>]>,
    agent_steps: Arc<[AiAgentStepPresentation]>,
    command_cards: Arc<[AiCommandCard]>,
    running: bool,
    streaming_assistant_id: Option<String>,
    response_phase: AiResponsePhase,
    expanded_message_thoughts: Vec<String>,
    expanded_command_details: Vec<String>,
    expanded_command_scripts: Vec<String>,
    expanded_execution_groups: Vec<String>,
    agent_history_expanded: bool,
}
impl Fixture {
    fn transcript_view(&self) -> TranscriptView<'_> {
        TranscriptView {
            index: &self.index,
            current_ai_session_id: &self.current_ai_session_id,
            owner_terminal_id: &self.owner_terminal_id,
            owner_connection_id: &self.owner_connection_id,
            messages: &self.messages,
            agent_steps: &self.agent_steps,
            command_cards: &self.command_cards,
            running: self.running,
            streaming_assistant_id: &self.streaming_assistant_id,
            response_phase: self.response_phase,
            expanded_message_thoughts: &self.expanded_message_thoughts,
            expanded_command_details: &self.expanded_command_details,
            expanded_command_scripts: &self.expanded_command_scripts,
            expanded_execution_groups: &self.expanded_execution_groups,
            agent_history_expanded: self.agent_history_expanded,
            native_run: None,
            native_approvals: Vec::new(),
            acp_approvals: Vec::new(),
        }
    }
    fn step_is_active(&self, index: u16) -> bool {
        self.transcript_view().step_is_active(index)
    }
    fn card_owner(&self, id: &str) -> Option<&str> {
        self.transcript_view().card_owner(id)
    }
    fn command_phase(&self, card: &AiCommandCard) -> crate::presentation::AiCommandPhase {
        self.transcript_view().command_phase(card)
    }
}
fn transcript_update(
    previous: Option<&Fixture>,
    next: &Fixture,
    old_rows: &[AiTranscriptRow],
    rows: &[AiTranscriptRow],
) -> AiTranscriptUpdate {
    let previous = previous.map(Fixture::transcript_view);
    AiTranscriptUpdate::between(
        previous.as_ref(),
        &next.transcript_view(),
        old_rows,
        rows,
        &TranscriptInvalidation::default(),
    )
}

fn transcript_message(index: usize) -> Arc<AiMessage> {
    Arc::new(AiMessage {
        attachments: Vec::new(),
        id: format!("message-{index}"),
        session_id: "fixture".to_string(),
        role: AiMessageRole::User,
        content: "fixture output\n".repeat(6),
        created_at: "2026-10-02T00:00:00Z".to_string(),
        reasoning_content: None,
        command_cards: Vec::new(),
    })
}

fn chat_card(id: &str) -> AiCommandCard {
    AiCommandCard {
        id: id.into(),
        title: "Inspect resources".into(),
        command: "echo fixture".into(),
        explanation: String::new(),
        risk_level: Some(RiskLevel::Low),
        risk_reason: Some("Read only".into()),
        expected_effect: "Show resources".into(),
        rollback: None,
        category: None,
        references: Vec::new(),
        target_terminal_session_id: Some("terminal-a".into()),
        target: None,
    }
}

fn linked_command_step(status: AiAgentStepStatus) -> AiAgentStepPresentation {
    AiAgentStepPresentation {
        step: AiAgentStepView {
            step_index: 0,
            status,
            kind: crate::presentation::AiAgentStepKind::Command,
            source_message_id: Some("message-0".into()),
            command_card_id: Some("agent-fixture".into()),
            exit_code: None,
            title: "Inspect resources".into(),
            detail: String::new(),
            thought: None,
            command: Some("echo fixture".into()),
            observation: None,
        },
        thought_open: false,
        output_open: false,
    }
}

#[test]
fn mixed_transcript_preserves_card_indices_and_remeasures_changed_agent_details() {
    let previous = Fixture {
        messages: (0..2).map(transcript_message).collect::<Vec<_>>().into(),
        agent_steps: (0..20)
            .map(|step_index| AiAgentStepPresentation {
                step: AiAgentStepView {
                    kind: crate::presentation::AiAgentStepKind::Command,
                    source_message_id: None,
                    command_card_id: None,
                    exit_code: None,
                    step_index,
                    status: AiAgentStepStatus::Completed,
                    title: "Fixture step".to_string(),
                    detail: String::new(),
                    thought: None,
                    command: None,
                    observation: Some("Fixture output".to_string()),
                },
                thought_open: false,
                output_open: false,
            })
            .collect::<Vec<_>>()
            .into(),
        command_cards: (0..10)
            .map(|index| AiCommandCard {
                id: format!("card-{index}"),
                title: "Fixture command".to_string(),
                command: "echo fixture".to_string(),
                explanation: String::new(),
                risk_level: None,
                risk_reason: None,
                expected_effect: String::new(),
                rollback: None,
                category: None,
                references: Vec::new(),
                target_terminal_session_id: None,
                target: None,
            })
            .collect::<Vec<_>>()
            .into(),
        ..Fixture::default()
    };
    let old_rows = AiTranscriptRow::project(&previous.transcript_view());
    assert_eq!(old_rows.len(), 26);
    assert!(matches!(
        old_rows[2],
        AiTranscriptRow::AgentStep {
            index: 4,
            step_index: 4
        }
    ));
    assert!(matches!(
        old_rows[25],
        AiTranscriptRow::Command { index: 7, .. }
    ));

    let mut next = previous.clone();
    next.messages = (0..3).map(transcript_message).collect::<Vec<_>>().into();
    let mut steps = next.agent_steps.to_vec();
    steps[19].output_open = true;
    next.agent_steps = steps.into();
    let rows = AiTranscriptRow::project(&next.transcript_view());
    let update = transcript_update(Some(&previous), &next, &old_rows, &rows);
    assert_eq!(
        update.splice,
        Some((2..2, 1)),
        "insert before the retained agent and command rows"
    );
    assert_eq!(
        update.remeasure,
        vec![18..19],
        "expanded output changes only its own row height"
    );
    assert!(!update.reset);
}

#[test]
fn transcript_deduplicates_ids_and_preserves_unrelated_commands_and_old_text() {
    use crate::presentation::{AiAgentStepKind, AiCommandPhase};
    let mut snapshot = Fixture::default();
    let mut message = transcript_message(0);
    let original = "Agent proposed `echo fixture`; legacy note";
    Arc::make_mut(&mut message).content = original.into();
    Arc::make_mut(&mut message).command_cards =
        vec![chat_card("agent-fixture"), chat_card("agent-fixture")];
    snapshot.messages = vec![message].into();
    snapshot.command_cards = vec![
        chat_card("agent-fixture"),
        chat_card("different-id"),
        chat_card("different-id"),
    ]
    .into();
    snapshot.agent_steps = vec![linked_command_step(AiAgentStepStatus::Running)].into();
    let rows = AiTranscriptRow::project(&snapshot.transcript_view());
    assert_eq!(rows.len(), 2);
    assert!(matches!(&rows[1], AiTranscriptRow::Command { id, index: 1 } if id == "different-id"));
    assert_eq!(snapshot.card_owner("agent-fixture"), Some("message-0"));
    assert_eq!(snapshot.messages[0].content, original);
    assert_eq!(
        snapshot.command_phase(&chat_card("agent-fixture")),
        AiCommandPhase::Running
    );
    snapshot.agent_steps = Vec::new().into();
    assert_eq!(
        snapshot.command_phase(&chat_card("agent-fixture")),
        AiCommandPhase::HistoryUnknown
    );
    let mut final_step = linked_command_step(AiAgentStepStatus::Completed);
    final_step.step.kind = AiAgentStepKind::FinalAnswer;
    final_step.step.command_card_id = None;
    snapshot.agent_steps = vec![final_step.clone()].into();
    assert_eq!(
        AiTranscriptRow::project(&snapshot.transcript_view()).len(),
        2
    );
    final_step.step.source_message_id = Some("unrelated-message".into());
    snapshot.agent_steps = vec![final_step].into();
    assert_eq!(
        AiTranscriptRow::project(&snapshot.transcript_view()).len(),
        3,
        "unrelated steps must remain visible"
    );
}

#[test]
fn linked_execution_changes_remeasure_only_the_owning_message() {
    let mut previous = Fixture::default();
    let mut messages = (0..3).map(transcript_message).collect::<Vec<_>>();
    Arc::make_mut(&mut messages[0]).command_cards = vec![chat_card("agent-fixture")];
    previous.messages = messages.into();
    previous.agent_steps = vec![linked_command_step(AiAgentStepStatus::Running)].into();
    let mut next = previous.clone();
    let mut steps = next.agent_steps.to_vec();
    steps[0].step.status = AiAgentStepStatus::Completed;
    steps[0].step.observation = Some("resource output".into());
    steps[0].output_open = true;
    next.agent_steps = steps.into();
    let update = transcript_update(
        Some(&previous),
        &next,
        &AiTranscriptRow::project(&previous.transcript_view()),
        &AiTranscriptRow::project(&next.transcript_view()),
    );
    assert_eq!(update.remeasure, vec![0..1]);
    assert!(update.splice.is_none() && !update.remeasure_all && !update.reset);
}

#[test]
fn advancing_and_stopping_agent_refreshes_activity_in_retained_rows() {
    let mut previous = Fixture::default();
    let mut planning = linked_command_step(AiAgentStepStatus::Planning);
    planning.step.kind = crate::presentation::AiAgentStepKind::Planning;
    planning.step.command_card_id = None;
    planning.step.source_message_id = None;
    previous.agent_steps = vec![planning.clone()].into();
    previous.running = true;
    assert!(previous.step_is_active(0));

    let mut next = previous.clone();
    planning.step.step_index = 1;
    next.agent_steps = vec![next.agent_steps[0].clone(), planning].into();
    assert!(!next.step_is_active(0));
    assert!(next.step_is_active(1));
    let update = transcript_update(
        Some(&previous),
        &next,
        &AiTranscriptRow::project(&previous.transcript_view()),
        &AiTranscriptRow::project(&next.transcript_view()),
    );
    assert!(update.splice.is_some());
    assert!(
        !AiTranscriptRow::project(&next.transcript_view())
            .iter()
            .any(|row| { matches!(row, AiTranscriptRow::AgentStep { step_index: 0, .. }) }),
        "earlier auxiliary activity is collapsed"
    );

    previous = next.clone();
    next.running = false;
    assert!(!next.step_is_active(1));
    let update = transcript_update(
        Some(&previous),
        &next,
        &AiTranscriptRow::project(&previous.transcript_view()),
        &AiTranscriptRow::project(&next.transcript_view()),
    );
    assert!(update.splice.is_some() && !update.reset);
    assert!(
        !AiTranscriptRow::project(&next.transcript_view())
            .iter()
            .any(|row| { matches!(row, AiTranscriptRow::AgentStep { .. }) })
    );
    next.agent_history_expanded = true;
    assert_eq!(
        AiTranscriptRow::project(&next.transcript_view())
            .iter()
            .filter(|row| { matches!(row, AiTranscriptRow::AgentStep { .. }) })
            .count(),
        2
    );
}

#[test]
fn execution_groups_do_not_merge_requests_or_promote_tool_narration_to_final_answers() {
    use crate::presentation::{AiAgentStepKind, AiResponsePhase};
    use crate::transcript::AiExecutionGroup;
    let mut snapshot = Fixture::default();
    let mut messages: Vec<_> = (0..6).map(transcript_message).collect();
    for index in [1, 2, 4, 5] {
        Arc::make_mut(&mut messages[index]).role = AiMessageRole::Assistant;
    }
    Arc::make_mut(&mut messages[1]).command_cards = vec![chat_card("agent-first")];
    Arc::make_mut(&mut messages[4]).command_cards = vec![chat_card("agent-second")];
    snapshot.messages = messages.into();
    let groups = AiExecutionGroup::project(&snapshot.transcript_view());
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].id, "message-0");
    assert_eq!(groups[0].final_message, Some(2));
    assert_eq!(groups[1].id, "message-3");
    assert_eq!(groups[1].final_message, Some(5));
    snapshot.expanded_execution_groups = vec!["message-0".into()];
    let rows = AiTranscriptRow::project(&snapshot.transcript_view());
    assert!(
        rows.iter()
            .any(|row| matches!(row, AiTranscriptRow::ActivityMessage { index: 1, .. }))
    );
    assert!(
        !rows
            .iter()
            .any(|row| matches!(row, AiTranscriptRow::ActivityMessage { index: 4, .. }))
    );
    let mut step = linked_command_step(AiAgentStepStatus::Running);
    step.step.kind = AiAgentStepKind::ToolProgress;
    step.step.command_card_id = None;
    step.step.source_message_id = Some("message-5".into());
    snapshot.agent_steps = vec![step].into();
    snapshot.running = true;
    snapshot.streaming_assistant_id = Some("message-5".into());
    snapshot.response_phase = AiResponsePhase::ToolArguments;
    let groups = AiExecutionGroup::project(&snapshot.transcript_view());
    assert!(!groups[0].is_live(&snapshot.transcript_view()));
    assert!(groups[1].is_live(&snapshot.transcript_view()));
    assert_eq!(
        groups[1].final_message, None,
        "tool narration stays in the process"
    );
}

#[test]
fn external_row_invalidations_remeasure_only_the_named_approval() {
    use super::ExternalRowKey;
    let fixture = Fixture::default();
    let mut view = fixture.transcript_view();
    view.native_approvals = vec!["native-first", "native-second"];
    view.acp_approvals = vec!["acp"];
    let rows = AiTranscriptRow::project(&view);
    assert!(matches!(&rows[0], AiTranscriptRow::Empty));
    assert!(
        matches!(&rows[1], AiTranscriptRow::NativeApproval { request_id, .. } if request_id == "native-first")
    );
    assert!(
        matches!(&rows[3], AiTranscriptRow::AcpApproval { request_id, .. } if request_id == "acp")
    );
    let invalidation = TranscriptInvalidation {
        external_changed: vec![ExternalRowKey::NativeApproval("native-second".into())],
        ..Default::default()
    };
    let update = AiTranscriptUpdate::between(Some(&view), &view, &rows, &rows, &invalidation);
    assert_eq!(update.remeasure, vec![2..3]);
    assert!(!update.reset && update.splice.is_none() && !update.remeasure_all);
}

#[test]
fn identical_row_ids_in_another_conversation_reset_the_transcript() {
    let previous = Fixture {
        messages: vec![transcript_message(0)].into(),
        ..Default::default()
    };
    let mut next = previous.clone();
    next.current_ai_session_id = "another-conversation".into();
    let rows = AiTranscriptRow::project(&previous.transcript_view());
    assert!(transcript_update(Some(&previous), &next, &rows, &rows).reset);
}

#[test]
fn index_matches_shared_inputs_and_falls_back_when_a_message_array_is_replaced() {
    let mut message = transcript_message(0);
    Arc::make_mut(&mut message).command_cards = vec![chat_card("agent-fixture")];
    let mut fixture = Fixture {
        messages: vec![message].into(),
        agent_steps: vec![linked_command_step(AiAgentStepStatus::Running)].into(),
        ..Default::default()
    };
    fixture.index = Arc::new(TranscriptIndex::build(&fixture.transcript_view()));
    assert!(fixture.index.matches(&fixture.transcript_view()));
    assert_eq!(fixture.card_owner("agent-fixture"), Some("message-0"));
    fixture.messages = vec![transcript_message(1)].into();
    assert!(!fixture.index.matches(&fixture.transcript_view()));
    assert!(fixture.card_owner("agent-fixture").is_none());
    assert!(
        fixture
            .transcript_view()
            .command_step("agent-fixture")
            .is_none()
    );
}
