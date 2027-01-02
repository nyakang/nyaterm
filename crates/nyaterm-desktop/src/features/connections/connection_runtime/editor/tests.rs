use nyaterm_core::{Group, SavedConnection, test_support::TestTempDir};
use nyaterm_store::ConnectionStore;
use serde_json::json;

use super::save_editor_connection;
use crate::features::connections::connection_runtime::helpers::{
    build_saved_connection_from_editor, connection_editor_from_saved,
};
use crate::models::{ConnectionEditorPasswordSource, ConnectionPasswordEdit};

#[test]
fn connection_type_preferences_initialize_protocol_defaults_and_route_narrow_selections() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::ConnectionKindTab;
    use crate::test_support::TestAppCleanup;
    use gpui::TestAppContext;

    let root = TestTempDir::new("nyaterm-preferred-connection-type");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        for (kind, port) in [
            (ConnectionKindTab::Ssh, "22"),
            (ConnectionKindTab::Telnet, "23"),
            (ConnectionKindTab::Rdp, "3389"),
            (ConnectionKindTab::Vnc, "5900"),
            (ConnectionKindTab::Adb, "5555"),
            (ConnectionKindTab::Ftp, "21"),
        ] {
            app.settings.reset_connection_type_layout();
            while app.settings.move_connection_type(kind, false) {}
            let draft = app.new_preferred_connection_editor_state(None, false, cx);
            assert_eq!(draft.kind, kind);
            assert_eq!(draft.port, port);
        }
        let draft = app.new_preferred_connection_editor_state(None, false, cx);
        app.connection_state.begin_editor(draft);
        // These two protocols previously had no narrow-selector event routing.
        for kind in [ConnectionKindTab::Adb, ConnectionKindTab::Ftp] {
            app.on_select_changed("connection-editor-kind", Some(kind.persistence_id()), cx);
            assert_eq!(
                app.connection_state.active_editor_draft().unwrap().kind,
                kind
            );
        }
        app.settings
            .set_connection_type_visible(ConnectionKindTab::Ftp, false);
        assert_eq!(
            app.connection_state.active_editor_draft().unwrap().kind,
            ConnectionKindTab::Ftp
        );
    });
}

fn connection(id: &str, group_id: Option<&str>, sort_order: i32) -> SavedConnection {
    // The older saved format omits timestamps and optional editor metadata.
    serde_json::from_value(json!({
        "id": id, "name": id, "type": "ssh", "host": "example.test",
        "username": "user", "group_id": group_id, "sort_order": sort_order
    }))
    .unwrap()
}

fn edited(connection: SavedConnection) -> SavedConnection {
    let mut editor = connection_editor_from_saved(connection, false);
    editor.description = "Edited configuration".to_string();
    build_saved_connection_from_editor(&editor).unwrap()
}

#[test]
fn docker_relay_switch_survives_edits_without_changing_other_connections() {
    let root = TestTempDir::new("nyaterm-relay-editor");
    let store = ConnectionStore::open(&root).unwrap();
    for id in ["first", "second"] {
        store.save_connection(&connection(id, None, 0)).unwrap();
    }
    for enabled in [true, false] {
        let saved = store.get_connection("first").unwrap().unwrap();
        let mut editor = connection_editor_from_saved(saved, false);
        assert_ne!(editor.docker_relay_enabled, enabled);
        editor.docker_relay_enabled = enabled;
        let built = build_saved_connection_from_editor(&editor).unwrap();
        save_editor_connection(&store, built, None, Some(ConnectionPasswordEdit::Keep)).unwrap();
        assert_eq!(
            store
                .get_connection("first")
                .unwrap()
                .unwrap()
                .extensions
                .docker_relay_enabled(),
            enabled
        );
        assert!(
            !store
                .get_connection("second")
                .unwrap()
                .unwrap()
                .extensions
                .docker_relay_enabled()
        );
    }
}

#[test]
fn telnet_network_settings_survive_edit_save_reload_and_raw_tcp_changes() {
    let root = TestTempDir::new("nyaterm-telnet-network");
    let store = ConnectionStore::open(&root).unwrap();
    let original: SavedConnection = serde_json::from_value(json!({
        "id":"telnet", "name":"Telnet", "type":"telnet", "host":"device.internal",
        "network":{"proxy_id":"proxy", "proxy_jump_id":"jump", "host_key_alias":"retained-alias"}
    }))
    .unwrap();
    store.save_connection(&original).unwrap();
    for raw in [false, true, false] {
        let stored = store.get_connection("telnet").unwrap().unwrap();
        let mut editor = connection_editor_from_saved(stored, false);
        editor.raw_tcp_cli = raw;
        editor.description = "Edited".into();
        let built = build_saved_connection_from_editor(&editor).unwrap();
        assert_eq!(built.network, original.network);
        save_editor_connection(&store, built, None, Some(ConnectionPasswordEdit::Keep)).unwrap();
        let reloaded = store.get_connection("telnet").unwrap().unwrap();
        assert_eq!(reloaded.network, original.network);
        assert!(
            matches!(reloaded.config, nyaterm_core::ConnectionType::Telnet { raw_tcp_cli, .. } if raw_tcp_cli == raw)
        );
    }
    let mut editor =
        connection_editor_from_saved(store.get_connection("telnet").unwrap().unwrap(), false);
    editor.proxy_id = None;
    editor.proxy_jump_id = None;
    editor.host_key_alias = None;
    assert!(
        build_saved_connection_from_editor(&editor)
            .unwrap()
            .network
            .is_none()
    );
}

#[test]
fn saving_mstsc_preserves_stored_authentication_and_unused_options() {
    let root = TestTempDir::new("nyaterm-mstsc-preserve");
    let store = ConnectionStore::open(&root).unwrap();
    for mode in ["password", "future-auth"] {
        let original: SavedConnection = serde_json::from_value(json!({
            "id":"rdp", "name":"RDP", "type":"rdp", "host":"example.test", "backend":"windows",
            "auth":{"mode":mode,"password":"sample","has_password":false,"password_id":"missing"},
            "security":{"certificate_policy":"future-policy"},
            "display":{"width":900,"height":700},
            "clipboard":{"mode":"future-clipboard"}, "reconnect":{"enabled":false,"max_attempts":21}
        }))
        .unwrap();
        store.save_connection(&original).unwrap();
        let previous = store.get_connection("rdp").unwrap().unwrap();
        let mut editor = connection_editor_from_saved(previous.clone(), false);
        editor.rdp_backend = "mstsc".into();
        editor.username.clear();
        editor.name = "External RDP".into();
        let built = build_saved_connection_from_editor(&editor).unwrap();
        save_editor_connection(
            &store,
            built.clone(),
            None,
            Some(ConnectionPasswordEdit::Keep),
        )
        .unwrap();
        let saved = store.get_connection("rdp").unwrap().unwrap();
        assert!(
            saved.auth == previous.auth,
            "hidden authentication must be preserved"
        );
        assert_eq!(saved.config, built.config);
        assert_eq!(saved.name, "External RDP");
    }
}

