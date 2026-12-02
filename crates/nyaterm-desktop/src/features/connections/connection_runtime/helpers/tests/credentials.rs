use super::super::ConnectionEditorValidationError;
use super::super::build_saved_connection_from_editor;
use super::super::connection_editor_from_saved;
use super::super::validate_editor_account;
use crate::models::ConnectionEditorPasswordSource;
use nyaterm_core::AiExecutionProfile;
use nyaterm_core::ConnectionAuth;
use nyaterm_core::ConnectionType;
use nyaterm_core::SavedConnection;

#[test]
fn connection_editor_round_trip_preserves_icon() {
    let connection = SavedConnection {
        extensions: Default::default(),
        tags: Vec::new(),
        id: "connection-1".to_string(),
        name: "Local".to_string(),
        config: ConnectionType::LocalTerminal {
            shell_path: "bash".to_string(),
            shell_args: String::new(),
            working_dir: None,
            ai_execution_profile: AiExecutionProfile::Posix,
            encoding: String::new(),
            dynamic_tab_title: false,
        },
        group_id: None,
        description: None,
        tree_order: None,
        sort_order: 0,
        icon: Some("linux".to_string()),
        icon_auto_detect: None,
        auth: None,
        recording: None,
        ssh_algorithms: None,
        allow_short_rsa_host_keys: false,
        ssh_compatibility_mode: false,
        ssh_profile: Default::default(),
        terminal_type: None,
        sftp: Default::default(),
        network: None,
        post_login: None,
        asset: None,
        created_at_ms: None,
        updated_at_ms: None,
        last_used_at_ms: None,
    };

    let editor = connection_editor_from_saved(connection, false);
    assert_eq!(editor.icon.as_deref(), Some("linux"));
    let saved = build_saved_connection_from_editor(&editor).expect("valid connection");
    assert_eq!(saved.icon.as_deref(), Some("linux"));
}

#[test]
fn connection_editor_round_trip_preserves_saved_password_reference() {
    let connection = SavedConnection {
        extensions: Default::default(),
        tags: Vec::new(),
        id: "connection-ssh".to_string(),
        name: "SSH".to_string(),
        config: ConnectionType::Ssh {
            host: "example.com".to_string(),
            port: 22,
            username: "root".to_string(),
            backspace_mode: "del".to_string(),
            ai_execution_profile: AiExecutionProfile::Auto,
            x11_forwarding: false,
            auth_agent_endpoint: None,
            auth_agent_policy: Default::default(),
            agent_forwarding_config: None,
            legacy_agent_forwarding: None,
            encoding: String::new(),
            dynamic_tab_title: false,
        },
        group_id: None,
        description: None,
        tree_order: None,
        sort_order: 0,
        icon: None,
        icon_auto_detect: None,
        auth: Some(ConnectionAuth {
            mode: "password".to_string(),
            password_id: Some("password-1".to_string()),
            ..ConnectionAuth::default()
        }),
        recording: None,
        ssh_algorithms: None,
        allow_short_rsa_host_keys: false,
        ssh_compatibility_mode: false,
        ssh_profile: Default::default(),
        terminal_type: None,
        sftp: Default::default(),
        network: None,
        post_login: None,
        asset: None,
        created_at_ms: None,
        updated_at_ms: None,
        last_used_at_ms: None,
    };

    let editor = connection_editor_from_saved(connection, false);
    assert_eq!(
        editor.password_source,
        ConnectionEditorPasswordSource::Saved
    );
    assert_eq!(editor.password_id.as_deref(), Some("password-1"));

    let saved = build_saved_connection_from_editor(&editor).expect("valid connection");
    assert_eq!(
        saved.auth.and_then(|auth| auth.password_id).as_deref(),
        Some("password-1")
    );
}

#[test]
fn connection_editor_preserves_direct_password_whitespace_when_saving_and_reopening() {
    for kind in ["ssh", "telnet", "rdp", "vnc"] {
        let connection: SavedConnection = serde_json::from_value(serde_json::json!({
            "id": "password-whitespace", "name": "Password whitespace", "type": kind,
            "host": "example.com", "username": "non-root",
            "auth": {"mode": "password"}
        }))
        .expect("connection");
        for password in [" abc123", "abc123 ", " abc123 ", "\tabc123\t", "  "] {
            let mut editor = connection_editor_from_saved(connection.clone(), false);
            editor.password_source = ConnectionEditorPasswordSource::Direct;
            editor.password = password.into();
            editor.password_edit = crate::models::ConnectionPasswordEdit::Replace;
            let saved = build_saved_connection_from_editor(&editor).expect("valid password");
            let auth = saved.auth.as_ref().expect("auth");
            assert_eq!(auth.password.as_deref(), Some(password), "{kind}");
            assert!(!auth.has_password);

            let reopened = connection_editor_from_saved(saved, false);
            assert_eq!(reopened.password.expose_secret(), password);
            assert_eq!(reopened.existing_password.as_deref(), Some(password));
            let saved = build_saved_connection_from_editor(&reopened).expect("unchanged password");
            assert_eq!(
                saved.auth.expect("auth").password.as_deref(),
                Some(password)
            );
        }
    }
}

