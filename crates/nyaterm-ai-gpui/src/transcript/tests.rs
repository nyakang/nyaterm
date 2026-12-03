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
    expanded_execution_plans: Vec<String>,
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
            expanded_execution_plans: &self.expanded_execution_plans,
            agent_history_expanded: self.agent_history_expanded,
            native_run: None,
            native_approvals: Vec::new(),
            acp_approvals: Vec::new(),
        }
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
fn internal_planning_steps_never_create_standalone_history_rows() {
    let mut snapshot = Fixture::default();
    let mut planning = linked_command_step(AiAgentStepStatus::Planning);
    planning.step.kind = crate::presentation::AiAgentStepKind::Planning;
    planning.step.command_card_id = None;
    planning.step.source_message_id = None;
    planning.step.command = None;
    snapshot.agent_steps = vec![planning].into();
    for running in [true, false] {
        snapshot.running = running;
        for expanded in [false, true] {
            snapshot.agent_history_expanded = expanded;
            assert!(AiTranscriptRow::project(&snapshot.transcript_view()).is_empty());
        }
    }
}

#[test]
fn standalone_tools_and_failures_are_visible_without_internal_progress_rows() {
    let snapshot = Fixture {
        agent_steps: [
            ("Tool tool", AiAgentStepStatus::Tool),
            ("update_plan", AiAgentStepStatus::Completed),
            ("Tool Search project files", AiAgentStepStatus::Completed),
            ("update_plan", AiAgentStepStatus::Failed),
            ("update_plan", AiAgentStepStatus::NeedsApproval),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, (title, status))| {
            let mut step = linked_command_step(status);
            step.step.step_index = index as u16;
            step.step.kind = crate::presentation::AiAgentStepKind::ToolProgress;
            step.step.title = title.into();
            step.step.command_card_id = None;
            step.step.source_message_id = None;
            step.step.command = None;
            step
        })
        .collect::<Vec<_>>()
        .into(),
        ..Fixture::default()
    };
    let rows = AiTranscriptRow::project(&snapshot.transcript_view());
    let visible_steps: Vec<_> = rows
        .iter()
        .filter_map(|row| match row {
            AiTranscriptRow::AgentStep { step_index, .. } => Some(*step_index),
            _ => None,
        })
        .collect();
    assert_eq!(visible_steps, vec![2, 3, 4]);
    assert!(
        !rows
            .iter()
            .any(|row| matches!(row, AiTranscriptRow::AgentHeader))
    );
}

#[test]
fn successful_plan_updates_leave_the_plan_header_without_an_empty_activity_message() {
    use crate::presentation::AiAgentStepKind;
    use crate::transcript::{AiActivitySummary, NativeRunSummary};
    use nyaterm_core::ai::harness::{AgentPlan, AgentPlanTask, AgentRunStatus, AgentTaskStatus};

    let mut messages: Vec<_> = (0..3).map(transcript_message).collect();
    Arc::make_mut(&mut messages[1]).role = AiMessageRole::Assistant;
    Arc::make_mut(&mut messages[1]).content.clear();
    Arc::make_mut(&mut messages[2]).role = AiMessageRole::Assistant;
    let mut step = linked_command_step(AiAgentStepStatus::Completed);
    step.step.kind = AiAgentStepKind::ToolProgress;
    step.step.title = "update_plan".into();
    step.step.source_message_id = Some("message-1".into());
    step.step.command_card_id = None;
    step.step.command = None;
    let fixture = Fixture {
        messages: messages.into(),
        agent_steps: vec![step].into(),
        expanded_execution_groups: vec!["message-0".into()],
        ..Default::default()
    };
    let plan = AgentPlan {
        tasks: vec![AgentPlanTask {
            id: "inspect".into(),
            description: "Inspect filesystem capacity".into(),
            status: AgentTaskStatus::Completed,
            verification: None,
        }],
    };
    let mut view = fixture.transcript_view();
    view.native_run = Some(NativeRunSummary {
        run_id: "run",
        status: AgentRunStatus::Completed,
        plan: &plan,
        has_questions: false,
        has_verification: false,
    });
    let rows = AiTranscriptRow::project(&view);
    assert_eq!(rows.len(), 3);
    assert!(matches!(
        &rows[0],
        AiTranscriptRow::Message { index: 0, .. }
    ));
    let AiTranscriptRow::Execution { group } = &rows[1] else {
        panic!("plan summary must retain its request header");
    };
    assert!(AiActivitySummary::project(&view, group).from_plan);
    assert!(matches!(
        &rows[2],
        AiTranscriptRow::FinalMessage { index: 2, .. }
    ));

    let mut narrated = fixture.clone();
    let mut messages = narrated.messages.to_vec();
    Arc::make_mut(&mut messages[1]).content = "Actual model explanation".into();
    narrated.messages = messages.into();
    assert!(
        AiTranscriptRow::project(&narrated.transcript_view())
            .iter()
            .any(|row| { matches!(row, AiTranscriptRow::ActivityMessage { index: 1, .. }) })
    );
}