#[test]
fn editing_middle_connection_preserves_custom_order_after_reloading() {
    for group_id in [None, Some("group")] {
        let root = TestTempDir::new("nyaterm-editor-order");
        let store = ConnectionStore::open(&root).unwrap();
        for (id, order) in [("c", 2), ("b", 8), ("a", 15)] {
            store
                .save_connection(&connection(id, group_id, order))
                .unwrap();
        }
        let built = edited(store.get_connection("b").unwrap().unwrap());
        let sessions =
            save_editor_connection(&store, built, None, Some(ConnectionPasswordEdit::Keep))
                .unwrap();
        assert_eq!(
            sessions
                .connections
                .iter()
                .map(|entry| entry.id.as_str())
                .collect::<Vec<_>>(),
            ["c", "b", "a"]
        );
        drop(store);
        let reopened = ConnectionStore::open(&root).unwrap();
        let connections = reopened.load_sessions().unwrap().connections;
        assert_eq!(
            connections
                .iter()
                .map(|entry| (entry.id.as_str(), entry.sort_order))
                .collect::<Vec<_>>(),
            [("c", 2), ("b", 8), ("a", 15)]
        );
        assert_eq!(
            connections[1].description.as_deref(),
            Some("Edited configuration")
        );
    }
}

#[test]
fn editor_save_preserves_latest_usage_order_and_unexposed_metadata() {
    let root = TestTempDir::new("nyaterm-editor-metadata");
    let store = ConnectionStore::open(&root).unwrap();
    store.save_connection(&connection("b", None, 8)).unwrap();
    let built = edited(store.get_connection("b").unwrap().unwrap());

    // Usage, ordering and monitoring can change while the editor remains open.
    let mut latest = store.get_connection("b").unwrap().unwrap();
    latest.sort_order = 12;
    latest.asset = Some(serde_json::from_value(json!({"os_name": "Linux"})).unwrap());
    let mut raw = serde_json::to_value(latest).unwrap();
    raw["future_metadata"] = json!({"retain": true});
    store
        .save_connection(&serde_json::from_value(raw).unwrap())
        .unwrap();
    store.mark_connection_used("b").unwrap();
    let previous = store.get_connection("b").unwrap().unwrap();
    assert!(previous.last_used_at_ms.is_some());

    save_editor_connection(&store, built, None, Some(ConnectionPasswordEdit::Keep)).unwrap();
    let saved = store.get_connection("b").unwrap().unwrap();
    assert_eq!(saved.sort_order, previous.sort_order);
    assert_eq!(saved.last_used_at_ms, previous.last_used_at_ms);
    assert_eq!(saved.created_at_ms, previous.created_at_ms);
    assert_eq!(saved.asset, previous.asset);
    assert_eq!(saved.extensions, previous.extensions);
    assert_eq!(
        serde_json::to_value(saved).unwrap()["future_metadata"],
        json!({"retain": true})
    );
}

#[test]
fn changing_group_appends_after_destination_siblings_and_preserves_usage() {
    for (source, target) in [
        (Some("source"), Some("target")),
        (None, Some("target")),
        (Some("source"), None),
    ] {
        let root = TestTempDir::new("nyaterm-editor-move");
        let store = ConnectionStore::open(&root).unwrap();
        for (id, group, order) in [
            ("moved", source, 88),
            ("source-peer", source, 99),
            ("first", target, 4),
            ("last", target, 12),
        ] {
            store
                .save_connection(&connection(id, group, order))
                .unwrap();
        }
        store.mark_connection_used("moved").unwrap();
        let previous = store.get_connection("moved").unwrap().unwrap();
        let mut editor = connection_editor_from_saved(previous.clone(), false);
        editor.group_id = target.map(str::to_owned);
        let built = build_saved_connection_from_editor(&editor).unwrap();
        let loaded =
            save_editor_connection(&store, built, None, Some(ConnectionPasswordEdit::Keep))
                .unwrap();
        let destination = loaded
            .connections
            .iter()
            .filter(|entry| entry.group_id.as_deref() == target)
            .collect::<Vec<_>>();
        assert_eq!(
            destination
                .iter()
                .map(|entry| entry.id.as_str())
                .collect::<Vec<_>>(),
            ["first", "last", "moved"]
        );
        assert_eq!(destination[2].sort_order, 13);
        assert_eq!(destination[2].last_used_at_ms, previous.last_used_at_ms);
        assert_eq!(
            store
                .get_connection("source-peer")
                .unwrap()
                .unwrap()
                .sort_order,
            99
        );
    }
}

#[test]
fn new_connection_appends_to_its_group_without_inheriting_usage() {
    for group_id in [None, Some("target")] {
        let root = TestTempDir::new("nyaterm-editor-create");
        let store = ConnectionStore::open(&root).unwrap();
        store
            .save_connection(&connection("existing", group_id, 8))
            .unwrap();
        store
            .save_connection(&connection("unrelated", Some("other"), 100))
            .unwrap();
        let mut editor = connection_editor_from_saved(connection("new", group_id, 0), false);
        editor.id = None;
        let built = build_saved_connection_from_editor(&editor).unwrap();
        let new_id = built.id.clone();
        save_editor_connection(&store, built, None, Some(ConnectionPasswordEdit::Keep)).unwrap();
        let saved = store.get_connection(&new_id).unwrap().unwrap();
        assert_eq!(saved.sort_order, 9);
        assert_eq!(saved.last_used_at_ms, None);
    }
}

#[test]
fn editor_save_into_new_group_starts_at_zero_and_saves_group() {
    for is_new in [false, true] {
        let root = TestTempDir::new("nyaterm-editor-new-group");
        let store = ConnectionStore::open(&root).unwrap();
        let original = connection("connection", None, 8);
        if !is_new {
            store.save_connection(&original).unwrap();
        }
        let group: Group = serde_json::from_value(
            json!({"id": "new-group", "name": "New group", "sort_order": 0}),
        )
        .unwrap();
        let mut editor = connection_editor_from_saved(original, false);
        editor.group_id = Some(group.id.clone());
        if is_new {
            editor.id = None;
        }
        let built = build_saved_connection_from_editor(&editor).unwrap();
        let loaded = save_editor_connection(
            &store,
            built,
            Some(&group),
            Some(ConnectionPasswordEdit::Keep),
        )
        .unwrap();
        assert_eq!(loaded.groups.len(), 1);
        assert_eq!(loaded.groups[0].id, group.id);
        assert_eq!(loaded.connections.len(), 1);
        assert_eq!(loaded.connections[0].group_id.as_deref(), Some("new-group"));
        assert_eq!(loaded.connections[0].sort_order, 0);
    }
}

