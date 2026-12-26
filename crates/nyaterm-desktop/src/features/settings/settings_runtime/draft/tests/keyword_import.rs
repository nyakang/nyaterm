use super::{app, finish_settings_apply};
use crate::features::NyaTermApp;
use crate::test_support::{TestAppCleanup, TestConfigDir};
use gpui::{Entity, TestAppContext};
use nyaterm_core::KeywordHighlightConfig;
use nyaterm_store::StoreDomain;
use std::time::{Duration, Instant};

const RULES: &str = r##"[{"id":"imported","name":"Imported","patterns":["fatal"],"color_dark":"#ff7b72","color_light":"#cf222e","enabled":true}]"##;

fn stored_keywords(app: &Entity<NyaTermApp>, cx: &mut TestAppContext) -> KeywordHighlightConfig {
    app.update(cx, |app, _| {
        app.store_blocking_client()
            .request_fn(StoreDomain::Settings, |store| {
                store.load_keyword_highlights()
            })
            .unwrap()
    })
}

fn finish_import(app: &Entity<NyaTermApp>, cx: &mut TestAppContext) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if app.read_with(cx, |app, _| {
            app.settings
                .keyword_config()
                .rules
                .iter()
                .any(|rule| rule.id == "imported")
        }) {
            return;
        }
        assert!(Instant::now() < deadline, "keyword import did not complete");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn keyword_import_can_be_edited_applied_and_closed_without_a_baseline_conflict() {
    for close_after_apply in [false, true] {
        let root = TestConfigDir::new("nyaterm-keyword-import");
        std::fs::create_dir_all(root.path()).unwrap();
        let path = root.path().join("rules.json");
        let document = if close_after_apply {
            format!(r#"{{"keyword_highlights":{RULES}}}"#)
        } else {
            RULES.to_string()
        };
        std::fs::write(&path, document).unwrap();
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app(&mut cx);
        app.update(&mut cx, |app, cx| {
            app.begin_settings_draft(cx);
            app.prompt_keyword_highlight_import(cx);
        });
        cx.platform()
            .simulate_path_prompt_response(|_| Some(vec![path]));
        finish_import(&app, &mut cx);
        let imported = stored_keywords(&app, &mut cx);
        app.update(&mut cx, |app, cx| {
            assert_eq!(app.settings.keyword_config(), &imported);
            assert!(!app.settings_draft_dirty());
            app.toggle_keyword_highlight_rule("imported".into(), cx);
            assert!(app.settings_draft_dirty());
            app.apply_settings_draft(close_after_apply, cx);
        });
        finish_settings_apply(&app, &mut cx);
        let saved = stored_keywords(&app, &mut cx);
        assert!(
            !saved
                .rules
                .iter()
                .find(|rule| rule.id == "imported")
                .unwrap()
                .enabled
        );
        app.update(&mut cx, |app, _| {
            assert_eq!(app.settings.keyword_config(), &saved);
            assert!(!app.settings_draft_dirty());
            assert_eq!(app.settings.has_settings_draft(), !close_after_apply);
        });
    }
}

#[test]
fn keyword_import_preserves_other_pending_settings_for_apply_or_cancel() {
    for apply in [false, true] {
        let root = TestConfigDir::new("nyaterm-keyword-import-other-draft");
        std::fs::create_dir_all(root.path()).unwrap();
        let path = root.path().join("rules.json");
        std::fs::write(&path, RULES).unwrap();
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app(&mut cx);
        let original = app.update(&mut cx, |app, cx| {
            app.begin_settings_draft(cx);
            app.prompt_keyword_highlight_import(cx);
            let original = app.settings.summary().terminal_show_wrap_markers;
            // Edits can arrive while the picker or background import is pending.
            app.toggle_terminal_wrap_markers(cx);
            original
        });
        cx.platform()
            .simulate_path_prompt_response(|_| Some(vec![path]));
        finish_import(&app, &mut cx);
        let imported = stored_keywords(&app, &mut cx);
        app.update(&mut cx, |app, cx| {
            assert!(
                app.settings_draft_dirty(),
                "import must not mark unrelated edits as saved"
            );
            assert_eq!(app.settings.summary().terminal_show_wrap_markers, !original);
            if apply {
                app.apply_settings_draft(false, cx);
            } else {
                app.cancel_settings(cx);
                assert_eq!(app.settings.summary().terminal_show_wrap_markers, original);
            }
        });
        if apply {
            finish_settings_apply(&app, &mut cx);
        }
        app.update(&mut cx, |app, _| {
            let saved = app
                .store_blocking_client()
                .request_fn(StoreDomain::Settings, |store| {
                    store.load_app_settings_summary()
                })
                .unwrap();
            assert_eq!(
                saved.terminal_show_wrap_markers,
                if apply { !original } else { original }
            );
            assert_eq!(app.settings.keyword_config(), &imported);
        });
        assert_eq!(stored_keywords(&app, &mut cx), imported);
    }
}
