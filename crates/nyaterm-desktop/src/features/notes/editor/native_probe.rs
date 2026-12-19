//! Opt-in native fixture with synthetic content and an isolated data directory.
use std::{path::PathBuf, time::Duration};

use gpui::{App, AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};
use nyaterm_core::{AppRuntime, NoteDocument, RuntimeMode};
use nyaterm_notes_gpui::editor::NoteViewMode;

use super::NoteEditor;
use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
use crate::features::{NyaTermApp, view_widgets::ChildWindowSpec};
use crate::test_support::{ProbeAssets, TestConfigDir};

const DOCUMENT: &str = "# Docker 运维手册\n\n记录常用操作，执行前先选择目标会话。支持 **加粗**、*强调* 和 [文内跳转](#检查服务)。\n\n## 检查服务\n\n查看容器状态和最近日志。\n\n```bash\ndocker ps --format 'table {{.Names}}\\t{{.Status}}'\ndocker logs --tail 50 nginx\n```\n\n## 发布前检查\n\n- [x] 确认目标环境\n- [ ] 备份配置文件\n- [ ] 检查健康状态\n\n> 分别运行命令时，每次使用独立子 Shell。\n\n| 检查项 | 预期结果 |\n| --- | --- |\n| HTTP 状态 | 200 OK |\n| 剩余空间 | 大于 20% |\n\n## Python 示例\n\n```python\nfrom pathlib import Path\nprint(Path.cwd())\n```\n\n## 回滚步骤\n\n保留上一版本镜像，并记录发布时使用的配置。\n";

#[test]
#[ignore = "native notes fixture; run alone with NYATERM_NOTES_PROBE_DIR"]
fn notes_editor_native_probe() {
    crate::preload_i18n().unwrap();
    let output = PathBuf::from(std::env::var("NYATERM_NOTES_PROBE_DIR").unwrap());
    std::fs::create_dir_all(&output).unwrap();
    let root = TestConfigDir::new("nyaterm-notes-native-probe");
    let path = root.path().to_path_buf();
    gpui_platform::application()
        .with_assets(ProbeAssets::new())
        .run(move |cx: &mut App| {
            cx.set_quit_mode(gpui::QuitMode::Explicit);
            nyaterm_ui::init_components(cx);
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
            cx.spawn(async move |cx| {
                for (theme, mode, width, outline) in [
                    ("github-dark", NoteViewMode::Split, 1400., true),
                    ("solarized-light", NoteViewMode::Split, 1400., true),
                    ("github-dark", NoteViewMode::Preview, 720., true),
                    ("github-dark", NoteViewMode::Source, 320., false),
                ] {
                    let window = cx.update(|cx| {
                        app.update(cx, |app, cx| {
                            app.settings.set_appearance_theme(theme.into());
                            app.settings.set_language("zh-CN");
                            app.sync_component_theme(cx);
                        });
                        nyaterm_i18n::apply_locale("zh-CN");
                        cx.open_window_sync(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(px(width), px(760.)),
                                    cx,
                                ))),
                                show: true,
                                focus: true,
                                ..Default::default()
                            },
                            |window, cx| {
                                let editor = cx.new(|cx| {
                                    NoteEditor::new(
                                        app.clone(),
                                        NoteDocument {
                                            id: "native-notes-fixture".into(),
                                            parent_id: None,
                                            title: "Docker 运维手册".into(),
                                            markdown: DOCUMENT.into(),
                                            sort_order: 0,
                                            revision: 1,
                                            created_at_ms: 1,
                                            updated_at_ms: 1,
                                            extra: Default::default(),
                                        },
                                        ChildWindowSpec::document("Note".into(), width, 760.)
                                            .chrome(),
                                        window,
                                        cx,
                                    )
                                });
                                editor.update(cx, |editor, cx| {
                                    editor.in_workspace = true;
                                    editor.set_view_mode(mode, cx);
                                    editor.layout.outline_visible = outline;
                                });
                                cx.new(|cx| nyaterm_ui::nya_root(editor, window, cx))
                            },
                        )
                        .unwrap()
                    });
                    cx.background_executor()
                        .timer(Duration::from_millis(700))
                        .await;
                    let image = cx
                        .update_window(window.into(), |_, window, _| {
                            window.render_to_image().unwrap()
                        })
                        .unwrap();
                    let file = output.join(format!("notes-{theme}-{width:.0}-{mode:?}.png"));
                    cx.background_executor()
                        .spawn(async move { crate::test_support::save_screenshot(image, file).unwrap() })
                        .await;
                    cx.update_window(window.into(), |_, window, _| window.remove_window())
                        .unwrap();
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    drop(root);
}
