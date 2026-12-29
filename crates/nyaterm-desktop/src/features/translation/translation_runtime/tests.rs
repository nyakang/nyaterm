use std::path::Path;
use std::time::{Duration, Instant};

use gpui::{
    AppContext as _, Entity, IntoElement, Modifiers, MouseButton, Render, TestAppContext,
    VisualTestContext, point, px, size,
};
use nyaterm_core::{AppRuntime, RuntimeMode, TranslateResult, translation::TranslationSettings};
use nyaterm_store::StoreDomain;

use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
use crate::features::NyaTermApp;
use crate::features::translation::state::{
    TranslateJobResult,
    settings::{TranslationProvider, TranslationTestStatus},
};
use crate::models::{NavItem, SettingsTab, TranslateInputField};
use crate::test_support::TestConfigDir;

fn app(cx: &mut TestAppContext, root: &Path) -> Entity<NyaTermApp> {
    let runtime = AppRuntime::from_parts_for_test(
        RuntimeMode::Portable,
        root.to_path_buf(),
        root.join("config"),
        root.join("logs"),
        root.join("cache"),
        None,
    );
    let stores = UiStoreHandles {
        startup_restore: cx.new(|_| StartupRestoreStore::default()),
        overlays: cx.new(|_| OverlayStore::default()),
    };
    let app = cx.new(|cx| NyaTermApp::new(runtime, stores, cx));
    app.update(cx, |app, cx| {
        app.sync_component_theme(cx);
        app.open_page(NavItem::Settings, cx);
        app.focus_settings_tab(SettingsTab::Translation, cx);
    });
    app
}

fn settle(cx: &mut TestAppContext, app: &Entity<NyaTermApp>) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if !app.read_with(cx, |app, _| {
            app.translation.settings_view(None).test_running
        }) {
            cx.run_until_parked();
            return;
        }
        assert!(Instant::now() < deadline, "translation test did not finish");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn stored_settings(cx: &mut TestAppContext, app: &Entity<NyaTermApp>) -> TranslationSettings {
    app.read_with(cx, |app, _| {
        app.store_blocking_client()
            .request_fn(StoreDomain::Settings, |store| {
                store.load_translation_settings()
            })
            .unwrap()
    })
}

struct TranslationHost {
    app: Entity<NyaTermApp>,
}

impl Render for TranslationHost {
    fn render(
        &mut self,
        _window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl IntoElement {
        self.app.update(cx, |app, cx| {
            app.translation_dialog_content(cx).into_any_element()
        })
    }
}

fn translation_window(cx: &mut TestAppContext, app: Entity<NyaTermApp>) -> VisualTestContext {
    let host = cx.new(|_| TranslationHost { app });
    let window = cx.open_window(size(px(720.), px(520.)), move |window, cx| {
        nyaterm_ui::nya_root(host, window, cx)
    });
    let _ = window.root(cx).expect("translation test window root");
    VisualTestContext::from_window(window.into(), cx)
}

fn draw_translation_dialog(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        _ = window.draw(cx);
    });
    cx.run_until_parked();
}

fn select_and_copy(
    cx: &mut VisualTestContext,
    selector: &'static str,
    shortcut: &'static str,
) -> Option<String> {
    let bounds = cx
        .debug_bounds(selector)
        .expect("selectable translation box");
    let start = point(bounds.left() + px(1.), bounds.center().y);
    let end = point(bounds.right() - px(1.), bounds.center().y);
    cx.simulate_mouse_move(start, None, Modifiers::none());
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    draw_translation_dialog(cx);
    cx.simulate_keystrokes(shortcut);
    draw_translation_dialog(cx);
    cx.update(|_, cx| cx.read_clipboard(gpui::ClipboardKind::Standard))
        .and_then(|item| item.text())
}

#[test]
fn translation_dialog_text_can_be_selected_and_copied() {
    let dir = TestConfigDir::new("nyaterm-translation-dialog-selection");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());

    app.update(&mut cx, |app, cx| {
        assert!(app.translation.open_dialog(
            "Original source text".into(),
            "google".into(),
            "Google".into(),
        ));
        assert!(app.translation.begin_run().is_some());
        assert!(
            app.translation
                .apply_event(TranslateJobResult::new(Ok(TranslateResult {
                    original: "Original source text".into(),
                    translated: "Translated result text".into(),
                    detected_language: "en".into(),
                    provider: "google".into(),
                },)))
        );
        cx.notify();
    });

    let mut vcx = translation_window(&mut cx, app);
    draw_translation_dialog(&mut vcx);
    let copy_shortcut = if cfg!(target_os = "macos") {
        "cmd-c"
    } else {
        "ctrl-c"
    };

    let copied_source = select_and_copy(&mut vcx, "translation-dialog-source-text", copy_shortcut);
    assert_eq!(copied_source.as_deref(), Some("Original source text"));

    let copied_result = select_and_copy(&mut vcx, "translation-dialog-result-text", copy_shortcut);
    assert_eq!(copied_result.as_deref(), Some("Translated result text"));
}

