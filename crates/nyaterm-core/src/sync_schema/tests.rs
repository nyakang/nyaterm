use crate::sync_schema::{
    SyncFieldId, SyncResourceId, SyncScope, apply_record, project_entities, project_record,
};
use serde_json::json;
use std::collections::BTreeMap;

#[test]
fn spice_sync_round_trips_reusable_endpoint_and_preserves_local_settings_and_extensions() {
    use crate::sync_schema::valid_fixed_cloud_sync_value;
    let original = json!({
        "id":"spice-saved", "type":"spice", "name":"Console", "username":"user",
        "endpoint":{"host":"vm.example", "port":null, "tls_port":5901,
                    "proxy":"http://proxy.example:3128", "future_local":"keep"},
        "settings":{"view_only":true, "security":{"ca_pem":"local-ca"}, "future_setting":42},
        "auth":{"mode":"password", "password":"local-secret"}
    });
    let projected = project_record("connection", &original).unwrap();
    let field = SyncFieldId::new(SyncResourceId::new("connection", "spice-saved"), "endpoint");
    assert!(valid_fixed_cloud_sync_value(&field, &projected["endpoint"]));
    assert_eq!(projected["endpoint"]["endpoint"]["tls_port"], 5901);
    assert_eq!(projected["endpoint"]["username"], "user");
    for private in ["future_local", "local-secret", "local-ca", "future_setting"] {
        assert!(!projected.to_string().contains(private));
    }
    let applied = apply_record("connection", &original, &projected).unwrap();
    assert_eq!(applied["settings"], original["settings"]);
    assert_eq!(applied["auth"], original["auth"]);
    assert_eq!(applied["endpoint"]["future_local"], "keep");
    assert_eq!(project_record("connection", &applied).unwrap(), projected);
    let fresh = apply_record("connection", &serde_json::Value::Null, &projected).unwrap();
    let restored: crate::models::connection::ConnectionType =
        serde_json::from_value(fresh).unwrap();
    assert!(matches!(
        restored,
        crate::models::connection::ConnectionType::Spice { .. }
    ));
    let mut cleared = projected.clone();
    cleared.as_object_mut().unwrap().remove("endpoint");
    let applied = apply_record("connection", &original, &cleared).unwrap();
    assert_eq!(applied["endpoint"], json!({"future_local":"keep"}));
}

#[test]
fn spice_sync_rejects_tickets_proxy_credentials_and_unclassified_cloud_fields() {
    use crate::sync_schema::valid_fixed_cloud_sync_value;
    let field = SyncFieldId::new(SyncResourceId::new("connection", "saved"), "endpoint");
    let original = json!({"type":"spice", "name":"Console",
                          "endpoint":{"host":"vm.example", "port":5900, "tls_port":null}});
    for endpoint in [
        json!({"host":"pvespiceproxy:ticket", "port":5900, "tls_port":null}),
        json!({"host":"vm.example", "port":5900, "tls_port":null, "proxy":"http://user:password@proxy"}),
        json!({"host":"vm.example", "port":0, "tls_port":null}),
    ] {
        let mut record = original.clone();
        record["endpoint"] = endpoint.clone();
        assert!(project_record("connection", &record).is_err());
        let mut projected = project_record("connection", &original).unwrap();
        projected["endpoint"]["endpoint"] = endpoint;
        assert!(!valid_fixed_cloud_sync_value(
            &field,
            &projected["endpoint"]
        ));
        assert!(apply_record("connection", &original, &projected).is_err());
    }
    let mut projected = project_record("connection", &original).unwrap();
    projected["endpoint"]["endpoint"]["future_secret"] = json!("must-not-sync");
    assert!(!valid_fixed_cloud_sync_value(
        &field,
        &projected["endpoint"]
    ));
    let applied = apply_record("connection", &original, &projected).unwrap();
    assert!(applied["endpoint"].get("future_secret").is_none());
}

#[test]
fn system_theme_preferences_sync_without_device_appearance_state() {
    let settings = json!({"appearance":{
        "theme":"dracula", "theme_mode":"system", "light_theme":"github-light", "dark_theme":"nord"
    }});
    let entities = BTreeMap::from([("settings".into(), settings.to_string())]);
    let projection = project_entities(
        &entities,
        &SyncScope {
            preferences: true,
            ..Default::default()
        },
    )
    .unwrap();
    for (key, expected) in [
        ("theme_mode", "system"),
        ("light_theme", "github-light"),
        ("dark_theme", "nord"),
    ] {
        let resource = SyncResourceId::new("preference", format!("appearance/{key}"));
        let field = SyncFieldId::new(resource, "value");
        assert_eq!(
            projection.values[&field.key()].decode().unwrap(),
            json!(expected)
        );
    }
    assert!(projection.values.keys().all(|key| {
        !SyncFieldId::from_key(key)
            .unwrap()
            .resource
            .id
            .contains("system_appearance")
    }));
}

