use crate::features::{NyaTermApp, test_support::app_with_visible_local_session};
use crate::test_support::TestConfigDir;
use gpui::{
    AppContext as _, Context, Entity, IntoElement, Render, TestAppContext, VisualTestContext,
    Window, div,
};
use nyaterm_core::models::credentials::{CredentialAuthSource, SavedPassword};
use nyaterm_ui::nya_root;

struct Host;
impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn hosted_app(
    cx: &mut TestAppContext,
    root: &std::path::Path,
) -> (Entity<NyaTermApp>, VisualTestContext) {
    cx.update(nyaterm_ui::init_components);
    cx.update(crate::features::init_protection_key_bindings);
    let app = app_with_visible_local_session(cx, root, "credential-editor");
    app.update(cx, |app, cx| {
        app.sync_component_theme(cx);
        let mut summary = app.settings.summary().clone();
        summary.has_master_password = true;
        app.settings.replace_summary(summary);
        let mut account: SavedPassword = serde_json::from_value(
            serde_json::json!({"id":"a", "name":"Server", "username":"alice"}),
        )
        .unwrap();
        account.has_password = true;
        app.security
            .replace_catalog(vec![], vec![], vec![account], vec![]);
        app.security.lock_secrets();
    });
    let window = cx.add_window(|window, cx| {
        let host = cx.new(|_| Host);
        nya_root(host, window, cx)
    });
    (app, VisualTestContext::from_window(window.into(), cx))
}

#[test]
fn credential_reference_quick_create_requires_unlock_and_never_copies_account_secrets() {
    let root = TestConfigDir::new("nyaterm-linked-credential-editor");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, mut vcx) = hosted_app(&mut cx, root.path());
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.create_account_credential("a".into(), window, cx);
            assert!(app.security.credential_editor().is_none());
            assert!(app.security.unlock_prompt_open());
            app.cancel_security_unlock_prompt(cx);
            assert!(app.security.credential_editor().is_none());
            app.security.complete_unlock();
            app.create_account_credential("a".into(), window, cx);
            let editor = app.security.credential_editor().unwrap();
            assert_eq!(editor.name, "Server");
            assert_eq!(editor.auth_source, CredentialAuthSource::Account);
            assert_eq!(editor.account_ids, vec!["a"]);
            assert!(editor.username.is_empty());
            assert!(editor.password.is_empty());
            assert!(editor.username_prompt_regex.is_empty());
            assert!(editor.password_prompt_regex.is_empty());
            assert!(!app.security.editor_busy());
            assert!(app.security.credentials().is_empty());
        })
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    app.update(&mut vcx, |app, cx| {
        app.close_security_credential_editor(cx);
        assert!(app.security.credentials().is_empty());
    });
}

#[test]
fn credential_reference_source_switch_discards_independent_draft_and_keeps_prompt_rules() {
    let root = TestConfigDir::new("nyaterm-linked-credential-switch-editor");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, mut vcx) = hosted_app(&mut cx, root.path());
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.security.complete_unlock();
            app.open_security_credential_editor(None, window, cx);
            let editor = app.security.credential_editor_mut().unwrap();
            editor.username = "independent".into();
            editor.password = "synthetic draft".into();
            editor.password_prompt_regex = "Password:".into();
            assert!(app.change_credential_auth_select("security-credential-source", "account", cx));
            app.security.toggle_credential_account("a");
            let editor = app.security.credential_editor().unwrap();
            assert_eq!(editor.account_ids, vec!["a"]);
            assert!(editor.username.is_empty());
            assert!(editor.password.is_empty());
            assert_eq!(editor.password_prompt_regex, "Password:");
            app.change_credential_auth_select("security-credential-source", "direct", cx);
            let editor = app.security.credential_editor().unwrap();
            assert!(editor.account_ids.is_empty());
            assert!(editor.username.is_empty());
            assert!(editor.password.is_empty());
            assert_eq!(editor.password_prompt_regex, "Password:");
        })
    });
}

