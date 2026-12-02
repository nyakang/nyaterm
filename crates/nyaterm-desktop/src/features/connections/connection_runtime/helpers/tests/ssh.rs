use super::super::ConnectionEditorValidationError;
use super::super::build_default_session_settings;
use super::super::build_saved_connection_from_editor;
use super::super::connection_editor_from_saved;
use crate::models::ConnectionEditorPasswordSource;
use nyaterm_core::AiExecutionProfile;
use nyaterm_core::ConnectionAuth;
use nyaterm_core::ConnectionType;
use nyaterm_core::SavedConnection;
use nyaterm_core::SftpCwdFollowMode;
use nyaterm_core::SftpSettings;
use nyaterm_core::SshAgentEndpoint;
use nyaterm_core::SshAlgorithmMode;
use nyaterm_core::SshAlgorithmPreferences;
use nyaterm_core::SshProfile;
use nyaterm_core::SshTerminalType;

#[test]
fn connection_editor_round_trip_preserves_ssh_agent_authentication() {
    let expected_endpoint = if cfg!(unix) {
        SshAgentEndpoint::WindowsOpenSsh
    } else {
        SshAgentEndpoint::Auto
    };
    let connection = SavedConnection {
        extensions: Default::default(),
        tags: Vec::new(),
        id: "connection-agent".to_string(),
        name: "Agent SSH".to_string(),
        config: ConnectionType::Ssh {
            host: "example.com".to_string(),
            port: 22,
            username: "root".to_string(),
            backspace_mode: "del".to_string(),
            ai_execution_profile: AiExecutionProfile::Auto,
            x11_forwarding: false,
            auth_agent_endpoint: Some(expected_endpoint.clone()),
            auth_agent_policy: Default::default(),
            agent_forwarding_config: Some(nyaterm_core::SshAgentForwardingConfig {
                enabled: true,
                sources: nyaterm_core::SshAgentForwardingSources {
                    external_agent: true,
                    external_agent_endpoints: vec![expected_endpoint.clone()],
                    stored_keys: false,
                },
                policy: nyaterm_core::SshAgentForwardingPolicy::All,
            }),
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
            mode: "agent".to_string(),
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
    assert_eq!(editor.auth_mode, "agent");
    assert!(editor.agent_forwarding_config.enabled);
    assert_eq!(editor.agent_endpoint, expected_endpoint);
    let saved = build_saved_connection_from_editor(&editor).expect("valid Agent connection");
    assert_eq!(saved.auth.as_ref().expect("auth settings").mode, "agent");
    assert!(matches!(
        saved.config,
        ConnectionType::Ssh {
            auth_agent_endpoint: Some(agent_endpoint),
            ..
        } if agent_endpoint == expected_endpoint
    ));
}

#[test]
fn connection_editor_rejects_invalid_ssh_agent_endpoint_before_save() {
    let connection = SavedConnection {
        extensions: Default::default(),
        tags: Vec::new(),
        id: "connection-agent-invalid".to_string(),
        name: "Agent SSH".to_string(),
        config: ConnectionType::Ssh {
            host: "example.com".to_string(),
            port: 22,
            username: "root".to_string(),
            backspace_mode: "del".to_string(),
            ai_execution_profile: AiExecutionProfile::Auto,
            x11_forwarding: false,
            auth_agent_endpoint: Some(SshAgentEndpoint::Auto),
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
            mode: "agent".to_string(),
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
    let mut editor = connection_editor_from_saved(connection, false);
    editor.agent_endpoint = SshAgentEndpoint::Environment {
        variable: "SSH=AUTH_SOCK".to_string(),
    };
    assert!(matches!(
        build_saved_connection_from_editor(&editor),
        Err(ConnectionEditorValidationError::SshAgentEndpoint(_))
    ));

    // A hidden endpoint draft must not block password authentication.
    editor.auth_mode = "password".to_string();
    assert!(build_saved_connection_from_editor(&editor).is_ok());
}

#[test]
fn connection_editor_round_trip_preserves_ssh_encoding_sftp_and_algorithms() {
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
            encoding: "GBK".to_string(),
            dynamic_tab_title: false,
        },
        group_id: None,
        description: None,
        tree_order: None,
        sort_order: 0,
        icon: None,
        icon_auto_detect: None,
        auth: None,
        recording: None,
        ssh_algorithms: Some(SshAlgorithmPreferences {
            mode: SshAlgorithmMode::Custom,
            kex: vec!["curve25519-sha256".to_string()],
            ciphers: vec!["aes128-ctr".to_string()],
            macs: vec!["hmac-sha2-256".to_string()],
            host_keys: vec!["ssh-ed25519".to_string()],
        }),
        allow_short_rsa_host_keys: false,
        ssh_compatibility_mode: false,
        ssh_profile: SshProfile::NetworkDevice,
        terminal_type: Some(SshTerminalType::Vt220),
        sftp: SftpSettings {
            compatibility_mode: false,
            pipeline_depth: None,
            extra: Default::default(),
            enabled: false,
            cwd_follow_mode: SftpCwdFollowMode::RcFile,
            shell_detection_timeout_ms: 5000,
            filename_encoding: "GB18030".to_string(),
        },
        network: None,
        post_login: None,
        asset: None,
        created_at_ms: None,
        updated_at_ms: None,
        last_used_at_ms: None,
    };

    for label in [
        "", "global", " GLOBAL ", " CP936 ", "GB2312", "sjis", "euckr", "unknown",
    ] {
        let mut legacy = connection.clone();
        if let ConnectionType::Ssh { encoding, .. } = &mut legacy.config {
            *encoding = label.into();
        }
        legacy.sftp.filename_encoding = label.into();
        let editor = connection_editor_from_saved(legacy.clone(), false);
        let saved = build_saved_connection_from_editor(&editor).unwrap();
        assert_eq!(saved.config, legacy.config);
        assert_eq!(saved.sftp, legacy.sftp);
    }
    let editor = connection_editor_from_saved(connection.clone(), false);
    let saved = build_saved_connection_from_editor(&editor).expect("valid connection");

    assert_eq!(saved.ssh_algorithms, connection.ssh_algorithms);
    assert_eq!(saved.sftp, connection.sftp);
    assert_eq!(saved.ssh_profile, SshProfile::NetworkDevice);
    assert_eq!(saved.terminal_type, Some(SshTerminalType::Vt220));
    let mut invalid = editor.clone();
    invalid.ssh_algorithm_kex = vec!["not-a-kex".to_string()];
    assert_eq!(
        build_saved_connection_from_editor(&invalid).unwrap_err(),
        ConnectionEditorValidationError::SshAlgorithms(
            nyaterm_transport::SshAlgorithmValidationError::Unsupported {
                kind: nyaterm_transport::SshAlgorithmListKind::KeyExchange,
                algorithm: "not-a-kex".to_string(),
            }
        )
    );
    match saved.config {
        ConnectionType::Ssh { encoding, .. } => assert_eq!(encoding, "GBK"),
        other => panic!("expected SSH connection, got {other:?}"),
    }

    let mut compatible = editor.clone();
    compatible.ssh_algorithm_mode = "compatible".to_string();
    compatible.ssh_algorithm_kex.clear();
    compatible.ssh_algorithm_ciphers.clear();
    compatible.ssh_algorithm_macs.clear();
    compatible.ssh_algorithm_host_keys.clear();
    assert_eq!(
        build_saved_connection_from_editor(&compatible)
            .expect("compatible connection")
            .ssh_algorithms,
        None
    );
}

#[test]
fn short_rsa_opt_in_survives_editor_save_and_can_be_disabled() {
    let saved: SavedConnection = serde_json::from_value(serde_json::json!({
        "name":"legacy", "type":"ssh", "host":"example.invalid", "ssh_profile":"network_device",
        "allow_short_rsa_host_keys":true, "future_field":{"v":7}
    }))
    .unwrap();
    let mut editor = connection_editor_from_saved(saved, false);
    assert!(editor.allow_short_rsa_host_keys);
    let saved = build_saved_connection_from_editor(&editor).unwrap();
    assert!(saved.allow_short_rsa_host_keys);
    assert!(
        !build_default_session_settings(&editor)
            .unwrap()
            .allow_short_rsa_host_keys
    );
    editor.allow_short_rsa_host_keys = false;
    let saved = build_saved_connection_from_editor(&editor).unwrap();
    assert!(!saved.allow_short_rsa_host_keys);
    assert!(
        serde_json::to_value(saved)
            .unwrap()
            .get("allow_short_rsa_host_keys")
            .is_none()
    );
}

#[test]
fn ssh_authentication_tabs_retain_credentials_and_honor_explicit_password_edits() {
    let connection: SavedConnection = serde_json::from_value(serde_json::json!({
        "id":"active-auth-test", "name":"Active auth", "type":"ssh", "host":"example.test", "username":"user",
        "auth":{"mode":"password", "password_source":"connection", "password":"existing"}
    })).unwrap();
    let mut editor = connection_editor_from_saved(connection, false);
    editor.key_id = Some("saved-key".into());
    editor.password = "new-draft".into();
    editor.agent_endpoint = nyaterm_core::SshAgentEndpoint::Environment {
        variable: "FIXTURE_SSH_AGENT".into(),
    };
    for mode in ["none", "key", "agent", "password"] {
        editor.auth_mode = mode.into();
        let saved = build_saved_connection_from_editor(&editor).unwrap();
        assert!(
            matches!(&saved.config, nyaterm_core::ConnectionType::Ssh { auth_agent_endpoint: Some(endpoint), .. } if endpoint == &editor.agent_endpoint)
        );
        let auth = saved.auth.unwrap();
        assert_eq!(auth.mode, mode);
        assert_eq!(auth.password.as_deref(), Some("existing"));
        assert_eq!(auth.key_id.as_deref(), Some("saved-key"));
        assert_eq!(editor.password.expose_secret(), "new-draft");
        editor.password_edit = crate::models::ConnectionPasswordEdit::Replace;
        assert_eq!(
            build_saved_connection_from_editor(&editor)
                .unwrap()
                .auth
                .unwrap()
                .password
                .as_deref(),
            Some("new-draft")
        );
        editor.password_edit = crate::models::ConnectionPasswordEdit::Remove;
        assert!(
            build_saved_connection_from_editor(&editor)
                .unwrap()
                .auth
                .unwrap()
                .password
                .is_none()
        );
        editor.password_edit = crate::models::ConnectionPasswordEdit::Keep;
    }
    editor.auth_mode = "password".into();
    editor.password_source = ConnectionEditorPasswordSource::Direct;
    editor.password_edit = crate::models::ConnectionPasswordEdit::Remove;
    assert!(
        build_saved_connection_from_editor(&editor)
            .unwrap()
            .auth
            .unwrap()
            .password
            .is_none()
    );
    editor.password_edit = crate::models::ConnectionPasswordEdit::Keep;
    editor.password = Default::default();
    assert_eq!(
        build_saved_connection_from_editor(&editor)
            .unwrap()
            .auth
            .unwrap()
            .password
            .as_deref(),
        Some("existing")
    );
}

#[test]
fn ssh_and_mosh_editor_preserve_login_policy_across_auth_mode_changes() {
    for kind in ["ssh", "mosh", "et"] {
        let connection: SavedConnection = serde_json::from_value(serde_json::json!({
            "id":"agent-login", "name":"Agent login", "type":kind, "host":"example.test", "username":"test",
            "auth":{"mode":"agent"},
            "auth_agent_policy":{"mode":"allowlist","fingerprints":[format!("SHA256:{}", "A".repeat(43))]}
        })).unwrap();
        let mut editor = connection_editor_from_saved(connection, false);
        let expected = editor.agent_auth_policy.clone();
        for auth_mode in ["agent", "password", "agent"] {
            editor.auth_mode = auth_mode.into();
            let saved = build_saved_connection_from_editor(&editor).unwrap();
            let ConnectionType::Ssh {
                auth_agent_policy, ..
            } = saved.config.ssh_bootstrap_config()
            else {
                panic!("SSH expected")
            };
            assert_eq!(auth_agent_policy, expected);
        }
        editor.agent_auth_policy =
            nyaterm_core::models::connection::agent_auth::SshAgentAuthPolicy::Allowlist {
                fingerprints: Vec::new(),
            };
        assert!(matches!(
            build_saved_connection_from_editor(&editor),
            Err(ConnectionEditorValidationError::SshAgentAuthPolicy)
        ));
    }
}
