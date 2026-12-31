//! Opt-in captures of the production native automation window with synthetic data.
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{
    App, AppContext as _, Bounds, Context, IntoElement, Render, Window, WindowBounds,
    WindowOptions, div, prelude::*, px, rgb, size,
};
use nyaterm_core::{
    models::{
        quick_commands::{QuickCommandCategory, QuickCommandsConfig},
        settings::AppSettingsSummary,
    },
    runtime::{AppRuntime, RuntimeMode},
    terminal_macro::{MacroKey, MacroStep, TerminalMacro},
    themes::appearance::ThemeMode,
};
use nyaterm_store::ConnectionStore;
use nyaterm_ui::nya_root;

use super::AutomationPage;
use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
use crate::features::NyaTermApp;
use crate::features::view_widgets::init_child_window_key_bindings;
use crate::test_support::{ProbeAssets, TestConfigDir};

struct CaptureParent;

impl Render for CaptureParent {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(0x10151b))
            .p_6()
            .text_color(rgb(0x9da7b1))
            .child("NyaTerm · synthetic automation visual fixture")
    }
}

fn macro_fixture() -> TerminalMacro {
    let mut document = TerminalMacro::new("capture-service-check".into(), "检查服务状态".into());
    document.description = "发送检查命令、等待终端输出，再填写本次运行的标记。".into();
    document.category_id = Some("capture-operations".into());
    document.steps = [
        MacroStep::SendText {
            text_mode: nyaterm_core::terminal_macro::MacroTextMode::Template,
            text: "printf 'Service ready\\n'".into(),
            enter: true,
        },
        MacroStep::WaitCommand { timeout_ms: 30_000 },
        MacroStep::WaitText {
            text_mode: nyaterm_core::terminal_macro::MacroTextMode::Template,
            text: "Service ready".into(),
            timeout_ms: 10_000,
        },
        MacroStep::Delay { milliseconds: 750 },
        MacroStep::RequestInput {
            prompt: "请输入本次检查的标记".into(),
            sensitive: false,
            enter: true,
        },
        MacroStep::SendKey {
            key: MacroKey::Enter,
        },
        MacroStep::PasteText {
            text_mode: nyaterm_core::terminal_macro::MacroTextMode::Template,
            text: "environment=staging\nowner=example\n".into(),
        },
    ]
    .into_iter()
    .map(|step| step.value())
    .collect();
    document
}

fn script_fixture() -> TerminalMacro {
    let source = r#"// 为本次运行选择一个已打开的终端会话。
let session = attach("target");

// 丢弃之前的输出，从当前命令开始等待。
discard_pending(session);
sendln(session, "printf 'Ready\\n'");

// 等待确认，然后记录结果。
wait_regex(session, r"Ready", 30000);
log("The target is ready.");

// 这个示例仅用于界面截图，不会被执行。
"#;
    let mut document = TerminalMacro::new_script(
        "capture-readiness-script".into(),
        "批量检查终端就绪状态".into(),
        source.into(),
    );
    document.description = "通过连接绑定复用同一段脚本，统一等待输出并记录结果。".into();
    document.category_id = Some("capture-operations".into());
    document
}

fn capture_settings() -> AppSettingsSummary {
    AppSettingsSummary {
        theme: "github-dark".into(),
        theme_mode: ThemeMode::Manual,
        language: "zh-CN".into(),
        ui_font_family: "Noto Sans CJK SC".into(),
        ui_font_size: 14,
        ..Default::default()
    }
}

fn capture_categories() -> Vec<QuickCommandCategory> {
    vec![QuickCommandCategory {
        id: "capture-operations".into(),
        name: "日常运维".into(),
        parent_id: None,
        sort_order: 0,
    }]
}

fn capture_documents(
    macro_document: &TerminalMacro,
    script_document: &TerminalMacro,
) -> Vec<TerminalMacro> {
    let mut second_macro = macro_document.clone();
    second_macro.id = "capture-deployment".into();
    second_macro.name = "部署前检查".into();
    second_macro.description = "复用终端操作步骤，减少重复输入。".into();
    let mut second_script = script_document.clone();
    second_script.id = "capture-report".into();
    second_script.name = "生成检查摘要".into();
    second_script.description = "等待指定输出并将结果写入运行日志。".into();
    vec![
        macro_document.clone(),
        script_document.clone(),
        second_macro,
        second_script,
    ]
}

fn seed_capture_store(path: &Path, documents: &[TerminalMacro]) {
    // Seed before GPUI starts: both the first frame and every asynchronous
    // bootstrap/refresh must observe the same locale, categories and documents.
    // The store is dropped before NyaTermApp opens its own worker connection.
    let store = ConnectionStore::open(path.join("config")).expect("open isolated fixture store");
    let settings = capture_settings();
    store
        .save_general_settings(&settings)
        .expect("seed fixture language");
    store
        .save_appearance_settings(&settings)
        .expect("seed fixture appearance");
    store
        .save_quick_commands(QuickCommandsConfig {
            commands: Vec::new(),
            categories: capture_categories(),
        })
        .expect("seed fixture categories");
    for document in documents {
        store
            .upsert_terminal_macro(document.clone(), None)
            .expect("seed fixture document");
    }
    // Editing a macro normally opts the commands into sync selection and
    // refreshes bootstrap state. No cloud account exists in this isolated DB.
    store
        .activate_terminal_macro_sync()
        .expect("seed macro participation");
}