#[test]
fn password_save_preserves_latest_secret_after_lock_and_round_trips_replace_and_clear() {
    for kind in ["ssh", "telnet", "rdp", "vnc"] {
        let root = TestTempDir::new("nyaterm-single-password-save");
        let store = ConnectionStore::open(&root).unwrap();
        let original: SavedConnection = serde_json::from_value(json!({
            "id": "password", "name": "Password", "type": kind,
            "host": "example.test", "username": "user",
            "auth": {"mode": "password", "password_source": "connection", "password": "old"}
        }))
        .unwrap();
        store.save_connection(&original).unwrap();
        let mut editor =
            connection_editor_from_saved(store.get_connection("password").unwrap().unwrap(), false);
        // A lock releases all plaintext; Keep must fetch the latest database value.
        editor.password = Default::default();
        editor.existing_password = None;
        let mut latest = store.get_connection("password").unwrap().unwrap();
        latest.auth.as_mut().unwrap().password = Some("latest".into());
        store.save_connection(&latest).unwrap();
        let built = build_saved_connection_from_editor(&editor).unwrap();
        save_editor_connection(&store, built, None, Some(ConnectionPasswordEdit::Keep)).unwrap();
        assert_eq!(
            store
                .get_connection("password")
                .unwrap()
                .unwrap()
                .auth
                .unwrap()
                .password
                .as_deref(),
            Some("latest")
        );

        editor.password = " new ".into();
        editor.password_edit = ConnectionPasswordEdit::Replace;
        let built = build_saved_connection_from_editor(&editor).unwrap();
        save_editor_connection(&store, built, None, Some(editor.password_edit)).unwrap();
        assert_eq!(
            store
                .get_connection("password")
                .unwrap()
                .unwrap()
                .auth
                .unwrap()
                .password
                .as_deref(),
            Some(" new ")
        );
        editor.password = Default::default();
        editor.password_edit = ConnectionPasswordEdit::Remove;
        let built = build_saved_connection_from_editor(&editor).unwrap();
        save_editor_connection(&store, built, None, Some(editor.password_edit)).unwrap();
        drop(store);
        let reopened = ConnectionStore::open(&root).unwrap();
        assert!(
            reopened
                .get_connection("password")
                .unwrap()
                .unwrap()
                .auth
                .unwrap()
                .password
                .is_none()
        );
    }
}

#[test]
fn keeping_unreadable_ciphertext_survives_saving_and_reopening() {
    for kind in ["ssh", "telnet", "rdp", "vnc"] {
        let root = TestTempDir::new("nyaterm-editor-unreadable-password");
        let store = ConnectionStore::open(&root).unwrap();
        let original: SavedConnection = serde_json::from_value(json!({
            "id":"locked", "name":"Locked", "type":kind, "host":"example.test", "username":"user",
            "auth":{"mode":"password", "password":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=", "has_password":true}
        }))
        .unwrap();
        store.save_connection(&original).unwrap();
        let mut editor =
            connection_editor_from_saved(store.get_connection("locked").unwrap().unwrap(), false);
        assert!(editor.password.is_empty());
        editor.name = "Renamed".into();
        editor.existing_password = None;
        let built = build_saved_connection_from_editor(&editor).unwrap();
        save_editor_connection(&store, built, None, Some(ConnectionPasswordEdit::Keep)).unwrap();
        drop(store);
        let reopened = ConnectionStore::open(&root).unwrap();
        let saved = reopened.get_connection("locked").unwrap().unwrap();
        assert_eq!(saved.name, "Renamed");
        let auth = saved.auth.unwrap();
        assert!(auth.has_password);
        assert_eq!(
            auth.password.as_deref(),
            Some("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=")
        );
    }
}

#[test]
fn ssh_authentication_tabs_preserve_password_sources_keys_and_agent_settings_after_restart() {
    for auth in [
        json!({"mode":"password", "password":" fixture password "}),
        json!({"mode":"password", "password":"   ", "account_id":"account", "password_source":"connection", "username_source":"connection"}),
        json!({"mode":"password", "account_id":"account", "password_source":"account"}),
        json!({"mode":"password", "password_id":"account"}),
    ] {
        let root = TestTempDir::new("nyaterm-ssh-auth-retention");
        let mut store = ConnectionStore::open(&root).unwrap();
        store.save_password(serde_json::from_value(json!({
            "id":"account", "name":"Fixture account", "username":"account-user", "password":"fixture-account-password"
        })).unwrap()).unwrap();
        let original: SavedConnection = serde_json::from_value(json!({
            "id":"ssh", "name":"SSH", "type":"ssh", "host":"example.test", "username":"user", "auth":auth
        })).unwrap();
        store.save_connection(&original).unwrap();
        let expected_password = original.auth.as_ref().unwrap().password.clone();
        let mut editor =
            connection_editor_from_saved(store.get_connection("ssh").unwrap().unwrap(), false);
        let expected_source = editor.password_source;
        let expected_account = editor.account_id.clone();
        let expected_username_source = editor.username_source;
        let endpoint = nyaterm_core::SshAgentEndpoint::Environment {
            variable: "FIXTURE_SSH_AGENT".into(),
        };
        editor.key_id = Some("fixture-key".into());
        editor.agent_endpoint = endpoint.clone();
        for mode in ["key", "agent", "none", "password", "key", "password"] {
            editor.auth_mode = mode.into();
            let built = build_saved_connection_from_editor(&editor).unwrap();
            let password_edit = (editor.password_source == ConnectionEditorPasswordSource::Direct)
                .then_some(editor.password_edit);
            save_editor_connection(&store, built, None, password_edit).unwrap();
            drop(store);
            store = ConnectionStore::open(&root).unwrap();
            let saved = store.get_connection("ssh").unwrap().unwrap();
            assert_eq!(saved.auth.as_ref().unwrap().mode, mode);
            assert_eq!(saved.auth.as_ref().unwrap().password, expected_password);
            editor = connection_editor_from_saved(saved, false);
            assert_eq!(editor.password_source, expected_source);
            assert_eq!(editor.account_id, expected_account);
            assert_eq!(editor.username_source, expected_username_source);
            assert_eq!(editor.key_id.as_deref(), Some("fixture-key"));
            assert_eq!(editor.agent_endpoint, endpoint);
            if expected_source == ConnectionEditorPasswordSource::Direct {
                assert_eq!(Some(&editor.password), expected_password.as_ref());
            }
        }
        editor.key_id = None;
        let built = build_saved_connection_from_editor(&editor).unwrap();
        save_editor_connection(
            &store,
            built,
            None,
            (expected_source == ConnectionEditorPasswordSource::Direct)
                .then_some(ConnectionPasswordEdit::Keep),
        )
        .unwrap();
        assert!(
            store
                .get_connection("ssh")
                .unwrap()
                .unwrap()
                .auth
                .unwrap()
                .key_id
                .is_none()
        );
    }
}

#[test]
fn inactive_ssh_password_keeps_latest_or_unreadable_secret_and_honors_replace_and_remove() {
    for mode in ["key", "agent", "none"] {
        for unreadable in [false, true] {
            let root = TestTempDir::new("nyaterm-inactive-ssh-password");
            let mut store = ConnectionStore::open(&root).unwrap();
            let mut original: SavedConnection = serde_json::from_value(json!({
                "id":"ssh", "name":"SSH", "type":"ssh", "host":"example.test", "username":"user",
                "auth":{"mode":"password", "password_source":"connection", "password":"fixture-old-password"}
            })).unwrap();
            store.save_connection(&original).unwrap();
            let mut editor =
                connection_editor_from_saved(store.get_connection("ssh").unwrap().unwrap(), false);
            editor.auth_mode = mode.into();
            editor.key_id = Some("fixture-key".into());
            // Model locking after opening the editor and a newer database credential.
            editor.password = Default::default();
            editor.existing_password = None;
            let latest = if unreadable {
                "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="
            } else {
                " fixture-latest-password "
            };
            original.auth.as_mut().unwrap().password = Some(latest.into());
            original.auth.as_mut().unwrap().has_password = unreadable;
            store.save_connection(&original).unwrap();
            let built = build_saved_connection_from_editor(&editor).unwrap();
            save_editor_connection(&store, built, None, Some(ConnectionPasswordEdit::Keep))
                .unwrap();
            drop(store);
            store = ConnectionStore::open(&root).unwrap();
            let saved = store.get_connection("ssh").unwrap().unwrap();
            let auth = saved.auth.unwrap();
            assert_eq!(auth.mode, mode);
            assert_eq!(auth.password.as_deref(), Some(latest));
            assert_eq!(auth.has_password, unreadable);

            editor.password = " fixture-replacement ".into();
            editor.password_edit = ConnectionPasswordEdit::Replace;
            let built = build_saved_connection_from_editor(&editor).unwrap();
            save_editor_connection(&store, built, None, Some(editor.password_edit)).unwrap();
            assert_eq!(
                store
                    .get_connection("ssh")
                    .unwrap()
                    .unwrap()
                    .auth
                    .unwrap()
                    .password
                    .as_deref(),
                Some(" fixture-replacement ")
            );

            editor.password = Default::default();
            editor.password_edit = ConnectionPasswordEdit::Remove;
            let built = build_saved_connection_from_editor(&editor).unwrap();
            save_editor_connection(&store, built, None, Some(editor.password_edit)).unwrap();
            drop(store);
            store = ConnectionStore::open(&root).unwrap();
            let auth = store.get_connection("ssh").unwrap().unwrap().auth.unwrap();
            assert_eq!(auth.mode, mode);
            assert!(auth.password.is_none());
            assert!(!auth.has_password);
            assert_eq!(auth.key_id.as_deref(), Some("fixture-key"));
        }
    }
}

#[test]
fn ssh_compatibility_mode_survives_editor_save_reload_and_profile_changes() {
    let root = TestTempDir::new("nyaterm-ssh-compatibility-editor");
    let store = ConnectionStore::open(&root).unwrap();
    let original = connection("ssh-compatibility", None, 0);
    assert!(!connection_editor_from_saved(original.clone(), false).ssh_compatibility_mode);
    store.save_connection(&original).unwrap();
    for profile in [
        nyaterm_core::SshProfile::Standard,
        nyaterm_core::SshProfile::NetworkDevice,
    ] {
        for enabled in [true, false] {
            let stored = store.get_connection(&original.id).unwrap().unwrap();
            let mut editor = connection_editor_from_saved(stored, false);
            editor.ssh_profile = profile;
            editor.ssh_compatibility_mode = enabled;
            let built = build_saved_connection_from_editor(&editor).unwrap();
            assert_eq!(built.ssh_compatibility_mode, enabled);
            save_editor_connection(&store, built, None, Some(ConnectionPasswordEdit::Keep))
                .unwrap();
            let reloaded = store.get_connection(&original.id).unwrap().unwrap();
            assert_eq!(reloaded.ssh_profile, profile);
            assert_eq!(reloaded.ssh_compatibility_mode, enabled);
            assert_eq!(
                connection_editor_from_saved(reloaded, false).ssh_compatibility_mode,
                enabled
            );
        }
    }
}

#[test]
fn default_editor_loads_each_protocol_and_keeps_its_unsaved_draft() {
    use super::default_session_settings_kind_id;
    use crate::app_shell::{GlobalStateMutation, SharedStateDomain};
    use crate::features::connections::connection_runtime::helpers::build_default_session_settings;
    use crate::features::connections::state::ConnectionFeatureState;
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::ConnectionKindTab;
    use crate::test_support::TestAppCleanup;
    use gpui::TestAppContext;

    let root = TestTempDir::new("nyaterm-default-editor-protocols");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        let kinds = [
            ConnectionKindTab::Ssh,
            ConnectionKindTab::Local,
            ConnectionKindTab::Telnet,
            ConnectionKindTab::Serial,
            ConnectionKindTab::Rdp,
            ConnectionKindTab::Vnc,
            ConnectionKindTab::Adb,
        ];
        let mut catalog = serde_json::Map::new();
        for kind in kinds {
            let mut draft = ConnectionFeatureState::prepare_editor_kind(
                app.new_connection_editor_state(None, false),
                kind,
            );
            draft.defaults_mode = true;
            draft.recording = Some(nyaterm_core::ConnectionRecordingSettings {
                auto_start: Some(true),
                ..Default::default()
            });
            let built = build_default_session_settings(&draft).unwrap();
            catalog.insert(
                default_session_settings_kind_id(kind).into(),
                serde_json::to_value(built).unwrap(),
            );
        }
        app.process_state.update(cx, |state, cx| {
            let mut snapshot = state.snapshot().clone();
            snapshot.default_session_settings = Some(catalog.into());
            state.mutate(
                GlobalStateMutation::ReplaceSnapshot {
                    snapshot: Box::new(snapshot),
                    domain: SharedStateDomain::Settings,
                },
                cx,
            );
        });
        let mut initial = app.new_connection_editor_state(None, false);
        initial.defaults_mode = true;
        app.apply_default_session_settings(&mut initial, cx);
        app.connection_state.begin_editor(initial);
        for kind in kinds {
            app.set_connection_editor_kind(kind, cx);
            let mut draft = app.connection_state.active_editor_draft().unwrap();
            assert_eq!(draft.kind, kind);
            assert_eq!(
                draft.recording.as_ref().unwrap().auto_start,
                Some(true),
                "{kind:?}"
            );
            draft.recording.as_mut().unwrap().auto_start = Some(false);
            app.connection_state.replace_editor_kind(draft);
        }
        for kind in kinds {
            app.set_connection_editor_kind(kind, cx);
            assert_eq!(
                app.connection_state
                    .active_editor_draft()
                    .unwrap()
                    .recording
                    .unwrap()
                    .auto_start,
                Some(false)
            );
        }
        app.connection_state.close_editor();
    });
}

