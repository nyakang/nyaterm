use super::{
    AiExecutionProfile, AssetAccelerator, AssetAcceleratorType, AssetDeviceType, AssetDiskKind,
    AssetDiskPurpose, AssetMetadata, ConnectionAuth, ConnectionType, DecryptedOtpEntry,
    DecryptedSavedCredential, MAX_SFTP_SHELL_DETECTION_TIMEOUT_MS,
    MIN_SFTP_SHELL_DETECTION_TIMEOUT_MS, ProxyConfig, QuickCommand, QuickCommandCategory,
    QuickCommandCategoryPosition, QuickCommandRelativePosition, QuickCommandsConfig, RecordingMode,
    RecordingRotationPolicy, RestorableOpenTab, SavedConnection, SessionsConfig, SftpCwdFollowMode,
    SftpSettings, SshAgentEndpoint, SshAlgorithmMode, SshAlgorithmPreferences, SshKey, SshProfile,
    SshTerminalType, default_sftp_shell_detection_timeout_ms, migrate_legacy_ssh_agent_settings,
    normalize_ssh_agent_endpoint, quick_command_category_move_neighbor,
    quick_command_category_sibling_order, resolve_ssh_terminal_type, validate_sftp_settings,
    validate_ssh_agent_endpoint, validate_ssh_agent_forwarding_shape,
};

#[test]
fn secret_bearing_model_debug_output_is_redacted() {
    let secret = "nya-test-secret-never-log";
    let values = [
        format!(
            "{:?}",
            ConnectionAuth {
                password: Some(secret.to_string().into()),
                ..ConnectionAuth::default()
            }
        ),
        format!(
            "{:?}",
            SshKey {
                sort_order: 0,
                id: "key-1".to_string(),
                name: "Test key".to_string(),
                key: Some(secret.to_string().into()),
                cert: Some(secret.to_string().into()),
                passphrase: Some(secret.to_string().into()),
                key_file_path: None,
                cert_file_path: None,
                has_key_data: true,
                has_cert_data: true,
            }
        ),
        format!(
            "{:?}",
            DecryptedSavedCredential {
                id: "credential-1".to_string(),
                sort_order: 0,
                name: "Test credential".to_string(),
                username: "tester".to_string(),
                password: Some(secret.to_string().into()),
                username_prompt_regex: None,
                password_prompt_regex: None,
                enabled: true,
            }
        ),
        format!(
            "{:?}",
            DecryptedOtpEntry {
                id: "otp-1".to_string(),
                otp_type: "totp".to_string(),
                issuer: "NyaTerm".to_string(),
                username: "tester".to_string(),
                prompt_regex: None,
                secret: Some(secret.to_string().into()),
                algorithm: "SHA1".to_string(),
                digits: 6,
                period: 30,
                counter: 0,
            }
        ),
        format!(
            "{:?}",
            ProxyConfig {
                command: Some(secret.to_string()),
                password: Some(secret.to_string().into()),
                ..ProxyConfig::default()
            }
        ),
    ];

    for output in values {
        assert!(!output.contains(secret));
        assert!(output.contains("<redacted>"));
    }
}

#[test]
fn parses_legacy_ssh_connection_shape() {
    let json = r#"{
            "sessions": [{
                "id": "conn-1",
                "name": "Production",
                "type": "ssh",
                "host": "10.0.0.8",
                "port": 2222,
                "username": "deploy",
                "auth": {
                    "mode": "password",
                    "password_id": "pw-1",
                    "has_password": true
                },
                "post_login": {
                    "enabled": true,
                    "command": "uptime",
                    "delay_ms": 1500
                }
            }],
            "groups": [{
                "id": "group-1",
                "name": "Servers"
            }]
        }"#;

    let config: SessionsConfig = serde_json::from_str(json).expect("valid sessions config");

    assert_eq!(config.groups.len(), 1);
    assert_eq!(config.connections.len(), 1);
    assert_eq!(config.connections[0].kind_label(), "SSH");
    assert_eq!(config.connections[0].endpoint(), "deploy@10.0.0.8:2222");
    match &config.connections[0].config {
        ConnectionType::Ssh {
            ai_execution_profile,
            ..
        } => assert_eq!(*ai_execution_profile, AiExecutionProfile::Auto),
        other => panic!("expected SSH connection, got {other:?}"),
    }
}

#[test]
fn legacy_connections_default_new_tauri_compatibility_fields() {
    let json = r#"{
            "sessions": [
                {"id":"ssh","name":"SSH","type":"ssh","host":"10.0.0.8"},
                {"id":"local","name":"Local","type":"local_terminal"},
                {"id":"telnet","name":"Telnet","type":"telnet","host":"10.0.0.9"},
                {"id":"serial","name":"Serial","type":"serial","port_name":"COM1"}
            ],
            "groups": []
        }"#;

    let config: SessionsConfig = serde_json::from_str(json).expect("valid sessions config");

    assert_eq!(config.connections.len(), 4);
    for connection in &config.connections {
        assert!(connection.recording.is_none());
        assert!(connection.ssh_algorithms.is_none());
        assert_eq!(connection.sftp, SftpSettings::default());
    }
    match &config.connections[0].config {
        ConnectionType::Ssh { encoding, .. } => assert_eq!(encoding, ""),
        other => panic!("expected SSH connection, got {other:?}"),
    }
    match &config.connections[1].config {
        ConnectionType::LocalTerminal { encoding, .. } => assert_eq!(encoding, ""),
        other => panic!("expected local connection, got {other:?}"),
    }
    match &config.connections[2].config {
        ConnectionType::Telnet {
            username, encoding, ..
        } => {
            assert_eq!(username, "");
            assert_eq!(encoding, "");
        }
        other => panic!("expected Telnet connection, got {other:?}"),
    }
    match &config.connections[3].config {
        ConnectionType::Serial { encoding, .. } => assert_eq!(encoding, ""),
        other => panic!("expected serial connection, got {other:?}"),
    }
}

#[test]
fn saved_connection_recording_override_round_trips() {
    let json = r#"{
            "id":"recording-override",
            "name":"Recorded SSH",
            "type":"ssh",
            "host":"example.com",
            "recording":{
                "auto_start":true,
                "mode":"raw",
                "path_template":"{session}.raw",
                "include_timestamps":false,
                "rotation":{"type":"size","max_bytes":1048576}
            }
        }"#;

    let connection: SavedConnection = serde_json::from_str(json).expect("valid connection");
    let recording = connection.recording.as_ref().expect("recording override");
    assert_eq!(recording.auto_start, Some(true));
    assert_eq!(recording.mode, Some(RecordingMode::Raw));
    assert_eq!(recording.path_template.as_deref(), Some("{session}.raw"));
    assert_eq!(recording.include_timestamps, Some(false));
    assert_eq!(
        recording.rotation,
        Some(RecordingRotationPolicy::Size {
            max_bytes: 1_048_576
        })
    );

    let round_trip: SavedConnection =
        serde_json::from_str(&serde_json::to_string(&connection).expect("serialize"))
            .expect("reload");
    assert_eq!(round_trip, connection);
}

#[test]
fn rdp_connection_defaults_and_endpoint_match_tauri_shape() {
    let json = r#"{
            "id":"rdp-1",
            "name":"Windows",
            "type":"rdp",
            "host":"192.168.1.20",
            "username":"Administrator"
        }"#;

    let connection: SavedConnection = serde_json::from_str(json).expect("valid connection");
    assert_eq!(connection.kind_label(), "RDP");
    assert_eq!(connection.endpoint(), "Administrator@192.168.1.20:3389");

    let ConnectionType::Rdp {
        port,
        domain,
        backend,
        security,
        display,
        clipboard,
        reconnect,
        ..
    } = &connection.config
    else {
        panic!("expected RDP connection");
    };

    assert_eq!(*port, 3389);
    assert!(domain.is_empty());
    assert_eq!(backend, "builtin");
    assert!(security.use_nla);
    assert_eq!(security.certificate_policy, "prompt");
    // Added after this document shape was written; absent must mean "off", which is
    // mRemoteNG's default for ConnectToAdministerServer.
    assert!(!security.administrative_session);
    assert_eq!(display.mode, "fit-window");
    assert_eq!(display.width, 1920);
    assert_eq!(display.height, 1080);
    assert_eq!(display.color_depth, 32);
    // Written before these keys existed: absent must mean the current default,
    // not a failed read and not a silently off capability.
    // Legacy connections keep their original opt-in default.
    assert!(!display.graphics_pipeline);
    assert!(display.display_wallpaper);
    assert!(display.display_themes);
    assert!(display.enable_font_smoothing);
    assert!(!display.enable_desktop_composition);
    assert!(display.disable_full_window_drag);
    assert!(display.disable_menu_animations);
    assert!(!display.disable_cursor_shadow);
    assert!(!display.disable_cursor_blinking);
    assert_eq!(clipboard.mode, "text-and-files");
    assert!(reconnect.enabled);
    assert_eq!(reconnect.max_attempts, 5);
}

