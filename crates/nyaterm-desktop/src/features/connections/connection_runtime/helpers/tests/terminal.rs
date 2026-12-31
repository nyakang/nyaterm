use super::super::ConnectionEditorValidationError;
use super::super::build_saved_connection_from_editor;
use super::super::connection_editor_from_saved;
use nyaterm_core::AiExecutionProfile;
use nyaterm_core::ConnectionAuth;
use nyaterm_core::ConnectionType;
use nyaterm_core::SavedConnection;

#[test]
fn connection_editor_round_trip_preserves_telnet_behavior() {
    let connection = SavedConnection {
        extensions: Default::default(),
        tags: Vec::new(),
        id: "connection-telnet".to_string(),
        name: "Telnet".to_string(),
        config: ConnectionType::Telnet {
            host: "device.local".to_string(),
            port: 2323,
            username: String::new(),
            ai_execution_profile: AiExecutionProfile::Auto,
            backspace_mode: "ctrl_h".to_string(),
            raw_tcp_cli: true,
            enter_mode: "lf".to_string(),
            local_echo: true,
            local_line_edit: true,
            force_character_at_a_time: true,
            send_naws: false,
            send_sga: false,
            keep_alive_interval_secs: 45,
            auto_login: Default::default(),
            encoding: String::new(),
        },
        group_id: None,
        description: None,
        tree_order: None,
        sort_order: 0,
        icon: None,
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
    assert_eq!(editor.telnet_keep_alive_interval_secs, "45");
    for invalid in ["", "-1", "1.5", "4294967296", "invalid"] {
        let mut invalid_editor = editor.clone();
        invalid_editor.telnet_keep_alive_interval_secs = invalid.into();
        assert_eq!(
            build_saved_connection_from_editor(&invalid_editor).unwrap_err(),
            ConnectionEditorValidationError::TelnetKeepAliveIntervalInvalid
        );
    }
    for valid in [0, 1, 60, u32::MAX] {
        let mut valid_editor = editor.clone();
        valid_editor.telnet_keep_alive_interval_secs = valid.to_string();
        let saved = build_saved_connection_from_editor(&valid_editor).unwrap();
        assert!(
            matches!(saved.config, ConnectionType::Telnet { keep_alive_interval_secs, .. } if keep_alive_interval_secs == valid)
        );
    }
    let saved = build_saved_connection_from_editor(&editor).expect("valid connection");
    let ConnectionType::Telnet {
        enter_mode,
        local_line_edit,
        force_character_at_a_time,
        send_naws,
        send_sga,
        keep_alive_interval_secs,
        ..
    } = saved.config
    else {
        panic!("expected telnet connection");
    };
    assert_eq!(enter_mode, "lf");
    assert!(local_line_edit);
    assert!(force_character_at_a_time);
    assert!(!send_naws);
    assert!(!send_sga);
    assert_eq!(keep_alive_interval_secs, 45);
}

#[test]
fn connection_editor_saves_telnet_username_password_and_encoding() {
    let connection = SavedConnection {
        extensions: Default::default(),
        tags: Vec::new(),
        id: "connection-telnet".to_string(),
        name: "Telnet".to_string(),
        config: ConnectionType::Telnet {
            host: "device.local".to_string(),
            port: 23,
            username: "operator".to_string(),
            ai_execution_profile: AiExecutionProfile::Auto,
            backspace_mode: "del".to_string(),
            raw_tcp_cli: false,
            enter_mode: "cr".to_string(),
            local_echo: true,
            local_line_edit: true,
            force_character_at_a_time: false,
            send_naws: true,
            send_sga: true,
            keep_alive_interval_secs:
                nyaterm_core::models::connection::DEFAULT_TELNET_KEEP_ALIVE_INTERVAL_SECS,
            auto_login: Default::default(),
            encoding: "GB18030".to_string(),
        },
        group_id: None,
        description: None,
        tree_order: None,
        sort_order: 0,
        icon: None,
        icon_auto_detect: None,
        auth: Some(ConnectionAuth {
            mode: "password".to_string(),
            password: Some("secret".to_string().into()),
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
    let saved = build_saved_connection_from_editor(&editor).expect("valid connection");

    match saved.config {
        ConnectionType::Telnet {
            username,
            encoding,
            local_echo,
            local_line_edit,
            ..
        } => {
            assert_eq!(username, "operator");
            assert_eq!(encoding, "GB18030");
            assert!(local_echo);
            assert!(local_line_edit);
        }
        other => panic!("expected Telnet connection, got {other:?}"),
    }
    assert_eq!(
        saved
            .auth
            .as_ref()
            .and_then(|auth| auth.password.as_deref()),
        Some("secret")
    );
}
#[test]
fn serial_editor_preserves_the_raw_color_switch() {
    let original: SavedConnection = serde_json::from_value(serde_json::json!({
        "id":"serial", "name":"Board", "type":"serial", "port_name":"COM7"
    }))
    .unwrap();
    let mut editor = connection_editor_from_saved(original, false);
    assert!(!editor.disable_raw_colors);
    editor.disable_raw_colors = true;
    let saved = build_saved_connection_from_editor(&editor).unwrap();
    assert!(connection_editor_from_saved(saved, false).disable_raw_colors);
}

/// A serial connection may defer its device to connect time, and only then
/// may the saved port be empty.
#[test]
fn serial_editor_accepts_an_empty_port_only_while_the_device_is_asked_at_connect() {
    let original: SavedConnection = serde_json::from_value(serde_json::json!({
        "id":"serial", "name":"Board", "type":"serial",
        "port_name":"COM7", "baud_rate":115200
    }))
    .unwrap();
    let mut editor = connection_editor_from_saved(original, false);
    editor.serial_port.clear();
    assert!(matches!(
        build_saved_connection_from_editor(&editor),
        Err(ConnectionEditorValidationError::SerialPortRequired)
    ));

    editor.serial_prompt_port = true;
    let saved = build_saved_connection_from_editor(&editor).unwrap();
    let nyaterm_core::ConnectionType::Serial {
        port_name,
        baud_rate,
        connect_prompt,
        ..
    } = &saved.config
    else {
        panic!("serial connection expected");
    };
    assert_eq!(port_name, "");
    assert_eq!(*baud_rate, 115200);
    assert_eq!(
        *connect_prompt,
        nyaterm_core::models::connection::SerialConnectPrompt {
            port: true,
            baud_rate: false,
        }
    );

    // The intent has to survive being reopened, otherwise the connection
    // silently loses its prompt on the next save.
    let reopened = connection_editor_from_saved(saved, false);
    assert!(reopened.serial_prompt_port);
    assert!(!reopened.serial_prompt_baud_rate);
    assert!(reopened.serial_port.is_empty());

    // Asking only for the baud rate keeps the device mandatory.
    let mut baud_only = connection_editor_from_saved(
        serde_json::from_value(serde_json::json!({
            "id":"serial", "name":"Board", "type":"serial",
            "port_name":"", "baud_rate":9600, "connect_prompt":{"baud_rate":true}
        }))
        .unwrap(),
        false,
    );
    assert!(baud_only.serial_prompt_baud_rate);
    assert!(matches!(
        build_saved_connection_from_editor(&baud_only),
        Err(ConnectionEditorValidationError::SerialPortRequired)
    ));
    baud_only.serial_port = "COM3".into();
    let saved = build_saved_connection_from_editor(&baud_only).unwrap();
    let nyaterm_core::ConnectionType::Serial { connect_prompt, .. } = &saved.config else {
        panic!("serial connection expected");
    };
    assert_eq!(
        *connect_prompt,
        nyaterm_core::models::connection::SerialConnectPrompt {
            port: false,
            baud_rate: true,
        }
    );

    // Turning the prompts back off restores the device requirement, so the
    // editor cannot save a connection that nothing can open.
    baud_only.serial_port.clear();
    baud_only.serial_prompt_baud_rate = false;
    assert!(matches!(
        build_saved_connection_from_editor(&baud_only),
        Err(ConnectionEditorValidationError::SerialPortRequired)
    ));
}

/// An unnamed serial connection is titled the way a quick serial link is —
/// device and rate. A connection that picks the device later still gets a
/// title the list can show instead of a blank row.

#[test]
fn an_unnamed_serial_connection_is_titled_after_its_device() {
    for (port_name, expected) in [
        ("COM7", "COM7 @ 115200"),
        (r"\\.\COM10", "COM10 @ 115200"),
        ("/dev/ttyUSB0", "ttyUSB0 @ 115200"),
    ] {
        let editor = connection_editor_from_saved(
            serde_json::from_value(serde_json::json!({
                "id":"serial", "name":"", "type":"serial",
                "port_name": port_name, "baud_rate":115200
            }))
            .unwrap(),
            false,
        );
        assert_eq!(
            build_saved_connection_from_editor(&editor).unwrap().name,
            expected,
            "{port_name}"
        );
    }

    let deferred = connection_editor_from_saved(
        serde_json::from_value(serde_json::json!({
            "id":"serial", "name":"", "type":"serial",
            "port_name":"", "baud_rate":115200, "connect_prompt":{"port":true}
        }))
        .unwrap(),
        false,
    );
    assert_eq!(
        build_saved_connection_from_editor(&deferred).unwrap().name,
        "Serial"
    );
}

#[test]
fn local_editor_repairs_legacy_powershell_and_preserves_explicit_profiles() {
    let legacy: SavedConnection = serde_json::from_str(
        r#"{"id":"local","name":"Local","type":"local_terminal","shell_path":"pwsh.exe","ai_execution_profile":"posix"}"#,
    ).unwrap();
    let mut editor = connection_editor_from_saved(legacy, false);
    assert_eq!(editor.local_ai_execution_profile, AiExecutionProfile::Auto);
    for profile in [
        AiExecutionProfile::Auto,
        AiExecutionProfile::Powershell,
        AiExecutionProfile::Cmd,
        AiExecutionProfile::SendOnly,
        AiExecutionProfile::Disabled,
        AiExecutionProfile::Posix,
    ] {
        if profile == AiExecutionProfile::Posix {
            editor.shell_path = "custom-launcher".into();
        }
        editor.local_ai_execution_profile = profile;
        let saved = build_saved_connection_from_editor(&editor).unwrap();
        let json = serde_json::to_string(&saved).unwrap();
        let restored = connection_editor_from_saved(serde_json::from_str(&json).unwrap(), false);
        assert_eq!(restored.local_ai_execution_profile, profile);
    }
}
