//! Optional native rendering fixture using only synthetic messages and targets.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    App, AppContext as _, Bounds, Entity, MouseMoveEvent, PlatformInput, WindowBounds,
    WindowOptions, point, px, size,
};
use nyaterm_core::ai::harness::{AgentPlan, AgentPlanTask, AgentRunStatus, AgentTaskStatus};
use nyaterm_core::ai::{AiAgentStepStatus, AiMessageRole};
use nyaterm_core::{AppRuntime, RuntimeMode};

use super::{CompactAiHost, chat_card, linked_command_step, transcript_message};
use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
use crate::features::NyaTermApp;
use crate::features::ai::panel::texts::TextOwner;
use crate::features::ai::panel::{AiPanel, AiPanelSnapshot};
use crate::features::ai::presentation::{AiAgentStepKind, AiResponsePhase};
use crate::features::ai::state::harness::NativeRunView;
use crate::test_support::TestConfigDir;

fn fixture(snapshot: &mut AiPanelSnapshot, output_open: bool) {
    let mut user = transcript_message(0);
    Arc::make_mut(&mut user).content = "分析一下磁盘剩余容量".into();
    let mut messages = vec![user];
    let mut steps = Vec::new();
    for (index, command, output, failed) in [
        (
            1,
            "uname -srm\ndf -hT -x tmpfs -x devtmpfs\ndf -i -x tmpfs -x devtmpfs",
            "Filesystem  Type  Size  Used  Avail  Use%\n/dev/vda1  ext4  80G  31G  45G  41%\n/dev/vdb1  ext4  200G  67G  123G  36%",
            false,
        ),
        (
            2,
            "du -h --max-depth=1 /var | sort -h",
            "du: cannot read directory '/var/lib/private': Permission denied\n2.1G  /var/log\n8.4G  /var/lib",
            true,
        ),
    ] {
        let mut message = transcript_message(index);
        let message = Arc::make_mut(&mut message);
        message.role = AiMessageRole::Assistant;
        message.content = if failed {
            "继续检查主要目录占用。"
        } else {
            "先检查各分区的剩余空间和 inode 使用率。"
        }
        .into();
        message.reasoning_content = Some("结合挂载点判断是否存在容量压力。".into());
        let id = format!("agent-probe-{index}");
        let mut card = chat_card(&id);
        card.command = command.into();
        card.title = "检查磁盘容量".into();
        card.risk_level = Some(nyaterm_core::RiskLevel::Low);
        card.risk_reason = Some("只读取磁盘和目录信息".into());
        card.target_terminal_session_id = Some("172.16.0.100".into());
        message.command_cards = vec![card];
        messages.push(Arc::new(message.clone()));
        let mut step = linked_command_step(if failed {
            AiAgentStepStatus::Failed
        } else {
            AiAgentStepStatus::Completed
        });
        step.step.step_index = index as u16;
        step.step.source_message_id = Some(format!("message-{index}"));
        step.step.command_card_id = Some(id);
        step.step.kind = AiAgentStepKind::Observation;
        step.step.exit_code = Some(if failed { 1 } else { 0 });
        step.step.command = Some(command.into());
        step.step.observation = Some(output.into());
        step.output_open = output_open;
        steps.push(step);
    }
    let mut answer = transcript_message(3);
    let answer_message = Arc::make_mut(&mut answer);
    answer_message.role = AiMessageRole::Assistant;
    answer_message.content = "磁盘剩余空间充足。部分目录因权限限制未能完成统计。".into();
    messages.push(answer);
    snapshot.enabled = true;
    snapshot.running = false;
    snapshot.agent_mode = true;
    snapshot.agent_label = "NyaTerm".into();
    snapshot.streaming_assistant_id = None;
    snapshot.response_phase = AiResponsePhase::Ended;
    snapshot.messages = messages.into();
    snapshot.agent_steps = steps.into();
    snapshot.command_cards = Vec::new().into();
    snapshot.expanded_execution_groups = vec!["message-0".into()].into();
    snapshot.expanded_execution_plans = Vec::new().into();
    snapshot.expanded_message_thoughts = Vec::new().into();
    snapshot.native_run = Some(NativeRunView {
        run_id: "probe-run".into(),
        call_id: None,
        status: AgentRunStatus::Failed,
        plan: AgentPlan {
            tasks: vec![
                AgentPlanTask {
                    id: "disk".into(),
                    description: "检查磁盘、挂载点和 inode 使用情况".into(),
                    status: AgentTaskStatus::Completed,
                    verification: None,
                },
                AgentPlanTask {
                    id: "directories".into(),
                    description: "分析主要目录占用并给出容量结论".into(),
                    status: AgentTaskStatus::Blocked,
                    verification: None,
                },
            ],
        },
        questions: Vec::new(),
        answers: HashMap::new(),
        verification: None,
    });
}

