use super::super::build_saved_connection_from_editor;
use super::super::connection_editor_from_saved;
use crate::models::ConnectionKindTab;
use nyaterm_core::ConnectionType;
use nyaterm_core::SavedConnection;

#[test]
fn a_browser_connection_keeps_its_login_certificate_policy_and_auth_mode() {
    // A saved console: an identity, a chosen saved password, and a
    // self-signed certificate the page needs accepted.
    let connection = serde_json::from_value::<SavedConnection>(serde_json::json!({
        "id": "browser-login",
        "name": "switch",
        "type": "browser",
        "url": "https://192.168.1.1/",
        "username": "admin",
        "allow_invalid_certificates": true,
        "auth": { "mode": "password", "password_id": "ops" }
    }))
    .expect("decode");

    let mut editor = connection_editor_from_saved(connection, false);
    assert_eq!(editor.kind, ConnectionKindTab::Browser);
    // The generic default is `root`, which is what a saved console used to
    // reopen with no matter what was stored.
    assert_eq!(editor.username, "admin");
    assert_eq!(editor.auth_mode, "password");
    assert_eq!(editor.password_id.as_deref(), Some("ops"));
    assert!(editor.browser_allow_invalid_certificates);

    // An edit to the identity has to reach storage, and has to come back.
    editor.username = "operator".to_string();
    let saved = build_saved_connection_from_editor(&editor).expect("save");
    let ConnectionType::Browser {
        username,
        allow_invalid_certificates,
        ..
    } = &saved.config
    else {
        panic!("expected a browser connection");
    };
    assert_eq!(username, "operator");
    assert!(allow_invalid_certificates);
    let auth = saved.auth.clone().expect("auth settings");
    assert_eq!(auth.mode, "password");
    assert_eq!(auth.password_id.as_deref(), Some("ops"));

    let reopened = connection_editor_from_saved(saved, false);
    assert_eq!(reopened.username, "operator");
    assert_eq!(reopened.password_id.as_deref(), Some("ops"));

    // Turning authentication off keeps the identity but drops the password
    // reference: the record must not point at a secret the page no longer
    // uses.
    editor.auth_mode = "none".to_string();
    let saved = build_saved_connection_from_editor(&editor).expect("save");
    let auth = saved.auth.clone().expect("auth settings");
    assert_eq!(auth.mode, "none");
    assert!(auth.password_id.is_none());
    let reopened = connection_editor_from_saved(saved, false);
    assert_eq!(reopened.auth_mode, "none");
    assert_eq!(reopened.username, "operator");
}
