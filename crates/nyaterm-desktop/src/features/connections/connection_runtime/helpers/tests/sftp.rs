use super::super::build_saved_connection_from_editor;
use super::super::connection_editor_from_saved;
use crate::models::ConnectionKindTab;
use nyaterm_core::ConnectionType;
use nyaterm_core::SavedConnection;

#[test]
fn sftp_editor_round_trips_the_endpoint_and_both_startup_directories() {
    let original: SavedConnection = serde_json::from_value(serde_json::json!({
        "id":"sftp", "name":"SFTP", "type":"sftp",
        "host":"files.example.test", "port":2222, "username":"deploy",
        "initial_directory":"/var/www", "local_initial_directory":"D:/srv",
        "auth":{"mode":"none"}
    }))
    .unwrap();

    let editor = connection_editor_from_saved(original.clone(), false);
    assert_eq!(editor.kind, ConnectionKindTab::Sftp);
    assert_eq!(editor.host, "files.example.test");
    assert_eq!(editor.port, "2222");
    assert_eq!(editor.username, "deploy");
    assert_eq!(editor.sftp_initial_directory, "/var/www");
    assert_eq!(editor.sftp_local_initial_directory, "D:/srv");

    let saved = build_saved_connection_from_editor(&editor).unwrap();
    assert_eq!(saved.config, original.config);
    // A file-only session needs the shared SFTP switch on, and has no shell to
    // track, so directory follow stays off.
    assert!(saved.sftp.enabled);
    assert_eq!(
        saved.sftp.cwd_follow_mode,
        nyaterm_core::SftpCwdFollowMode::Off
    );

    let reopened = connection_editor_from_saved(saved, false);
    assert_eq!(reopened.kind, ConnectionKindTab::Sftp);
    assert_eq!(reopened.sftp_initial_directory, "/var/www");
    assert_eq!(
        reopened.sftp_local_initial_directory,
        editor.sftp_local_initial_directory
    );
}

#[test]
fn sftp_editor_accepts_blank_startup_directories() {
    let editor = connection_editor_from_saved(
        serde_json::from_value::<SavedConnection>(serde_json::json!({
            "id":"sftp", "name":"SFTP", "type":"sftp",
            "host":"files.example.test", "auth":{"mode":"none"}
        }))
        .unwrap(),
        false,
    );
    let saved = build_saved_connection_from_editor(&editor).expect("valid connection");
    match saved.config {
        ConnectionType::Sftp {
            port,
            initial_directory,
            local_initial_directory,
            ..
        } => {
            assert_eq!(port, 22);
            assert!(initial_directory.is_empty());
            assert!(local_initial_directory.is_empty());
        }
        other => panic!("expected SFTP config, got {other:?}"),
    }
}

#[test]
fn sftp_editor_keeps_an_entered_password() {
    use crate::models::ConnectionPasswordEdit;

    let mut editor = connection_editor_from_saved(
        serde_json::from_value::<SavedConnection>(serde_json::json!({
            "id":"sftp", "name":"SFTP", "type":"sftp",
            "host":"files.example.test", "auth":{"mode":"password"}
        }))
        .unwrap(),
        false,
    );
    // Typing into the password box flips the source to `Direct`; mirror that
    // intent here instead of only filling the text.
    editor.auth_mode = "password".to_string();
    editor.password = "s3cret".into();
    editor.password_source = crate::models::ConnectionEditorPasswordSource::Direct;
    editor.password_edit = ConnectionPasswordEdit::Replace;

    let saved = build_saved_connection_from_editor(&editor).expect("valid connection");
    let auth = saved
        .auth
        .clone()
        .expect("SFTP must keep its SSH auth record");
    assert_eq!(auth.mode, "password");
    assert_eq!(auth.password.as_deref(), Some("s3cret"));
    assert!(!auth.has_password);

    // Reopening the editor shows the stored secret, and the next save keeps it
    // instead of dropping the auth record.
    let reopened = connection_editor_from_saved(saved.clone(), false);
    assert_eq!(reopened.auth_mode, "password");
    assert_eq!(reopened.existing_password.as_deref(), Some("s3cret"));
    let again = build_saved_connection_from_editor(&reopened).expect("valid connection");
    assert_eq!(
        again.auth.as_ref().map(|auth| auth.password.clone()),
        saved.auth.as_ref().map(|auth| auth.password.clone())
    );
}