#[test]
fn vnc_connection_defaults_and_endpoint_match_tauri_shape() {
    let json = r#"{
            "id":"vnc-1",
            "name":"Remote X",
            "type":"vnc",
            "host":"192.168.1.30"
        }"#;

    let connection: SavedConnection = serde_json::from_str(json).expect("valid connection");
    assert_eq!(connection.kind_label(), "VNC");
    assert_eq!(connection.endpoint(), "192.168.1.30:5900");

    let ConnectionType::Vnc {
        port,
        security,
        display,
        clipboard,
        reconnect,
        shared,
        view_only,
        ..
    } = &connection.config
    else {
        panic!("expected VNC connection");
    };

    assert_eq!(*port, 5900);
    assert_eq!(security.mode, "auto");
    assert_eq!(display.scale_mode, "fit");
    assert!(clipboard.enabled);
    assert!(reconnect.enabled);
    assert_eq!(reconnect.max_attempts, 5);
    assert!(*shared);
    assert!(!*view_only);

    let round_trip: SavedConnection =
        serde_json::from_str(&serde_json::to_string(&connection).expect("serialize"))
            .expect("reload");
    assert_eq!(round_trip, connection);
}

#[test]
fn tauri_ssh_algorithm_sftp_and_encoding_fields_round_trip() {
    let json = r#"{
            "id":"ssh-tauri",
            "name":"SSH",
            "type":"ssh",
            "host":"example.com",
            "port":2222,
            "username":"deploy",
            "encoding":"GBK",
            "ssh_algorithms":{
                "mode":"custom",
                "kex":["curve25519-sha256"],
                "ciphers":["aes128-ctr"],
                "macs":["hmac-sha2-256"],
                "host_keys":["ssh-ed25519"]
            },
            "sftp":{
                "enabled":false,
                "cwd_follow_mode":"rc_file",
                "shell_detection_timeout_ms":5000,
                "filename_encoding":"GB18030"
            }
        }"#;

    let connection: SavedConnection = serde_json::from_str(json).expect("valid connection");

    match &connection.config {
        ConnectionType::Ssh { encoding, .. } => assert_eq!(encoding, "GBK"),
        other => panic!("expected SSH connection, got {other:?}"),
    }
    assert_eq!(
        connection.ssh_algorithms,
        Some(SshAlgorithmPreferences {
            mode: SshAlgorithmMode::Custom,
            kex: vec!["curve25519-sha256".to_string()],
            ciphers: vec!["aes128-ctr".to_string()],
            macs: vec!["hmac-sha2-256".to_string()],
            host_keys: vec!["ssh-ed25519".to_string()],
        })
    );
    assert_eq!(
        connection.sftp,
        SftpSettings {
            compatibility_mode: false,
            pipeline_depth: None,
            extra: Default::default(),
            enabled: false,
            cwd_follow_mode: SftpCwdFollowMode::RcFile,
            shell_detection_timeout_ms: 5000,
            filename_encoding: "GB18030".to_string(),
        }
    );

    let round_trip: SavedConnection =
        serde_json::from_str(&serde_json::to_string(&connection).expect("serialize"))
            .expect("reload");
    assert_eq!(round_trip, connection);
}

#[test]
fn tauri_telnet_username_auth_and_encoding_fields_round_trip() {
    let json = r#"{
            "id":"telnet-tauri",
            "name":"Telnet",
            "type":"telnet",
            "host":"10.0.0.9",
            "port":23,
            "username":"operator",
            "encoding":"GB18030",
            "local_echo":true,
            "local_line_edit":true,
            "auth":{
                "mode":"password",
                "password":"secret"
            }
        }"#;

    let connection: SavedConnection = serde_json::from_str(json).expect("valid connection");

    match &connection.config {
        ConnectionType::Telnet {
            username,
            encoding,
            local_echo,
            local_line_edit,
            ..
        } => {
            assert_eq!(username, "operator");
            assert_eq!(encoding, "GB18030");
            assert!(*local_echo);
            assert!(*local_line_edit);
        }
        other => panic!("expected Telnet connection, got {other:?}"),
    }
    assert_eq!(
        connection
            .auth
            .as_ref()
            .and_then(|auth| auth.password.as_deref()),
        Some("secret")
    );

    let round_trip: SavedConnection =
        serde_json::from_str(&serde_json::to_string(&connection).expect("serialize"))
            .expect("reload");
    assert_eq!(round_trip, connection);
}

#[test]
fn telnet_network_fields_round_trip_and_legacy_connections_remain_direct() {
    let legacy: SavedConnection = serde_json::from_value(serde_json::json!({
        "id":"legacy-telnet", "name":"Legacy", "type":"telnet", "host":"device.internal"
    }))
    .unwrap();
    assert!(legacy.network.is_none());
    for raw_tcp_cli in [false, true] {
        let mut connection = legacy.clone();
        if let ConnectionType::Telnet {
            raw_tcp_cli: raw, ..
        } = &mut connection.config
        {
            *raw = raw_tcp_cli;
        }
        connection.network = Some(crate::models::network::ConnectionNetwork {
            proxy_id: Some("proxy".into()),
            proxy_jump_id: Some("jump".into()),
            host_key_alias: Some("existing-alias".into()),
        });
        let json = serde_json::to_value(&connection).unwrap();
        assert_eq!(json["network"]["proxy_id"], "proxy");
        assert_eq!(json["network"]["proxy_jump_id"], "jump");
        assert_eq!(
            serde_json::from_value::<SavedConnection>(json).unwrap(),
            connection
        );
    }
}

#[test]
fn validates_sftp_shell_detection_timeout_range() {
    for value in [
        MIN_SFTP_SHELL_DETECTION_TIMEOUT_MS,
        default_sftp_shell_detection_timeout_ms(),
        MAX_SFTP_SHELL_DETECTION_TIMEOUT_MS,
    ] {
        let settings = SftpSettings {
            shell_detection_timeout_ms: value,
            ..Default::default()
        };
        assert!(validate_sftp_settings(&settings).is_ok());
    }

    for value in [
        MIN_SFTP_SHELL_DETECTION_TIMEOUT_MS - 1,
        MAX_SFTP_SHELL_DETECTION_TIMEOUT_MS + 1,
    ] {
        let settings = SftpSettings {
            shell_detection_timeout_ms: value,
            ..Default::default()
        };
        assert!(validate_sftp_settings(&settings).is_err());
    }
}

#[test]
fn sftp_compatibility_mode_defaults_off_and_is_omitted() {
    let default = SftpSettings::default();
    let value = serde_json::to_value(&default).expect("serialize SFTP settings");
    assert_eq!(value.get("compatibility_mode"), None);

    let parsed: SftpSettings = serde_json::from_value(serde_json::json!({
        "compatibility_mode": true
    }))
    .expect("parse compatibility mode");
    assert!(parsed.compatibility_mode);
    assert!(
        serde_json::to_value(parsed)
            .expect("round trip compatibility mode")
            .get("compatibility_mode")
            .is_some_and(|value| value == true)
    );
}

