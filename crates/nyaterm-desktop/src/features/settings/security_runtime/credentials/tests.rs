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
            assert_eq!(editor.account_id.as_deref(), Some("a"));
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
            app.change_credential_auth_select("security-credential-account", "a", cx);
            let editor = app.security.credential_editor().unwrap();
            assert_eq!(editor.account_id.as_deref(), Some("a"));
            assert!(editor.username.is_empty());
            assert!(editor.password.is_empty());
            assert_eq!(editor.password_prompt_regex, "Password:");
            app.change_credential_auth_select("security-credential-source", "direct", cx);
            let editor = app.security.credential_editor().unwrap();
            assert!(editor.account_id.is_none());
            assert!(editor.username.is_empty());
            assert!(editor.password.is_empty());
            assert_eq!(editor.password_prompt_regex, "Password:");
        })
    });
}