#[test]
fn rdp_backend_round_trips_into_reopened_defaults_and_new_connections() {
    use crate::features::connections::connection_runtime::helpers::{
        apply_session_defaults, build_default_session_settings,
    };

    let original: SavedConnection = serde_json::from_value(json!({
        "id": "rdp", "name": "RDP", "type": "rdp", "host": "example.test",
        "username": "root", "auth": {"mode": "password"}
    }))
    .unwrap();
    let fresh = connection_editor_from_saved(original, false);
    assert_eq!(fresh.rdp_backend, "builtin");
    for backend in ["windows", "mstsc", "builtin"] {
        let mut draft = fresh.clone();
        draft.defaults_mode = true;
        draft.rdp_backend = backend.into();
        draft.normalize_rdp_backend_settings();
        let saved = build_default_session_settings(&draft).unwrap();
        let value = serde_json::to_value(saved).unwrap();
        let defaults = connection_editor_from_saved(serde_json::from_value(value).unwrap(), false);
        for defaults_mode in [true, false] {
            let mut editor = fresh.clone();
            editor.defaults_mode = defaults_mode;
            apply_session_defaults(&defaults, &mut editor);
            assert_eq!(editor.rdp_backend, backend, "defaults_mode={defaults_mode}");
        }
    }
}

