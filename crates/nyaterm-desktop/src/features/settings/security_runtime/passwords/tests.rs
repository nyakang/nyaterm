use std::path::Path;
use std::time::{Duration, Instant};

use gpui::{
    AppContext as _, Context, Entity, IntoElement, Render, TestAppContext, VisualTestContext,
    Window, div,
};
use nyaterm_core::models::credentials::PasswordUpdate;
use nyaterm_store::{ConnectionStore, StoreDomain};
use nyaterm_ui::{NyaInputState, nya_root};

use crate::features::{NyaTermApp, test_support::app_with_visible_local_session};
use crate::test_support::{TestAppCleanup, TestConfigDir};

struct Host;

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn hosted_app(cx: &mut TestAppContext, root: &Path) -> (Entity<NyaTermApp>, VisualTestContext) {
    let store = ConnectionStore::open(root.join("config")).unwrap();
    store
        .save_password(
            serde_json::from_value(serde_json::json!({
                "id": "account", "name": "Server", "username": "root",
                "password": "original fixture"
            }))
            .unwrap(),
        )
        .unwrap();
    let accounts = store.list_passwords().unwrap();
    drop(store);
    cx.update(nyaterm_ui::init_components);
    cx.update(crate::features::init_protection_key_bindings);
    let app = app_with_visible_local_session(cx, root, "account-password-input");
    app.update(cx, |app, cx| {
        app.sync_component_theme(cx);
        let mut summary = app.settings.summary().clone();
        summary.has_master_password = true;
        app.settings.replace_summary(summary);
        app.security
            .replace_catalog(vec![], vec![], accounts, vec![]);
        app.security.lock_secrets();
    });
    let window = cx.add_window(|window, cx| {
        let host = cx.new(|_| Host);
        nya_root(host, window, cx)
    });
    (app, VisualTestContext::from_window(window.into(), cx))
}

fn open_editor(app: &Entity<NyaTermApp>, cx: &mut VisualTestContext, existing: bool) {
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_security_password_editor(existing.then(|| "account".into()), window, cx);
        });
    });
    draw(cx);
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        _ = window.draw(cx);
    });
    cx.run_until_parked();
}

fn input(app: &Entity<NyaTermApp>, cx: &VisualTestContext) -> Entity<NyaInputState> {
    app.read_with(cx, |app, _| {
        app.existing_text_input("security.editor.pw-value").unwrap()
    })
}

fn edit_password(app: &Entity<NyaTermApp>, value: &str, cx: &mut VisualTestContext) {
    app.update(cx, |app, cx| {
        app.existing_text_input("security.editor.pw-value")
            .unwrap()
            .update(cx, |input, cx| input.set_content_silent(value, cx));
        app.apply_security_editor_input("pw-value", value.to_string(), cx);
    });
    draw(cx);
}

#[test]
fn account_password_input_starts_empty_and_the_eye_requires_unlock_for_saved_secrets() {
    let root = TestConfigDir::new("nyaterm-account-password-locked");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, mut cx) = hosted_app(&mut cx, root.path());
    open_editor(&app, &mut cx, true);
    let input = input(&app, &cx);
    assert!(input.read_with(&cx, |input, cx| input.value(cx).is_empty()));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.toggle_account_password_visibility(window, cx);
            assert!(app.security.unlock_prompt_open());
            assert!(matches!(
                app.security.password_editor().unwrap().password_update,
                PasswordUpdate::Keep
            ));
            assert!(input.read(cx).is_masked());
        });
    });
}

#[test]
fn account_password_reveal_is_not_an_edit_and_normal_input_deletion_removes_it() {
    let root = TestConfigDir::new("nyaterm-account-password-loaded");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, mut cx) = hosted_app(&mut cx, root.path());
    open_editor(&app, &mut cx, true);
    let input = input(&app, &cx);
    app.update(&mut cx, |app, cx| {
        app.security.complete_unlock();
        let token = app.security.begin_account_password_reveal().unwrap();
        app.complete_account_password_reveal(token, Ok(Some("original fixture".into())), cx);
    });
    draw(&mut cx);
    app.read_with(&cx, |app, cx| {
        assert!(matches!(
            app.security.password_editor().unwrap().password_update,
            PasswordUpdate::Keep
        ));
        assert!(input.read(cx).value(cx) == "original fixture");
        assert!(!input.read(cx).is_masked());
    });
    cx.update(|window, cx| {
        input.update(cx, |input, cx| input.focus_with_cursor_at_end(window, cx));
    });
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a backspace"
    } else {
        "ctrl-a backspace"
    });
    draw(&mut cx);
    app.read_with(&cx, |app, _| {
        assert!(matches!(
            app.security.password_editor().unwrap().password_update,
            PasswordUpdate::Remove
        ));
    });
}

#[test]
fn account_password_late_reveal_cannot_overwrite_replacement_or_cleared_input() {
    let root = TestConfigDir::new("nyaterm-account-password-stale");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, mut cx) = hosted_app(&mut cx, root.path());
    open_editor(&app, &mut cx, true);
    let input = input(&app, &cx);
    let token = app.update(&mut cx, |app, _| {
        app.security.complete_unlock();
        app.security.begin_account_password_reveal().unwrap()
    });
    edit_password(&app, "new fixture", &mut cx);
    app.update(&mut cx, |app, cx| {
        app.complete_account_password_reveal(token, Ok(Some("original fixture".into())), cx);
    });
    draw(&mut cx);
    assert!(input.read_with(&cx, |input, cx| input.value(cx) == "new fixture"));
    edit_password(&app, "", &mut cx);
    app.update(&mut cx, |app, cx| {
        app.complete_account_password_reveal(token, Ok(Some("original fixture".into())), cx);
        assert!(matches!(
            app.security.password_editor().unwrap().password_update,
            PasswordUpdate::Remove
        ));
    });
    draw(&mut cx);
    assert!(input.read_with(&cx, |input, cx| input.value(cx).is_empty()));
}