#[test]
fn credential_group_picker_keeps_selection_across_search_and_restores_keyboard_focus() {
    use gpui::{KeyDownEvent, KeyUpEvent, Keystroke, Modifiers};
    let root = TestConfigDir::new("nyaterm-credential-group-picker");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, mut vcx) = hosted_app(&mut cx, root.path());
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let mut accounts = app.security.passwords().to_vec();
            accounts.push(
                serde_json::from_value(
                    serde_json::json!({"id":"b", "name":"Second", "username":"bob"}),
                )
                .unwrap(),
            );
            app.security
                .replace_catalog(vec![], vec![], accounts, vec![]);
            app.security.complete_unlock();
            app.create_account_credential("a".into(), window, cx);
        });
        _ = window.draw(cx);
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let focus = app
            .read(cx)
            .security
            .credential_account_trigger_focus()
            .clone();
        window.focus(&focus, cx);
        _ = window.draw(cx);
        assert!(
            focus.is_focused(window),
            "account picker trigger must hold focus"
        );
    });
    let keystroke = Keystroke::parse("enter").unwrap();
    vcx.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    vcx.simulate_event(KeyUpEvent { keystroke });
    vcx.run_until_parked();
    for _ in 0..3 {
        vcx.update(|window, cx| {
            _ = window.draw(cx);
        });
    }
    app.read_with(&vcx, |app, _| {
        assert!(
            app.security
                .credential_editor()
                .unwrap()
                .account_picker_open
        );
        assert!(!app.security.editor_busy());
    });
    let row = vcx
        .debug_bounds("credential-account-row-b")
        .expect("second account row");
    vcx.simulate_click(row.center(), Modifiers::default());
    vcx.run_until_parked();
    app.update(&mut vcx, |app, cx| {
        let editor = app.security.credential_editor().unwrap();
        assert_eq!(editor.account_ids, vec!["a", "b"]);
        assert!(editor.account_picker_open);
        app.security
            .apply_editor_input("cred-account-search", "bob".into());
        cx.notify();
    });
    vcx.update(|window, cx| {
        _ = window.draw(cx);
    });
    assert!(vcx.debug_bounds("credential-account-row-a").is_none());
    assert!(vcx.debug_bounds("credential-account-row-b").is_some());
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        app.read_with(cx, |app, _| {
            let editor = app.security.credential_editor().unwrap();
            assert!(!editor.account_picker_open);
            assert_eq!(editor.account_ids, vec!["a", "b"]);
            assert!(
                app.security
                    .credential_account_trigger_focus()
                    .is_focused(window)
            );
        });
    });
    app.update(&mut vcx, |app, cx| {
        app.close_security_credential_editor(cx);
        assert!(app.security.credentials().is_empty());
    });
}

#[test]
fn credential_group_editor_saves_one_shared_configuration_and_rejects_empty_selection() {
    use nyaterm_store::StoreDomain;
    use std::time::{Duration, Instant};
    let root = TestConfigDir::new("nyaterm-credential-group-editor-save");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, mut vcx) = hosted_app(&mut cx, root.path());
    let client = app.read_with(&vcx, |app, _| app.store_blocking_client());
    let accounts = client
        .request_mutation_fn(StoreDomain::Security, |store| {
            for id in ["a", "b"] {
                store.save_password(
                    serde_json::from_value(serde_json::json!({"id":id, "name":id, "username":id}))
                        .unwrap(),
                )?;
            }
            store.list_passwords()
        })
        .unwrap();
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.security
                .replace_catalog(vec![], vec![], accounts, vec![]);
            app.security.complete_unlock();
            app.create_account_credential("a".into(), window, cx);
            app.security.toggle_credential_account("a");
            app.save_security_credential_editor(window, cx);
            assert!(app.security.credential_editor().unwrap().error.is_some());
            assert!(!app.security.editor_busy());
            app.security.toggle_credential_account("a");
            app.security.toggle_credential_account("b");
            let editor = app.security.credential_editor_mut().unwrap();
            editor.name = "Shared rules".into();
            editor.username_prompt_regex = "Login:".into();
            editor.password_prompt_regex = "Password:".into();
            editor.enabled = false;
            app.save_security_credential_editor(window, cx);
        })
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        vcx.run_until_parked();
        if app.read_with(&vcx, |app, _| app.security.credential_editor().is_none()) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "credential group save did not finish"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let entries = client
        .request_fn(StoreDomain::Security, |store| store.list_credentials())
        .unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].auth_source, CredentialAuthSource::AccountGroup);
    assert_eq!(entries[0].account_ids, vec!["a", "b"]);
    assert_eq!(entries[0].name, "Shared rules");
    assert_eq!(
        entries[0].password_prompt_regex.as_deref(),
        Some("Password:")
    );
    assert!(!entries[0].enabled);
    assert!(entries[0].username.is_empty());
    assert!(entries[0].password.is_none());
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_security_credential_editor(Some(entries[0].id.clone()), window, cx);
            assert!(!app.security.editor_busy());
            app.change_credential_auth_select("security-credential-source", "account", cx);
            let editor = app.security.credential_editor().unwrap();
            assert_eq!(editor.account_ids, vec!["a", "b"]);
            assert_eq!(editor.password_prompt_regex, "Password:");
            assert!(editor.password.is_empty());
        })
    });
}
