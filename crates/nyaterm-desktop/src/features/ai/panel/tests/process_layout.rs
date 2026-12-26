use std::sync::Arc;

use gpui::{Entity, TestAppContext, VisualTestContext, px};
use nyaterm_core::ai::{AiAgentStepStatus, AiMessageRole};

use super::{
    chat_card, compact_host, edit_panel_snapshot, linked_command_step, sized_host,
    transcript_message,
};
use crate::features::NyaTermApp;
use crate::features::ai::panel::AiPanelSnapshot;
use crate::features::ai::panel::texts::TextOwner;
use crate::features::ai::panel::transcript::AiTranscriptRow;
use crate::features::ai::presentation::{AiAgentStepKind, AiResponsePhase};
use crate::test_support::{TestAppCleanup, TestConfigDir};

fn process_snapshot(snapshot: &mut AiPanelSnapshot) {
    let user = transcript_message(0);
    let mut activity = transcript_message(1);
    let activity_message = Arc::make_mut(&mut activity);
    activity_message.role = AiMessageRole::Assistant;
    activity_message.content = "Inspect the disk without changing files.".into();
    activity_message.reasoning_content =
        Some("Check mounts before interpreting disk usage.".into());
    activity_message.command_cards = vec![chat_card("agent-fixture")];
    let mut final_message = transcript_message(2);
    let answer = Arc::make_mut(&mut final_message);
    answer.role = AiMessageRole::Assistant;
    answer.content = "No storage pressure was detected.".into();
    snapshot.messages = vec![user, activity, final_message].into();
    let mut step = linked_command_step(AiAgentStepStatus::Completed);
    step.step.kind = AiAgentStepKind::Observation;
    step.step.source_message_id = Some("message-1".into());
    step.step.exit_code = Some(0);
    step.step.observation = Some("\nFilesystem  Size  Used\n/dev/test  10G  1G".into());
    snapshot.agent_steps = vec![step].into();
    snapshot.expanded_execution_groups = vec!["message-0".into()].into();
}

fn visible_text_keys(
    app: &Entity<NyaTermApp>,
    vcx: &mut VisualTestContext,
) -> Vec<(TextOwner, String)> {
    vcx.update(|_, cx| {
        let panel = app.read(cx).ai_panel.read(cx);
        let snapshot = panel.snapshot().unwrap();
        panel
            .transcript_text_order(
                snapshot,
                &AiTranscriptRow::project(&snapshot.transcript_view()),
            )
            .into_iter()
            .map(|(_, key)| key)
            .collect()
    })
}

#[test]
fn process_narration_and_reasoning_wait_for_explicit_expansion_even_while_streaming() {
    let root = TestConfigDir::new("nyaterm-ai-process-thought");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    edit_panel_snapshot(&app, vcx, process_snapshot);
    let message = TextOwner::Message("message-1".into());
    let thought_key = (message.clone(), "thought".into());
    let narration_key = (message.clone(), "answer".into());
    assert!(vcx.debug_bounds("ai-thought-toggle-message-1").is_some());
    assert!(vcx.debug_bounds("ai-copy-message-1").is_none());
    assert!(vcx.debug_bounds("ai-answer-message-2").is_some());
    let keys = visible_text_keys(&app, vcx);
    assert!(!keys.contains(&thought_key));
    assert!(!keys.contains(&narration_key));

    edit_panel_snapshot(&app, vcx, |snapshot| {
        snapshot.messages = snapshot.messages[..2].to_vec().into();
        snapshot.running = true;
        snapshot.streaming_assistant_id = Some("message-1".into());
        snapshot.response_phase = AiResponsePhase::Thinking;
    });
    let keys = visible_text_keys(&app, vcx);
    assert!(!keys.contains(&thought_key));
    assert!(!keys.contains(&narration_key));

    edit_panel_snapshot(&app, vcx, |snapshot| {
        snapshot.expanded_message_thoughts = vec!["message-1".into()].into();
    });
    let keys = visible_text_keys(&app, vcx);
    assert!(keys.contains(&thought_key));
    assert!(keys.contains(&narration_key));
    let thought = vcx.update(|_, cx| {
        app.read(cx)
            .ai_panel
            .read(cx)
            .text_state(message.clone(), "thought")
            .unwrap()
    });
    vcx.update(|_, cx| thought.select_all(cx));
    edit_panel_snapshot(&app, vcx, |snapshot| {
        let mut messages = snapshot.messages.to_vec();
        Arc::make_mut(&mut messages[1])
            .content
            .push_str(" Then inspect inode use.");
        snapshot.messages = messages.into();
        snapshot.response_phase = AiResponsePhase::Responding;
    });
    assert!(visible_text_keys(&app, vcx).contains(&thought_key));
    edit_panel_snapshot(&app, vcx, |snapshot| {
        snapshot.expanded_message_thoughts = Vec::new().into();
    });
    assert!(!visible_text_keys(&app, vcx).contains(&thought_key));
    vcx.update(|_, cx| assert_eq!(thought.selected_text(cx), ""));
}

