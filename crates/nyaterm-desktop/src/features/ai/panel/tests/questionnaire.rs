use std::time::Duration;

use crate::features::runtime_jobs::AiChatWorkerEvent;
use gpui::{Entity, TestAppContext, VisualTestContext};
use nyaterm_agent_client::acp::questions::AgentQuestions;
use nyaterm_core::AiMode;
use nyaterm_core::ai::external_agents::ExternalAgentProfile;
use nyaterm_core::ai::harness::{AgentRunStatus, AgentToolRegistry};
use nyaterm_ui::questionnaire::{NyaQuestionnaireEvent, NyaQuestionnaireState};
use serde_json::{Value, json};

use super::{compact_draw, sized_host};
use crate::features::NyaTermApp;
use crate::test_support::{TestAppCleanup, TestConfigDir};

fn ask(
    app: &Entity<NyaTermApp>,
    vcx: &mut VisualTestContext,
    questions: Value,
) -> (String, String, Entity<NyaQuestionnaireState>) {
    let result = vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            // Keep the synthetic model job pending so submitting cannot start a provider.
            app.ai
                .begin_chat_request("Inspect resources".into(), AiMode::Agent, None);
            app.ai.begin_native_run(
                serde_json::from_value(json!({
                    "mode": "agent", "action": "generate_command", "userInput": "Inspect resources"
                }))
                .unwrap(),
            );
            let call = AgentToolRegistry::parse(
                &[],
                &json!({"action": "request_user_input", "arguments": {"questions": questions}})
                    .to_string(),
            )
            .unwrap();
            let call_id = call.id.clone();
            let questions = serde_json::from_value(call.arguments["questions"].clone()).unwrap();
            let (run_id, _, _) = app.ai.begin_native_call(call).unwrap();
            app.ai.wait_native_user(questions).unwrap();
            app.flush_ai_panel_snapshot(cx);
            let questionnaire = app
                .ai_panel
                .read(cx)
                .snapshot()
                .unwrap()
                .native_questionnaire
                .clone()
                .unwrap();
            (run_id, call_id, questionnaire)
        })
    });
    compact_draw(app, vcx);
    result
}

fn settle_choice(app: &Entity<NyaTermApp>, vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.advance_clock(Duration::from_secs(1));
    compact_draw(app, vcx);
}

#[test]
fn narrow_questionnaire_wraps_choices_and_click_submits_the_original_answer() {
    let root = TestConfigDir::new("nyaterm-questionnaire-narrow");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = sized_host(&mut cx, root.path(), 300.);
    let long_answer = "Show available memory, the processes using the most memory, and whether the server is under memory pressure.";
    ask(
        &app,
        vcx,
        json!([{
            "id": "memory", "question": "Which memory information should be inspected?",
            "options": [long_answer, "Totals only"]
        }]),
    );
    let host = vcx.debug_bounds("ai-compact-host").unwrap();
    let first = vcx.debug_bounds("nya-questionnaire-choice-0-0").unwrap();
    let second = vcx.debug_bounds("nya-questionnaire-choice-0-1").unwrap();
    assert!(first.left() >= host.left() && first.right() <= host.right());
    assert!(
        second.top() >= first.bottom(),
        "choices form a vertical list"
    );
    assert!(first.size.height > second.size.height, "long options wrap");
    vcx.simulate_click(first.center(), gpui::Modifiers::default());
    settle_choice(&app, vcx);
    vcx.update(|window, cx| {
        let app = app.read(cx);
        let context = app.ai.native_request_context().unwrap();
        assert_eq!(context.turns.len(), 1);
        assert_eq!(context.turns[0].results.len(), 1);
        assert_eq!(
            context.turns[0].results[0].value,
            json!({"answers": {"memory": long_answer}})
        );
        let snapshot = app.ai_panel.read(cx).snapshot().unwrap();
        assert!(snapshot.native_questionnaire.is_none());
        assert!(
            snapshot
                .prompt_input
                .read(cx)
                .component_focus_handle(cx)
                .is_focused(window)
        );
    });
}