#[test]
fn empty_activity_messages_remain_visible_while_thinking_or_when_a_step_fails() {
    use crate::presentation::AiAgentStepKind;
    let mut messages: Vec<_> = (0..2).map(transcript_message).collect();
    Arc::make_mut(&mut messages[1]).role = AiMessageRole::Assistant;
    Arc::make_mut(&mut messages[1]).content.clear();
    let mut step = linked_command_step(AiAgentStepStatus::Tool);
    step.step.kind = AiAgentStepKind::ToolProgress;
    step.step.title = "Tool tool".into();
    step.step.source_message_id = Some("message-1".into());
    step.step.command_card_id = None;
    step.step.command = None;
    let mut fixture = Fixture {
        messages: messages.into(),
        agent_steps: vec![step].into(),
        expanded_execution_groups: vec!["message-0".into()],
        running: true,
        streaming_assistant_id: Some("message-1".into()),
        ..Default::default()
    };
    for phase in [AiResponsePhase::Thinking, AiResponsePhase::ToolArguments] {
        fixture.response_phase = phase;
        assert!(
            AiTranscriptRow::project(&fixture.transcript_view())
                .iter()
                .any(|row| { matches!(row, AiTranscriptRow::ActivityMessage { index: 1, .. }) })
        );
    }
    fixture.running = false;
    fixture.response_phase = AiResponsePhase::Ended;
    assert!(
        !AiTranscriptRow::project(&fixture.transcript_view())
            .iter()
            .any(|row| { matches!(row, AiTranscriptRow::ActivityMessage { index: 1, .. }) })
    );
    let mut steps = fixture.agent_steps.to_vec();
    steps[0].step.status = AiAgentStepStatus::Failed;
    fixture.agent_steps = steps.into();
    assert!(
        AiTranscriptRow::project(&fixture.transcript_view())
            .iter()
            .any(|row| { matches!(row, AiTranscriptRow::ActivityMessage { index: 1, .. }) })
    );
}

#[test]
fn activity_summary_counts_visible_tools_once_without_internal_progress() {
    use crate::presentation::AiAgentStepKind;
    use crate::transcript::{AiActivityStatus, AiActivitySummary, AiExecutionGroup};
    let mut messages: Vec<_> = (0..3).map(transcript_message).collect();
    Arc::make_mut(&mut messages[1]).role = AiMessageRole::Assistant;
    Arc::make_mut(&mut messages[1]).command_cards =
        vec![chat_card("agent-fixture"), chat_card("agent-fixture")];
    Arc::make_mut(&mut messages[2]).role = AiMessageRole::Assistant;
    let mut command = linked_command_step(AiAgentStepStatus::Completed);
    command.step.source_message_id = Some("message-1".into());
    command.step.exit_code = Some(0);
    let mut steps = vec![command];
    for (title, kind, status) in [
        (
            "Tool tool",
            AiAgentStepKind::ToolProgress,
            AiAgentStepStatus::Tool,
        ),
        (
            "update_plan",
            AiAgentStepKind::ToolProgress,
            AiAgentStepStatus::Completed,
        ),
        (
            "Tool Search files",
            AiAgentStepKind::ToolProgress,
            AiAgentStepStatus::Completed,
        ),
        (
            "update_plan",
            AiAgentStepKind::ToolProgress,
            AiAgentStepStatus::Failed,
        ),
        (
            "Planning",
            AiAgentStepKind::Planning,
            AiAgentStepStatus::Failed,
        ),
        (
            "Historic command",
            AiAgentStepKind::Command,
            AiAgentStepStatus::Completed,
        ),
    ] {
        let mut step = linked_command_step(status);
        step.step.step_index = steps.len() as u16;
        step.step.kind = kind;
        step.step.title = title.into();
        step.step.source_message_id = Some("message-1".into());
        step.step.command_card_id = None;
        step.step.command = None;
        if kind == AiAgentStepKind::Command {
            step.step.command_card_id = Some("missing-historic-card".into());
            step.step.command = Some("pwd".into());
        }
        steps.push(step);
    }
    let fixture = Fixture {
        messages: messages.into(),
        agent_steps: steps.into(),
        ..Default::default()
    };
    let view = fixture.transcript_view();
    let group = AiExecutionGroup::project(&view).pop().unwrap();
    let summary = AiActivitySummary::project(&view, &group);
    assert_eq!((summary.completed, summary.total), (5, 5));
    assert_eq!(summary.status, AiActivityStatus::Failed);
    assert_eq!(group.step_count(&view), summary.total);

    let mut hidden = fixture.clone();
    let mut messages = hidden.messages.to_vec();
    Arc::make_mut(&mut messages[1]).command_cards.clear();
    hidden.messages = messages.into();
    hidden.agent_steps = fixture.agent_steps[1..3].to_vec().into();
    let view = hidden.transcript_view();
    let group = AiExecutionGroup::project(&view).pop().unwrap();
    assert_eq!(AiActivitySummary::project(&view, &group).total, 0);
    assert_eq!(
        group.step_count(&view),
        0,
        "fallback counts must also omit hidden phases"
    );
}

