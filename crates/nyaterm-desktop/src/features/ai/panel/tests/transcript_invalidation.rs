use super::{compact_host, transcript_message};
use crate::features::ai::panel::AiPanelSnapshot;
use crate::features::ai::panel::transcript::{AiTranscriptRow, transcript_update};
use crate::features::ai::state::harness::NativeRunView;
use crate::features::capability_runtime::CapabilityApprovalRequest;
use crate::features::capability_runtime::approvals::NativeCapabilityApproval;
use crate::test_support::{TestAppCleanup, TestConfigDir};
use gpui::TestAppContext;
use nyaterm_core::ai::AiMessageRole;
use nyaterm_core::ai::external_agents::AcpPermissionView;
use nyaterm_core::ai::harness::{
    AgentQuestion, AgentRunStatus, AgentVerification, AgentVerificationStatus,
};
use std::sync::Arc;

fn assert_only_row_remeasured(previous: &AiPanelSnapshot, next: &AiPanelSnapshot, index: usize) {
    let old_rows = AiTranscriptRow::project(&previous.transcript_view());
    let rows = AiTranscriptRow::project(&next.transcript_view());
    let update = transcript_update(Some(previous), next, &old_rows, &rows);
    assert!(!update.reset);
    assert!(update.splice.is_none());
    assert!(!update.remeasure_all);
    assert_eq!(update.remeasure, vec![index..index + 1]);
}

#[test]
fn changing_window_density_remeasures_transcript_without_replacing_rows() {
    let root = TestConfigDir::new("nyaterm-transcript-density-invalidation");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    let previous = vcx.update(|_, cx| app.read(cx).ai_panel.read(cx).snapshot().unwrap().clone());
    let mut next = previous.clone();
    next.chrome.metrics.density = nyaterm_ui::sizing::UiDensity::Compact;
    let rows = AiTranscriptRow::project(&previous.transcript_view());
    let update = transcript_update(Some(&previous), &next, &rows, &rows);
    assert!(update.remeasure_all);
    assert!(!update.reset);
    assert!(update.splice.is_none());
    assert_eq!(previous.ui_font_family, next.ui_font_family);
}

#[test]
fn unchanged_approval_ids_still_remeasure_changed_native_and_acp_contents() {
    let root = TestConfigDir::new("nyaterm-transcript-approval-invalidation");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    let mut previous =
        vcx.update(|_, cx| app.read(cx).ai_panel.read(cx).snapshot().unwrap().clone());
    previous.messages = vec![transcript_message(0)].into();
    previous.native_approvals = ["first", "second"]
        .into_iter()
        .map(|id| NativeCapabilityApproval {
            run_id: "run".into(),
            ai_session_id: "conversation".into(),
            approval: CapabilityApprovalRequest {
                request_id: id.into(),
                approval_instance_id: format!("approval-{id}"),
                client: "fixture".into(),
                capability: "terminal.execute".into(),
                target: Some("target".into()),
                parameter_summary: "original".into(),
                risk_level: "high".into(),
                destructive: false,
                allow_session: false,
            },
            command: Some("pwd".into()),
        })
        .collect::<Vec<_>>()
        .into();
    previous.acp_approvals = vec![AcpPermissionView {
        id: "external".into(),
        profile_id: "profile".into(),
        title: "Read files".into(),
        details: "original".into(),
        allow_once: true,
    }]
    .into();
    let rows = AiTranscriptRow::project(&previous.transcript_view());
    let native_index = rows
        .iter()
        .position(|row| matches!(row, AiTranscriptRow::NativeApproval { request_id, .. } if request_id == "second"))
        .unwrap();
    let acp_index = rows
        .iter()
        .position(|row| matches!(row, AiTranscriptRow::AcpApproval { .. }))
        .unwrap();
    let unchanged = transcript_update(Some(&previous), &previous, &rows, &rows);
    assert!(unchanged.remeasure.is_empty());
    for field in ["command", "summary", "scope"] {
        let mut next = previous.clone();
        let approval = &mut Arc::make_mut(&mut next.native_approvals)[1];
        match field {
            "command" => approval.command = Some("pwd\nls".into()),
            "summary" => approval.approval.parameter_summary = "expanded parameters".into(),
            "scope" => approval.approval.allow_session = true,
            _ => unreachable!(),
        }
        assert_only_row_remeasured(&previous, &next, native_index);
    }
    for field in ["details", "permission"] {
        let mut next = previous.clone();
        let approval = &mut Arc::make_mut(&mut next.acp_approvals)[0];
        match field {
            "details" => approval.details = "expanded details\nsecond line".into(),
            "permission" => approval.allow_once = false,
            _ => unreachable!(),
        }
        assert_only_row_remeasured(&previous, &next, acp_index);
    }
}

#[test]
fn native_run_details_remeasure_when_borrowed_summary_stays_the_same() {
    let root = TestConfigDir::new("nyaterm-transcript-run-invalidation");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    let mut previous =
        vcx.update(|_, cx| app.read(cx).ai_panel.read(cx).snapshot().unwrap().clone());
    let mut answer = transcript_message(1);
    Arc::make_mut(&mut answer).role = AiMessageRole::Assistant;
    previous.messages = vec![transcript_message(0), answer].into();
    previous.native_run = Some(NativeRunView {
        used_steps: 1,
        run_id: "run".into(),
        call_id: Some("call".into()),
        status: AgentRunStatus::WaitingForUser,
        plan: Default::default(),
        questions: vec![AgentQuestion {
            id: "question".into(),
            question: "Which directory?".into(),
            options: None,
        }],
        verification: Some(AgentVerification {
            status: AgentVerificationStatus::Unverified,
            summary: "Pending verification".into(),
        }),
    });
    let rows = AiTranscriptRow::project(&previous.transcript_view());
    let run_index = rows
        .iter()
        .position(|row| matches!(row, AiTranscriptRow::NativeRun { .. }))
        .unwrap();
    for field in ["call", "question", "verification"] {
        let mut next = previous.clone();
        let run = next.native_run.as_mut().unwrap();
        match field {
            "call" => run.call_id = Some("another-call".into()),
            "question" => run.questions[0].question = "Which destination directory?".into(),
            "verification" => {
                run.verification.as_mut().unwrap().summary = "New evidence".into();
            }
            _ => unreachable!(),
        }
        assert_only_row_remeasured(&previous, &next, run_index);
    }
}