#[test]
fn local_terminal_endpoint_uses_shell_and_working_dir() {
    let connection = SavedConnection {
        extensions: Default::default(),
        tags: Vec::new(),
        id: "local-1".to_string(),
        name: "Local".to_string(),
        config: ConnectionType::LocalTerminal {
            shell_path: "zsh".to_string(),
            shell_args: String::new(),
            working_dir: Some("/data".to_string()),
            ai_execution_profile: AiExecutionProfile::Auto,
            encoding: String::new(),
            dynamic_tab_title: false,
        },
        group_id: None,
        description: None,
        tree_order: None,
        sort_order: 0,
        icon: None,
        icon_auto_detect: None,
        auth: None,
        ssh_algorithms: None,
        allow_short_rsa_host_keys: false,
        ssh_compatibility_mode: false,
        ssh_profile: Default::default(),
        terminal_type: None,
        sftp: Default::default(),
        network: None,
        post_login: None,
        recording: None,
        asset: None,
        created_at_ms: None,
        updated_at_ms: None,
        last_used_at_ms: None,
    };

    assert_eq!(connection.endpoint(), "zsh in /data");
}

#[test]
fn persisted_protocol_id_matches_the_serde_discriminator_for_every_connection_kind() {
    // `type` is the serde discriminator; `protocol_id` is the default-session
    // catalog key. Only local terminals differ, and that difference has to
    // stay explicit: a catalog save compares the decoded protocol against its
    // key, so a silent rename here would reject `local` again.
    let cases = [
        (r#"{"id":"c","name":"","type":"et","host":"h"}"#, "et", "et"),
        (
            r#"{"id":"c","name":"","type":"mosh","host":"h"}"#,
            "mosh",
            "mosh",
        ),
        (
            r#"{"id":"c","name":"","type":"ssh","host":"h"}"#,
            "ssh",
            "ssh",
        ),
        (
            r#"{"id":"c","name":"","type":"local_terminal","shell_path":"zsh"}"#,
            "local_terminal",
            "local",
        ),
        (
            r#"{"id":"c","name":"","type":"telnet","host":"h"}"#,
            "telnet",
            "telnet",
        ),
        (
            r#"{"id":"c","name":"","type":"serial","port_name":"COM1"}"#,
            "serial",
            "serial",
        ),
        (
            r#"{"id":"c","name":"","type":"rdp","host":"h"}"#,
            "rdp",
            "rdp",
        ),
        (
            r#"{"id":"c","name":"","type":"vnc","host":"h"}"#,
            "vnc",
            "vnc",
        ),
        (
            r#"{"id":"c","name":"","type":"spice","endpoint":{"host":"h","port":5900,"tls_port":null}}"#,
            "spice",
            "spice",
        ),
        (
            r#"{"id":"c","name":"","type":"adb","device":{"kind":"usb","serial":"dev"}}"#,
            "adb",
            "adb",
        ),
        (
            r#"{"id":"c","name":"","type":"ftp","host":"h"}"#,
            "ftp",
            "ftp",
        ),
        (
            r#"{"id":"c","name":"","type":"browser","url":"https://example.test/"}"#,
            "browser",
            "browser",
        ),
    ];

    for (raw, type_tag, protocol_id) in cases {
        let connection: SavedConnection = serde_json::from_str(raw).unwrap();
        assert_eq!(connection.protocol_id(), protocol_id, "{raw}");
        let serialized = serde_json::to_value(&connection).unwrap();
        assert_eq!(
            serialized.get("type").and_then(|value| value.as_str()),
            Some(type_tag),
            "{raw}"
        );
    }
}

#[test]
fn icon_auto_detect_defaults_to_filling_in_a_blank_only() {
    let mut connection: SavedConnection = serde_json::from_str(
        r#"{"id":"c1","name":"Box","type":"ssh","host":"h","port":22,"username":"root"}"#,
    )
    .expect("valid connection");

    // Unset flag, no icon: detection may fill one in.
    assert!(connection.icon_auto_detect_enabled());

    // Unset flag but an icon chosen by an older build: leave it alone.
    connection.icon = Some("ubuntu".to_string());
    assert!(!connection.icon_auto_detect_enabled());

    // An explicit flag always wins over the heuristic, either way.
    connection.icon_auto_detect = Some(true);
    assert!(connection.icon_auto_detect_enabled());
    connection.icon = None;
    connection.icon_auto_detect = Some(false);
    assert!(!connection.icon_auto_detect_enabled());
}

#[test]
fn icon_auto_detect_round_trips_and_stays_absent_when_unset() {
    let connection: SavedConnection = serde_json::from_str(
        r#"{"id":"c1","name":"Box","type":"ssh","host":"h","port":22,"username":"root"}"#,
    )
    .expect("valid connection");

    // Files written by builds predating the field must round-trip byte-for-
    // byte, so an unset flag is never serialized.
    let json = serde_json::to_string(&connection).expect("serializes");
    assert!(!json.contains("icon_auto_detect"), "{json}");

    let explicit = SavedConnection {
        icon_auto_detect: Some(false),
        ..connection
    };
    let reloaded: SavedConnection =
        serde_json::from_str(&serde_json::to_string(&explicit).expect("serializes"))
            .expect("reloads");
    assert_eq!(reloaded.icon_auto_detect, Some(false));
}

#[test]
fn restorable_open_tab_lock_is_backward_compatible_and_sparse() {
    let legacy = r#"{
            "title":"Local",
            "session_type":"Local",
            "connection_id":null,
            "custom_name":null,
            "tab_color":null,
            "active_pane_id":null,
            "root":null
        }"#;
    let tab: RestorableOpenTab = serde_json::from_str(legacy).expect("legacy tab loads");
    assert!(!tab.locked);
    let json = serde_json::to_string(&tab).expect("tab serializes");
    assert!(!json.contains("locked"), "{json}");

    let locked = RestorableOpenTab {
        locked: true,
        ..tab
    };
    let json = serde_json::to_string(&locked).expect("locked tab serializes");
    assert!(json.contains(r#""locked":true"#), "{json}");
    let reloaded: RestorableOpenTab = serde_json::from_str(&json).expect("locked tab reloads");
    assert!(reloaded.locked);
}

#[test]
fn legacy_ssh_profile_defaults_without_rewriting_sparse_json() {
    let json = r#"{
            "id":"legacy-ssh",
            "name":"Legacy SSH",
            "type":"ssh",
            "host":"example.com"
        }"#;
    let connection: SavedConnection = serde_json::from_str(json).expect("legacy SSH loads");
    assert_eq!(connection.ssh_profile, SshProfile::Standard);
    assert_eq!(connection.terminal_type, None);
    assert_eq!(
        resolve_ssh_terminal_type(connection.ssh_profile, connection.terminal_type),
        SshTerminalType::Xterm256Color
    );
    let serialized = serde_json::to_string(&connection).expect("serialize");
    assert!(!serialized.contains("ssh_profile"), "{serialized}");
    assert!(!serialized.contains("terminal_type"), "{serialized}");
    assert!(!serialized.contains("agent_endpoint"), "{serialized}");
    assert!(!serialized.contains("agent_forwarding"), "{serialized}");
    assert!(!connection.config.dynamic_tab_title_enabled());
    assert!(!serialized.contains("dynamic_tab_title"), "{serialized}");
}

#[test]
fn dynamic_tab_title_round_trips_for_ssh_and_local_connections() {
    for json in [
        r#"{"id":"ssh-title","name":"SSH","type":"ssh","host":"example.com","dynamic_tab_title":true}"#,
        r#"{"id":"local-title","name":"Local","type":"local_terminal","dynamic_tab_title":true}"#,
    ] {
        let connection: SavedConnection = serde_json::from_str(json).expect("connection loads");
        assert!(connection.config.dynamic_tab_title_enabled());
        let serialized = serde_json::to_string(&connection).expect("connection serializes");
        assert!(
            serialized.contains(r#""dynamic_tab_title":true"#),
            "{serialized}"
        );
        let reloaded: SavedConnection =
            serde_json::from_str(&serialized).expect("connection reloads");
        assert!(reloaded.config.dynamic_tab_title_enabled());
    }
}

#[test]
fn ssh_agent_legacy_fields_migrate_to_canonical_without_secrets() {
    let json = r#"{
            "id":"agent-ssh","name":"Agent SSH","type":"ssh","host":"example.com",
            "auth":{"mode":"agent"},
            "agent_endpoint":{"type":"unix_socket","path":"/run/user/1000/agent.sock"},
            "agent_forwarding":true
        }"#;
    let connection: SavedConnection = serde_json::from_str(json).expect("agent SSH loads");
    assert_eq!(
        connection.auth.as_ref().map(|auth| auth.mode.as_str()),
        Some("agent")
    );
    let mut connection = connection;
    assert!(migrate_legacy_ssh_agent_settings(&mut connection));
    let ConnectionType::Ssh {
        auth_agent_endpoint,
        legacy_agent_forwarding,
        agent_forwarding_config,
        ..
    } = &connection.config
    else {
        panic!("SSH expected");
    };
    assert_eq!(
        auth_agent_endpoint.as_ref().expect("agent endpoint"),
        &SshAgentEndpoint::UnixSocket {
            path: "/run/user/1000/agent.sock".to_string()
        }
    );
    assert_eq!(*legacy_agent_forwarding, None);
    assert_eq!(
        agent_forwarding_config.as_ref().map(|config| (
            config.enabled,
            config.sources.external_agent,
            config.sources.stored_keys,
            &config.policy,
        )),
        Some((true, true, false, &super::SshAgentForwardingPolicy::All))
    );
    let serialized = serde_json::to_string(&connection).expect("agent SSH serializes");
    assert!(serialized.contains("unix_socket"), "{serialized}");
    assert!(
        serialized.contains("agent_forwarding_config"),
        "{serialized}"
    );
    assert!(!serialized.contains("\"agent_endpoint\":"), "{serialized}");
    assert!(
        !serialized.contains("\"agent_forwarding\":"),
        "{serialized}"
    );
}

#[test]
fn legacy_agent_migration_keeps_inactive_endpoints_and_is_idempotent() {
    for mode in ["password", "key", "none"] {
        let mut connection: SavedConnection = serde_json::from_value(serde_json::json!({
            "id":"inactive-agent", "name":"SSH", "type":"ssh", "host":"example.test",
            "auth":{"mode":mode}, "agent_endpoint":{"type":"environment", "variable":"FIXTURE_SSH_AGENT"},
            "agent_forwarding":true
        })).unwrap();
        assert!(migrate_legacy_ssh_agent_settings(&mut connection));
        let expected_endpoint = SshAgentEndpoint::Environment {
            variable: "FIXTURE_SSH_AGENT".into(),
        };
        assert!(
            matches!(&connection.config, ConnectionType::Ssh { auth_agent_endpoint: Some(endpoint), .. } if endpoint == &expected_endpoint)
        );
        assert!(!migrate_legacy_ssh_agent_settings(&mut connection));
        let reloaded: SavedConnection =
            serde_json::from_value(serde_json::to_value(&connection).unwrap()).unwrap();
        assert_eq!(reloaded, connection);
    }
}

#[test]
fn canonical_agent_forwarding_takes_precedence_over_legacy_boolean() {
    let json = r#"{
        "id":"agent-canonical","name":"Agent Canonical","type":"ssh",
        "host":"example.com","auth":{"mode":"password"},
        "agent_forwarding":true,
        "agent_forwarding_config":{
            "enabled":false,
            "sources":{"external_agent":false,"stored_keys":true},
            "policy":{"mode":"allowlist","fingerprints":[]}
        }
    }"#;
    let mut connection: SavedConnection = serde_json::from_str(json).expect("connection parses");
    assert!(migrate_legacy_ssh_agent_settings(&mut connection));
    let ConnectionType::Ssh {
        legacy_agent_forwarding,
        agent_forwarding_config,
        ..
    } = &connection.config
    else {
        panic!("SSH expected");
    };
    assert_eq!(*legacy_agent_forwarding, None);
    assert_eq!(
        agent_forwarding_config
            .as_ref()
            .map(|config| config.enabled),
        Some(false)
    );
    let serialized = serde_json::to_string(&connection).expect("connection serializes");
    assert!(!serialized.contains("\"agent_forwarding\":"));
}