#[test]
fn translation_connection_test_flushes_result_uses_draft_and_never_persists() {
    let dir = TestConfigDir::new("nyaterm-translation-connection-test");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());
    let before = stored_settings(&mut cx, &app);
    app.update(&mut cx, |app, cx| {
        app.apply_translate_input(
            TranslateInputField::DeeplApiKey,
            "test-draft-key".into(),
            cx,
        );
        app.translation.select_target_language("ja");
        app.test_translation_connection_using(
            TranslationProvider::Deepl,
            |provider, settings| {
                assert_eq!(provider, TranslationProvider::Deepl);
                assert_eq!(settings.deepl_api_key.expose_secret(), "test-draft-key");
                assert_eq!(settings.target_language, "ja");
                true
            },
            cx,
        );
    });
    settle(&mut cx, &app);
    app.read_with(&cx, |app, cx| {
        let snapshot = app.settings_panel.read(cx).snapshot().unwrap();
        assert!(snapshot.draft_dirty);
        assert!(!snapshot.translation.test_running);
        let row = snapshot
            .translation
            .providers
            .iter()
            .find(|row| row.provider == TranslationProvider::Deepl)
            .unwrap();
        assert!(row.dirty);
        assert_eq!(row.test, TranslationTestStatus::Success);
        assert!(!app.translation.is_pending());
        assert!(app.translation.result_snapshot().is_none());
    });
    assert_eq!(stored_settings(&mut cx, &app), before);
    app.update(&mut cx, |app, cx| app.cancel_settings(cx));
    assert_eq!(
        app.read_with(&cx, |app, _| app.translation.pending_settings()),
        before
    );
    app.read_with(&cx, |app, cx| {
        let key = format!(
            "translation.input.{}",
            TranslateInputField::DeeplApiKey.input_key()
        );
        assert!(
            app.existing_text_input(key)
                .unwrap()
                .read(cx)
                .value(cx)
                .is_empty()
        );
    });
}

#[test]
fn translation_test_failure_and_executor_rejection_clear_busy_state() {
    let dir = TestConfigDir::new("nyaterm-translation-test-rejection");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());
    app.update(&mut cx, |app, cx| {
        app.test_translation_connection_using(TranslationProvider::Google, |_, _| false, cx)
    });
    settle(&mut cx, &app);
    for shutdown in [false, true] {
        app.update(&mut cx, |app, cx| {
            if shutdown {
                app.blocking_jobs.shutdown();
            }
            app.test_translation_connection_using(TranslationProvider::Google, |_, _| true, cx);
        });
        settle(&mut cx, &app);
        app.read_with(&cx, |app, cx| {
            let snapshot = app.settings_panel.read(cx).snapshot().unwrap();
            assert!(!snapshot.translation.test_running);
            let row = snapshot
                .translation
                .providers
                .iter()
                .find(|row| row.provider == TranslationProvider::Google)
                .unwrap();
            assert_eq!(
                row.test,
                if shutdown {
                    TranslationTestStatus::Failed
                } else {
                    TranslationTestStatus::Success
                }
            );
        });
    }
}

#[test]
fn translation_clearing_credentials_updates_existing_inputs_and_cancel_restores_them() {
    let dir = TestConfigDir::new("nyaterm-translation-clear-inputs");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());
    app.update(&mut cx, |app, cx| {
        app.apply_translate_input(TranslateInputField::BaiduAppId, "app-id".into(), cx);
        app.apply_translate_input(TranslateInputField::BaiduAppKey, "draft-key".into(), cx);
        app.reset_translation_settings_inputs(cx);
        app.clear_translation_secret("baidu", cx);
        let key_id = format!(
            "translation.input.{}",
            TranslateInputField::BaiduAppKey.input_key()
        );
        assert!(
            app.existing_text_input(key_id)
                .unwrap()
                .read(cx)
                .value(cx)
                .is_empty()
        );
        assert_eq!(app.translation.pending_settings().baidu_app_id, "app-id");
        app.cancel_settings(cx);
    });
    assert_eq!(
        app.read_with(&cx, |app, _| app.translation.pending_settings()),
        stored_settings(&mut cx, &app)
    );
}

#[test]
fn translation_apply_persists_credentials_and_rebases_inputs_then_cancel_restores_saved_values() {
    let dir = TestConfigDir::new("nyaterm-translation-apply-round-trip");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());
    app.update(&mut cx, |app, cx| {
        app.translation
            .toggle_settings_provider(TranslationProvider::Baidu);
        app.apply_translate_input(TranslateInputField::BaiduAppId, "saved-id".into(), cx);
        app.apply_translate_input(TranslateInputField::BaiduAppKey, "saved-key".into(), cx);
        app.reset_translation_settings_inputs(cx);
        assert!(app.pending_settings_validation_error().is_none());
        app.apply_settings_draft(false, cx);
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if app.read_with(&cx, |app, _| !app.settings_draft_dirty()) {
            break;
        }
        assert!(Instant::now() < deadline, "settings apply did not complete");
        std::thread::sleep(Duration::from_millis(10));
    }
    let persisted = stored_settings(&mut cx, &app);
    assert_eq!(persisted.baidu_app_id, "saved-id");
    assert_eq!(persisted.baidu_app_key.expose_secret(), "saved-key");
    app.update(&mut cx, |app, cx| {
        assert_eq!(
            app.translation.settings_view(None).expanded,
            Some(TranslationProvider::Baidu)
        );
        let key_id = format!(
            "translation.input.{}",
            TranslateInputField::BaiduAppKey.input_key()
        );
        assert!(
            app.existing_text_input(key_id)
                .unwrap()
                .read(cx)
                .value(cx)
                .is_empty()
        );
        app.clear_translation_secret("baidu", cx);
        assert!(app.translation.pending_settings().baidu_app_key.is_empty());
        app.cancel_settings(cx);
        assert_eq!(
            app.translation
                .pending_settings()
                .baidu_app_key
                .expose_secret(),
            "saved-key"
        );
        app.open_page(NavItem::Settings, cx);
        assert!(app.translation.settings_view(None).expanded.is_none());
    });
    assert_eq!(stored_settings(&mut cx, &app), persisted);
}