#[test]
fn questionnaire_back_navigation_preserves_choices_and_freeform_enter_submits_all_answers() {
    let root = TestConfigDir::new("nyaterm-questionnaire-navigation");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = sized_host(&mut cx, root.path(), 300.);
    let (_, _, questionnaire) = ask(
        &app,
        vcx,
        json!([
            {"id": "metric", "question": "Which metric?", "options": ["Memory", "Disk"]},
            {"id": "target", "question": "Which target?", "options": ["All hosts", "Current host"]}
        ]),
    );
    let first = vcx.debug_bounds("nya-questionnaire-choice-0-0").unwrap();
    vcx.simulate_click(first.center(), gpui::Modifiers::default());
    settle_choice(&app, vcx);
    vcx.update(|_, cx| {
        assert_eq!(questionnaire.read(cx).current_index(cx), Some(1));
        assert_eq!(
            app.read(cx).ai.native_run_view().unwrap().status,
            AgentRunStatus::WaitingForUser
        );
    });
    let previous = vcx.debug_bounds("nya-questionnaire-previous").unwrap();
    vcx.simulate_click(previous.center(), gpui::Modifiers::default());
    compact_draw(&app, vcx);
    vcx.update(|_, cx| {
        assert_eq!(questionnaire.read(cx).current_index(cx), Some(0));
        assert_eq!(
            questionnaire.read(cx).answer("metric", cx).as_deref(),
            Some("Memory")
        );
    });
    vcx.simulate_keystrokes("2");
    settle_choice(&app, vcx);
    vcx.update(|window, cx| {
        let input = questionnaire.read(cx).input(1).unwrap();
        window.focus(&input.read(cx).component_focus_handle(cx), cx);
    });
    vcx.simulate_keystrokes("enter");
    compact_draw(&app, vcx);
    vcx.update(|_, cx| {
        assert_eq!(
            app.read(cx).ai.native_run_view().unwrap().status,
            AgentRunStatus::WaitingForUser
        );
    });
    vcx.simulate_input("2 database hosts");
    compact_draw(&app, vcx);
    vcx.update(|_, cx| {
        assert_eq!(
            questionnaire.read(cx).answer("target", cx).as_deref(),
            Some("2 database hosts")
        );
        assert_eq!(questionnaire.read(cx).current_index(cx), Some(1));
    });
    vcx.simulate_keystrokes("enter");
    compact_draw(&app, vcx);
    vcx.update(|_, cx| {
        let context = app.read(cx).ai.native_request_context().unwrap();
        assert_eq!(
            context.turns[0].results[0].value,
            json!({"answers": {"metric": "Disk", "target": "2 database hosts"}})
        );
    });
}

#[test]
fn questionnaire_draft_survives_scope_switch_and_stale_events_cannot_answer_or_restart_a_run() {
    let root = TestConfigDir::new("nyaterm-questionnaire-scope");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = sized_host(&mut cx, root.path(), 300.);
    vcx.update(|_, cx| app.update(cx, |app, _| app.ai.switch_scope("terminal:owner")));
    let (_, _, questionnaire) = ask(
        &app,
        vcx,
        json!([{"id": "target", "question": "Which target?"}]),
    );
    vcx.simulate_input("database host");
    compact_draw(&app, vcx);
    vcx.update(|_, cx| {
        assert_eq!(
            questionnaire.read(cx).answer("target", cx).as_deref(),
            Some("database host")
        );
        app.update(cx, |app, cx| {
            app.ai.switch_scope("terminal:other");
            app.flush_ai_panel_snapshot(cx);
        });
        questionnaire.update(cx, |_, cx| {
            cx.emit(NyaQuestionnaireEvent::Submitted(vec![(
                "target".into(),
                "stale answer".into(),
            )]));
        });
    });
    compact_draw(&app, vcx);
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            assert_eq!(app.ai.active_scope_key(), "terminal:other");
            app.ai.switch_scope("terminal:owner");
            assert_eq!(
                app.ai.native_run_view().unwrap().status,
                AgentRunStatus::WaitingForUser
            );
            assert!(app.ai.native_request_context().unwrap().turns.is_empty());
            app.flush_ai_panel_snapshot(cx);
            assert_eq!(
                app.ai_panel
                    .read(cx)
                    .snapshot()
                    .unwrap()
                    .native_questionnaire
                    .as_ref(),
                Some(&questionnaire)
            );
        });
        assert_eq!(
            questionnaire.read(cx).answer("target", cx).as_deref(),
            Some("database host")
        );
    });
    compact_draw(&app, vcx);
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| app.cancel_ai_chat(cx));
        questionnaire.update(cx, |_, cx| {
            cx.emit(NyaQuestionnaireEvent::Submitted(vec![(
                "target".into(),
                "stale answer".into(),
            )]));
        });
    });
    compact_draw(&app, vcx);
    vcx.update(|_, cx| {
        let app = app.read(cx);
        assert_eq!(
            app.ai.native_run_view().unwrap().status,
            AgentRunStatus::Cancelled
        );
        assert!(!app.ai.chat_is_pending());
        assert_eq!(
            app.ai.native_request_context().unwrap().turns[0].results[0].value["code"],
            "cancelled"
        );
    });
}