#[test]
fn connection_editor_restores_inactive_direct_passwords_and_hides_account_or_locked_secrets() {
    for auth in [
        serde_json::json!({"mode": "password", "password_source": "account", "account_id": "account", "password": "fixture-secret"}),
        serde_json::json!({"mode": "key", "password": "fixture-secret"}),
        serde_json::json!({"mode": "none", "password": "fixture-secret"}),
        serde_json::json!({"mode": "key", "password": "fixture-secret", "has_password": true}),
    ] {
        let connection: SavedConnection = serde_json::from_value(serde_json::json!({
            "id": "password-prefill", "name": "Password prefill", "type": "ssh",
            "host": "example.com", "username": "non-root", "auth": auth
        }))
        .expect("connection");
        let editor = connection_editor_from_saved(connection, false);
        if editor.password_source == ConnectionEditorPasswordSource::Direct
            && !editor.existing_password_locked
        {
            assert_eq!(editor.password.expose_secret(), "fixture-secret");
        } else {
            assert!(editor.password.is_empty());
        }
    }
}

#[test]
fn connection_editor_preserves_locked_ciphertext_until_password_is_replaced() {
    let connection: SavedConnection = serde_json::from_value(serde_json::json!({
        "id": "locked-editor", "name": "Locked SSH", "type": "ssh",
        "host": "example.com", "username": "root",
        "auth": {"mode": "password", "password": "locked-ciphertext", "has_password": true}
    }))
    .expect("connection");
    let editor = connection_editor_from_saved(connection.clone(), false);
    assert!(editor.existing_password_locked);
    assert!(editor.password.is_empty());
    let saved = build_saved_connection_from_editor(&editor).expect("unchanged password");
    let auth = saved.auth.expect("auth");
    assert_eq!(auth.password.as_deref(), Some("locked-ciphertext"));
    assert!(auth.has_password);

    let mut editor = connection_editor_from_saved(connection, false);
    editor.password = "new-secret".to_string().into();
    editor.password_edit = crate::models::ConnectionPasswordEdit::Replace;
    let replaced = build_saved_connection_from_editor(&editor).expect("replacement password");
    let auth = replaced.auth.expect("auth");
    assert_eq!(auth.password.as_deref(), Some("new-secret"));
    assert!(!auth.has_password);
}

#[test]
fn connection_password_edits_preserve_or_replace_or_remove_supported_saved_formats() {
    use crate::models::ConnectionPasswordEdit;

    for kind in ["ssh", "telnet", "rdp", "vnc"] {
        for locked in [false, true] {
            let connection: SavedConnection = serde_json::from_value(serde_json::json!({
                "id": "password-edits", "name": "Password edits", "type": kind,
                "host": "example.test", "username": "user",
                "auth": {"mode": "password", "password": "old", "has_password": locked}
            }))
            .unwrap();
            let mut editor = connection_editor_from_saved(connection, false);
            assert_eq!(editor.password.is_empty(), locked);
            assert_eq!(editor.password_edit, ConnectionPasswordEdit::Keep);

            editor.name = "Renamed".into();
            validate_editor_account(&editor, &[]).unwrap();
            let auth = build_saved_connection_from_editor(&editor)
                .unwrap()
                .auth
                .unwrap();
            assert_eq!(auth.password.as_deref(), Some("old"));
            assert_eq!(auth.has_password, locked);

            editor.password_edit = ConnectionPasswordEdit::Replace;
            editor.password = " new ".into();
            let auth = build_saved_connection_from_editor(&editor)
                .unwrap()
                .auth
                .unwrap();
            assert_eq!(auth.password.as_deref(), Some(" new "));
            assert!(!auth.has_password);

            editor.password = Default::default();
            editor.password_edit = ConnectionPasswordEdit::Remove;
            let auth = build_saved_connection_from_editor(&editor)
                .unwrap()
                .auth
                .unwrap();
            assert!(auth.password.is_none());
            assert!(!auth.has_password);

            editor.password_edit = ConnectionPasswordEdit::Keep;
            let auth = build_saved_connection_from_editor(&editor)
                .unwrap()
                .auth
                .unwrap();
            assert_eq!(auth.password.as_deref(), Some("old"));
            assert_eq!(auth.has_password, locked);
        }
    }
}