#[test]
fn ai_scope_excludes_keys_headers_permissions_paths_and_discovery() {
    let mut ai = serde_json::to_value(crate::ai::AiSettings::default()).unwrap();
    ai["provider_credentials"] = json!([{"id":"custom","name":"Provider","provider_kind":"openai","base_url":"https://example.com/v1/","api_key":"private-key-fixture","extra_headers":[{"name":"Authorization","value":"private-header-fixture"}],"enabled":true,"future_secret":"future-fixture"}]);
    ai["models"] = json!([{"id":"model","name":"a-model","credential_id":"custom","last_seen_at":"private-runtime-fixture","supported_reasoning_efforts":["high"]}]);
    ai["codex"] = json!({"binary_path":"private-path-fixture"});
    ai["agent_command_execution_mode"] = json!("auto");
    ai["agent_custom_instructions"] = json!("local-instruction-fixture");
    ai["agent_auto_match_skills"] = json!(true);
    let entities = BTreeMap::from([("settings".into(), json!({"ai":ai}).to_string())]);
    let scope = SyncScope {
        ai: true,
        ..Default::default()
    };
    let projection = project_entities(&entities, &scope).unwrap();
    let decoded = projection
        .values
        .values()
        .map(|value| value.decode().unwrap().to_string())
        .collect::<Vec<_>>()
        .join("\n");
    for excluded in [
        "private-key-fixture",
        "private-header-fixture",
        "future-fixture",
        "private-runtime-fixture",
        "private-path-fixture",
        "agent_command_execution_mode",
        "local-instruction-fixture",
        "agent_auto_match_skills",
        "supported_reasoning_efforts",
    ] {
        assert!(!decoded.contains(excluded));
    }
    assert!(decoded.contains("example.com"));
    assert!(
        !project_entities(&entities, &SyncScope::default())
            .unwrap()
            .complete
            .contains("ai_provider")
    );
}

