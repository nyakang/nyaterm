use super::super::ConnectionEditorValidationError;
use super::super::build_saved_connection_from_editor;
use super::super::connection_editor_from_saved;
use super::super::validate_editor_account;
use crate::models::ConnectionEditorPasswordSource;
use crate::models::ConnectionKindTab;
use nyaterm_core::ConnectionAuth;
use nyaterm_core::ConnectionRecordingSettings;
use nyaterm_core::ConnectionType;
use nyaterm_core::RdpClipboardSettings;
use nyaterm_core::RdpDisplaySettings;
use nyaterm_core::RdpReconnectSettings;
use nyaterm_core::RdpSecuritySettings;
use nyaterm_core::RecordingMode;
use nyaterm_core::RecordingRotationPolicy;
use nyaterm_core::SavedConnection;
use nyaterm_core::VncClipboardSettings;
use nyaterm_core::VncDisplaySettings;
use nyaterm_core::VncReconnectSettings;
use nyaterm_core::VncSecuritySettings;

#[test]
fn old_windows_connections_preserve_clipboard_settings_through_editor_and_save() {
    for backend in ["windows", "active-x"] {
        for mode in ["text-only", "text-and-files", "disabled"] {
            for authentication in [None, Some("system"), Some("future-auth")] {
                let mut document = serde_json::json!({
                    "id":"old-windows", "name":"Old Windows", "type":"rdp",
                    "backend":backend, "host":"example.invalid", "username":"user",
                    "security":{"certificate_policy":"strict"},
                    "clipboard":{"mode":mode}
                });
                if let Some(authentication) = authentication {
                    document["security"]["windows_authentication"] = authentication.into();
                }
                let stored: SavedConnection = serde_json::from_value(document).unwrap();
                let original = serde_json::to_value(&stored).unwrap();
                let editor = connection_editor_from_saved(stored.clone(), false);
                assert_eq!(editor.rdp_clipboard.mode, mode);
                assert_eq!(editor.rdp_security.certificate_policy, "strict");
                assert_eq!(
                    editor.rdp_security.windows_authentication.as_deref(),
                    Some(authentication.unwrap_or("system"))
                );
                let saved = build_saved_connection_from_editor(&editor);
                if authentication == Some("future-auth") {
                    assert_eq!(
                        saved.unwrap_err(),
                        ConnectionEditorValidationError::RdpWindowsAuthenticationRequired
                    );
                } else {
                    let saved = serde_json::to_value(saved.unwrap()).unwrap();
                    assert_eq!(saved["clipboard"]["mode"], mode);
                    assert_eq!(saved["security"]["windows_authentication"], "system");
                    assert_eq!(saved["security"]["certificate_policy"], "strict");
                }
                assert_eq!(serde_json::to_value(&stored).unwrap(), original);
            }
        }
    }
}