#[test]
fn inherited_agent_all_policy_requires_fresh_consent_for_defaults_and_connections() {
    use crate::features::connections::connection_runtime::helpers::apply_session_defaults;
    use nyaterm_core::SshAgentForwardingPolicy;
    let mut defaults = connection_editor_from_saved(connection("defaults", None, 0), false);
    defaults.agent_forwarding_config.enabled = true;
    defaults.agent_forwarding_config.policy = SshAgentForwardingPolicy::All;
    defaults.agent_allow_all_confirmed = true;
    for defaults_mode in [false, true] {
        let mut draft = connection_editor_from_saved(connection("new", None, 0), false);
        draft.defaults_mode = defaults_mode;
        apply_session_defaults(&defaults, &mut draft);
        assert!(draft.agent_forwarding_config.enabled);
        assert!(matches!(
            draft.agent_forwarding_config.policy,
            SshAgentForwardingPolicy::All
        ));
        assert!(!draft.agent_allow_all_confirmed);
    }
}

#[test]
fn saving_defaults_with_inactive_agent_all_opens_confirmation_before_submitting() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::TestAppCleanup;
    use gpui::TestAppContext;
    use nyaterm_ui::NyaDialogWindowExt as _;
    let root = TestTempDir::new("nyaterm-default-agent-confirmation");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        let mut draft = app.new_connection_editor_state(None, false);
        draft.defaults_mode = true;
        app.connection_state.begin_editor(draft.clone());
        draft.agent_forwarding_config.enabled = true;
        draft.agent_forwarding_config.policy = nyaterm_core::SshAgentForwardingPolicy::All;
        app.connection_state.replace_editor_kind(draft);
        app.set_connection_editor_kind(crate::models::ConnectionKindTab::Telnet, cx);
    });
    app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
    let host = gpui::AppContext::new(&mut cx, |_| gpui::EmptyView);
    let (_, ref mut cx) =
        cx.add_window_view(move |window, cx| nyaterm_ui::nya_root(host, window, cx));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| app.save_connection_editor(window, cx));
        assert!(window.has_active_nya_dialog(cx));
        assert!(!app.read(cx).connection_state.editor_save_in_flight());
        assert_eq!(
            app.read(cx)
                .connection_state
                .active_editor_draft()
                .unwrap()
                .kind,
            crate::models::ConnectionKindTab::Ssh
        );
        assert!(
            app.read(cx)
                .process_state
                .read(cx)
                .snapshot()
                .default_session_settings
                .is_none()
        );
    });
}

#[test]
fn new_protocol_inherits_identity_once_and_preserves_each_protocol_draft() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::{ConnectionEditorField, ConnectionKindTab};
    use crate::test_support::TestAppCleanup;
    let root = TestTempDir::new("nyaterm-new-protocol-identity");
    let mut cx = gpui::TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        let mut initial = app.new_connection_editor_state(Some("group".into()), false);
        initial.name = "Shared identity".into();
        let original_name = initial.name.as_ptr();
        initial.host = "server.example".into();
        initial.username = "operator".into();
        initial.description = "description".into();
        initial.tags = vec!["tag".into()];
        initial.pending_group_name = Some("New group".into());
        initial.password = "synthetic-test-password".into();
        app.connection_state.begin_editor(initial);
        app.set_connection_editor_kind(ConnectionKindTab::Telnet, cx);
        let telnet = app.connection_state.active_editor_draft().unwrap();
        assert_eq!(telnet.name, "Shared identity");
        assert_eq!(telnet.host, "server.example");
        assert_eq!(telnet.username, "operator");
        assert_eq!(telnet.pending_group_name.as_deref(), Some("New group"));
        assert_eq!(telnet.port, "23");
        assert!(telnet.password.is_empty());
        app.connection_state
            .set_editor_field_text(ConnectionEditorField::Name, "Telnet name".into());
        app.set_connection_editor_kind(ConnectionKindTab::Ssh, cx);
        assert_eq!(
            app.connection_state
                .editor_draft_ref()
                .unwrap()
                .name
                .as_ptr(),
            original_name
        );
        assert_eq!(
            app.connection_state.active_editor_draft().unwrap().name,
            "Shared identity"
        );
        app.connection_state
            .set_editor_field_text(ConnectionEditorField::Port, "2022".into());
        app.set_connection_editor_kind(ConnectionKindTab::Rdp, cx);
        assert_eq!(
            app.connection_state.active_editor_draft().unwrap().port,
            "2022"
        );
        app.set_connection_editor_kind(ConnectionKindTab::Telnet, cx);
        assert_eq!(
            app.connection_state.active_editor_draft().unwrap().name,
            "Telnet name"
        );
        app.connection_state.close_editor();
    });
}

/// Device and baud changes preserve the name in both the draft and input.
#[test]
fn serial_device_and_baud_changes_preserve_the_name_input() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::{ConnectionEditorField, ConnectionEditorSelect, ConnectionKindTab};
    use crate::test_support::TestAppCleanup;
    let root = TestTempDir::new("nyaterm-serial-title");
    let mut cx = gpui::TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        let draft = app.new_connection_editor_state(None, false);
        app.connection_state.begin_editor(draft);
        app.connection_state.build_editor_fields(cx);
        app.set_connection_editor_kind(ConnectionKindTab::Serial, cx);
        let initial_name = app.connection_state.active_editor_draft().unwrap().name;
        app.set_connection_editor_select_value(
            ConnectionEditorSelect::SerialPort,
            Some("COM9"),
            cx,
        );
        assert_eq!(
            app.connection_state.active_editor_draft().unwrap().name,
            initial_name
        );
        // The input retains the initial name.
        assert_eq!(
            app.connection_state.editor_fields()[&ConnectionEditorField::Name]
                .read(cx)
                .value(cx),
            initial_name
        );
        // The baud popover also preserves both values.
        app.set_connection_editor_baud_rate("921600".to_string(), cx);
        assert_eq!(
            app.connection_state.active_editor_draft().unwrap().name,
            initial_name
        );
        assert_eq!(
            app.connection_state.editor_fields()[&ConnectionEditorField::Name]
                .read(cx)
                .value(cx),
            initial_name
        );
        app.connection_state.close_editor();
    });
}

#[test]
fn default_session_changes_ignore_navigation_and_freeze_while_saving() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::{ConnectionEditorSection, ConnectionKindTab};
    use crate::test_support::TestAppCleanup;
    let root = TestTempDir::new("nyaterm-default-session-dirty");
    let mut cx = gpui::TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        let mut draft = app.new_connection_editor_state(None, false);
        draft.defaults_mode = true;
        app.connection_state.begin_editor(draft);
        app.connection_state
            .select_editor_section(ConnectionEditorSection::Terminal);
        app.set_connection_editor_kind(ConnectionKindTab::Telnet, cx);
        assert!(app.connection_state.modified_default_drafts().is_empty());
        app.connection_state.set_editor_select_value(
            crate::models::ConnectionEditorSelect::Encoding,
            Some("GBK".into()),
        );
        app.set_connection_editor_kind(ConnectionKindTab::Ssh, cx);
        app.connection_state.set_editor_select_value(
            crate::models::ConnectionEditorSelect::Encoding,
            Some("UTF-8".into()),
        );
        let changed = app.connection_state.modified_default_drafts();
        assert_eq!(changed.len(), 2);
        assert_eq!(changed[0].kind, ConnectionKindTab::Ssh);
        assert_eq!(changed[1].kind, ConnectionKindTab::Telnet);
        let generation = app.connection_state.begin_editor_save().unwrap();
        app.set_connection_editor_kind(ConnectionKindTab::Rdp, cx);
        app.connection_state.set_editor_select_value(
            crate::models::ConnectionEditorSelect::Encoding,
            Some("late edit".into()),
        );
        let active = app.connection_state.active_editor_draft().unwrap();
        assert_eq!(active.kind, ConnectionKindTab::Ssh);
        assert_eq!(active.encoding, "UTF-8");
        app.connection_state.finish_editor_save_request(generation);
        assert_eq!(app.connection_state.modified_default_drafts().len(), 2);
        app.connection_state.close_editor();
    });
}