#[test]
#[ignore = "native automation visual fixture; run alone with NYATERM_AUTOMATION_CAPTURE_DIR"]
fn automation_native_probe() {
    let Some(output) = std::env::var_os("NYATERM_AUTOMATION_CAPTURE_DIR") else {
        eprintln!("Set NYATERM_AUTOMATION_CAPTURE_DIR to capture the native automation window.");
        return;
    };
    let output = PathBuf::from(output);
    std::fs::create_dir_all(&output).expect("create automation capture directory");
    crate::preload_i18n().expect("load fixture translations");
    let root = TestConfigDir::new("nyaterm-automation-native-capture");
    let path = root.path().to_path_buf();
    let macro_document = macro_fixture();
    let script_document = script_fixture();
    let documents = capture_documents(&macro_document, &script_document);
    seed_capture_store(&path, &documents);

    gpui_platform::application()
        .with_assets(ProbeAssets::new())
        .run(move |cx: &mut App| {
            init_child_window_key_bindings(cx);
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
            app.update(cx, |app, cx| {
                app.settings.replace_summary(capture_settings());
                nyaterm_i18n::apply_locale("zh-CN");
                app.sync_component_theme(cx);
            });
            let parent = cx
                .open_window_sync(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                            None,
                            size(px(1280.), px(900.)),
                            cx,
                        ))),
                        show: true,
                        focus: false,
                        ..Default::default()
                    },
                    |window, cx| {
                        let view = cx.new(|_| CaptureParent);
                        cx.new(|cx| nya_root(view, window, cx))
                    },
                )
                .expect("open capture owner window");
            app.update(cx, |app, cx| {
                app.shell.remember_main_window(parent);
                app.commands
                    .replace_quick_command_catalog(Vec::new(), capture_categories());
                app.commands.macros.catalog.macros = documents.clone();
                app.open_automation_page(AutomationPage::Library, cx);
            });

            cx.spawn(async move |cx| {
                // This waits for production deferred window creation and the
                // first native frame, rather than rendering a separate mock UI.
                cx.background_executor()
                    .timer(Duration::from_millis(600))
                    .await;
                let handle = app
                    .read_with(cx, |app, _| app.commands.automation.window.handle())
                    .expect("native automation window opened");
                for (label, page) in [
                    ("library", AutomationPage::Library),
                    ("macro-editor", AutomationPage::MacroEditor),
                    ("script-editor", AutomationPage::ScriptEditor),
                    ("script-runs", AutomationPage::Runs),
                ] {
                    app.update(cx, |app, cx| match page {
                        AutomationPage::MacroEditor => app.edit_terminal_macro_now(
                            macro_document.clone(),
                            Some(macro_document.clone()),
                            cx,
                        ),
                        AutomationPage::ScriptEditor => {
                            app.commands.macros.editor = None;
                            app.edit_terminal_script_now(
                                script_document.clone(),
                                Some(script_document.clone()),
                                cx,
                            );
                        }
                        AutomationPage::Runs => {
                            app.run_terminal_script(
                                TerminalMacro::new_script(
                                    "capture-run".into(), "并发巡检报告（演示）".into(),
                                    "let child = spawn { log(\"子任务检查完成\"); };\nlog(\"开始检查\");\njoin(child);\nfail(\"演示错误：请检查配置\");".into(),
                                ),
                                crate::features::commands::terminal_scripts::ScriptBindings::default(),
                                cx,
                            ).expect("start synthetic script run");
                            app.open_automation_page(AutomationPage::Runs, cx);
                        }
                        _ => app.show_automation_library(cx),
                    });
                    for (width, height) in [(1040., 720.), (760., 520.)] {
                        cx.update_window(handle.into(), |_, window, _| {
                            window.resize(size(px(width), px(height)));
                            window.refresh();
                        })
                        .expect("resize native automation window");
                        cx.background_executor()
                            .timer(Duration::from_millis(600))
                            .await;
                        let image = cx
                            .update_window(handle.into(), |_, window, cx| {
                                // Keep the screenshot's locale and frame atomic even
                                // when another startup callback just refreshed labels.
                                app.update(cx, |app, cx| {
                                    app.settings.replace_summary(capture_settings());
                                    nyaterm_i18n::apply_locale("zh-CN");
                                    app.sync_component_theme(cx);
                                });
                                window.refresh();
                                window.draw(cx).clear(cx);
                                window.render_to_image().expect("capture native automation")
                            })
                            .expect("read native automation frame");
                        assert!(image.size().width.0 > 0 && image.size().height.0 > 0);
                        let file =
                            output.join(format!("automation-{label}-{width}x{height}-dark.png"));
                        cx.background_executor()
                            .spawn(async move {
                                crate::test_support::save_screenshot(image, &file).expect("save automation screenshot");
                                println!("{}", file.display());
                            })
                            .await;
                    }
                }
                app.update(cx, |app, cx| app.close_automation_window(cx));
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    drop(root);
}
