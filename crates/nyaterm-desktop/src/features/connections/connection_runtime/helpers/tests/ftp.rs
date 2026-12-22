use super::super::ConnectionEditorValidationError;
use super::super::build_saved_connection_from_editor;
use super::super::connection_editor_from_saved;
use crate::models::ConnectionEditorPasswordSource;
use crate::models::ConnectionKindTab;
use nyaterm_core::ConnectionPasswordSource;
use nyaterm_core::ConnectionType;
use nyaterm_core::ConnectionUsernameSource;
use nyaterm_core::SavedConnection;

use super::super::validate_editor_account;
use nyaterm_core::SavedPassword;

fn ftp_with_auth(auth: serde_json::Value) -> SavedConnection {
    serde_json::from_value(serde_json::json!({
        "id":"ftp", "name":"FTP", "type":"ftp",
        "host":"ftp.example.test", "port":21, "username":"deploy",
        "auth":auth
    }))
    .unwrap()
}

#[test]
fn ftp_editor_round_trips_protocol_and_charset_settings() {
    let original: SavedConnection = serde_json::from_value(serde_json::json!({
        "id":"ftp", "name":"FTP", "type":"ftp",
        "host":"ftp.example.test", "port":2121, "username":"deploy",
        "initial_directory":"/pub", "local_initial_directory":"D:/downloads",
        "passive_mode":"epsv",
        "ftp_filename_encoding_mode":"custom",
        "ftp_filename_encoding":"Windows-1252",
        "ftp_ascii_mode":true,
        "ftp_security_mode":"explicit",
        "ftp_tls_version":"tls12",
        "connect_timeout_ms":30000,
        "auth":{"mode":"none"}
    }))
    .unwrap();
    let editor = connection_editor_from_saved(original.clone(), false);
    assert_eq!(editor.host, "ftp.example.test");
    assert_eq!(editor.port, "2121");
    assert_eq!(editor.ftp_passive_mode, "epsv");
    assert_eq!(editor.ftp_filename_encoding_mode, "custom");
    assert_eq!(editor.ftp_filename_encoding, "Windows-1252");
    assert!(editor.ftp_ascii_mode);
    assert_eq!(editor.ftp_security_mode, "explicit");
    assert_eq!(editor.ftp_tls_version, "tls12");
    assert_eq!(editor.ftp_connect_timeout_ms, "30000");
    assert_eq!(editor.auth_mode, "none");

    let saved = build_saved_connection_from_editor(&editor).unwrap();
    assert_eq!(saved.config, original.config);
    assert_eq!(
        saved.auth.as_ref().map(|auth| auth.mode.as_str()),
        Some("none")
    );

    let reopened = connection_editor_from_saved(saved, false);
    assert_eq!(reopened.ftp_initial_directory, editor.ftp_initial_directory);
    assert_eq!(
        reopened.ftp_local_initial_directory,
        editor.ftp_local_initial_directory
    );
    assert_eq!(reopened.ftp_passive_mode, editor.ftp_passive_mode);
    assert_eq!(
        reopened.ftp_filename_encoding_mode,
        editor.ftp_filename_encoding_mode
    );
    assert_eq!(reopened.ftp_filename_encoding, editor.ftp_filename_encoding);
    assert_eq!(reopened.ftp_ascii_mode, editor.ftp_ascii_mode);
    assert_eq!(reopened.ftp_security_mode, editor.ftp_security_mode);
    assert_eq!(reopened.ftp_tls_version, editor.ftp_tls_version);
    assert_eq!(
        reopened.ftp_connect_timeout_ms,
        editor.ftp_connect_timeout_ms
    );
}

#[test]
fn ftp_editor_canonicalizes_custom_charset_aliases() {
    let mut editor = connection_editor_from_saved(
        serde_json::from_value::<SavedConnection>(serde_json::json!({
            "id":"ftp", "name":"FTP", "type":"ftp",
            "host":"ftp.example.test", "port":21, "username":"",
            "auth":{"mode":"none"}
        }))
        .unwrap(),
        false,
    );
    editor.ftp_filename_encoding_mode = "custom".to_string();
    editor.ftp_filename_encoding = "cp1252".to_string();
    let saved = build_saved_connection_from_editor(&editor).unwrap();
    match saved.config {
        ConnectionType::Ftp {
            ftp_filename_encoding,
            ..
        } => assert_eq!(ftp_filename_encoding, "Windows-1252"),
        other => panic!("expected FTP config, got {other:?}"),
    }
}

