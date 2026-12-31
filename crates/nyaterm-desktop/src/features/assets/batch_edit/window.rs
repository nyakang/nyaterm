//! The batch editor's own window.
//!
//! Mirrors `ConnectionEditorWindow`: same child-window contract, same header,
//! same focus policy. The form itself lives in `view.rs`.

use super::panel::AssetBatchEditPanel;
use crate::features::{
    NyaTermApp,
    local_form::{FormAppearance, FormPanel, FormWindow},
    view_widgets::ChildWindowSpec,
};
use gpui::{App, Context, Entity};
use nyaterm_i18n::t;
use nyaterm_ui::activate_child_window;

impl FormPanel for AssetBatchEditPanel {
    fn appearance(&self) -> &FormAppearance {
        &self.appearance
    }

    fn title(&self) -> String {
        t!("assets.batch.title").to_string()
    }
}

impl NyaTermApp {
    pub(in crate::features) fn activate_asset_batch_edit_window(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(handle) = self.start_workspace.batch_window.handle() else {
            return false;
        };
        activate_child_window(
            &cx.entity(),
            handle,
            |app: &mut NyaTermApp| Some(&mut app.start_workspace.batch_window),
            cx,
        );
        true
    }
}

pub(super) fn open(app: Entity<NyaTermApp>, panel: Entity<AssetBatchEditPanel>, cx: &mut App) {
    let workspace = &app.read(cx).start_workspace;
    if !workspace.batch_window.is_pending() || workspace.batch_panel() != Some(&panel) {
        return;
    }
    let title = panel.read(cx).title();
    let spec = ChildWindowSpec::modal_editor(title, 900., 680.).min_size(420., 480.);
    let result = FormWindow::open(&app, panel, spec, AssetBatchEditPanel::close, cx);

    app.update(cx, |app, cx| match result {
        Ok(handle) => {
            app.start_workspace.batch_window.finish_open(handle);
            cx.notify();
        }
        Err(error) => {
            app.close_asset_batch_edit(cx);
            app.shell.set_status(error.to_string());
            cx.notify();
        }
    });
}

#[cfg(test)]
mod native_probe {
    use super::{AssetBatchEditPanel, FormWindow};
    use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
    use crate::features::NyaTermApp;
    use crate::features::assets::batch_edit::fields::BatchFieldKey;
    use crate::features::view_widgets::ChildWindowSpec;
    use crate::test_support::TestConfigDir;
    use gpui::{App, AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};
    use nyaterm_core::{AppRuntime, RuntimeMode};
    use std::time::Duration;

    #[test]
    #[ignore = "native batch editor visual fixture; run alone with NYATERM_EDITOR_PROBE_OUTPUT"]
    fn batch_editor_native_probe() {
        crate::preload_i18n().unwrap();
        let output = std::env::var("NYATERM_EDITOR_PROBE_OUTPUT").unwrap();
        let root = TestConfigDir::new("nyaterm-batch-ui-probe");
        let path = root.path().to_path_buf();
        gpui_platform::application().run(move |cx: &mut App| {
            let runtime = AppRuntime::from_parts_for_test(RuntimeMode::Portable, path.clone(), path.join("config"), path.join("logs"), path.join("cache"), None);
            let stores = UiStoreHandles { startup_restore: cx.new(|_| StartupRestoreStore::default()), overlays: cx.new(|_| OverlayStore::default()) };
            let app = cx.new(|cx| NyaTermApp::new(runtime, stores, cx));
            app.update(cx, |app, cx| {
                let connections = (0..10).map(|index| serde_json::from_value(serde_json::json!({"id": format!("synthetic-{index}"), "name": format!("Synthetic {index}"), "type": if index % 2 == 0 { "ssh" } else { "ftp" }, "host": "example.invalid", "username": "fixture"})).unwrap()).collect::<Vec<nyaterm_core::SavedConnection>>();
                let ids = connections.iter().map(|connection| connection.id.clone()).collect::<Vec<_>>();
                app.connection_state.replace_loaded(connections, Vec::new());
                app.start_batch_panel(ids,cx).update(cx, |panel,cx|{
                    panel.change_scope(None,cx);
                    panel.draft.set_value(BatchFieldKey::Description,"Synthetic description".into());
                    panel.draft.toggle_summary();
                    panel.reseed_asset_batch_inputs(super::super::snapshot::AssetBatchEditSnapshot::project(app,&panel.draft),cx);
                });
                app.sync_component_theme(cx);
            });
            cx.spawn(async move |cx| {
                for (width, height, font_size) in [(420., 480., 12), (420., 480., 24), (900., 680., 24)] {
                    let window = cx.update(|cx| {
                        app.update(cx, |app, cx| {
                            let mut summary = app.settings.summary().clone();
                            summary.ui_font_size = font_size;
                            app.settings.replace_summary(summary);
                            app.sync_batch_appearance(cx);
                        });
                        let app = app.clone();
                        cx.open_window_sync(WindowOptions { window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(width), px(height)), cx))), show: true, focus: false, ..Default::default() }, move |window, cx| {
                            let panel=app.read(cx).start_workspace.batch_panel().unwrap().clone();
                            let editor = cx.new(|cx| FormWindow::new(panel, &app, window, ChildWindowSpec::modal_editor("Fixture".into(), width, height).chrome(), AssetBatchEditPanel::close, cx));
                            cx.new(|cx| nyaterm_ui::nya_root(editor, window, cx))
                        }).unwrap()
                    });
                    cx.background_executor().timer(Duration::from_millis(300)).await;
                    let image = cx.update_window(window.into(), |_, window, _| window.render_to_image().unwrap()).unwrap();
                    let file = std::path::Path::new(&output).join(format!("batch-{width}x{height}-font{font_size}.png"));
                    cx.background_executor().spawn(async move { crate::test_support::save_screenshot(image, file).unwrap(); }).await;
                    cx.update_window(window.into(), |_, window, cx| {
                        window.dispatch_event(gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                            position: gpui::point(px(width - 40.), px(240.)),
                            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-1400.))),
                            ..Default::default()
                        }), cx);
                    }).unwrap();
                    cx.background_executor().timer(Duration::from_millis(150)).await;
                    let image = cx.update_window(window.into(), |_, window, _| window.render_to_image().unwrap()).unwrap();
                    let file = std::path::Path::new(&output).join(format!("batch-{width}x{height}-font{font_size}-scrolled.png"));
                    cx.background_executor().spawn(async move { crate::test_support::save_screenshot(image, file).unwrap(); }).await;
                }
                cx.update(|cx| cx.quit());
            }).detach();
        });
        drop(root);
    }
}
