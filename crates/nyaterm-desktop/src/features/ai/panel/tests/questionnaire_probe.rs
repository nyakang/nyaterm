//! Optional native questionnaire captures containing synthetic questions only.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::{
    App, AppContext as _, Bounds, Entity, MouseMoveEvent, PlatformInput, WindowBounds,
    WindowOptions, point, px, size,
};
use nyaterm_core::ai::harness::AgentToolRegistry;
use nyaterm_core::{AiMode, AppRuntime, RuntimeMode};
use serde_json::json;

use super::CompactAiHost;
use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
use crate::features::NyaTermApp;
use crate::features::ai::panel::texts::TextOwner;
use crate::test_support::TestConfigDir;

const PROMPT: &str = "分析内存还剩多少";

fn prepare_question(app: &Entity<NyaTermApp>, cx: &mut App) {
    app.update(cx, |app, cx| {
        let mut settings = app.ai.settings_config_cloned();
        settings.enabled = true;
        app.ai.replace_settings_config(settings, false);
        // This synthetic job stays pending, so the fixture cannot call a provider.
        app.ai
            .begin_chat_request(PROMPT.into(), AiMode::Agent, None);
        app.ai.begin_native_run(
            serde_json::from_value(json!({
                "mode": "agent", "action": "generate_command", "userInput": PROMPT
            }))
            .unwrap(),
        );
        let call = AgentToolRegistry::parse(
            &[],
            &json!({
                "action": "request_user_input",
                "arguments": {"questions": [{
                    "id": "memory",
                    "question": "你是想分析 192.0.2.10 这台服务器的哪项内存情况？",
                    "options": [
                        "还剩多少可用内存，同时查看主要占用进程",
                        "只查看内存总量、已用和可用",
                        "排查内存占用过高或内存泄漏",
                        "其他，请补充说明"
                    ]
                }]}
            })
            .to_string(),
        )
        .unwrap();
        let questions = serde_json::from_value(call.arguments["questions"].clone()).unwrap();
        app.ai.begin_native_call(call).unwrap();
        app.ai.wait_native_user(questions).unwrap();
        app.flush_ai_panel_snapshot(cx);
    });
}

fn fixture_ready(app: &Entity<NyaTermApp>, cx: &mut App) -> bool {
    let panel = app.read(cx).ai_panel.clone();
    let text = {
        let panel = panel.read(cx);
        let Some(snapshot) = panel.snapshot() else {
            return false;
        };
        let Some(questionnaire) = &snapshot.native_questionnaire else {
            return false;
        };
        if questionnaire.read(cx).current_index(cx) != Some(0)
            || questionnaire
                .read(cx)
                .input(0)
                .is_none_or(|input| input.read(cx).component_state().is_none())
        {
            return false;
        }
        let Some(message) = snapshot.messages.first() else {
            return false;
        };
        panel.text_state(TextOwner::Message(message.id.clone()), "answer")
    };
    let Some(text) = text else {
        return false;
    };
    text.select_all(cx);
    let ready = text.selected_text(cx) == PROMPT;
    text.clear_selection(cx);
    ready
}

#[test]
#[ignore = "native questionnaire fixture; run alone with NYATERM_AI_QUESTIONNAIRE_PROBE_DIR"]
fn ai_questionnaire_native_probe() {
    crate::preload_i18n().unwrap();
    let output = PathBuf::from(std::env::var("NYATERM_AI_QUESTIONNAIRE_PROBE_DIR").unwrap());
    std::fs::create_dir_all(&output).unwrap();
    let root = TestConfigDir::new("nyaterm-ai-questionnaire-probe");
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
                .open_window_sync(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                            None,
                            size(px(300.), px(700.)),
                            cx,
                        ))),
                        show: true,
                        focus: false,
                        ..Default::default()
                    },
                    move |window, cx| {
                        let host = cx.new(|_| CompactAiHost {
                            panel,
                            width: 300.,
                            height: 700.,
                        });
                        cx.new(|cx| nyaterm_ui::nya_root(host, window, cx))
                    },
                )
                .unwrap();
            cx.spawn(async move |cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(600))
                    .await;
                cx.update(|cx| {
                    app.update(cx, |app, cx| {
                        app.settings.set_language("zh-CN");
                        app.sync_component_theme(cx);
                    });
                    nyaterm_i18n::apply_locale("zh-CN");
                    prepare_question(&app, cx);
                });
                for theme in ["github-dark", "solarized-light"] {
                    cx.update(|cx| {
                        app.update(cx, |app, cx| {
                            app.settings.set_appearance_theme(theme.into());
                            app.sync_component_theme(cx);
                            app.flush_ai_panel_snapshot(cx);
                        });
                    });
                    let deadline = Instant::now() + Duration::from_secs(3);
                    loop {
                        let ready = cx
                            .update_window(window.into(), |_, window, cx| {
                                window.draw(cx).clear(cx);
                                fixture_ready(&app, cx)
                            })
                            .unwrap();
                        if ready {
                            break;
                        }
                        assert!(
                            Instant::now() < deadline,
                            "questionnaire did not mount: {theme}"
                        );
                        cx.background_executor()
                            .timer(Duration::from_millis(50))
                            .await;
                    }
                    // Let virtual row measurements settle and avoid incidental hover chrome.
                    for _ in 0..3 {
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
                    let file = output.join(format!("ai-questionnaire-{theme}.png"));
                    cx.background_executor()
                        .spawn(async move { crate::test_support::save_screenshot(image, file).unwrap() })
                        .await;
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    drop(root);
}