#[test]
fn account_validation_uses_effective_username_and_preserves_missing_references() {
    let connection: SavedConnection = serde_json::from_value(serde_json::json!({
        "id":"account-test", "name":"Account", "type":"ssh", "host":"example.test", "username":"",
        "auth":{"mode":"password", "account_id":"ops", "password_source":"account"}
    }))
    .unwrap();
    let mut editor = connection_editor_from_saved(connection, false);
    let mut account: nyaterm_core::SavedPassword =
        serde_json::from_value(serde_json::json!({"id":"ops", "name":"Ops", "username":"deploy"}))
            .unwrap();
    account.has_password = true;
    assert!(validate_editor_account(&editor, &[account.clone()]).is_ok());
    assert_eq!(
        validate_editor_account(&editor, &[]),
        Err(ConnectionEditorValidationError::MissingAccount)
    );
    assert_eq!(editor.account_id.as_deref(), Some("ops"));
    account.username.clear();
    assert_eq!(
        validate_editor_account(&editor, &[account.clone()]),
        Err(ConnectionEditorValidationError::UsernameRequired)
    );
    editor.username = "manual".into();
    account.has_password = false;
    assert!(validate_editor_account(&editor, &[account.clone()]).is_ok());
    editor.password_source = ConnectionEditorPasswordSource::Ask;
    assert!(validate_editor_account(&editor, &[account.clone()]).is_ok());
    account.username = "deploy".into();
    editor.username_source = nyaterm_core::ConnectionUsernameSource::Connection;
    editor.username.clear();
    assert_eq!(
        validate_editor_account(&editor, &[account.clone()]),
        Err(ConnectionEditorValidationError::UsernameRequired)
    );
    editor.username = "manual".into();
    let saved = build_saved_connection_from_editor(&editor).unwrap();
    assert_eq!(
        saved.auth.unwrap().username_source,
        Some(nyaterm_core::ConnectionUsernameSource::Connection)
    );
    editor.username_source = nyaterm_core::ConnectionUsernameSource::Account;
    let saved = build_saved_connection_from_editor(&editor).unwrap();
    assert!(saved.auth.unwrap().username_source.is_none());
    let mut unlinked = editor.clone();
    unlinked.account_id = None;
    unlinked.username_source = nyaterm_core::ConnectionUsernameSource::Connection;
    assert!(validate_editor_account(&unlinked, &[]).is_ok());
}

#[test]
fn legacy_local_password_override_keeps_its_source_until_account_is_reselected() {
    for kind in ["ssh", "telnet", "rdp", "vnc"] {
        for locked in [false, true] {
            let original: nyaterm_core::SavedConnection = serde_json::from_value(serde_json::json!({
                    "id":"legacy", "name":"Legacy", "type":kind, "host":"example.test", "username":"user",
                    "auth":{"mode":"password", "account_id": if kind == "ssh" || kind == "telnet" { Some("account") } else { None }, "password_id":"account", "password":"local", "has_password":locked}
                })).unwrap();
            let editor = connection_editor_from_saved(original, false);
            assert_eq!(
                editor.password_source,
                crate::models::ConnectionEditorPasswordSource::Direct
            );
            assert_eq!(editor.password.is_empty(), locked);
            let auth = build_saved_connection_from_editor(&editor)
                .unwrap()
                .auth
                .unwrap();
            assert_eq!(auth.password.as_deref(), Some("local"));
            assert_eq!(auth.has_password, locked);
            assert_eq!(auth.saved_account_id(), Some("account"));
            assert!(!auth.uses_account_password());
        }
    }
}

#[test]
fn password_only_account_references_survive_empty_passwords_and_report_missing_accounts() {
    for kind in ["ssh", "telnet", "rdp", "vnc"] {
        let original: nyaterm_core::SavedConnection = serde_json::from_value(serde_json::json!({
            "id":"account", "name":"Account", "type":kind, "host":"example.test", "username":"user",
            "auth":{"mode":"password", "password_id":"account"}
        }))
        .unwrap();
        let editor = connection_editor_from_saved(original, false);
        let account: nyaterm_core::SavedPassword = serde_json::from_value(serde_json::json!({
            "id":"account", "name":"Account", "username":"user", "has_password":false
        }))
        .unwrap();
        assert!(validate_editor_account(&editor, &[account]).is_ok());
        assert_eq!(
            validate_editor_account(&editor, &[]),
            Err(ConnectionEditorValidationError::MissingAccount)
        );
        let auth = build_saved_connection_from_editor(&editor)
            .unwrap()
            .auth
            .unwrap();
        assert_eq!(auth.saved_account_id(), Some("account"));
        assert!(auth.password.is_none());
    }
}