#[test]
fn network_defaults_include_every_protocol_with_a_route_page() {
    use crate::features::connections::connection_runtime::helpers::{
        apply_session_defaults, build_default_session_settings,
    };
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::{ConnectionEditorSection, ConnectionEditorSelect, ConnectionKindTab};
    use crate::test_support::TestAppCleanup;
    let root = TestTempDir::new("nyaterm-default-routes");
    let mut cx = gpui::TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        let mut draft = app.new_connection_editor_state(None, false);
        draft.defaults_mode = true;
        app.connection_state.begin_editor(draft);
        let mut count = 0;
        for kind in ConnectionKindTab::ALL {
            if !ConnectionEditorSection::for_kind(kind, true)
                .contains(&ConnectionEditorSection::Network)
            {
                continue;
            }
            count += 1;
            app.set_connection_editor_kind(kind, cx);
            app.connection_state
                .set_editor_select_value(ConnectionEditorSelect::ProxyJump, Some("gateway".into()));
        }
        let changed = app.connection_state.modified_default_drafts();
        assert_eq!(changed.len(), count);
        for draft in changed {
            let saved = build_default_session_settings(&draft)
                .unwrap_or_else(|err| panic!("{:?} {err:?}", draft.kind));
            let defaults = connection_editor_from_saved(saved, false);
            let mut fresh = app.new_connection_editor_state(None, false);
            fresh.kind = draft.kind;
            apply_session_defaults(&defaults, &mut fresh);
            assert_eq!(
                fresh.proxy_jump_id.as_deref(),
                Some("gateway"),
                "{:?}",
                draft.kind
            );
        }
    });
}

#[test]
fn saving_defaults_reveals_an_invalid_inactive_protocol_without_submitting() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::{ConnectionEditorField, ConnectionKindTab};
    use crate::test_support::TestAppCleanup;
    let root = TestTempDir::new("nyaterm-default-hidden-invalid");
    let mut cx = gpui::TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        let mut draft = app.new_connection_editor_state(None, false);
        draft.defaults_mode = true;
        app.connection_state.begin_editor(draft);
        app.connection_state.build_editor_fields(cx);
        app.connection_state.set_editor_field_text(
            ConnectionEditorField::SftpShellDetectionTimeout,
            "invalid".into(),
        );
        app.set_connection_editor_kind(ConnectionKindTab::Telnet, cx);
        app.connection_state.set_editor_select_value(
            crate::models::ConnectionEditorSelect::Encoding,
            Some("GBK".into()),
        );
    });
    let host = gpui::AppContext::new(&mut cx, |_| gpui::EmptyView);
    let (_, ref mut cx) =
        cx.add_window_view(move |window, cx| nyaterm_ui::nya_root(host, window, cx));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.save_connection_editor(window, cx);
            assert_eq!(
                app.connection_state.active_editor_draft().unwrap().kind,
                ConnectionKindTab::Ssh
            );
            assert!(!app.connection_state.editor_save_in_flight());
            assert_eq!(app.connection_state.modified_default_drafts().len(), 2);
            app.connection_state.close_editor();
        });
    });
}

#[test]
fn saving_default_sessions_persists_all_modified_protocols_before_closing() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::{ConnectionEditorSelect, ConnectionKindTab};
    use crate::test_support::TestAppCleanup;
    let root = TestTempDir::new("nyaterm-default-save-all");
    let mut cx = gpui::TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    let store = app.update(&mut cx, |app, cx| {
        let mut draft = app.new_connection_editor_state(None, false);
        draft.defaults_mode = true;
        app.connection_state.begin_editor(draft);
        app.connection_state
            .set_editor_select_value(ConnectionEditorSelect::Encoding, Some("UTF-8".into()));
        app.set_connection_editor_kind(ConnectionKindTab::Telnet, cx);
        app.connection_state
            .set_editor_select_value(ConnectionEditorSelect::Encoding, Some("GBK".into()));
        // Local terminals persist their payload as `local_terminal` while the
        // catalog key stays `local`; saving them must not be rejected.
        app.set_connection_editor_kind(ConnectionKindTab::Local, cx);
        app.connection_state
            .set_editor_select_value(ConnectionEditorSelect::Encoding, Some("ISO-8859-1".into()));
        app.store_blocking_client()
    });
    let host = gpui::AppContext::new(&mut cx, |_| gpui::EmptyView);
    let (_, ref mut cx) =
        cx.add_window_view(move |window, cx| nyaterm_ui::nya_root(host, window, cx));
    cx.update(|window, cx| app.update(cx, |app, cx| app.save_connection_editor(window, cx)));
    // The worker barrier makes the persistence result available before pumping GPUI.
    let saved = store
        .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
            store.load_default_session_settings()
        })
        .unwrap()
        .unwrap();
    assert_eq!(saved["ssh"]["encoding"], "UTF-8");
    assert_eq!(saved["telnet"]["encoding"], "GBK");
    assert_eq!(saved["local"]["type"], "local_terminal");
    assert_eq!(saved["local"]["encoding"], "ISO-8859-1");
    cx.run_until_parked();
    assert!(app.read_with(cx, |app, _| {
        app.connection_state.active_editor_draft().is_none()
    }));
}

#[test]
fn open_new_connection_after_save_applies_only_to_new_connections() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::TestAppCleanup;
    let root = TestTempDir::new("nyaterm-open-new-connection");
    let mut cx = gpui::TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, _| {
        // Explicit entry points keep working, and editing an existing
        // connection never starts it after the preference is enabled.
        assert!(!app.connection_editor_connect_after_save(None, false));
        assert!(app.connection_editor_connect_after_save(None, true));
        assert!(!app.connection_editor_connect_after_save(Some("saved"), false));
        assert!(app.connection_editor_connect_after_save(Some("saved"), true));

        let mut settings = app.settings.summary().clone();
        settings.open_new_connection_after_save = true;
        app.settings.replace_summary(settings);

        assert!(app.connection_editor_connect_after_save(None, false));
        assert!(app.connection_editor_connect_after_save(None, true));
        assert!(!app.connection_editor_connect_after_save(Some("saved"), false));
    });
}

#[test]
fn connection_test_slot_is_generation_scoped_and_cancelled_on_close() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::TestAppCleanup;

    let root = TestTempDir::new("nyaterm-connection-test-slot");
    let mut cx = gpui::TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        let draft = app.new_preferred_connection_editor_state(None, false, cx);
        app.connection_state.begin_editor(draft);
        let (generation, attempt) = app
            .connection_state
            .begin_editor_test()
            .expect("an open draft can be tested");
        assert!(app.connection_state.editor_test_in_flight());
        assert!(
            app.connection_state.begin_editor_test().is_none(),
            "only one test may run at a time"
        );

        app.connection_state.cancel_editor_test();
        assert!(attempt.is_cancelled());
        assert!(!app.connection_state.editor_test_in_flight());
        assert!(
            !app.connection_state.finish_editor_test(generation),
            "a cancelled generation cannot publish a late result"
        );
    });
}