#[test]
fn ftp_editor_rejects_unsupported_auth_and_invalid_advanced_values() {
    let mut editor = connection_editor_from_saved(
        serde_json::from_value::<SavedConnection>(serde_json::json!({
            "id":"ftp", "name":"FTP", "type":"ftp",
            "host":"ftp.example.test", "port":21, "username":"",
            "auth":{"mode":"none"}
        }))
        .unwrap(),
        false,
    );
    assert!(build_saved_connection_from_editor(&editor).is_ok());

    editor.auth_mode = "key".to_string();
    assert_eq!(
        build_saved_connection_from_editor(&editor).unwrap_err(),
        ConnectionEditorValidationError::FtpAuthModeUnsupported
    );
    editor.auth_mode = "none".to_string();

    editor.ftp_passive_mode = "active".to_string();
    assert_eq!(
        build_saved_connection_from_editor(&editor).unwrap_err(),
        ConnectionEditorValidationError::FtpPassiveModeInvalid
    );
    editor.ftp_passive_mode = "auto".to_string();

    editor.ftp_filename_encoding_mode = "custom".to_string();
    editor.ftp_filename_encoding = "not-an-encoding".to_string();
    assert_eq!(
        build_saved_connection_from_editor(&editor).unwrap_err(),
        ConnectionEditorValidationError::FtpFilenameEncodingInvalid
    );
    editor.ftp_filename_encoding_mode = "auto".to_string();

    editor.ftp_security_mode = "implicit".to_string();
    assert!(build_saved_connection_from_editor(&editor).is_ok());
    editor.ftp_security_mode = "starttls".to_string();
    assert_eq!(
        build_saved_connection_from_editor(&editor).unwrap_err(),
        ConnectionEditorValidationError::FtpSecurityModeInvalid
    );
    editor.ftp_security_mode = "none".to_string();

    editor.ftp_tls_version = "ssl2".to_string();
    assert_eq!(
        build_saved_connection_from_editor(&editor).unwrap_err(),
        ConnectionEditorValidationError::FtpTlsVersionInvalid
    );
    editor.ftp_tls_version = "auto".to_string();

    editor.ftp_connect_timeout_ms = "999".to_string();
    assert_eq!(
        build_saved_connection_from_editor(&editor).unwrap_err(),
        ConnectionEditorValidationError::FtpConnectTimeoutInvalid
    );
    editor.ftp_connect_timeout_ms = "abc".to_string();
    assert_eq!(
        build_saved_connection_from_editor(&editor).unwrap_err(),
        ConnectionEditorValidationError::FtpConnectTimeoutInvalid
    );
}

#[test]
fn ftp_account_validation_reads_the_account_slot() {
    let mut editor =
        connection_editor_from_saved(ftp_with_auth(serde_json::json!({"mode":"password"})), false);
    editor.account_id = Some("account".to_string());
    editor.username_source = ConnectionUsernameSource::Account;
    editor.password_source = ConnectionEditorPasswordSource::Saved;

    assert_eq!(
        validate_editor_account(&editor, &[]).unwrap_err(),
        ConnectionEditorValidationError::MissingAccount
    );
    let account = SavedPassword {
        id: "account".to_string(),
        name: "Deploy".to_string(),
        username: "deploy".to_string(),
        password: Some("secret".into()),
        has_password: false,
        sort_order: 0,
    };
    assert!(validate_editor_account(&editor, &[account]).is_ok());
}

#[test]
fn ftp_editor_keeps_a_selected_account_in_the_account_slot() {
    let mut editor =
        connection_editor_from_saved(ftp_with_auth(serde_json::json!({"mode":"password"})), false);
    assert_eq!(editor.kind, ConnectionKindTab::Ftp);
    assert_eq!(editor.account_id, None);
    assert_eq!(editor.password_id, None);

    editor.account_id = Some("account".to_string());
    editor.username_source = ConnectionUsernameSource::Account;
    editor.password_source = ConnectionEditorPasswordSource::Saved;
    assert_eq!(editor.password_account_id(), Some("account"));

    let saved = build_saved_connection_from_editor(&editor).expect("valid connection");
    let auth = saved.auth.clone().expect("auth");
    assert_eq!(auth.account_id.as_deref(), Some("account"));
    assert_eq!(auth.password_id, None);
    assert_eq!(
        auth.password_source,
        Some(ConnectionPasswordSource::Account)
    );
    assert!(auth.password.is_none());

    let reopened = connection_editor_from_saved(saved, false);
    assert_eq!(reopened.account_id.as_deref(), Some("account"));
    assert_eq!(reopened.password_id, None);
    assert_eq!(
        reopened.password_source,
        ConnectionEditorPasswordSource::Saved
    );
    assert_eq!(reopened.username_source, ConnectionUsernameSource::Account);
}

#[test]
fn ftp_legacy_account_reference_folds_into_one_slot() {
    // A record the older editor wrote while an account was selected and a new
    // account was added: two references, a stale connection password source,
    // and no connection secret.
    let reopened = connection_editor_from_saved(
        ftp_with_auth(serde_json::json!({
            "mode":"password",
            "account_id":"first",
            "password_id":"second",
            "password_source":"connection"
        })),
        false,
    );
    assert_eq!(reopened.account_id.as_deref(), Some("first"));
    assert_eq!(reopened.password_id, None);
    assert_eq!(
        reopened.password_source,
        ConnectionEditorPasswordSource::Saved
    );

    let saved = build_saved_connection_from_editor(&reopened).expect("valid connection");
    let auth = saved.auth.clone().expect("auth");
    assert_eq!(auth.account_id.as_deref(), Some("first"));
    assert_eq!(auth.password_id, None);
    assert_eq!(
        auth.password_source,
        Some(ConnectionPasswordSource::Account)
    );
}

#[test]
fn ftp_inline_password_still_wins_over_a_legacy_reference() {
    let reopened = connection_editor_from_saved(
        ftp_with_auth(serde_json::json!({
            "mode":"password",
            "password_id":"second",
            "password":" inline-secret "
        })),
        false,
    );
    // The legacy slot is the only reference, so it also becomes the account;
    // the inline secret still supplies the password at start.
    assert_eq!(reopened.account_id.as_deref(), Some("second"));
    assert_eq!(reopened.password_id.as_deref(), Some("second"));
    assert_eq!(
        reopened.password_source,
        ConnectionEditorPasswordSource::Direct
    );
    assert_eq!(reopened.password.expose_secret(), " inline-secret ");

    let saved = build_saved_connection_from_editor(&reopened).expect("valid connection");
    let auth = saved.auth.clone().expect("auth");
    assert_eq!(auth.account_id.as_deref(), Some("second"));
    assert_eq!(auth.password_id.as_deref(), Some("second"));
    assert_eq!(
        auth.password_source,
        Some(ConnectionPasswordSource::Connection)
    );
    assert_eq!(auth.password.as_deref(), Some(" inline-secret "));
}