fn fixture_texts_ready(panel: &Entity<AiPanel>, expected: &AiPanelSnapshot, cx: &mut App) -> bool {
    let states = {
        let panel = panel.read(cx);
        let mut sources = Vec::new();
        for message in expected.messages.iter() {
            if !panel.prepared_message(&message.id).is_some_and(|prepared| {
                prepared.display == message.content
                    && prepared.reasoning == message.reasoning_content
            }) {
                return false;
            }
            sources.push((
                TextOwner::Message(message.id.clone()),
                "answer",
                message.content.clone(),
            ));
            for card in &message.command_cards {
                sources.push((
                    TextOwner::Command(card.id.clone()),
                    "script",
                    card.command.clone(),
                ));
            }
        }
        for step in expected.agent_steps.iter().filter(|step| step.output_open) {
            if let Some(output) = &step.step.observation {
                sources.push((
                    TextOwner::Step(step.step.step_index),
                    "output",
                    output.clone(),
                ));
            }
        }
        sources
            .into_iter()
            .map(|(owner, purpose, source)| {
                panel
                    .text_state(owner, purpose)
                    .map(|state| (state, source))
            })
            .collect::<Option<Vec<_>>>()
    };
    let Some(states) = states else {
        return false;
    };
    states.into_iter().all(|(state, source)| {
        if !state.matches_source(&source) {
            return false;
        }
        // Selecting the parsed text verifies completion of the renderer's
        // asynchronous parse, not merely the requested message source.
        state.select_all(cx);
        let ready = state.selected_text(cx) == source;
        state.clear_selection(cx);
        ready
    })
}

#[test]
#[ignore = "native AI visual fixture; run alone with NYATERM_AI_PROCESS_PROBE_DIR"]
fn ai_process_native_probe() {
    crate::preload_i18n().unwrap();
    let output = PathBuf::from(std::env::var("NYATERM_AI_PROCESS_PROBE_DIR").unwrap());
    std::fs::create_dir_all(&output).unwrap();
    let root = TestConfigDir::new("nyaterm-ai-process-probe");
    let path = root.path().to_path_buf();
    gpui_platform::application()
        .with_assets(crate::test_support::ProbeAssets::new())
        .run(move |cx: &mut App| {
            let runtime = AppRuntime::from_parts_for_test(
                RuntimeMode::Portable,
                path.clone(),
                path.join("config"),
                path.join("logs"),
                path.join("cache"),
                None,
            );
            let stores = UiStoreHandles {
                startup_restore: cx.new(|_| StartupRestoreStore::default()),
                overlays: cx.new(|_| OverlayStore::default()),
            };
            let app = cx.new(|cx| NyaTermApp::new(runtime, stores, cx));
            let panel = app.read(cx).ai_panel.clone();
            let window = cx
                .open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                            None,
                            size(px(320.), px(1100.)),
                            cx,
                        ))),
                        show: true,
                        focus: false,
                        ..Default::default()
                    },
                    move |window, cx| {
                        let host = cx.new(|_| CompactAiHost {
                            panel,
                            width: 320.,
                            height: 1100.,
                        });
                        cx.new(|cx| nyaterm_ui::nya_root(host, window, cx))
                    },
                )
                .unwrap();
            cx.spawn(async move |cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(600))
                    .await;
                for theme in ["github-dark", "solarized-light"] {
                    for output_open in [false, true] {
                        let expected = cx.update(|cx| {
                            app.update(cx, |app, cx| {
                                app.settings.set_appearance_theme(theme.into());
                                app.settings.set_language("zh-CN");
                                app.sync_component_theme(cx);
                                app.flush_ai_panel_snapshot(cx);
                            });
                            nyaterm_i18n::apply_locale("zh-CN");
                            let panel = app.read(cx).ai_panel.clone();
                            panel.update(cx, |panel, cx| {
                                let mut snapshot = panel.snapshot().unwrap().clone();
                                fixture(&mut snapshot, output_open);
                                panel.set_snapshot(snapshot.clone(), cx);
                                panel
                                    .transcript_scroll
                                    .update(cx, |scroll, cx| scroll.scroll_to_item(0, cx));
                                snapshot
                            })
                        });
                        let deadline = Instant::now() + Duration::from_secs(3);
                        loop {
                            let ready = cx
                                .update_window(window.into(), |_, window, cx| {
                                    window.draw(cx).clear(cx);
                                    let panel = app.read(cx).ai_panel.clone();
                                    fixture_texts_ready(&panel, &expected, cx)
                                })
                                .unwrap();
                            if ready {
                                break;
                            }
                            assert!(
                                Instant::now() < deadline,
                                "AI fixture text did not become ready: {theme}, output_open={output_open}"
                            );
                            cx.background_executor()
                                .timer(Duration::from_millis(50))
                                .await;
                        }
                        // Allow text-layout observers and virtual-row measurements
                        // to settle, with no incidental hover controls in the frame.
                        for _ in 0..2 {
                            cx.update_window(window.into(), |_, window, cx| {
                                window.dispatch_event(
                                    PlatformInput::MouseMove(MouseMoveEvent {
                                        position: point(px(-20.), px(-20.)),
                                        ..Default::default()
                                    }),
                                    cx,
                                );
                                window.draw(cx).clear(cx);
                            })
                            .unwrap();
                            cx.background_executor()
                                .timer(Duration::from_millis(50))
                                .await;
                        }
                        let image = cx
                            .update_window(window.into(), |_, window, _| {
                                window.render_to_image().unwrap()
                            })
                            .unwrap();
                        let file = output.join(format!(
                            "ai-process-{theme}-{}.png",
                            if output_open { "output" } else { "compact" }
                        ));
                        cx.background_executor()
                            .spawn(async move { image.save(file).unwrap() })
                            .await;
                    }
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    drop(root);
}