#[test]
fn explicit_adb_discovery_is_scoped_to_the_android_editor_tab() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::ConnectionKindTab;
    use crate::test_support::TestAppCleanup;
    use gpui::TestAppContext;

    let root = TestTempDir::new("nyaterm-android-discovery-lease");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        // Nothing consumes discovery before an Android tab or view exists.
        assert!(!app.android_discovery_needed(cx));
        assert!(!app.android.holds_discovery());

        let draft = app.new_preferred_connection_editor_state(None, false, cx);
        app.connection_state.begin_editor(draft);
        app.connection_state.set_editor_kind(ConnectionKindTab::Ssh);
        app.sync_android_discovery(cx);
        assert!(!app.android.holds_discovery());

        // The new Android editor must allow choosing MTP before installing ADB.
        let installed_component = app.plugins.native_launch_fixture.take();
        app.connection_state.set_editor_kind(ConnectionKindTab::Adb);
        app.prepare_android_editor_tracker(cx);
        app.sync_android_discovery(cx);
        assert!(!app.android.holds_discovery());
        // Explicit ADB refresh acquires discovery while this editor is visible.
        app.plugins.native_launch_fixture = installed_component;
        app.prepare_android_tracker(cx);
        app.sync_android_discovery(cx);
        assert!(app.android.holds_discovery());

        // Switching the tab away releases it, so adb does not outlive the tab.
        app.connection_state.set_editor_kind(ConnectionKindTab::Ssh);
        app.sync_android_discovery(cx);
        assert!(!app.android.holds_discovery());

        // Closing the editor is the other exit.
        app.connection_state.set_editor_kind(ConnectionKindTab::Adb);
        app.prepare_android_tracker(cx);
        app.sync_android_discovery(cx);
        assert!(app.android.holds_discovery());
        app.close_connection_editor(cx);
        assert!(!app.android_discovery_needed(cx));
        assert!(!app.android.holds_discovery());
    });
}

#[test]
fn discovery_without_a_tracker_is_restarted_after_a_release() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::TestAppCleanup;
    use gpui::TestAppContext;

    let root = TestTempDir::new("nyaterm-android-tracker-restart");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, _cx| {
        // Nothing consumes discovery, so nothing may start a tracker.
        assert!(!app.android.holds_discovery());
        assert!(!app.android_needs_tracker());

        // A consumer without an editor tab (a saved connection opening a view)
        // still needs a tracker of its own.
        app.android.sync_discovery(true);
        assert!(app.android.holds_discovery());
        assert!(!app.android.tracker.is_active());
        assert!(app.android_needs_tracker());

        // Releasing stops it; a later consumer must be able to start it again.
        app.android.sync_discovery(false);
        assert!(!app.android_needs_tracker());
        app.android.sync_discovery(true);
        assert!(app.android_needs_tracker());
    });
}

#[test]
fn mosh_editor_save_preserves_credentials_settings_and_unknown_extensions() {
    let original: SavedConnection = serde_json::from_value(serde_json::json!({
        "id":"mosh", "name":"Mosh", "type":"mosh", "host":"example.test",
        "username":"alice", "port":2222,
        "mosh":{"server_path":"/opt/mosh-server", "udp_port_start":60100,
            "udp_port_end":60105, "prediction":"never", "future":42},
        "auth":{"mode":"password", "password":"fixture-password"},
        "future_top_level":true
    }))
    .unwrap();
    let root = TestTempDir::new("nyaterm-mosh-editor");
    let store = ConnectionStore::open(&root).unwrap();
    store.save_connection(&original).unwrap();
    let mut editor = connection_editor_from_saved(original, false);
    assert_eq!(editor.kind, crate::models::ConnectionKindTab::Mosh);
    assert_eq!(editor.mosh.port_start, "60100");
    editor.mosh.udp_host = "udp.example.test".into();
    let saved = build_saved_connection_from_editor(&editor).unwrap();
    assert!(
        matches!(&saved.config, nyaterm_core::ConnectionType::Mosh { port: 2222, mosh, .. }
        if mosh.udp_host == "udp.example.test")
    );
    save_editor_connection(&store, saved, None, Some(ConnectionPasswordEdit::Keep)).unwrap();
    let saved = store.get_connection("mosh").unwrap().unwrap();
    let value = serde_json::to_value(&saved).unwrap();
    assert_eq!(value["mosh"]["future"], 42);
    assert_eq!(value["future_top_level"], true);
    let reopened = connection_editor_from_saved(saved, false);
    assert_eq!(reopened.password, "fixture-password");
    assert_eq!(reopened.mosh, editor.mosh);
    editor.mosh.port_end = "60000".into();
    assert!(matches!(
        build_saved_connection_from_editor(&editor),
        Err(crate::features::connections::connection_runtime::helpers::ConnectionEditorValidationError::MoshInvalid(_))
    ));
}

#[test]
fn et_editor_save_preserves_credentials_settings_and_unknown_extensions() {
    let original: SavedConnection = serde_json::from_value(serde_json::json!({
        "id":"et", "name":"Et", "type":"et", "host":"example.test",
        "username":"alice", "port":2222,
        "et":{"server_path":"/opt/etterminal", "tcp_port":2023, "future":42},
        "auth":{"mode":"password", "password":"fixture-password"},
        "future_top_level":true
    }))
    .unwrap();
    let root = TestTempDir::new("nyaterm-et-editor");
    let store = ConnectionStore::open(&root).unwrap();
    store.save_connection(&original).unwrap();
    let mut editor = connection_editor_from_saved(original, false);
    assert_eq!(editor.kind, crate::models::ConnectionKindTab::Et);
    assert_eq!(editor.et.tcp_port, "2023");
    editor.et.tcp_host = "et.example.test".into();
    let saved = build_saved_connection_from_editor(&editor).unwrap();
    assert!(
        matches!(&saved.config, nyaterm_core::ConnectionType::Et { port: 2222, et, .. }
        if et.tcp_host == "et.example.test")
    );
    save_editor_connection(&store, saved, None, Some(ConnectionPasswordEdit::Keep)).unwrap();
    let saved = store.get_connection("et").unwrap().unwrap();
    let value = serde_json::to_value(&saved).unwrap();
    assert_eq!(value["et"]["future"], 42);
    assert_eq!(value["future_top_level"], true);
    let reopened = connection_editor_from_saved(saved, false);
    assert_eq!(reopened.password, "fixture-password");
    assert_eq!(reopened.et, editor.et);
    editor.et.tcp_port = "0".into();
    assert!(matches!(
        build_saved_connection_from_editor(&editor),
        Err(crate::features::connections::connection_runtime::helpers::ConnectionEditorValidationError::EtInvalid(_))
    ));
}