#[test]
fn unsupported_ai_endpoint_and_action_cannot_establish_deletion() {
    let entities = BTreeMap::from([("settings".into(), json!({"ai":{
        "provider_credentials":[{"id":"p","name":"P","base_url":"https://example.com/?token=private"}],
        "terminal_ai_actions":[{"name":"unknown-identity"}], "file_ai_actions":[]
    }}).to_string())]);
    let projection = project_entities(
        &entities,
        &SyncScope {
            ai: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!projection.complete.contains("ai_provider"));
    assert!(!projection.complete.contains("ai_action"));
    assert!(
        !projection
            .values
            .keys()
            .any(|key| SyncFieldId::from_key(key).unwrap().resource.kind == "ai_provider")
    );
}

#[test]
fn runtime_activity_and_local_bindings_do_not_change_cloud_projection() {
    let original = json!({"id":"a","type":"ssh","name":"Server","host":"example","port":22,"username":"u","updated_at_ms":1,"last_used_at_ms":1,"asset":{"cpu_model":"old","tags":["prod"]},"auth_agent_endpoint":"old"});
    let mut used = original.clone();
    used["updated_at_ms"] = json!(9);
    used["last_used_at_ms"] = json!(8);
    used["asset"]["cpu_model"] = json!("new");
    used["asset"]["memory_bytes"] = json!(123);
    used["auth_agent_endpoint"] = json!("new");
    used["auth_agent_policy"] = json!({"mode":"allowlist","fingerprints":["fixture"]});
    assert_eq!(
        project_record("connection", &original).unwrap(),
        project_record("connection", &used).unwrap()
    );
}

#[test]
fn local_shell_and_serial_port_are_not_portable() {
    for kind in ["local", "serial"] {
        let mut a = json!({"type":kind,"name":"a","shell_path":"pwsh","working_dir":"C:/","port_name":"COM1"});
        let projected = project_record("connection", &a).unwrap();
        a["shell_path"] = json!("/bin/zsh");
        a["working_dir"] = json!("/tmp");
        a["port_name"] = json!("/dev/ttyS0");
        assert_eq!(projected, project_record("connection", &a).unwrap());
    }
}

#[test]
fn serial_color_preference_stays_local_when_serial_settings_sync() {
    let local = json!({
        "type":"serial", "name":"Serial", "baud_rate":9600, "disable_raw_colors":true
    });
    let mut projected = project_record("connection", &local).unwrap();
    assert!(projected["serial"].get("disable_raw_colors").is_none());
    projected["serial"]["baud_rate"] = json!(115200);
    let applied = apply_record("connection", &local, &projected).unwrap();
    assert_eq!(applied["baud_rate"], 115200);
    assert_eq!(applied["disable_raw_colors"], true);
}

#[test]
fn serial_connect_prompt_sync_preserves_flags_and_local_extensions() {
    let original = json!({
        "type":"serial", "name":"Serial", "port_name":"COM9", "baud_rate":115200,
        "connect_prompt":{"port":true,"baud_rate":true,"future_local":{"keep":true}}
    });
    let mut projected = project_record("connection", &original).unwrap();
    assert_eq!(
        projected["serial"]["connect_prompt"],
        json!({"port":true,"baud_rate":true})
    );
    let field = SyncFieldId::new(SyncResourceId::new("connection", "serial"), "serial");
    assert!(crate::sync_schema::valid_fixed_cloud_sync_value(
        &field,
        &projected["serial"]
    ));
    projected["serial"]["connect_prompt"] = json!({"baud_rate":false});
    let applied = apply_record("connection", &original, &projected).unwrap();
    assert_eq!(applied["port_name"], "COM9");
    assert_eq!(
        applied["connect_prompt"],
        json!({"baud_rate":false,"future_local":{"keep":true}})
    );
    projected["serial"]
        .as_object_mut()
        .unwrap()
        .remove("connect_prompt");
    let cleared = apply_record("connection", &original, &projected).unwrap();
    assert_eq!(
        cleared["connect_prompt"],
        json!({"future_local":{"keep":true}})
    );
    assert_eq!(cleared["port_name"], "COM9");
}

#[test]
fn fixed_serial_values_accept_only_known_boolean_connect_prompt_flags() {
    let field = SyncFieldId::new(SyncResourceId::new("connection", "serial"), "serial");
    for prompt in [
        json!({}),
        json!({"port":true}),
        json!({"baud_rate":true}),
        json!({"port":true,"baud_rate":true}),
        json!({"port":false,"baud_rate":false}),
    ] {
        assert!(crate::sync_schema::valid_fixed_cloud_sync_value(
            &field,
            &json!({"connect_prompt":prompt})
        ));
    }
    for prompt in [
        json!({"future":true}),
        json!({"port":"true"}),
        json!({"baud_rate":1}),
        json!({"port":{"nested":true}}),
        json!(true),
        json!(null),
    ] {
        assert!(!crate::sync_schema::valid_fixed_cloud_sync_value(
            &field,
            &json!({"connect_prompt":prompt})
        ));
    }
}

#[test]
fn settings_allowlist_excludes_unknown_security_and_device_values() {
    let entities = BTreeMap::from([("settings".into(), json!({"appearance":{"theme":"dark","font_size":14,"window_material":"mica","future_secret":"secret"},"cloud_sync":{"access_token":"secret"},"security":{"master_password":"secret"}}).to_string())]);
    let scope = SyncScope {
        preferences: true,
        ..Default::default()
    };
    let projection = project_entities(&entities, &scope).unwrap();
    assert_eq!(projection.values.len(), 4);
    assert!(!format!("{projection:?}").contains("secret"));
    assert!(
        project_entities(&entities, &SyncScope::default())
            .unwrap()
            .values
            .is_empty()
    );
}

#[test]
fn font_smoothing_and_app_icon_color_remain_local_when_preferences_are_synced() {
    let scope = SyncScope {
        preferences: true,
        ..Default::default()
    };
    let entities = |appearance| {
        BTreeMap::from([(
            "settings".into(),
            json!({"appearance": appearance}).to_string(),
        )])
    };
    let original = json!({"theme": "dark"});
    let before = project_entities(&entities(original.clone()), &scope).unwrap();
    assert!(!before.values.is_empty());
    for enabled in [false, true] {
        let mut changed = original.clone();
        changed["font_smoothing"] = json!(enabled);
        changed["app_icon_color"] = json!("violet");
        assert_eq!(
            before,
            project_entities(&entities(changed), &scope).unwrap()
        );
    }
}

#[test]
fn terminal_row_stripes_remain_local_when_preferences_are_synced() {
    let scope = SyncScope {
        preferences: true,
        ..Default::default()
    };
    let entities = |enabled| {
        BTreeMap::from([(
            "settings".into(),
            json!({
                "appearance": {"theme": "dark"},
                "terminal": {"zebra_stripes_enabled": true, "zebra_stripes_by_row": enabled}
            })
            .to_string(),
        )])
    };
    let before = project_entities(&entities(false), &scope).unwrap();
    assert!(!before.values.is_empty());
    assert_eq!(before, project_entities(&entities(true), &scope).unwrap());
}

#[test]
fn applying_portable_fields_preserves_device_and_unknown_fields() {
    let original = json!({"type":"ssh","name":"old","host":"a","auth_agent_endpoint":"local","auth_agent_policy":{"mode":"allowlist","fingerprints":["fixture"]},"future":{"x":1},"asset":{"cpu_model":"local","tags":["old"]}});
    let mut projected = project_record("connection", &original).unwrap();
    projected["name"] = json!("new");
    projected["asset"]["tags"] = json!(["new"]);
    let applied = apply_record("connection", &original, &projected).unwrap();
    assert_eq!(applied["auth_agent_endpoint"], "local");
    assert_eq!(applied["auth_agent_policy"], original["auth_agent_policy"]);
    assert_eq!(applied["future"], original["future"]);
    assert_eq!(applied["asset"]["cpu_model"], "local");
    assert_eq!(applied["name"], "new");
}

#[test]
fn segmented_quick_command_options_survive_sync_projection() {
    let original = json!({
        "label": "Deploy",
        "command": "one\ntwo",
        "execution_mode": "append",
        "segmented_send": {"mode": "character", "interval_ms": 20},
        "raw_send": true,
        "normalize_newlines": true,
        "future_local": "retained"
    });
    let projected = project_record("command", &original).unwrap();
    assert_eq!(projected["segmented_send"], original["segmented_send"]);
    assert_eq!(projected["raw_send"], true);
    assert_eq!(projected["normalize_newlines"], true);
    assert!(projected.get("future_local").is_none());
    let applied = apply_record("command", &original, &projected).unwrap();
    assert_eq!(applied["segmented_send"], original["segmented_send"]);
    assert_eq!(applied["raw_send"], true);
    assert_eq!(applied["normalize_newlines"], true);
    assert_eq!(applied["future_local"], "retained");
}

#[test]
fn field_identity_cannot_alias_separator_containing_names() {
    let a = SyncFieldId::new(SyncResourceId::new("a/b", "c"), "d");
    let b = SyncFieldId::new(SyncResourceId::new("a", "b/c"), "d");
    assert_ne!(a.key(), b.key());
    assert_eq!(SyncFieldId::from_key(&a.key()), Some(a));
}

#[test]
fn deleted_fields_are_removed_and_unclassified_remote_fields_cannot_override_local_data() {
    let original = json!({"type":"ssh","host":"server","name":"old","description":"remove","tags":["remove"],"asset":{"tags":["remove"],"cpu_model":"keep"},"future":"keep","shell_path":"local"});
    let projected = json!({"name":"new","endpoint":{"type":"ssh","host":"server","shell_path":"remote"},"asset":{"notes":"new","cpu_model":"remote"},"future":"remote","shell_path":"remote"});
    let result = apply_record("connection", &original, &projected).unwrap();
    assert!(result.get("description").is_none());
    assert!(result.get("tags").is_none());
    assert!(result["asset"].get("tags").is_none());
    assert_eq!(result["asset"]["cpu_model"], "keep");
    assert_eq!(result["future"], "keep");
    assert_eq!(result["shell_path"], "local");
}

#[test]
fn unknown_theme_extensions_stay_local_and_survive_known_color_updates() {
    let mut original = serde_json::to_value(crate::themes::builtins()[0].copy_as_custom()).unwrap();
    original["future_secret"] = json!("local");
    original["colors"]["future_secret"] = json!("local");
    original["colors"]["terminal"]["future_secret"] = json!("local");
    let mut projected = project_record("theme", &original).unwrap();
    assert!(projected.get("future_secret").is_none());
    assert!(projected["colors"].get("future_secret").is_none());
    assert!(
        projected["colors"]["terminal"]
            .get("future_secret")
            .is_none()
    );
    projected["colors"]["primary"] = json!("#ff0000");
    let result = apply_record("theme", &original, &projected).unwrap();
    assert_eq!(result["future_secret"], "local");
    assert_eq!(result["colors"]["future_secret"], "local");
    assert_eq!(result["colors"]["terminal"]["future_secret"], "local");
    assert_eq!(result["colors"]["primary"], "#ff0000");
}

#[test]
fn network_identity_and_associated_configuration_are_one_atomic_value() {
    for (kind, original) in [
        (
            "proxy",
            json!({"protocol":"socks5","host":"old","port":1080,"username":"user","password":"local","command":"local command","password_id":"vault","name":"Proxy"}),
        ),
        (
            "tunnel",
            json!({"tunnel_type":"local","connection_id":"ssh","listen_port":8080,"target_host":"old","target_port":80,"bind_localhost":true,"bind_address":"192.168.1.20","is_open":true,"name":"Tunnel"}),
        ),
    ] {
        let mut projected = project_record(kind, &original).unwrap();
        assert!(projected.get("host").is_none());
        assert!(projected.get("target_host").is_none());
        projected["endpoint"][if kind == "proxy" {
            "host"
        } else {
            "target_host"
        }] = json!("new");
        projected["endpoint"]["password"] = json!("remote");
        let result = apply_record(kind, &original, &projected).unwrap();
        if kind == "proxy" {
            assert_eq!(result["host"], "new");
            assert_eq!(result["password"], "local");
            assert_eq!(result["command"], "local command");
        } else {
            assert_eq!(result["target_host"], "new");
            assert_eq!(result["bind_address"], "192.168.1.20");
            assert_eq!(result["is_open"], true);
            assert!(result.get("password").is_none());
        }
    }
}

#[test]
fn keybindings_are_opt_in_and_unsupported_entries_cannot_prove_deletion() {
    let mut entities = BTreeMap::from([(
        "settings".into(),
        json!({"keybindings":{"terminal.copy":"ctrl+shift+c"}}).to_string(),
    )]);
    assert!(
        project_entities(&entities, &SyncScope::default())
            .unwrap()
            .values
            .is_empty()
    );
    let scope = SyncScope {
        keybindings: true,
        ..Default::default()
    };
    let projected = project_entities(&entities, &scope).unwrap();
    assert!(projected.complete.contains("keybinding"));
    assert_eq!(projected.values.len(), 2);
    entities.insert(
        "settings".into(),
        json!({"keybindings":{"terminal.copy":"ctrl+shift+c","future":{"binding":"unsupported"}}})
            .to_string(),
    );
    let projected = project_entities(&entities, &scope).unwrap();
    assert!(!projected.complete.contains("keybinding"));
    assert_eq!(projected.values.len(), 2);
}

#[test]
fn unsupported_theme_entries_make_the_category_incomplete() {
    let entities = BTreeMap::from([(
        "settings".into(),
        json!({"appearance":{"custom_themes":[{"id":"future","colors":"new format"}]}}).to_string(),
    )]);
    let projected = project_entities(&entities, &SyncScope::default()).unwrap();
    assert!(!projected.complete.contains("theme"));
}

#[test]
fn nested_connection_options_use_allowlists_and_keep_local_tuning() {
    let original = json!({"type":"ssh","host":"example","name":"Server","sftp":{"enabled":true,"pipeline_depth":32,"shell_detection_timeout_ms":800,"future_secret":"local"},"ssh_algorithms":{"mode":"custom","kex":["curve25519-sha256"],"future_secret":"local"}});
    let mut projected = project_record("connection", &original).unwrap();
    assert!(projected["sftp"].get("pipeline_depth").is_none());
    assert!(projected["sftp"].get("future_secret").is_none());
    assert!(projected["ssh_algorithms"].get("future_secret").is_none());
    projected["sftp"]["enabled"] = json!(false);
    let result = apply_record("connection", &original, &projected).unwrap();
    assert_eq!(result["sftp"]["enabled"], false);
    assert_eq!(result["sftp"]["pipeline_depth"], 32);
    assert_eq!(result["sftp"]["shell_detection_timeout_ms"], 800);
    assert_eq!(result["sftp"]["future_secret"], "local");
    assert_eq!(result["ssh_algorithms"]["future_secret"], "local");
}

#[test]
fn first_monitoring_result_does_not_create_an_empty_portable_asset() {
    let before = json!({"type":"ssh","host":"server","name":"Server","icon":"manual-icon"});
    let mut after = before.clone();
    after["asset"] = json!({"os_name":"Linux","cpu_cores":16,"memory_bytes":8192});
    assert_eq!(
        project_record("connection", &before).unwrap(),
        project_record("connection", &after).unwrap()
    );
    assert_eq!(
        project_record("connection", &before).unwrap()["icon"]["icon"],
        "manual-icon"
    );
    after["icon_auto_detect"] = json!(true);
    assert!(
        project_record("connection", &after)
            .unwrap()
            .get("icon")
            .is_none()
    );
}

#[test]
fn login_monitoring_remains_local_and_does_not_affect_cloud_projection() {
    let scope = SyncScope {
        preferences: true,
        ..Default::default()
    };
    let project = |enabled| {
        project_entities(
            &BTreeMap::from([(
                "settings".into(),
                json!({"ui":{"remote_stats_show_users":enabled}}).to_string(),
            )]),
            &scope,
        )
        .unwrap()
    };
    assert_eq!(project(false), project(true));
}

#[test]
fn ssh_compatibility_mode_syncs_as_a_terminal_option_and_can_be_cleared() {
    let original = json!({"type":"ssh", "name":"SSH", "host":"example.test",
        "ssh_compatibility_mode":true, "ssh_profile":"standard", "future_local":"retained"});
    let mut projection = project_record("connection", &original).unwrap();
    assert_eq!(projection["terminal"]["ssh_compatibility_mode"], true);
    for enabled in [false, true] {
        projection["terminal"]["ssh_compatibility_mode"] = json!(enabled);
        let applied = apply_record("connection", &original, &projection).unwrap();
        assert_eq!(applied["ssh_compatibility_mode"], enabled);
        assert_eq!(applied["future_local"], "retained");
    }
    projection["terminal"]
        .as_object_mut()
        .unwrap()
        .remove("ssh_compatibility_mode");
    let applied = apply_record("connection", &original, &projection).unwrap();
    assert!(applied.get("ssh_compatibility_mode").is_none());
}

#[test]
fn android_projection_includes_portable_device_and_screen_but_no_runtime_fields() {
    use crate::sync_schema::{apply_record, project_record};
    let original = serde_json::json!({"type":"adb","name":"Device","device":{"kind":"tcp","host":"example.test","port":5555,"transport_id":9},"directory":"/sdcard/","screen":{"max_size":1280,"max_fps":30,"bit_rate":8000000,"view_only":false,"future_local":1},"future":{"keep":true}});
    let projected = project_record("connection", &original).unwrap();
    assert!(
        projected["endpoint"]["device"]
            .get("transport_id")
            .is_none()
    );
    assert!(projected["android"]["screen"].get("future_local").is_none());
    let applied = apply_record("connection", &original, &projected).unwrap();
    assert_eq!(applied["future"], original["future"]);
    assert_eq!(applied["device"]["host"], "example.test");
    assert_eq!(applied["screen"]["future_local"], 1);
}

#[test]
fn serial_reconnect_enter_remains_local_when_preferences_are_synced() {
    let base = BTreeMap::from([("settings".into(), json!({"terminal": {}}).to_string())]);
    for enabled in [true, false] {
        let changed = BTreeMap::from([(
            "settings".into(),
            json!({
                "terminal": {"serial_reconnect_send_enter": enabled}
            })
            .to_string(),
        )]);
        for scope in [
            SyncScope::default(),
            SyncScope {
                preferences: true,
                ..Default::default()
            },
        ] {
            assert_eq!(
                project_entities(&base, &scope).unwrap(),
                project_entities(&changed, &scope).unwrap()
            );
        }
    }
}

#[test]
fn default_session_settings_remain_local_in_the_existing_v4_projection() {
    let settings = json!({"ui":{"language":"en"}});
    let base = BTreeMap::from([("settings".into(), settings.to_string())]);
    let mut changed = settings;
    changed["default_session"] = json!({"ssh":{"type":"ssh","host":"", "future_field":1}});
    let changed = BTreeMap::from([("settings".into(), changed.to_string())]);
    for scope in [
        SyncScope::default(),
        SyncScope {
            preferences: true,
            ..Default::default()
        },
    ] {
        assert_eq!(
            project_entities(&base, &scope).unwrap(),
            project_entities(&changed, &scope).unwrap()
        );
    }
}
#[test]
fn short_rsa_opt_in_syncs_per_connection_and_can_be_cleared() {
    let original = json!({"type":"ssh", "name":"SSH", "host":"example.test",
        "allow_short_rsa_host_keys":true, "ssh_profile":"standard", "future_local":"retained"});
    let mut projection = project_record("connection", &original).unwrap();
    assert_eq!(projection["terminal"]["allow_short_rsa_host_keys"], true);
    for enabled in [false, true] {
        projection["terminal"]["allow_short_rsa_host_keys"] = json!(enabled);
        let applied = apply_record("connection", &original, &projection).unwrap();
        assert_eq!(applied["allow_short_rsa_host_keys"], enabled);
        assert_eq!(applied["future_local"], "retained");
    }
    projection["terminal"]
        .as_object_mut()
        .unwrap()
        .remove("allow_short_rsa_host_keys");
    let applied = apply_record("connection", &original, &projection).unwrap();
    assert!(applied.get("allow_short_rsa_host_keys").is_none());
}

#[test]
fn ftp_projection_round_trips_portable_settings_and_preserves_local_extensions() {
    let original = json!({
        "type":"ftp", "id":"ftp-legacy", "name":"FTP", "host":"example.com", "port":21, "username":"u",
        "initial_directory":"/remote", "local_initial_directory":"C:/private", "connect_timeout_ms":15000,
        "passive_mode":"epsv", "ftp_filename_encoding_mode":"custom", "ftp_filename_encoding":"gbk",
        "ftp_ascii_mode":true, "ftp_security_mode":"implicit", "ftp_tls_version":"tls12",
        "auth":{"password":"local-secret", "mode":"password"}, "future_ftp":{"keep":true}
    });
    let projected = project_record("connection", &original).unwrap();
    assert_eq!(
        projected["endpoint"],
        json!({"type":"ftp","host":"example.com","port":21,"username":"u"})
    );
    for field in [
        "initial_directory",
        "passive_mode",
        "ftp_filename_encoding_mode",
        "ftp_filename_encoding",
        "ftp_ascii_mode",
        "ftp_security_mode",
        "ftp_tls_version",
    ] {
        assert_eq!(projected["ftp"][field], original[field]);
    }
    assert!(!projected.to_string().contains("local-secret"));
    assert!(!projected.to_string().contains("C:/private"));
    let applied = apply_record("connection", &original, &projected).unwrap();
    assert_eq!(applied["auth"], original["auth"]);
    assert_eq!(applied["future_ftp"], original["future_ftp"]);
    assert_eq!(
        applied["local_initial_directory"],
        original["local_initial_directory"]
    );
    assert_eq!(project_record("connection", &applied).unwrap(), projected);
    let mut cleared = projected.clone();
    cleared.as_object_mut().unwrap().remove("ftp");
    let applied = apply_record("connection", &original, &cleared).unwrap();
    assert!(applied.get("ftp_ascii_mode").is_none());
    assert_eq!(applied["future_ftp"], original["future_ftp"]);
    assert_eq!(applied["auth"], original["auth"]);
}

#[test]
fn legacy_ftp_without_new_settings_stays_compatible_and_rejects_cloud_extensions() {
    let original = json!({"type":"ftp","name":"legacy","host":"example","port":21,"username":"anonymous", "future_ftp":"local"});
    let mut projected = project_record("connection", &original).unwrap();
    assert_eq!(projected["ftp"], json!({}));
    projected["ftp"]["future_ftp"] = json!("cloud");
    let applied = apply_record("connection", &original, &projected).unwrap();
    assert_eq!(applied["future_ftp"], "local");
    assert!(applied.get("ftp_security_mode").is_none());
}

#[test]
fn sftp_connections_project_their_endpoint_and_keep_local_paths_device_local() {
    let original = json!({
        "type":"sftp", "id":"sftp-nas", "name":"NAS", "host":"172.24.8.20", "port":22,
        "username":"201508022", "initial_directory":"/srv", "local_initial_directory":"C:/private",
        "encoding":"", "sort_order":2, "tree_order":10, "icon":null, "icon_auto_detect":false,
        "auth":{"mode":"password", "password_id":null, "password":null},
        "sftp":{"enabled":false, "cwd_follow_mode":"shell_integration"},
        "future_sftp":{"keep":true}
    });
    let projected = project_record("connection", &original).unwrap();
    assert_eq!(
        projected["endpoint"],
        json!({"type":"sftp","host":"172.24.8.20","port":22,"username":"201508022"})
    );
    assert_eq!(projected["sftp"], original["sftp"]);
    assert!(!projected.to_string().contains("/srv"));
    assert!(!projected.to_string().contains("C:/private"));
    let applied = apply_record("connection", &original, &projected).unwrap();
    assert_eq!(applied["auth"], original["auth"]);
    assert_eq!(applied["future_sftp"], original["future_sftp"]);
    assert_eq!(applied["initial_directory"], "/srv");
    assert_eq!(applied["local_initial_directory"], "C:/private");
    assert_eq!(project_record("connection", &applied).unwrap(), projected);
    // A saved SFTP connection must not make the whole local view unreadable.
    let entities = BTreeMap::from([(
        "sessions".to_string(),
        json!({"connections":[original], "groups":[], "custom_icons":[]}).to_string(),
    )]);
    let projection =
        project_entities(&entities, &crate::sync_schema::FIXED_CLOUD_SYNC_SCOPE).unwrap();
    assert!(projection.complete.contains("connection"));
    assert!(projection.values.contains_key(
        &SyncFieldId::new(SyncResourceId::new("connection", "sftp-nas"), "endpoint").key()
    ));
}

#[test]
fn external_agent_executables_environment_and_permissions_stay_device_local() {
    let scope = SyncScope {
        ai: true,
        ..Default::default()
    };
    let baseline = BTreeMap::from([("settings".into(), json!({"ai":{}}).to_string())]);
    let local = BTreeMap::from([(
        "settings".into(),
        json!({"ai":{"external_agents":[{
            "id":"local-agent", "enabled":true, "executable":"private-device-path",
            "environment":[{"id":"secret-row","name":"TOKEN","value":"private-fixture"}]
        }]}})
        .to_string(),
    )]);
    assert_eq!(
        project_entities(&baseline, &scope).unwrap().values,
        project_entities(&local, &scope).unwrap().values
    );
}

#[test]
fn mcp_client_preferences_stay_local_in_sync_projection() {
    let scope = SyncScope {
        ai: true,
        ..Default::default()
    };
    let baseline = BTreeMap::from([("settings".into(), json!({"ai":{}}).to_string())]);
    let local = BTreeMap::from([(
        "settings".into(),
        json!({"ai":{"external_mcp": {
            "enabled": true, "stdio_client": "vscode", "http_client": "opencode",
            "future_client_preference": {"keep":true}
        }}})
        .to_string(),
    )]);
    assert_eq!(
        project_entities(&baseline, &scope).unwrap().values,
        project_entities(&local, &scope).unwrap().values
    );
}

#[test]
fn browser_definition_is_projected_without_local_trust_or_secrets() {
    let entities = BTreeMap::from([(
        "sessions".to_string(),
        json!({
            "connections": [
                {"id": "ssh-1", "type": "ssh", "name": "shell", "host": "a.example"},
                {"id": "web-1", "type": "browser", "name": "console", "url": "https://10.11.8.60/", "allow_invalid_certificates": true, "auth": {"mode":"password", "password":"fixture-secret"}}
            ]
        })
        .to_string(),
    )]);
    let projection = project_entities(&entities, &crate::sync_schema::FIXED_CLOUD_SYNC_SCOPE)
        .expect("projection");
    // The rest of the collection still syncs, and the category is still
    // complete: dropping the category would make peers stop deleting
    // connections that really were removed.
    assert!(projection.complete.contains("connection"));
    assert!(
        projection.values.keys().any(|key| key.contains("ssh-1")),
        "an ordinary connection is still uploaded"
    );
    assert!(
        projection.values.keys().any(|key| key.contains("web-1")),
        "the browser definition is portable"
    );
}

#[test]
fn browser_projection_preserves_local_trust_and_unknown_fields_when_applied() {
    let original = serde_json::json!({"id":"web", "type":"browser", "url":"https://device.test/", "allow_invalid_certificates":true, "future":{"keep":true}, "auth":{"mode":"password", "password":"fixture-secret"}});
    let projected = crate::sync_schema::project_record("connection", &original).unwrap();
    let wire = projected.to_string();
    assert!(!wire.contains("fixture-secret"));
    assert!(!wire.contains("allow_invalid_certificates"));
    let applied = crate::sync_schema::apply_record("connection", &original, &projected).unwrap();
    assert_eq!(applied["allow_invalid_certificates"], true);
    assert_eq!(applied["future"], original["future"]);
    assert_eq!(applied["auth"]["password"], "fixture-secret");
}

#[test]
fn terminal_spacing_sync_validates_ranges_and_recognizes_legacy_defaults() {
    use crate::sync_schema::{SyncValue, is_default_preference, valid_preference};
    for (field, min, default, max) in [
        ("line_height_percent", 80, 100, 200),
        ("letter_spacing_tenths", -20, 0, 50),
    ] {
        let id = format!("appearance/{field}");
        let resource = SyncResourceId::new("preference", &id);
        assert!(is_default_preference(
            &resource,
            &SyncValue::new(&json!(default))
        ));
        assert!(!is_default_preference(
            &resource,
            &SyncValue::new(&json!(max))
        ));
        assert!(valid_preference(&id, &json!(min)));
        assert!(valid_preference(&id, &json!(max)));
        assert!(!valid_preference(&id, &json!(min - 1)));
        assert!(!valid_preference(&id, &json!(max + 1)));
        assert!(!valid_preference(&id, &json!(1.5)));
    }
}

#[test]
fn post_login_escape_preference_syncs_and_clears_without_losing_local_fields() {
    let original = json!({
        "id":"ssh", "type":"ssh", "name":"Test", "host":"example.test",
        "post_login":{"enabled":true, "command":r"a\r\pb", "delay_ms":500, "future_local":42}
    });
    let legacy = project_record("connection", &original).unwrap();
    let mut updated = legacy.clone();
    updated["post_login"]["interpret_escapes"] = json!(true);
    let enabled = apply_record("connection", &original, &updated).unwrap();
    assert_eq!(project_record("connection", &enabled).unwrap(), updated);
    let cleared = apply_record("connection", &enabled, &legacy).unwrap();
    assert_eq!(cleared["post_login"], original["post_login"]);
}

#[test]
fn quake_mode_stays_local_even_with_preference_and_keybinding_sync() {
    let scope = SyncScope {
        preferences: true,
        keybindings: true,
        ..Default::default()
    };
    let project = |keys: &str| {
        let settings = json!({"general": {"quake_mode_hotkey": keys}});
        project_entities(
            &BTreeMap::from([("settings".into(), settings.to_string())]),
            &scope,
        )
        .unwrap()
    };
    assert_eq!(project(""), project("ctrl+alt+backquote"));
}

#[test]
fn monitoring_dashboards_project_as_sync_resources_without_runtime_state() {
    let entities = BTreeMap::from([(
        "monitoring_dashboards".into(),
        json!({
            "version": 1,
            "dashboards": [{
                "id": "dashboard-1",
                "name": "Servers",
                "targets": [{"connection_id": "ssh-1", "name_hint": "prod", "secret": "drop"}],
                "layout": "cards",
                "metrics": {"gpu": true, "npu": false, "runtime": "drop"},
                "interval_secs": 3,
                "runtime_only": "must not sync"
            }]
        })
        .to_string(),
    )]);
    let projection = project_entities(&entities, &SyncScope::default()).unwrap();
    let resource = SyncResourceId::new("monitoring_dashboard", "dashboard-1");
    let value = projection
        .values
        .get(&SyncFieldId::new(resource, "targets").key())
        .unwrap()
        .decode()
        .unwrap();
    assert_eq!(value[0]["connection_id"], "ssh-1");
    assert!(value[0].get("secret").is_none());
    let metrics = projection
        .values
        .get(
            &SyncFieldId::new(
                SyncResourceId::new("monitoring_dashboard", "dashboard-1"),
                "metrics",
            )
            .key(),
        )
        .unwrap()
        .decode()
        .unwrap();
    assert_eq!(metrics, json!({"gpu": true, "npu": false}));
    assert!(
        !projection.values.values().any(|value| value
            .decode()
            .unwrap()
            .to_string()
            .contains("runtime_only"))
    );
}