#[test]
fn focus_pending_entry_reopens_background_questionnaire_without_losing_its_draft() {
    let root = TestConfigDir::new("nyaterm-questionnaire-focus-pending");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = sized_host(&mut cx, root.path(), 300.);
    vcx.update(|_, cx| app.update(cx, |app, _| app.ai.switch_scope("terminal:owner")));
    let (_, _, questionnaire) = ask(
        &app,
        vcx,
        json!([{"id": "target", "question": "Which target?"}]),
    );
    vcx.simulate_input("database host");
    compact_draw(&app, vcx);
    let pending = vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.toggle_workspace_focus(cx);
            app.ai.switch_visible_scope("terminal:other");
            app.flush_ai_panel_snapshot(cx);
            assert!(app.workspace_focus_active());
            assert!(
                app.ai_panel
                    .read(cx)
                    .snapshot()
                    .unwrap()
                    .native_questionnaire
                    .is_none()
            );
            let pending = app.workspace_pending_ai_scopes();
            assert_eq!(pending.len(), 1);
            assert_eq!(pending[0].scope, "terminal:owner");
            assert_eq!(pending[0].questions, 1);
            assert_eq!(app.workspace_pending_count(), 1);
            pending[0].clone()
        })
    });
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.reveal_workspace_pending_scope(&pending, window, cx);
            assert!(app.workspace_focus_active());
            assert_eq!(app.ai.active_scope_key(), "terminal:owner");
            assert_eq!(
                app.ai_panel
                    .read(cx)
                    .snapshot()
                    .unwrap()
                    .native_questionnaire
                    .as_ref(),
                Some(&questionnaire)
            );
            assert_eq!(
                questionnaire.read(cx).answer("target", cx).as_deref(),
                Some("database host")
            );
            let side = app
                .panel_side_for_item(crate::models::NavItem::AiAssistant)
                .unwrap();
            assert_eq!(
                app.shell.panels.floating_panel(side),
                Some(crate::models::NavItem::AiAssistant)
            );
            app.cancel_ai_chat(cx);
            app.ai.switch_visible_scope("terminal:other");
            app.reveal_workspace_pending_scope(&pending, window, cx);
            assert_eq!(
                app.ai.active_scope_key(),
                "terminal:other",
                "resolved menu entries must not steal focus"
            );
            assert_eq!(app.workspace_pending_count(), 0);
        });
    });
}

#[test]
fn leaving_a_questionnaire_cancels_delayed_choice_confirmation_but_keeps_its_draft() {
    let root = TestConfigDir::new("nyaterm-questionnaire-pending-choice");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = sized_host(&mut cx, root.path(), 300.);
    vcx.update(|_, cx| app.update(cx, |app, _| app.ai.switch_scope("terminal:owner")));
    let (_, _, questionnaire) = ask(
        &app,
        vcx,
        json!([{"id": "target", "question": "Which target?", "options": ["Database", "Web"]}]),
    );
    let choice = vcx.debug_bounds("nya-questionnaire-choice-0-0").unwrap();
    vcx.simulate_click(choice.center(), gpui::Modifiers::default());
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.ai.switch_scope("terminal:other");
            app.flush_ai_panel_snapshot(cx);
        });
    });
    compact_draw(&app, vcx);
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.ai.switch_scope("terminal:owner");
            app.flush_ai_panel_snapshot(cx);
        });
    });
    settle_choice(&app, vcx);
    vcx.update(|_, cx| {
        assert_eq!(
            questionnaire.read(cx).answer("target", cx).as_deref(),
            Some("Database")
        );
        assert_eq!(
            app.read(cx).ai.native_run_view().unwrap().status,
            AgentRunStatus::WaitingForUser,
            "returning to a question must not revive the previous delayed submission"
        );
    });
}

fn start_codex_fixture(app: &mut NyaTermApp) -> (u64, String) {
    app.ai.switch_scope("terminal:owner");
    let mut profile = ExternalAgentProfile::new("fixture".into(), "codex");
    profile.enabled = true;
    profile.executable = "fixture".into();
    let mut settings = app.ai.settings_config_cloned();
    settings.external_agents = Some(vec![profile.clone()]);
    app.ai.replace_settings_config(settings, true);
    assert!(
        app.ai
            .set_chat_run_mode(AiMode::Agent, profile.agent_kind())
    );
    let job = app
        .ai
        .begin_chat_request("fixture".into(), AiMode::Agent, None);
    (job.job_id, job.session_id)
}

