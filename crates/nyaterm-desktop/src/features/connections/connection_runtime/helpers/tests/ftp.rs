use super::super::ConnectionEditorValidationError;
use super::super::build_saved_connection_from_editor;
use super::super::connection_editor_from_saved;
use nyaterm_core::ConnectionType;
use nyaterm_core::SavedConnection;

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