#[test]
fn ssh_agent_endpoint_validation_rejects_empty_environment_variable() {
    let result = validate_ssh_agent_endpoint(&SshAgentEndpoint::Environment {
        variable: "  $  ".to_string(),
    });
    assert!(result.is_err());
}

#[test]
fn ssh_agent_forwarding_shape_rejects_duplicate_endpoints_and_fingerprints() {
    let endpoint = SshAgentEndpoint::UnixSocket {
        path: "/run/user/1000/agent.sock".to_string(),
    };
    let duplicate_endpoints = super::SshAgentForwardingConfig {
        sources: super::SshAgentForwardingSources {
            external_agent: true,
            external_agent_endpoints: vec![endpoint.clone(), endpoint],
            stored_keys: false,
        },
        ..Default::default()
    };
    assert_eq!(
        validate_ssh_agent_forwarding_shape(&duplicate_endpoints),
        Err(super::SshAgentEndpointValidationError::DuplicateEndpoint)
    );

    let duplicate_fingerprints = super::SshAgentForwardingConfig {
        policy: super::SshAgentForwardingPolicy::Allowlist {
            fingerprints: vec!["SHA256:abc".to_string(), "SHA256:abc".to_string()],
        },
        ..Default::default()
    };
    assert_eq!(
        validate_ssh_agent_forwarding_shape(&duplicate_fingerprints),
        Err(super::SshAgentEndpointValidationError::DuplicateFingerprint)
    );
}

#[test]
fn ssh_agent_endpoint_validation_rejects_invalid_unix_socket_path() {
    let result = validate_ssh_agent_endpoint(&SshAgentEndpoint::UnixSocket {
        path: "agent\0.sock".to_string(),
    });
    assert!(result.is_err());
}

#[test]
fn ssh_agent_endpoint_validation_rejects_unix_socket_path_over_legacy_limit() {
    let result = validate_ssh_agent_endpoint(&SshAgentEndpoint::UnixSocket {
        path: "a".repeat(4097),
    });
    assert!(result.is_err());
}

#[test]
fn ssh_agent_endpoint_normalization_falls_back_for_foreign_platform_endpoint() {
    let endpoint = SshAgentEndpoint::WindowsOpenSsh;
    let normalized = normalize_ssh_agent_endpoint(endpoint);
    if cfg!(unix) {
        assert_eq!(normalized, SshAgentEndpoint::Auto);
    } else if cfg!(windows) {
        assert_eq!(normalized, SshAgentEndpoint::WindowsOpenSsh);
    }
}

#[test]
fn network_device_profile_and_explicit_terminal_round_trip() {
    let json = r#"{
            "id":"switch",
            "name":"Core switch",
            "type":"ssh",
            "host":"10.0.0.2",
            "ssh_profile":"network_device"
        }"#;
    let mut connection: SavedConnection = serde_json::from_str(json).expect("profile loads");
    assert_eq!(connection.ssh_profile, SshProfile::NetworkDevice);
    assert_eq!(
        resolve_ssh_terminal_type(connection.ssh_profile, connection.terminal_type),
        SshTerminalType::Vt100
    );
    connection.terminal_type = Some(SshTerminalType::Ansi);
    assert_eq!(
        resolve_ssh_terminal_type(connection.ssh_profile, connection.terminal_type),
        SshTerminalType::Ansi
    );
    let reloaded: SavedConnection =
        serde_json::from_str(&serde_json::to_string(&connection).expect("serialize profile"))
            .expect("reload profile");
    assert_eq!(reloaded, connection);
}

fn quick_command(id: &str, category: Option<&str>, pinned: bool, order: i32) -> QuickCommand {
    QuickCommand {
        id: id.to_string(),
        label: id.to_string(),
        command: id.to_string(),
        shortcut: None,
        category_id: category.map(ToString::to_string),
        description: None,
        color_tag: None,
        icon_tag: None,
        pinned: pinned.then_some(true),
        execution_mode: None,
        segmented_send: None,
        raw_send: None,
        normalize_newlines: None,
        source: None,
        risk_level: None,
        updated_at: None,
        created_at: None,
        use_count: None,
        sort_order: Some(order),
        extra: Default::default(),
    }
}