#[test]
fn browser_connection_stores_a_normalized_address_and_its_open_mode() {
    let root = TestTempDir::new("nyaterm-browser-round-trip");
    let store = ConnectionStore::open(&root).unwrap();
    // A stored connection can carry a value written by any build, so the editor
    // reads the raw string and only normalizes what it writes back.
    let original: SavedConnection = serde_json::from_value(json!({
        "id":"web", "name":"ESXi", "type":"browser",
        "url":"https://esxi.lan:8443/ui", "open_mode":"external"
    }))
    .unwrap();
    store.save_connection(&original).unwrap();
    let mut editor =
        connection_editor_from_saved(store.get_connection("web").unwrap().unwrap(), false);
    assert_eq!(editor.browser_url, "https://esxi.lan:8443/ui");
    assert_eq!(editor.browser_open_mode, "external");

    // A bare host is what a user actually types; the scheme is added on save and
    // the path after it survives untouched.
    editor.browser_url = "esxi.lan/ui".into();
    editor.browser_open_mode = nyaterm_core::browser::BrowserOpenMode::STORED_EMBEDDED.into();
    let saved = build_saved_connection_from_editor(&editor).unwrap();
    let stored_url = saved.config.browser_url().unwrap().to_string();
    assert_eq!(stored_url, "https://esxi.lan/ui");
    save_editor_connection(&store, saved, None, Some(ConnectionPasswordEdit::Keep)).unwrap();

    let reopened =
        connection_editor_from_saved(store.get_connection("web").unwrap().unwrap(), false);
    assert_eq!(reopened.browser_url, "https://esxi.lan/ui");
    assert_eq!(reopened.browser_open_mode, "embedded");
}

#[test]
fn browser_network_settings_survive_edit_save_reload() {
    let root = TestTempDir::new("nyaterm-browser-network");
    let store = ConnectionStore::open(&root).unwrap();
    // A browser connection shares the same network block as the other
    // connection types, so an imported or synced proxy reference must not be
    // dropped when the connection is edited.
    let original: SavedConnection = serde_json::from_value(json!({
        "id":"web", "name":"BMC", "type":"browser",
        "url":"https://bmc.internal",
        "network":{"proxy_id":"proxy", "proxy_jump_id":"jump", "host_key_alias":"retained-alias"}
    }))
    .unwrap();
    store.save_connection(&original).unwrap();
    let editor = connection_editor_from_saved(store.get_connection("web").unwrap().unwrap(), false);
    assert_eq!(editor.proxy_id.as_deref(), Some("proxy"));
    let built = build_saved_connection_from_editor(&editor).unwrap();
    assert_eq!(built.network, original.network);
    save_editor_connection(&store, built, None, Some(ConnectionPasswordEdit::Keep)).unwrap();
    let reloaded = store.get_connection("web").unwrap().unwrap();
    assert_eq!(reloaded.network, original.network);
}

#[test]
fn browser_connection_rejects_an_address_it_could_not_open() {
    let editor_source: SavedConnection = serde_json::from_value(json!({
        "id":"web", "name":"Web", "type":"browser", "url":"https://example.com"
    }))
    .unwrap();
    for (candidate, reason) in [
        ("", "URL is empty"),
        ("javascript:alert(1)", "scheme `javascript` is not allowed"),
        ("https://user:pass@example.com", "url embeds credentials"),
    ] {
        let mut editor = connection_editor_from_saved(editor_source.clone(), false);
        editor.browser_url = candidate.into();
        match build_saved_connection_from_editor(&editor) {
            Err(crate::features::connections::connection_runtime::helpers::ConnectionEditorValidationError::BrowserUrl(message)) => {
                assert!(
                    message.to_lowercase().contains(&reason.to_lowercase()),
                    "{candidate:?} produced {message:?}"
                );
            }
            other => panic!("{candidate:?} was accepted: {other:?}"),
        }
    }
}

#[test]
fn local_post_login_validates_and_round_trips_legacy_and_disabled_connections() {
    let root = TestTempDir::new("nyaterm-local-post-login");
    let store = ConnectionStore::open(&root).unwrap();
    let legacy: SavedConnection = serde_json::from_value(json!({
        "id":"local", "name":"Local", "type":"local_terminal","shell_path":"/bin/sh"
    }))
    .unwrap();
    let mut draft = connection_editor_from_saved(legacy, false);
    assert!(
        build_saved_connection_from_editor(&draft)
            .unwrap()
            .post_login
            .is_none()
    );
    draft.post_login_enabled = true;
    draft.post_login_command = "  ".into();
    assert!(build_saved_connection_from_editor(&draft).is_err());
    draft.post_login_command = r"echo first\r\pecho second".into();
    draft.post_login_interpret_escapes = true;
    for invalid in ["60001", "-1", "invalid"] {
        draft.post_login_delay_ms = invalid.into();
        assert!(build_saved_connection_from_editor(&draft).is_err());
    }
    for (enabled, delay) in [(true, "0"), (true, "60000"), (false, "750")] {
        draft.post_login_enabled = enabled;
        draft.post_login_delay_ms = delay.into();
        let saved = build_saved_connection_from_editor(&draft).unwrap();
        store.save_connection(&saved).unwrap();
        draft =
            connection_editor_from_saved(store.get_connection("local").unwrap().unwrap(), false);
        assert_eq!(draft.post_login_enabled, enabled);
        assert_eq!(draft.post_login_delay_ms, delay);
        assert!(draft.post_login_interpret_escapes);
        assert_eq!(draft.post_login_command, r"echo first\r\pecho second");
    }
}

#[test]
fn disabling_master_post_login_switch_deactivates_interactive_rules_without_losing_steps() {
    let legacy: SavedConnection = serde_json::from_value(json!({
        "id": "interactive-ssh",
        "name": "Interactive SSH",
        "type": "ssh",
        "host": "example.test",
        "username": "root"
    }))
    .unwrap();
    let mut draft = connection_editor_from_saved(legacy, false);
    draft.post_login_enabled = true;
    draft.post_login_interactive_enabled = true;
    draft.post_login_steps = vec![nyaterm_core::PostLoginStep {
        candidates: vec![nyaterm_core::PostLoginCandidate {
            match_mode: nyaterm_core::PostLoginMatchMode::Text,
            pattern: "$ ".into(),
            send: nyaterm_core::PostLoginSend::Literal("sudo -i".into()),
            append_enter: true,
            interpret_escapes: true,
        }],
        timeout_ms: 15_000,
        optional: true,
    }];

    let active_saved = build_saved_connection_from_editor(&draft).unwrap();
    let active_post_login = active_saved.post_login.as_ref().unwrap();
    assert!(!active_post_login.enabled);
    assert!(active_post_login.interactive_enabled);
    assert_eq!(active_post_login.steps.len(), 1);

    // Turning off the master switch must deactivate interactive execution on
    // save while preserving the configured steps for re-enabling later.
    draft.post_login_enabled = false;
    let disabled_saved = build_saved_connection_from_editor(&draft).unwrap();
    let disabled_post_login = disabled_saved.post_login.as_ref().unwrap();
    assert!(!disabled_post_login.enabled);
    assert!(!disabled_post_login.interactive_enabled);
    assert_eq!(disabled_post_login.steps.len(), 1);

    let reopened = connection_editor_from_saved(disabled_saved, false);
    assert!(!reopened.post_login_enabled);
    assert!(reopened.post_login_interactive_enabled);
    assert_eq!(reopened.post_login_steps.len(), 1);
}
