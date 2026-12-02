use super::super::apply_session_defaults;
use super::super::build_default_session_settings;
use super::super::connection_editor_from_saved;
use nyaterm_core::SavedConnection;

#[test]
fn default_session_settings_builder_strips_identity_and_survives_a_round_trip() {
    let editor = connection_editor_from_saved(
        serde_json::from_value::<SavedConnection>(serde_json::json!({
            "id":"defaults", "name":"", "type":"ssh",
            "host":"", "port":22, "username":"root",
            "encoding":"UTF-8",
            "sftp":{"enabled":false,"compatibility_mode":true}
        }))
        .unwrap(),
        false,
    );
    let built = build_default_session_settings(&editor).unwrap();
    assert_eq!(built.name, "");
    // The stored payload must deserialize back into a connection so a
    // later version can seed new drafts from it.
    let value = serde_json::to_value(&built).unwrap();
    let reopened: SavedConnection = serde_json::from_value(value).unwrap();
    assert!(!reopened.sftp.enabled);
    assert!(reopened.sftp.compatibility_mode);
}

#[test]
fn session_defaults_apply_everything_except_basic_info() {
    let defaults = connection_editor_from_saved(
        serde_json::from_value::<SavedConnection>(serde_json::json!({
            "id":"defaults", "name":"prod", "type":"ssh",
            "host":"10.0.0.9", "port":2022, "username":"deploy",
            "encoding":"UTF-8",
            "network":{"proxy_id":"proxy-1"},
            "sftp":{"enabled":false,"compatibility_mode":true}
        }))
        .unwrap(),
        false,
    );
    // A fresh new-connection draft: empty identity, stock parameters.
    let mut draft = connection_editor_from_saved(
        serde_json::from_value::<SavedConnection>(serde_json::json!({
            "id":"fresh", "name":"", "type":"ssh",
            "host":"", "port":22, "username":"root"
        }))
        .unwrap(),
        false,
    );
    draft.id = None;
    draft.name = String::new();
    apply_session_defaults(&defaults, &mut draft);
    assert_eq!(draft.encoding, "UTF-8");
    assert!(!draft.sftp_enabled);
    assert!(draft.sftp_compatibility_mode);
    assert_eq!(draft.proxy_id.as_deref(), Some("proxy-1"));
    // Basic info stays untouched.
    assert_eq!(draft.host, "");
    assert_eq!(draft.port, "22");
    assert_eq!(draft.username, "root");
    assert_eq!(draft.name, "");
    assert!(draft.id.is_none());
}

#[test]
fn session_defaults_skip_a_draft_of_another_kind() {
    let defaults = connection_editor_from_saved(
        serde_json::from_value::<SavedConnection>(serde_json::json!({
            "id":"defaults", "name":"", "type":"ssh",
            "host":"", "port":22, "username":"root",
            "encoding":"UTF-8"
        }))
        .unwrap(),
        false,
    );
    let mut draft = connection_editor_from_saved(
        serde_json::from_value::<SavedConnection>(serde_json::json!({
            "id":"fresh", "name":"", "type":"telnet",
            "host":"", "port":23, "username":""
        }))
        .unwrap(),
        false,
    );
    apply_session_defaults(&defaults, &mut draft);
    assert_ne!(draft.encoding, "UTF-8");
}