fn quick_category(id: &str, parent: Option<&str>, order: i32) -> QuickCommandCategory {
    QuickCommandCategory {
        id: id.to_string(),
        name: id.to_string(),
        parent_id: parent.map(ToString::to_string),
        sort_order: order,
    }
}

#[test]
fn quick_command_reorder_adopts_target_partition_and_normalizes_order() {
    let mut config = QuickCommandsConfig {
        commands: vec![
            quick_command("a", Some("one"), false, 0),
            quick_command("b", Some("two"), true, 0),
            quick_command("c", Some("two"), true, 1),
        ],
        categories: vec![],
    };
    assert!(config.reorder_command_relative("a", "c", QuickCommandRelativePosition::Before));
    let a = config
        .commands
        .iter()
        .find(|item| item.id == "a")
        .expect("a");
    assert_eq!(a.category_id.as_deref(), Some("two"));
    assert!(a.pinned.unwrap_or_default());
    assert_eq!(a.sort_order, Some(1));
    assert_eq!(
        config
            .commands
            .iter()
            .find(|item| item.id == "c")
            .and_then(|item| item.sort_order),
        Some(2)
    );
}

#[test]
fn category_sibling_order_follows_sort_order_then_name() {
    let categories = vec![
        quick_category("zeta", None, 0),
        quick_category("alpha", None, 0),
        quick_category("later", None, 5),
        quick_category("nested", Some("alpha"), 0),
    ];
    let roots = quick_command_category_sibling_order(&categories, None)
        .into_iter()
        .map(|item| item.id.as_str())
        .collect::<Vec<_>>();
    // Equal sort_order falls back to name, so "alpha" precedes "zeta".
    assert_eq!(roots, vec!["alpha", "zeta", "later"]);
    let children = quick_command_category_sibling_order(&categories, Some("alpha"))
        .into_iter()
        .map(|item| item.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(children, vec!["nested"]);
}

#[test]
fn category_sibling_order_treats_orphaned_parent_as_root() {
    let categories = vec![
        quick_category("kept", None, 0),
        quick_category("orphan", Some("missing"), 1),
    ];
    let roots = quick_command_category_sibling_order(&categories, None)
        .into_iter()
        .map(|item| item.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(roots, vec!["kept", "orphan"]);
    assert!(quick_command_category_sibling_order(&categories, Some("missing")).is_empty());
}

#[test]
fn category_move_neighbor_is_none_at_each_end_of_a_sibling_run() {
    let categories = vec![
        quick_category("first", None, 0),
        quick_category("middle", None, 1),
        quick_category("last", None, 2),
        quick_category("child", Some("first"), 0),
    ];
    assert_eq!(
        quick_command_category_move_neighbor(&categories, "first", true),
        None
    );
    assert_eq!(
        quick_command_category_move_neighbor(&categories, "last", false),
        None
    );
    assert_eq!(
        quick_command_category_move_neighbor(&categories, "middle", true).as_deref(),
        Some("first")
    );
    assert_eq!(
        quick_command_category_move_neighbor(&categories, "middle", false).as_deref(),
        Some("last")
    );
    // An only child cannot move within its own parent.
    assert_eq!(
        quick_command_category_move_neighbor(&categories, "child", true),
        None
    );
    assert_eq!(
        quick_command_category_move_neighbor(&categories, "child", false),
        None
    );
    assert_eq!(
        quick_command_category_move_neighbor(&categories, "absent", true),
        None
    );
}

#[test]
fn category_move_up_and_down_swap_adjacent_siblings() {
    let mut config = QuickCommandsConfig {
        commands: vec![],
        categories: vec![
            quick_category("first", None, 0),
            quick_category("middle", None, 1),
            quick_category("last", None, 2),
        ],
    };

    let order = |config: &QuickCommandsConfig| {
        quick_command_category_sibling_order(&config.categories, None)
            .into_iter()
            .map(|item| item.id.clone())
            .collect::<Vec<_>>()
    };

    let target = quick_command_category_move_neighbor(&config.categories, "last", true)
        .expect("last has a neighbor above");
    assert!(config.move_category("last", &target, QuickCommandCategoryPosition::Before));
    assert_eq!(order(&config), vec!["first", "last", "middle"]);

    let target = quick_command_category_move_neighbor(&config.categories, "first", false)
        .expect("first has a neighbor below");
    assert!(config.move_category("first", &target, QuickCommandCategoryPosition::After));
    assert_eq!(order(&config), vec!["last", "first", "middle"]);

    // Round trip restores the original order.
    let target = quick_command_category_move_neighbor(&config.categories, "last", false)
        .expect("last is no longer at the bottom");
    assert!(config.move_category("last", &target, QuickCommandCategoryPosition::After));
    assert_eq!(order(&config), vec!["first", "last", "middle"]);
}

#[test]
fn category_move_rejects_descendant_cycles_and_normalizes_siblings() {
    let mut config = QuickCommandsConfig {
        commands: vec![],
        categories: vec![
            quick_category("root", None, 0),
            quick_category("child", Some("root"), 0),
            quick_category("peer", None, 1),
        ],
    };
    assert!(!config.move_category("root", "child", QuickCommandCategoryPosition::Inside));
    assert!(config.move_category("child", "peer", QuickCommandCategoryPosition::Before));
    let child = config
        .categories
        .iter()
        .find(|item| item.id == "child")
        .expect("child");
    assert_eq!(child.parent_id, None);
    assert_eq!(child.sort_order, 1);
    assert_eq!(
        config
            .categories
            .iter()
            .find(|item| item.id == "peer")
            .map(|item| item.sort_order),
        Some(2)
    );
}

#[test]
fn category_root_move_works_without_a_peer_and_preserves_the_subtree() {
    let mut config = QuickCommandsConfig {
        commands: vec![],
        categories: vec![
            quick_category("root", None, 9),
            quick_category("child", Some("root"), 3),
            quick_category("grandchild", Some("child"), 0),
        ],
    };
    assert!(config.move_category_to_parent("child", None, usize::MAX));
    assert_eq!(config.categories[1].parent_id, None);
    assert_eq!(config.categories[0].sort_order, 0);
    assert_eq!(config.categories[1].sort_order, 1);
    assert_eq!(config.categories[2].parent_id.as_deref(), Some("child"));
    assert!(!config.move_category_to_parent("child", None, usize::MAX));
    let stored = serde_json::to_string(&config).unwrap();
    assert_eq!(
        serde_json::from_str::<QuickCommandsConfig>(&stored).unwrap(),
        config
    );
}

#[test]
fn category_outdent_moves_one_level_after_the_parent_and_normalizes_both_groups() {
    let mut config = QuickCommandsConfig {
        commands: vec![],
        categories: vec![
            quick_category("a", None, 0),
            quick_category("b", Some("a"), 0),
            quick_category("c", Some("b"), 4),
            quick_category("d", Some("b"), 8),
            quick_category("leaf", Some("c"), 0),
        ],
    };
    assert!(config.outdent_category("c"));
    assert_eq!(config.categories[2].parent_id.as_deref(), Some("a"));
    assert_eq!(config.categories[2].sort_order, 1);
    assert_eq!(config.categories[3].sort_order, 0);
    assert!(config.outdent_category("c"));
    assert_eq!(config.categories[2].parent_id, None);
    assert_eq!(config.categories[2].sort_order, 1);
    assert_eq!(config.categories[4].parent_id.as_deref(), Some("c"));
    assert!(!config.outdent_category("c"));
}

#[test]
fn category_reparent_rejects_invalid_moves_without_changing_any_data() {
    let original = QuickCommandsConfig {
        commands: vec![],
        categories: vec![
            quick_category("root", None, 0),
            quick_category("child", Some("root"), 0),
        ],
    };
    for (source, parent) in [
        ("root", Some("root")),
        ("root", Some("child")),
        ("child", Some("missing")),
        ("missing", None),
    ] {
        let mut config = original.clone();
        assert!(!config.move_category_to_parent(source, parent, 0));
        assert_eq!(config, original);
    }
    for position in [
        QuickCommandCategoryPosition::Before,
        QuickCommandCategoryPosition::After,
        QuickCommandCategoryPosition::Inside,
    ] {
        let mut config = original.clone();
        assert!(!config.move_category("root", "child", position));
        assert_eq!(config, original);
    }
}

#[test]
fn category_insertion_uses_sidebar_order_and_indexes_exclude_the_source() {
    let mut config = QuickCommandsConfig {
        commands: vec![],
        categories: vec![
            quick_category("z", None, 0),
            quick_category("a", None, 0),
            quick_category("child", Some("z"), 0),
        ],
    };
    assert!(config.move_category("child", "z", QuickCommandCategoryPosition::Before));
    let order = |config: &QuickCommandsConfig| {
        quick_command_category_sibling_order(&config.categories, None)
            .into_iter()
            .map(|item| item.id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(order(&config), vec!["a", "child", "z"]);
    assert!(config.move_category_to_parent("a", None, 1));
    assert_eq!(order(&config), vec!["child", "a", "z"]);
    assert!(config.move_category_to_parent("z", None, 0));
    assert_eq!(order(&config), vec!["z", "child", "a"]);
}

#[test]
fn saved_connection_defaults_missing_asset_to_none() {
    let connection: SavedConnection = serde_json::from_value(serde_json::json!({
        "id": "conn-1",
        "name": "Test",
        "type": "ssh",
        "host": "example.com",
        "port": 22,
        "username": "root"
    }))
    .expect("connection");

    assert!(connection.asset.is_none());
}

#[test]
fn saved_connection_without_asset_does_not_serialize_the_field() {
    // Connections written by builds predating the field must round-trip without
    // ever gaining an `asset` key.
    let connection: SavedConnection = serde_json::from_value(serde_json::json!({
        "id": "conn-1",
        "name": "Test",
        "type": "ssh",
        "host": "example.com",
        "port": 22,
        "username": "root"
    }))
    .expect("connection");

    let json = serde_json::to_string(&connection).expect("serializes");
    assert!(!json.contains("\"asset\""), "{json}");
}

#[test]
fn saved_connection_roundtrips_complete_asset_metadata() {
    let raw = serde_json::json!({
        "id": "conn-1",
        "name": "Asset Host",
        "type": "ssh",
        "host": "10.0.0.2",
        "port": 22,
        "username": "root",
        "asset": {
            "device_type": "physical",
            "os_name": "Ubuntu",
            "os_version": "24.04",
            "architecture": "x86_64",
            "kernel_version": "6.8.0",
            "hostname": "gpu-node-01",
            "cpu_model": "AMD EPYC 9654",
            "cpu_sockets": 2,
            "cpu_cores": 192,
            "cpu_threads": 384,
            "memory_bytes": 1099511627776u64,
            "accelerators": [
                {
                    "type": "gpu",
                    "vendor": "NVIDIA",
                    "model": "H100",
                    "count": 8,
                    "memory_bytes": 85899345920u64
                }
            ],
            "disks": [
                {
                    "kind": "nvme",
                    "model": "PM9A3",
                    "capacity_bytes": 7680000000000u64,
                    "count": 4,
                    "purpose": "data"
                }
            ],
            "tags": ["training", "production"],
            "notes": "Static asset metadata",
            "updated_at": "2026-08-03T12:00:00.000Z"
        }
    });

    let connection: SavedConnection = serde_json::from_value(raw).expect("connection");
    let encoded = serde_json::to_value(&connection).expect("asset json");
    let asset = connection.asset.expect("asset");

    assert_eq!(asset.device_type, Some(AssetDeviceType::Physical));
    assert_eq!(asset.os_name.as_deref(), Some("Ubuntu"));
    assert_eq!(asset.cpu_sockets, Some(2));
    assert_eq!(asset.cpu_threads, Some(384));
    assert_eq!(asset.memory_bytes, Some(1_099_511_627_776));
    assert_eq!(
        asset.updated_at.as_deref(),
        Some("2026-08-03T12:00:00.000Z")
    );
    let accelerator = asset
        .accelerators
        .as_ref()
        .and_then(|items| items.first())
        .expect("accelerator");
    assert_eq!(accelerator.r#type, AssetAcceleratorType::Gpu);
    assert_eq!(accelerator.count, Some(8));
    let disk = asset
        .disks
        .as_ref()
        .and_then(|items| items.first())
        .expect("disk");
    assert_eq!(disk.kind, Some(AssetDiskKind::Nvme));
    assert_eq!(disk.purpose, Some(AssetDiskPurpose::Data));
    // Enum snake_case renamings must match the Tauri wire contract.
    assert_eq!(encoded["asset"]["device_type"], "physical");
    assert_eq!(encoded["asset"]["accelerators"][0]["type"], "gpu");
    assert_eq!(encoded["asset"]["disks"][0]["kind"], "nvme");
    assert_eq!(encoded["asset"]["disks"][0]["purpose"], "data");
}

#[test]
fn asset_accelerators_distinguish_missing_null_and_empty() {
    let load = |accelerators: serde_json::Value| -> Option<Vec<AssetAccelerator>> {
        let connection: SavedConnection = serde_json::from_value(serde_json::json!({
            "id": "conn",
            "name": "Box",
            "type": "ssh",
            "host": "example.com",
            "port": 22,
            "username": "root",
            "asset": { "accelerators": accelerators }
        }))
        .expect("connection");
        connection.asset.expect("asset").accelerators
    };

    let missing: SavedConnection = serde_json::from_value(serde_json::json!({
        "id": "conn",
        "name": "Box",
        "type": "ssh",
        "host": "example.com",
        "port": 22,
        "username": "root",
        "asset": {}
    }))
    .expect("connection");

    assert!(missing.asset.expect("asset").accelerators.is_none());
    assert!(load(serde_json::Value::Null).is_none());
    assert_eq!(load(serde_json::json!([])), Some(Vec::new()));
}

#[test]
fn asset_metadata_skips_absent_optional_fields_on_serialize() {
    let asset = AssetMetadata {
        hostname: Some("node".to_string()),
        ..AssetMetadata::default()
    };
    let encoded = serde_json::to_value(&asset).expect("asset json");
    let object = encoded.as_object().expect("object");
    // Only the populated field is present; everything else is skipped.
    assert_eq!(object.len(), 1);
    assert_eq!(object.get("hostname"), Some(&serde_json::json!("node")));
}

#[test]
fn merge_monitoring_patch_only_overwrites_present_fields() {
    let mut asset = AssetMetadata {
        device_type: Some(AssetDeviceType::Physical),
        hostname: Some("old-host".to_string()),
        cpu_model: Some("old-cpu".to_string()),
        tags: Some(vec!["operator".to_string()]),
        notes: Some("keep me".to_string()),
        ..AssetMetadata::default()
    };

    asset.merge_monitoring_patch(AssetMetadata {
        hostname: Some("new-host".to_string()),
        memory_bytes: Some(4096),
        ..AssetMetadata::default()
    });

    // Monitoring updated the hostname and added memory, but never reports device
    // type, tags, or notes, so operator-entered facts survive the merge.
    assert_eq!(asset.hostname.as_deref(), Some("new-host"));
    assert_eq!(asset.memory_bytes, Some(4096));
    assert_eq!(asset.cpu_model.as_deref(), Some("old-cpu"));
    assert_eq!(asset.device_type, Some(AssetDeviceType::Physical));
    assert_eq!(asset.tags, Some(vec!["operator".to_string()]));
    assert_eq!(asset.notes.as_deref(), Some("keep me"));
}

#[test]
fn merge_monitoring_patch_replaces_accelerators_per_type() {
    let gpu = |model: &str| AssetAccelerator {
        r#type: AssetAcceleratorType::Gpu,
        vendor: Some("NVIDIA".to_string()),
        model: Some(model.to_string()),
        count: Some(1),
        memory_bytes: None,
    };
    let npu = |model: &str| AssetAccelerator {
        r#type: AssetAcceleratorType::Npu,
        vendor: Some("Huawei".to_string()),
        model: Some(model.to_string()),
        count: Some(1),
        memory_bytes: None,
    };

    let mut asset = AssetMetadata {
        accelerators: Some(vec![gpu("A100"), npu("910B")]),
        ..AssetMetadata::default()
    };

    // A GPU-only patch replaces GPU entries but leaves the NPU untouched.
    asset.merge_monitoring_patch(AssetMetadata {
        accelerators: Some(vec![gpu("H100")]),
        ..AssetMetadata::default()
    });

    let accelerators = asset.accelerators.expect("accelerators");
    assert_eq!(accelerators.len(), 2);
    assert!(
        accelerators
            .iter()
            .any(|a| a.r#type == AssetAcceleratorType::Npu && a.model.as_deref() == Some("910B"))
    );
    let gpus: Vec<_> = accelerators
        .iter()
        .filter(|a| a.r#type == AssetAcceleratorType::Gpu)
        .collect();
    assert_eq!(gpus.len(), 1);
    assert_eq!(gpus[0].model.as_deref(), Some("H100"));
}

#[test]
fn merge_monitoring_patch_with_empty_accelerators_keeps_current() {
    let mut asset = AssetMetadata {
        accelerators: Some(vec![AssetAccelerator {
            r#type: AssetAcceleratorType::Gpu,
            vendor: None,
            model: Some("A100".to_string()),
            count: Some(1),
            memory_bytes: None,
        }]),
        ..AssetMetadata::default()
    };

    // An empty (but present) accelerator list must not wipe existing entries.
    asset.merge_monitoring_patch(AssetMetadata {
        accelerators: Some(Vec::new()),
        ..AssetMetadata::default()
    });

    assert_eq!(asset.accelerators.expect("accelerators").len(), 1);
}

#[test]
fn asset_survives_full_sessions_config_roundtrip() {
    let raw = serde_json::json!({
        "groups": [],
        "connections": [{
            "id": "conn-asset",
            "name": "Asset",
            "type": "ssh",
            "host": "h",
            "port": 22,
            "username": "root",
            "asset": { "hostname": "node-1", "cpu_cores": 8 }
        }]
    });
    let config: SessionsConfig = serde_json::from_value(raw).expect("sessions");
    let encoded = serde_json::to_value(&config).expect("sessions json");
    assert_eq!(encoded["connections"][0]["asset"]["hostname"], "node-1");
    assert_eq!(encoded["connections"][0]["asset"]["cpu_cores"], 8);
    let reloaded: SessionsConfig = serde_json::from_value(encoded).expect("reload");
    assert_eq!(
        reloaded.connections[0].asset.as_ref().unwrap().cpu_cores,
        Some(8)
    );
}

#[test]
fn sftp_pipeline_depth_preserves_legacy_range_and_unknown_settings() {
    for (input, expected) in [
        ("null", None),
        ("0", Some(4)),
        ("-10", Some(4)),
        ("999", Some(64)),
        ("32", Some(32)),
        ("\"fast\"", None),
    ] {
        let settings: SftpSettings = serde_json::from_str(&format!(
            r#"{{"pipeline_depth":{input},"future_option":{{"enabled":true}}}}"#
        ))
        .unwrap();
        assert_eq!(settings.pipeline_depth, expected);
        let output = serde_json::to_value(&settings).unwrap();
        assert_eq!(output["future_option"]["enabled"], true);
        if expected.is_none() {
            assert!(output.get("pipeline_depth").is_none());
        }
    }
}

#[test]
fn serial_flow_control_preserves_legacy_and_round_trips_supported_values() {
    use crate::models::connection::{ConnectionType, SerialFlowControl};
    let legacy = serde_json::json!({"type":"serial", "port_name":"COM3"});
    let connection: ConnectionType = serde_json::from_value(legacy.clone()).unwrap();
    assert!(matches!(
        connection,
        ConnectionType::Serial {
            flow_control: SerialFlowControl::None,
            ..
        }
    ));
    assert!(
        serde_json::to_value(connection)
            .unwrap()
            .get("flow_control")
            .is_none()
    );
    for value in ["none", "software", "hardware"] {
        let mut input = legacy.clone();
        input["flow_control"] = value.into();
        let decoded: ConnectionType = serde_json::from_value(input).unwrap();
        let encoded = serde_json::to_value(&decoded).unwrap();
        assert_eq!(
            serde_json::from_value::<ConnectionType>(encoded).unwrap(),
            decoded
        );
    }
    let mut invalid = legacy;
    invalid["flow_control"] = "rtscts".into();
    assert!(serde_json::from_value::<ConnectionType>(invalid).is_err());
}

#[test]
fn serial_raw_color_switch_defaults_off_and_round_trips_when_enabled() {
    use crate::models::connection::ConnectionType;

    let legacy = serde_json::json!({"type":"serial", "port_name":"COM3"});
    let decoded: ConnectionType = serde_json::from_value(legacy).unwrap();
    assert!(matches!(
        decoded,
        ConnectionType::Serial {
            disable_raw_colors: false,
            ..
        }
    ));

    assert!(
        serde_json::to_value(&decoded)
            .unwrap()
            .get("disable_raw_colors")
            .is_none()
    );

    let enabled = ConnectionType::Serial {
        port_name: "COM3".to_string(),
        baud_rate: 115_200,
        data_bits: 8,
        parity: "none".to_string(),
        flow_control: Default::default(),
        stop_bits: "1".to_string(),
        connect_prompt: Default::default(),
        ai_execution_profile: Default::default(),
        backspace_mode: "ctrl_h".to_string(),
        encoding: String::new(),
        disable_raw_colors: true,
    };
    let encoded = serde_json::to_value(&enabled).unwrap();
    assert_eq!(encoded["disable_raw_colors"], true);
    assert_eq!(
        serde_json::from_value::<ConnectionType>(encoded).unwrap(),
        enabled
    );
}

#[test]
fn serial_connect_prompt_defaults_off_and_round_trips_independent_switches() {
    use crate::models::connection::{ConnectionType, SerialConnectPrompt};

    let legacy = serde_json::json!({"type":"serial", "port_name":"COM3"});
    let connection: ConnectionType = serde_json::from_value(legacy).unwrap();
    let ConnectionType::Serial { connect_prompt, .. } = &connection else {
        panic!("serial connection");
    };
    assert!(!connect_prompt.asks_anything());
    assert!(
        serde_json::to_value(&connection)
            .unwrap()
            .get("connect_prompt")
            .is_none(),
        "a disabling prompt must not be serialized"
    );

    for prompt in [
        SerialConnectPrompt {
            port: true,
            baud_rate: false,
        },
        SerialConnectPrompt {
            port: false,
            baud_rate: true,
        },
        SerialConnectPrompt {
            port: true,
            baud_rate: true,
        },
    ] {
        let deployed = ConnectionType::Serial {
            connect_prompt: prompt,
            disable_raw_colors: false,
            port_name: String::new(),
            baud_rate: 9_600,
            data_bits: 8,
            parity: "none".to_string(),
            flow_control: Default::default(),
            stop_bits: "1".to_string(),
            ai_execution_profile: Default::default(),
            backspace_mode: "ctrl_h".to_string(),
            encoding: String::new(),
        };
        let encoded = serde_json::to_value(&deployed).unwrap();
        assert_eq!(
            serde_json::from_value::<ConnectionType>(encoded).unwrap(),
            deployed
        );
    }
}

#[test]
fn serial_prompt_only_states_its_enabled_switches() {
    use crate::models::connection::SerialConnectPrompt;

    let value = serde_json::to_value(SerialConnectPrompt {
        port: false,
        baud_rate: true,
    })
    .unwrap();
    assert_eq!(value, serde_json::json!({"baud_rate": true}));
}

#[test]
fn encoding_aliases_and_unknown_labels_survive_saved_connection_round_trips() {
    for label in ["GB2312", "CP936", "sjis", "euckr", "future-encoding"] {
        let value = serde_json::json!({"id":"compat", "name":"compat", "type":"ssh", "host":"localhost", "port":22, "username":"user", "encoding":label, "sftp":{"filename_encoding":label,"future_option":true}});
        let connection: SavedConnection = serde_json::from_value(value).unwrap();
        let saved = serde_json::to_value(&connection).unwrap();
        assert_eq!(saved["encoding"], label);
        assert_eq!(saved["sftp"]["filename_encoding"], label);
        assert_eq!(saved["sftp"]["future_option"], true);
        let reloaded: SavedConnection = serde_json::from_value(saved).unwrap();
        assert_eq!(reloaded, connection);
    }
}

#[test]
fn rdp_backend_legacy_aliases_and_unknown_values_survive_editing() {
    for (value, expected) in [
        (None, "builtin"),
        (Some("auto"), "builtin"),
        (Some("internal"), "builtin"),
        (Some("builtin"), "builtin"),
        (Some("windows"), "windows"),
        (Some("active-x"), "windows"),
        (Some("mstsc"), "mstsc"),
        (Some("future-engine"), "future-engine"),
    ] {
        let mut document = serde_json::json!({
            "id":"rdp", "name":"RDP", "type":"rdp", "host":"example.invalid",
            "username":"user", "port":3389
        });
        if let Some(value) = value {
            document["backend"] = value.into();
        }
        let mut saved: SavedConnection = serde_json::from_value(document).unwrap();
        saved.name = "Edited name".into();
        let serialized = serde_json::to_value(&saved).unwrap();
        assert_eq!(serialized["backend"], expected);
        assert_eq!(
            serde_json::from_value::<SavedConnection>(serialized).unwrap(),
            saved
        );
    }
}

#[test]
fn ssh_compatibility_mode_defaults_and_round_trips_without_resurrecting_cleared_values() {
    let legacy = serde_json::json!({
        "name":"Legacy SSH", "type":"ssh", "host":"example.test", "username":"user"
    });
    let mut connection: SavedConnection = serde_json::from_value(legacy).unwrap();
    assert!(!connection.ssh_compatibility_mode);
    assert!(
        serde_json::to_value(&connection)
            .unwrap()
            .get("ssh_compatibility_mode")
            .is_none()
    );
    for profile in [SshProfile::Standard, SshProfile::NetworkDevice] {
        connection.ssh_profile = profile;
        for enabled in [true, false, true, false] {
            connection.ssh_compatibility_mode = enabled;
            let mut encoded = serde_json::to_value(&connection).unwrap();
            encoded["future_option"] = serde_json::json!({"retained":true});
            let mut loaded: SavedConnection = serde_json::from_value(encoded).unwrap();
            assert_eq!(loaded.ssh_compatibility_mode, enabled);
            assert_eq!(loaded.ssh_profile, profile);
            loaded.ssh_compatibility_mode = false;
            let cleared = serde_json::to_value(&loaded).unwrap();
            assert!(cleared.get("ssh_compatibility_mode").is_none());
            assert_eq!(cleared["future_option"]["retained"], true);
        }
    }
    let explicit_false: SavedConnection = serde_json::from_value(serde_json::json!({
        "name":"SSH", "type":"ssh", "host":"example.test", "ssh_compatibility_mode":false
    }))
    .unwrap();
    assert!(
        serde_json::to_value(explicit_false)
            .unwrap()
            .get("ssh_compatibility_mode")
            .is_none()
    );
}

#[test]
fn short_rsa_opt_in_defaults_off_and_clears_without_resurrecting_extensions() {
    let mut connection: SavedConnection = serde_json::from_value(serde_json::json!({
        "name":"old device", "type":"ssh", "host":"example.invalid", "ssh_profile":"network_device", "future_field":{"v":7}
    })).unwrap();
    assert!(!connection.allow_short_rsa_host_keys);
    assert!(
        serde_json::to_value(&connection)
            .unwrap()
            .get("allow_short_rsa_host_keys")
            .is_none()
    );
    connection.allow_short_rsa_host_keys = true;
    let value = serde_json::to_value(&connection).unwrap();
    assert_eq!(value["allow_short_rsa_host_keys"], true);
    connection = serde_json::from_value(value).unwrap();
    assert!(connection.allow_short_rsa_host_keys);
    connection.allow_short_rsa_host_keys = false;
    let value = serde_json::to_value(&connection).unwrap();
    assert!(value.get("allow_short_rsa_host_keys").is_none());
    assert_eq!(value["future_field"]["v"], 7);
    assert!(
        !serde_json::from_value::<SavedConnection>(value)
            .unwrap()
            .allow_short_rsa_host_keys
    );
}

#[test]
fn ftp_ascii_and_tls_settings_default_and_round_trip() {
    let legacy = serde_json::json!({
        "name":"Legacy FTP", "type":"ftp", "host":"ftp.example.test", "port":21
    });
    let connection: SavedConnection = serde_json::from_value(legacy).unwrap();
    let ConnectionType::Ftp {
        ftp_ascii_mode,
        ftp_security_mode,
        ftp_tls_version,
        ..
    } = &connection.config
    else {
        panic!("expected FTP connection");
    };
    assert!(!ftp_ascii_mode);
    assert_eq!(ftp_security_mode, "none");
    assert_eq!(ftp_tls_version, "auto");
    let encoded = serde_json::to_value(&connection).unwrap();
    for key in ["ftp_ascii_mode", "ftp_security_mode", "ftp_tls_version"] {
        assert!(
            encoded.get(key).is_none(),
            "default value must not be serialized: {key}"
        );
    }

    for (ascii, security, tls) in [
        (true, "none", "auto"),
        (false, "explicit", "tls12"),
        (true, "explicit", "tls13"),
        (false, "explicit", "ssl3"),
        (false, "implicit", "tls12"),
        (true, "implicit", "auto"),
    ] {
        let mut document = serde_json::to_value(&connection).unwrap();
        document["ftp_ascii_mode"] = ascii.into();
        document["ftp_security_mode"] = security.into();
        document["ftp_tls_version"] = tls.into();
        let decoded: SavedConnection = serde_json::from_value(document).unwrap();
        let ConnectionType::Ftp {
            ftp_ascii_mode,
            ftp_security_mode,
            ftp_tls_version,
            ..
        } = &decoded.config
        else {
            panic!("expected FTP connection");
        };
        assert_eq!(*ftp_ascii_mode, ascii);
        assert_eq!(ftp_security_mode, security);
        assert_eq!(ftp_tls_version, tls);
        assert_eq!(
            serde_json::from_value::<SavedConnection>(serde_json::to_value(&decoded).unwrap())
                .unwrap(),
            decoded
        );
    }
}

#[test]
fn gm_preferences_round_trip_as_existing_custom_connection_format() {
    let json = r#"{
        "id":"gm-fixture","name":"GM","type":"ssh","host":"gm.example",
        "port":22,"username":"fixture","ssh_algorithms":{
            "mode":"custom","kex":["sm2-sm3"],"ciphers":["sm4-ctr"],
            "macs":["hmac-sm3"],"host_keys":["sm2"]
        }
    }"#;
    let connection: SavedConnection = serde_json::from_str(json).unwrap();
    assert_eq!(
        connection.ssh_algorithms.as_ref().unwrap().mode,
        SshAlgorithmMode::Custom
    );
    let encoded = serde_json::to_string(&connection).unwrap();
    let restored: SavedConnection = serde_json::from_str(&encoded).unwrap();
    assert_eq!(restored, connection);
    assert_eq!(restored.ssh_algorithms.unwrap().host_keys, ["sm2"]);
}

#[test]
fn quick_command_shortcut_round_trips_and_legacy_data_defaults() {
    let config: QuickCommandsConfig = serde_json::from_value(serde_json::json!({
        "commands": [{"id": "id", "label": "Label", "command": "echo ok", "shortcut": "Ctrl+Alt+1"}],
        "categories": []
    })).expect("shortcut config parses");
    assert_eq!(config.commands[0].shortcut.as_deref(), Some("Ctrl+Alt+1"));
    let encoded = serde_json::to_value(&config).expect("shortcut config serializes");
    assert_eq!(encoded["commands"][0]["shortcut"], "Ctrl+Alt+1");
    let legacy: QuickCommandsConfig = serde_json::from_value(serde_json::json!({
        "commands": [{"id": "legacy", "label": "Legacy", "command": "echo legacy"}],
        "categories": []
    }))
    .expect("legacy config parses");
    assert_eq!(legacy.commands[0].shortcut, None);
}