#[test]
fn activity_filter_preserves_narration_reasoning_and_attachment_only_messages() {
    use crate::presentation::AiAgentStepKind;
    use nyaterm_core::ai::AiAttachment;
    for payload in 0..3 {
        let mut messages: Vec<_> = (0..2).map(transcript_message).collect();
        let assistant = Arc::make_mut(&mut messages[1]);
        assistant.role = AiMessageRole::Assistant;
        assistant.content.clear();
        match payload {
            0 => assistant.content = "Actual model explanation".into(),
            1 => assistant.reasoning_content = Some("Actual model reasoning".into()),
            _ => {
                assistant.attachments = vec![AiAttachment {
                    id: "result".into(),
                    name: "result.txt".into(),
                    ..Default::default()
                }]
            }
        }
        let mut step = linked_command_step(AiAgentStepStatus::Completed);
        step.step.kind = AiAgentStepKind::ToolProgress;
        step.step.title = "update_plan".into();
        step.step.source_message_id = Some("message-1".into());
        step.step.command_card_id = None;
        step.step.command = None;
        let fixture = Fixture {
            messages: messages.into(),
            agent_steps: vec![step].into(),
            expanded_execution_groups: vec!["message-0".into()],
            ..Default::default()
        };
        assert!(
            AiTranscriptRow::project(&fixture.transcript_view())
                .iter()
                .any(|row| { matches!(row, AiTranscriptRow::ActivityMessage { index: 1, .. }) }),
            "payload {payload} must remain accessible"
        );
    }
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
fn plan_disclosure_remeasures_only_its_open_request_header() {
    let mut previous = Fixture::default();
    let mut messages: Vec<_> = (0..6).map(transcript_message).collect();
    for index in [1, 2, 4, 5] {
        Arc::make_mut(&mut messages[index]).role = AiMessageRole::Assistant;
    }
    Arc::make_mut(&mut messages[1]).command_cards = vec![chat_card("agent-first")];
    Arc::make_mut(&mut messages[4]).command_cards = vec![chat_card("agent-second")];
    previous.messages = messages.into();
    previous.expanded_execution_groups = vec!["message-0".into()];
    let rows = AiTranscriptRow::project(&previous.transcript_view());
    let header = rows
        .iter()
        .position(
            |row| matches!(row, AiTranscriptRow::Execution { group } if group.id == "message-0"),
        )
        .unwrap();

    let mut next = previous.clone();
    next.expanded_execution_plans = vec!["message-0".into()];
    let update = transcript_update(Some(&previous), &next, &rows, &rows);
    assert_eq!(update.remeasure, vec![header..header + 1]);
    assert!(!update.reset && update.splice.is_none() && !update.remeasure_all);

    next.expanded_execution_plans = vec!["message-3".into()];
    let update = transcript_update(Some(&previous), &next, &rows, &rows);
    assert!(
        update.remeasure.is_empty(),
        "a collapsed request has no visible plan"
    );
}

#[test]
fn streamed_reasoning_remains_folded_until_the_user_opens_it() {
    let mut fixture = Fixture {
        running: true,
        streaming_assistant_id: Some("message-1".into()),
        response_phase: AiResponsePhase::Thinking,
        ..Default::default()
    };
    assert!(!fixture.transcript_view().activity_thought_open("message-1"));

    fixture.expanded_message_thoughts.push("message-1".into());
    for phase in [
        AiResponsePhase::Thinking,
        AiResponsePhase::ToolArguments,
        AiResponsePhase::Responding,
        AiResponsePhase::Ended,
    ] {
        fixture.response_phase = phase;
        assert!(fixture.transcript_view().activity_thought_open("message-1"));
    }
    fixture.expanded_message_thoughts.clear();
    fixture.response_phase = AiResponsePhase::Thinking;
    assert!(!fixture.transcript_view().activity_thought_open("message-1"));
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