#[test]
fn expanding_output_keeps_visual_and_selection_order_consistent_and_clears_hidden_selection() {
    let root = TestConfigDir::new("nyaterm-ai-process-output");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    edit_panel_snapshot(&app, vcx, |snapshot| {
        process_snapshot(snapshot);
        let mut messages = snapshot.messages.to_vec();
        let message = Arc::make_mut(&mut messages[1]);
        message.command_cards.push(message.command_cards[0].clone());
        snapshot.messages = messages.into();
    });
    let command = TextOwner::Command("agent-fixture".into());
    let script_key = (command.clone(), "script".into());
    let output_key = (command.clone(), "output".into());
    let target_key = (command.clone(), "target-label".into());
    let keys = visible_text_keys(&app, vcx);
    assert!(keys.contains(&script_key));
    assert!(!keys.contains(&output_key));
    assert!(!keys.contains(&(command.clone(), "output-preview".into())));
    assert!(!keys.contains(&(command.clone(), "exit-code".into())));
    assert_eq!(keys.iter().filter(|key| **key == target_key).count(), 1);
    let script = vcx.debug_bounds("ai-command-body-agent-fixture").unwrap();
    let output = vcx.debug_bounds("ai-command-output-agent-fixture").unwrap();
    assert!(output.top() >= script.bottom());
    assert!(
        vcx.debug_bounds("ai-command-output-body-agent-fixture")
            .is_none()
    );

    edit_panel_snapshot(&app, vcx, |snapshot| {
        let mut steps = snapshot.agent_steps.to_vec();
        steps[0].output_open = true;
        snapshot.agent_steps = steps.into();
    });
    assert!(
        vcx.debug_bounds("ai-command-output-body-agent-fixture")
            .is_some()
    );
    let keys = visible_text_keys(&app, vcx);
    let script_index = keys.iter().position(|key| key == &script_key).unwrap();
    let output_index = keys.iter().position(|key| key == &output_key).unwrap();
    assert!(script_index < output_index);
    let mut unique = std::collections::HashSet::new();
    assert!(keys.into_iter().all(|key| unique.insert(key)));
    let output = vcx.update(|_, cx| {
        app.read(cx)
            .ai_panel
            .read(cx)
            .text_state(command.clone(), "output")
            .unwrap()
    });
    vcx.update(|_, cx| output.select_all(cx));
    edit_panel_snapshot(&app, vcx, |snapshot| {
        let mut steps = snapshot.agent_steps.to_vec();
        steps[0].output_open = false;
        snapshot.agent_steps = steps.into();
    });
    vcx.update(|_, cx| assert_eq!(output.selected_text(cx), ""));
}

#[test]
fn failed_bare_tools_keep_the_error_visible_when_the_observation_is_empty() {
    let root = TestConfigDir::new("nyaterm-ai-empty-failure-output");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    edit_panel_snapshot(&app, vcx, |snapshot| {
        process_snapshot(snapshot);
        let mut step = linked_command_step(AiAgentStepStatus::Failed);
        step.step.step_index = 3;
        step.step.kind = AiAgentStepKind::ToolProgress;
        step.step.title = "Tool sftp_read_text".into();
        step.step.source_message_id = Some("message-1".into());
        step.step.command_card_id = None;
        step.step.command = None;
        step.step.observation = Some(" \n".into());
        step.step.detail = "Permission denied reading the requested file".into();
        let mut steps = snapshot.agent_steps.to_vec();
        steps.push(step);
        snapshot.agent_steps = steps.into();
    });
    assert!(vcx.debug_bounds("ai-agent-output-3").is_none());
    assert!(vcx.debug_bounds("ai-text-Step(3)-detail").is_some());
    assert!(visible_text_keys(&app, vcx).contains(&(TextOwner::Step(3), "detail".into())));
}

#[test]
fn tool_headers_and_previews_fit_narrow_and_wide_panels_in_both_themes() {
    for width in [240., 320., 480.] {
        let root = TestConfigDir::new("nyaterm-ai-process-width");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let (app, ref mut vcx) = sized_host(&mut cx, root.path(), width);
        for theme in ["github-dark", "solarized-light"] {
            let palette = nyaterm_ui::theme_palette(theme);
            vcx.update(|_, cx| {
                nyaterm_ui::apply_component_theme(palette, gpui::font("Arial"), px(12.), cx)
            });
            edit_panel_snapshot(&app, vcx, |snapshot| {
                process_snapshot(snapshot);
                snapshot.chrome.palette = palette;
                let mut messages = snapshot.messages.to_vec();
                Arc::make_mut(&mut messages[1]).command_cards[0].command =
                    "printf '%s' ".repeat(100);
                snapshot.messages = messages.into();
            });
            let card = vcx.debug_bounds("ai-command-agent-fixture").unwrap();
            let viewport = vcx.debug_bounds("ai-transcript-viewport").unwrap();
            assert!(card.left() >= viewport.left() && card.right() <= viewport.right());
            for selector in [
                "ai-command-header-agent-fixture-status",
                "ai-command-header-agent-fixture-risk",
                "ai-command-body-agent-fixture",
                "ai-command-output-agent-fixture",
            ] {
                let element = vcx.debug_bounds(selector).unwrap();
                assert!(
                    element.left() >= card.left() && element.right() <= card.right(),
                    "{selector} escapes the {width}px {theme} card"
                );
            }
            assert!(
                vcx.debug_bounds("ai-command-body-agent-fixture")
                    .unwrap()
                    .size
                    .height
                    <= px(116.)
            );
        }
    }
}