#[test]
fn account_password_reveal_does_not_replace_text_before_its_edit_event_arrives() {
    let root = TestConfigDir::new("nyaterm-account-password-preedit");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, mut cx) = hosted_app(&mut cx, root.path());
    open_editor(&app, &mut cx, true);
    let field = input(&app, &cx);
    let token = app.update(&mut cx, |app, _| {
        app.security.complete_unlock();
        app.security.begin_account_password_reveal().unwrap()
    });
    field.update(&mut cx, |input, cx| {
        input.set_content_silent("uncommitted fixture", cx);
    });
    draw(&mut cx);
    app.update(&mut cx, |app, cx| {
        app.complete_account_password_reveal(token, Ok(Some("original fixture".into())), cx);
        assert!(matches!(
            app.security.password_editor().unwrap().password_update,
            PasswordUpdate::Keep
        ));
    });
    draw(&mut cx);
    assert!(field.read_with(&cx, |input, cx| input.value(cx) == "uncommitted fixture"));
    assert!(field.read_with(&cx, |input, _| input.is_masked()));
}

#[test]
fn account_password_placeholder_deletion_only_applies_when_the_password_input_is_focused() {
    let root = TestConfigDir::new("nyaterm-account-password-placeholder");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, mut cx) = hosted_app(&mut cx, root.path());
    open_editor(&app, &mut cx, true);
    cx.simulate_keystrokes("delete");
    app.read_with(&cx, |app, _| {
        assert!(matches!(
            app.security.password_editor().unwrap().password_update,
            PasswordUpdate::Keep
        ));
    });
    let input = input(&app, &cx);
    cx.update(|window, cx| {
        input.update(cx, |input, cx| input.focus_with_cursor_at_end(window, cx));
    });
    cx.simulate_keystrokes("backspace");
    draw(&mut cx);
    app.read_with(&cx, |app, _| {
        assert!(matches!(
            app.security.password_editor().unwrap().password_update,
            PasswordUpdate::Remove
        ));
        assert!(!app.security.unlock_prompt_open());
    });
    assert!(input.read_with(&cx, |input, cx| input.value(cx).is_empty()));
}

#[test]
fn account_password_reopen_and_load_failure_preserve_the_saved_secret() {
    let root = TestConfigDir::new("nyaterm-account-password-reopen");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, mut cx) = hosted_app(&mut cx, root.path());
    open_editor(&app, &mut cx, true);
    let token = app.update(&mut cx, |app, cx| {
        app.security.complete_unlock();
        let token = app.security.begin_account_password_reveal().unwrap();
        app.close_security_password_editor(cx);
        token
    });
    open_editor(&app, &mut cx, true);
    app.update(&mut cx, |app, cx| {
        app.complete_account_password_reveal(token, Ok(Some("old fixture".into())), cx);
        let current = app.security.begin_account_password_reveal().unwrap();
        app.complete_account_password_reveal(current, Err("unavailable fixture".into()), cx);
        let editor = app.security.password_editor().unwrap();
        assert!(matches!(editor.password_update, PasswordUpdate::Keep));
        assert!(editor.error.is_some());
    });
    draw(&mut cx);
    assert!(input(&app, &cx).read_with(&cx, |input, cx| input.value(cx).is_empty()));
}

#[test]
fn account_password_new_draft_eye_needs_no_saved_secret_unlock() {
    let root = TestConfigDir::new("nyaterm-account-password-new");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, mut cx) = hosted_app(&mut cx, root.path());
    open_editor(&app, &mut cx, false);
    edit_password(&app, "new fixture", &mut cx);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.toggle_account_password_visibility(window, cx);
            assert!(!app.security.unlock_prompt_open());
        });
    });
    assert!(!input(&app, &cx).read_with(&cx, |input, _| input.is_masked()));
}

#[test]
fn account_password_save_preserves_untouched_values_replaces_edits_and_removes_cleared_values() {
    let root = TestConfigDir::new("nyaterm-account-password-save");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, mut cx) = hosted_app(&mut cx, root.path());
    let client = app.read_with(&cx, |app, _| app.store_blocking_client());
    app.update(&mut cx, |app, _| {
        app.security.complete_unlock();
    });
    for (edit, expected) in [
        (None, Some("original fixture")),
        (Some("replacement fixture"), Some("replacement fixture")),
        (Some(""), None),
    ] {
        open_editor(&app, &mut cx, true);
        if let Some(edit) = edit {
            edit_password(&app, edit, &mut cx);
        }
        if edit.is_none() {
            let field = input(&app, &cx);
            cx.update(|window, cx| {
                field.update(cx, |input, cx| input.focus_with_cursor_at_end(window, cx));
            });
            // Enter must save without treating an unloaded placeholder as a deletion.
            cx.simulate_keystrokes("enter");
        } else {
            cx.update(|window, cx| {
                app.update(cx, |app, cx| app.save_security_password_editor(window, cx));
            });
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            if app.read_with(&cx, |app, _| app.security.password_editor().is_none()) {
                break;
            }
            assert!(Instant::now() < deadline, "account save did not finish");
            std::thread::sleep(Duration::from_millis(10));
        }
        let stored = client
            .request_fn(StoreDomain::Security, |store| {
                store.load_decrypted_password_by_id("account")
            })
            .unwrap()
            .unwrap();
        assert!(stored.password.as_ref().map(|value| value.expose_secret()) == expected);
        assert_eq!(stored.username, "root");
    }
}