#[test]
fn codex_card_preserves_focus_and_submits_a_choice_and_text_while_streaming() {
    let root = TestConfigDir::new("nyaterm-codex-questions");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = sized_host(&mut cx, root.path(), 300.);
    let (questions, mut reply) = AgentQuestions::fixture("fixture", true);
    let (state, focus) = vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let (job_id, session_id) = start_codex_fixture(app);
            app.flush_ai_panel_snapshot(cx);
            let prompt = app
                .ai_panel
                .read(cx)
                .snapshot()
                .unwrap()
                .prompt_input
                .clone();
            let focus = prompt.read(cx).component_focus_handle(cx);
            window.focus(&focus, cx);
            app.dispatch_ai_chat_event(
                AiChatWorkerEvent::AcpQuestions {
                    job_id,
                    session_id: session_id.clone(),
                    questions,
                },
                cx,
            );
            app.dispatch_ai_chat_event(
                AiChatWorkerEvent::Delta {
                    job_id,
                    session_id,
                    text_delta: "Still working".into(),
                    reasoning_delta: None,
                },
                cx,
            );
            app.flush_ai_panel_snapshot(cx);
            assert_eq!(app.workspace_pending_count(), 2);
            let view = app.ai.acp_question_view().unwrap();
            assert!(view.asynchronous);
            (view.state, focus)
        })
    });
    compact_draw(&app, vcx);
    vcx.update(|window, _| assert!(focus.is_focused(window)));
    let host = vcx.debug_bounds("ai-compact-host").unwrap();
    let first = vcx.debug_bounds("nya-questionnaire-choice-0-0").unwrap();
    assert!(first.left() >= host.left() && first.right() <= host.right());
    assert!(vcx.debug_bounds("ai-codex-questionnaire").is_some());
    vcx.simulate_click(first.center(), gpui::Modifiers::default());
    settle_choice(&app, vcx);
    vcx.update(|window, cx| {
        assert_eq!(state.read(cx).current_index(cx), Some(1));
        let input = state.read(cx).input(1).unwrap();
        window.focus(&input.read(cx).component_focus_handle(cx), cx);
    });
    vcx.simulate_input("my details");
    vcx.simulate_keystrokes("enter");
    compact_draw(&app, vcx);
    assert_eq!(
        serde_json::to_value(reply.try_recv().unwrap().unwrap()).unwrap(),
        json!({"action":"accept","content":{"scope":"Selected","summary":"my details"}})
    );
    assert!(vcx.debug_bounds("ai-codex-questionnaire").is_none());
    vcx.update(|_, cx| {
        assert_eq!(app.read(cx).workspace_pending_count(), 0);
        assert!(app.read(cx).ai.chat_is_pending());
    });
}

#[test]
fn codex_questions_keep_drafts_across_scopes_prioritize_blocking_and_expire_on_cancel() {
    let root = TestConfigDir::new("nyaterm-codex-question-scopes");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = sized_host(&mut cx, root.path(), 360.);
    let (background, mut reply) = AgentQuestions::fixture("fixture", true);
    let (blocking, mut skipped) = AgentQuestions::fixture("fixture", false);
    let (job_id, draft) = vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let (job_id, _) = start_codex_fixture(app);
            assert!(app.receive_acp_questions(job_id, background.clone(), cx));
            let draft = app.ai.acp_question_view().unwrap().state;
            draft.update(cx, |state, cx| {
                state.set_input_value("scope", "draft", window, cx)
            });
            app.flush_ai_panel_snapshot(cx);
            (job_id, draft)
        })
    });
    compact_draw(&app, vcx);
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.ai.switch_scope("terminal:other");
            app.flush_ai_panel_snapshot(cx);
            assert!(app.ai.acp_question_view().is_none());
            assert!(!app.ai.answer_acp_questions(background.id(), &[]));
            assert_eq!(app.workspace_pending_count(), 2);
        })
    });
    compact_draw(&app, vcx);
    assert!(vcx.debug_bounds("ai-codex-questionnaire").is_none());
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.ai.switch_scope("terminal:owner");
            assert!(app.receive_acp_questions(job_id, blocking.clone(), cx));
            assert_eq!(app.ai.acp_question_view().unwrap().id, blocking.id());
            assert!(!app.ai.answer_acp_questions(background.id(), &[]));
            assert!(app.ai.answer_acp_questions(blocking.id(), &[]));
            assert_eq!(
                serde_json::to_value(skipped.try_recv().unwrap().unwrap()).unwrap(),
                json!({"action":"decline"})
            );
            assert!(app.ai.chat_is_pending());
            assert_eq!(app.ai.acp_question_view().unwrap().state, draft);
            assert_eq!(draft.read(cx).answer("scope", cx).as_deref(), Some("draft"));
            assert!(reply.try_recv().unwrap().is_none());
            app.cancel_ai_chat(cx);
            assert!(!background.is_pending());
            assert!(!app.ai.answer_acp_questions(background.id(), &[]));
            assert!(app.ai.acp_question_view().is_none());
            let (stale, _rx) = AgentQuestions::fixture("fixture", true);
            assert!(!app.receive_acp_questions(job_id, stale, cx));
        })
    });
}