#[test]
fn connection_editor_round_trip_preserves_rdp_settings_and_auth_mode() {
    let expected_backend = "windows";
    let expected_security = RdpSecuritySettings {
        use_nla: false,
        certificate_policy: "strict".to_string(),
        windows_authentication: Some("system".into()),
        // Opposite of the default, so a silently re-defaulted field fails the assert.
        administrative_session: true,
    };
    let expected_display = RdpDisplaySettings {
        mode: "fixed".to_string(),
        width: 2560,
        height: 1440,
        color_depth: 24,
        // Every option differs from its default to detect re-defaulting.
        graphics_pipeline: true,
        display_wallpaper: false,
        display_themes: false,
        enable_font_smoothing: false,
        enable_desktop_composition: true,
        disable_full_window_drag: false,
        disable_menu_animations: false,
        disable_cursor_shadow: true,
        disable_cursor_blinking: true,
    };
    let expected_clipboard = RdpClipboardSettings {
        mode: "disabled".to_string(),
    };
    let expected_reconnect = RdpReconnectSettings {
        enabled: false,
        max_attempts: 17,
    };
    let expected_redirection = nyaterm_core::RdpRedirectionSettings {
        drives: true,
        drive_letters: "*".to_string(),
        custom_drive_path: String::new(),
        printers: true,
        ports: true,
        smartcards: true,
        microphone: true,
        webauthn: false,
        clipboard: false,
        audio: "remote".to_string(),
    };
    let expected_recording = ConnectionRecordingSettings {
        auto_start: Some(true),
        mode: Some(RecordingMode::Raw),
        path_template: Some("rdp/{session}.bin".to_string()),
        include_timestamps: Some(false),
        rotation: Some(RecordingRotationPolicy::Size { max_bytes: 4096 }),
    };
    let connection = SavedConnection {
        extensions: Default::default(),
        tags: Vec::new(),
        id: "connection-rdp".to_string(),
        name: "RDP".to_string(),
        config: ConnectionType::Rdp {
            host: "desktop.example.com".to_string(),
            port: 3390,
            username: "operator".to_string(),
            domain: "ACME".to_string(),
            backend: expected_backend.to_string(),
            security: expected_security.clone(),
            display: expected_display.clone(),
            clipboard: expected_clipboard.clone(),
            reconnect: expected_reconnect.clone(),
            redirection: expected_redirection.clone(),
            // The macOS key exchange is the one setting the editor owns
            // directly instead of through a nested settings struct.
            swap_control_command: true,
        },
        group_id: None,
        description: None,
        tree_order: None,
        sort_order: 0,
        icon: None,
        icon_auto_detect: None,
        auth: Some(ConnectionAuth {
            mode: "none".to_string(),
            ..ConnectionAuth::default()
        }),
        recording: Some(expected_recording.clone()),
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
    assert_eq!(editor.kind, ConnectionKindTab::Rdp);
    assert_eq!(editor.domain, "ACME");
    assert_eq!(editor.auth_mode, "none");
    assert_eq!(editor.rdp_backend, expected_backend);
    assert!(
        editor.rdp_swap_control_command,
        "the key exchange must survive the round trip"
    );

    let mut invalid = editor.clone();
    invalid.username.clear();
    assert_eq!(
        build_saved_connection_from_editor(&invalid).unwrap_err(),
        ConnectionEditorValidationError::UsernameRequired
    );
    invalid.username = "operator".to_string();
    invalid.rdp_display.width = 639;
    assert_eq!(
        build_saved_connection_from_editor(&invalid).unwrap_err(),
        ConnectionEditorValidationError::RdpDisplayWidthInvalid
    );
    invalid.rdp_display.width = 2560;
    invalid.rdp_display.height = 4321;
    assert_eq!(
        build_saved_connection_from_editor(&invalid).unwrap_err(),
        ConnectionEditorValidationError::RdpDisplayHeightInvalid
    );
    invalid.rdp_display.height = 1440;
    invalid.rdp_reconnect.max_attempts = 21;
    assert_eq!(
        build_saved_connection_from_editor(&invalid).unwrap_err(),
        ConnectionEditorValidationError::RdpReconnectAttemptsInvalid
    );

    let saved = build_saved_connection_from_editor(&editor).expect("valid connection");
    let ConnectionType::Rdp {
        host,
        port,
        username,
        domain,
        backend,
        security,
        display,
        clipboard,
        redirection,
        reconnect,
        swap_control_command,
    } = saved.config
    else {
        panic!("expected RDP connection");
    };

    assert_eq!(backend, expected_backend);
    assert_eq!(host, "desktop.example.com");
    assert_eq!(port, 3390);
    assert_eq!(username, "operator");
    assert_eq!(domain, "ACME");
    assert_eq!(security, expected_security);
    assert_eq!(display, expected_display);
    assert_eq!(clipboard, expected_clipboard);
    assert_eq!(reconnect, expected_reconnect);
    assert_eq!(redirection, expected_redirection);
    assert!(swap_control_command);
    assert_eq!(saved.auth.expect("auth settings").mode, "none");
    assert_eq!(saved.recording, Some(expected_recording));
}

#[test]
fn connection_editor_round_trip_preserves_vnc_settings_and_auth_mode() {
    let expected_security = VncSecuritySettings {
        mode: "vnc-auth".to_string(),
    };
    let expected_display = VncDisplaySettings {
        scale_mode: "actual".to_string(),
    };
    let expected_clipboard = VncClipboardSettings { enabled: false };
    let expected_reconnect = VncReconnectSettings {
        enabled: false,
        max_attempts: 12,
    };
    let connection = SavedConnection {
        extensions: Default::default(),
        tags: Vec::new(),
        id: "connection-vnc".to_string(),
        name: "VNC".to_string(),
        config: ConnectionType::Vnc {
            username: String::new(),
            host: "desktop.example.com".to_string(),
            port: 5901,
            security: expected_security.clone(),
            display: expected_display.clone(),
            clipboard: expected_clipboard.clone(),
            reconnect: expected_reconnect.clone(),
            shared: false,
            view_only: true,
        },
        group_id: None,
        description: None,
        tree_order: None,
        sort_order: 0,
        icon: None,
        icon_auto_detect: None,
        auth: Some(ConnectionAuth {
            mode: "password".to_string(),
            has_password: true,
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
    assert_eq!(editor.kind, ConnectionKindTab::Vnc);
    assert_eq!(editor.auth_mode, "password");
    assert_eq!(
        editor.password_source,
        ConnectionEditorPasswordSource::Direct
    );

    let mut invalid = editor.clone();
    invalid.vnc_reconnect.max_attempts = 21;
    assert_eq!(
        build_saved_connection_from_editor(&invalid).unwrap_err(),
        ConnectionEditorValidationError::VncReconnectAttemptsInvalid
    );

    let mut password_boundary = editor.clone();
    password_boundary.password_source = ConnectionEditorPasswordSource::Direct;
    password_boundary.password_edit = crate::models::ConnectionPasswordEdit::Replace;
    password_boundary.vnc_security.mode = "vnc_auth".to_string();
    password_boundary.password = "12345678".to_string().into();
    assert!(build_saved_connection_from_editor(&password_boundary).is_ok());
    for password in [" 12345678", "12345678 ", "\t12345678\t"] {
        password_boundary.password = password.into();
        assert_eq!(
            build_saved_connection_from_editor(&password_boundary).unwrap_err(),
            ConnectionEditorValidationError::VncPasswordTooLong
        );
    }
    password_boundary.password = "密码密码密".to_string().into();
    assert_eq!(
        build_saved_connection_from_editor(&password_boundary).unwrap_err(),
        ConnectionEditorValidationError::VncPasswordTooLong
    );
    // Existing secrets may predate these limits; an unrelated edit keeps them.
    password_boundary.password_edit = crate::models::ConnectionPasswordEdit::Keep;
    password_boundary.existing_password = Some(password_boundary.password.clone());
    assert!(build_saved_connection_from_editor(&password_boundary).is_ok());

    let saved = build_saved_connection_from_editor(&editor).expect("valid connection");
    let ConnectionType::Vnc {
        username,
        host,
        port,
        security,
        display,
        clipboard,
        reconnect,
        shared,
        view_only,
    } = saved.config
    else {
        panic!("expected VNC connection");
    };

    assert!(username.is_empty());
    assert_eq!(host, "desktop.example.com");
    assert_eq!(port, 5901);
    assert_eq!(security, expected_security);
    assert_eq!(display, expected_display);
    assert_eq!(clipboard, expected_clipboard);
    assert_eq!(reconnect, expected_reconnect);
    assert!(!shared);
    assert!(view_only);
    let saved_auth = saved.auth.expect("auth settings");
    assert_eq!(saved_auth.mode, "password");
    assert!(!saved_auth.has_password);
    assert!(saved_auth.password.is_none());
}

#[test]
fn vnc_without_authentication_ignores_inactive_password_errors_and_keeps_the_draft() {
    let connection: SavedConnection = serde_json::from_value(serde_json::json!({
        "id":"vnc-draft", "name":"VNC", "type":"vnc", "host":"example.test", "port":5900,
        "auth":{"mode":"password", "password_id":"deleted-account"}
    }))
    .unwrap();
    let mut editor = connection_editor_from_saved(connection, false);
    editor.vnc_security.mode = "none".into();
    editor.password = "x".repeat(300).into();
    assert!(validate_editor_account(&editor, &[]).is_ok());
    let saved = build_saved_connection_from_editor(&editor).unwrap();
    let auth = saved.auth.unwrap();
    assert_eq!(auth.mode, "none");
    assert!(auth.password.is_none());
    assert!(auth.password_id.is_none());
    assert_eq!(editor.password.len(), 300);
    editor.vnc_security.mode = "auto".into();
    assert_eq!(
        validate_editor_account(&editor, &[]),
        Err(ConnectionEditorValidationError::MissingAccount)
    );
}

#[test]
fn mstsc_saves_without_unused_credentials_display_or_reconnect_validation() {
    let original: SavedConnection = serde_json::from_value(serde_json::json!({
        "id":"mstsc", "name":"System RDP", "type":"rdp", "backend":"mstsc",
        "host":"example.test", "username":"", "domain":"EXAMPLE",
        "auth":{"mode":"password", "password_id":"missing-account"},
        "security":{"use_nla":false, "certificate_policy":"future-policy", "windows_authentication":"future-auth"},
        "display":{"width":1, "height":1}, "reconnect":{"enabled":true, "max_attempts":21}
    })).unwrap();
    let editor = connection_editor_from_saved(original.clone(), false);
    assert!(validate_editor_account(&editor, &[]).is_ok());
    let saved = build_saved_connection_from_editor(&editor).unwrap();
    assert_eq!(saved.config, original.config);
    assert_eq!(saved.auth, original.auth);
    let mut embedded = editor;
    embedded.rdp_backend = "builtin".into();
    assert_eq!(
        build_saved_connection_from_editor(&embedded).unwrap_err(),
        ConnectionEditorValidationError::UsernameRequired
    );
}

#[test]
fn mstsc_requires_a_valid_direct_target_without_discarding_network_settings() {
    let original: SavedConnection = serde_json::from_value(serde_json::json!({
        "id":"mstsc", "name":"System RDP", "type":"rdp", "backend":"mstsc", "host":"example.test"
    }))
    .unwrap();
    let mut editor = connection_editor_from_saved(original, false);
    for (proxy, jump) in [(Some("proxy"), None), (None, Some("jump"))] {
        editor.proxy_id = proxy.map(str::to_owned);
        editor.proxy_jump_id = jump.map(str::to_owned);
        assert_eq!(
            build_saved_connection_from_editor(&editor).unwrap_err(),
            ConnectionEditorValidationError::RdpMstscRelayUnsupported
        );
        assert_eq!(editor.proxy_id.as_deref(), proxy);
        assert_eq!(editor.proxy_jump_id.as_deref(), jump);
    }
    editor.proxy_jump_id = None;
    editor.host = "example.test:3390".into();
    assert_eq!(
        build_saved_connection_from_editor(&editor).unwrap_err(),
        ConnectionEditorValidationError::RdpMstscHostInvalid
    );
    editor.host = "example.test".into();
    for port in ["0", "65536", "invalid"] {
        editor.port = port.into();
        assert_eq!(
            build_saved_connection_from_editor(&editor).unwrap_err(),
            ConnectionEditorValidationError::PortInvalid
        );
    }
}

#[test]
fn editing_an_unrelated_field_preserves_an_unknown_rdp_backend() {
    let connection: SavedConnection = serde_json::from_value(serde_json::json!({
        "id":"future-rdp", "name":"Remote desktop", "type":"rdp",
        "host":"example.invalid", "port":3389, "username":"user", "backend":"future-engine"
    }))
    .unwrap();
    let mut editor = connection_editor_from_saved(connection, false);
    editor.name = "Edited".into();
    let saved = build_saved_connection_from_editor(&editor).unwrap();
    assert!(
        matches!(saved.config, nyaterm_core::ConnectionType::Rdp { backend, .. } if backend == "future-engine")
    );
}
