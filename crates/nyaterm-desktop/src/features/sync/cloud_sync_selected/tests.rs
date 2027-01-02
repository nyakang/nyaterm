use super::{apply_and_publish, destination, preview};
use crate::test_support::{TestConfigDir, blocking_test_store};
use nyaterm_core::sync_schema::selection::{CloudSyncCategory, CloudSyncSelection};
use nyaterm_core::{CloudSyncError, CloudSyncSettings, LocalCloudSyncOptions, SavedConnection};
use nyaterm_store::{StoreBlockingClient, StoreConfig, StoreDomain, StoreRuntime};
use serde_json::json;
use uuid::Uuid;

fn setup(
    dir: &TestConfigDir,
    remote: &TestConfigDir,
) -> (
    StoreBlockingClient,
    CloudSyncSettings,
    LocalCloudSyncOptions,
) {
    let (_, store, settings, options) = setup_runtime(dir, remote);
    (store, settings, options)
}

fn setup_runtime(
    dir: &TestConfigDir,
    remote: &TestConfigDir,
) -> (
    StoreRuntime,
    StoreBlockingClient,
    CloudSyncSettings,
    LocalCloudSyncOptions,
) {
    let runtime = StoreRuntime::spawn(StoreConfig {
        config_dir: dir.path().join("config"),
        portable_key_path: None,
    })
    .unwrap();
    let store = runtime.blocking_client();
    let mut selection = CloudSyncSelection::default();
    selection.set(CloudSyncCategory::Credentials, true);
    let settings = CloudSyncSettings {
        enabled: true,
        provider: "local_directory".into(),
        remote_root: "space".into(),
        selection,
        ..Default::default()
    };
    let saved = settings.clone();
    store
        .request_fn(StoreDomain::CloudSync, move |store| {
            store.save_master_password(Some("password"))?;
            store.save_cloud_sync_settings(saved)
        })
        .unwrap();
    let options = LocalCloudSyncOptions {
        config_dir: dir.path().into(),
        portable_key_path: None,
        remote_dir: remote.path().into(),
        remote_root: settings.remote_root.clone(),
        device_id: Uuid::new_v4().to_string(),
        device_name: None,
        app_version: env!("CARGO_PKG_VERSION").into(),
        master_password: "password".into(),
        enabled: true,
    };
    (runtime, store, settings, options)
}

fn sync(
    store: &StoreBlockingClient,
    settings: &CloudSyncSettings,
    options: &LocalCloudSyncOptions,
) {
    let control = Default::default();
    let preview = preview(store, settings, options, &control).unwrap();
    let report = apply_and_publish(store, settings, options, preview, &control).unwrap();
    assert!(report.verified, "{:?}", report.publication_error);
}

#[test]
fn selected_sync_round_trips_basic_and_secret_data_and_retains_disabled_local_edits() {
    let remote = TestConfigDir::new("nyaterm-selected-remote");
    let source_dir = TestConfigDir::new("nyaterm-selected-source");
    let target_dir = TestConfigDir::new("nyaterm-selected-target");
    let (source, settings, options) = setup(&source_dir, &remote);
    let (target, mut target_settings, target_options) = setup(&target_dir, &remote);
    source.request_fn(StoreDomain::CloudSync, |store| {
        let connection: SavedConnection = serde_json::from_value(json!({"id":"server", "name":"Server", "type":"ssh", "host":"example.test", "port":22, "username":"root"}))?;
        store.save_connection(&connection)?;
        store.save_password(serde_json::from_value(json!({"id":"account", "name":"Shared account", "password":"fixture-secret"}))?)?;
        Ok(())
    }).unwrap();
    sync(&source, &settings, &options);
    sync(&target, &target_settings, &target_options);
    let received = target
        .request_fn(StoreDomain::CloudSync, |store| {
            store.get_connection("server")
        })
        .unwrap()
        .unwrap();
    assert_eq!(received.name, "Server");
    let key = destination(&target_settings, &target_options);
    assert!(
        target
            .request_fn(StoreDomain::CloudSync, move |store| Ok(store
                .load_selected_replica(&key, "password")?
                .unwrap()
                .0
                .secret_objects
                .values()
                .any(|object| object.reference.resource.id == "account")))
            .unwrap()
    );
    target_settings
        .selection
        .set(CloudSyncCategory::Connections, false);
    let saved = target_settings.clone();
    target
        .request_fn(StoreDomain::CloudSync, move |store| {
            store.save_cloud_sync_settings(saved)?;
            let mut connection = store.get_connection("server")?.unwrap();
            connection.name = "Offline edit".into();
            store.save_connection(&connection)
        })
        .unwrap();
    sync(&target, &target_settings, &target_options);
    sync(&source, &settings, &options);
    assert_eq!(
        source
            .request_fn(StoreDomain::CloudSync, |store| store
                .get_connection("server"))
            .unwrap()
            .unwrap()
            .name,
        "Server"
    );
    assert_eq!(
        target
            .request_fn(StoreDomain::CloudSync, |store| store
                .get_connection("server"))
            .unwrap()
            .unwrap()
            .name,
        "Offline edit"
    );
}

#[test]
fn all_categories_off_never_constructs_an_invalid_remote_adapter() {
    let dir = TestConfigDir::new("nyaterm-selected-disabled");
    let remote = TestConfigDir::new("nyaterm-selected-disabled-remote");
    let (store, mut settings, options) = setup(&dir, &remote);
    settings.provider = "s3".into();
    for category in CloudSyncCategory::ALL {
        settings.selection.set(category, false);
    }
    assert!(matches!(
        preview(&store, &settings, &options, &Default::default()),
        Err(CloudSyncError::Disabled)
    ));
}

#[test]
fn rotation_can_resume_after_restart_and_preserves_closed_categories() {
    let remote = TestConfigDir::new("nyaterm-selected-rotation-remote");
    let dir = TestConfigDir::new("nyaterm-selected-rotation");
    let (runtime, store, mut settings, options) = setup_runtime(&dir, &remote);
    store
        .request_fn(StoreDomain::CloudSync, |store| {
            store.save_password(serde_json::from_value(
                json!({"id":"account", "name":"Account", "password":"fixture-secret"}),
            )?)?;
            Ok(())
        })
        .unwrap();
    sync(&store, &settings, &options);
    let prepared = preview(&store, &settings, &options, &Default::default()).unwrap();
    let mut target_options = options.clone();
    target_options.remote_root = "space/rotation-fixture".into();
    let target_key = destination(&settings, &target_options);
    let stage = store
        .request_fn(StoreDomain::CloudSync, move |store| {
            store.stage_selected_password_rotation(
                prepared.apply,
                "next-password",
                &target_key,
                "space/rotation-fixture",
            )
        })
        .unwrap();
    let original = stage
        .publications
        .iter()
        .map(|p| p.pending.bytes.clone())
        .collect::<Vec<_>>();
    runtime.close_blocking().unwrap();
    drop(store);
    let store = blocking_test_store(dir.path());
    let source_key = destination(&settings, &options);
    let key = source_key.clone();
    assert!(
        store
            .request_fn(StoreDomain::CloudSync, move |store| store
                .load_selected_password_rotation(&key, "wrong-next-password"))
            .unwrap()
            .is_none()
    );
    let key = source_key.clone();
    let resumed = store
        .request_fn(StoreDomain::CloudSync, move |store| {
            store.load_selected_password_rotation(&key, "next-password")
        })
        .unwrap()
        .unwrap();
    assert!(
        original
            == resumed
                .publications
                .iter()
                .map(|p| p.pending.bytes.clone())
                .collect::<Vec<_>>()
    );
    assert_eq!(resumed.ticket, stage.ticket);
    assert!(
        store
            .request_fn(StoreDomain::CloudSync, |store| Ok(store
                .load_cloud_sync_master_password()?
                .unwrap()
                .expose_secret()
                == "password"))
            .unwrap()
    );
    // A failed upload must retain the old password and the exact staging ticket.
    std::fs::write(remote.path().join("space/rotation-fixture"), b"blocked").unwrap();
    assert!(
        super::rotate_password(
            &store,
            &settings,
            &options,
            "next-password".into(),
            &Default::default()
        )
        .is_err()
    );
    std::fs::remove_file(remote.path().join("space/rotation-fixture")).unwrap();
    let rotated = super::rotate_password(
        &store,
        &settings,
        &options,
        "next-password".into(),
        &Default::default(),
    )
    .unwrap();
    assert_eq!(rotated.remote_root, "space/rotation-fixture");
    let old_key = source_key;
    assert!(
        store
            .request_fn(StoreDomain::CloudSync, move |store| {
                store.load_selected_view(
                    &old_key,
                    "next-password",
                    &CloudSyncSelection::default(),
                    nyaterm_core::sync_schema::keybindings::KeybindingPlatform::Linux,
                )
            })
            .is_err()
    );
    target_options.master_password = "next-password".into();
    sync(&store, &rotated, &target_options);
    settings = rotated;
    for category in CloudSyncCategory::ALL {
        settings.selection.set(category, false);
    }
    let saved = settings.clone();
    store
        .request_fn(StoreDomain::CloudSync, move |store| {
            store.save_cloud_sync_settings(saved)
        })
        .unwrap();
    let rotated_again = super::rotate_password(
        &store,
        &settings,
        &target_options,
        "third-password".into(),
        &Default::default(),
    )
    .unwrap();
    let mut third = target_options.clone();
    third.remote_root = rotated_again.remote_root.clone();
    third.master_password = "third-password".into();
    let key = destination(&rotated_again, &third);
    assert!(
        store
            .request_fn(StoreDomain::CloudSync, move |store| Ok(store
                .load_selected_replica(&key, "third-password")?
                .unwrap()
                .0
                .secret_objects
                .values()
                .any(|object| object.reference.resource.id == "account")))
            .unwrap()
    );
}

#[test]
fn closed_category_reopens_with_conflict_instead_of_overwriting_remote_edit() {
    let remote = TestConfigDir::new("nyaterm-selected-reopen-remote");
    let a_dir = TestConfigDir::new("nyaterm-selected-reopen-a");
    let b_dir = TestConfigDir::new("nyaterm-selected-reopen-b");
    let (a, settings, options) = setup(&a_dir, &remote);
    let (b, mut b_settings, b_options) = setup(&b_dir, &remote);
    a.request_fn(StoreDomain::CloudSync, |store| store.save_connection(&serde_json::from_value(json!({"id":"server", "name":"Initial", "type":"ssh", "host":"example.test", "port":22, "username":"root"}))?)).unwrap();
    sync(&a, &settings, &options);
    sync(&b, &b_settings, &b_options);
    sync(&a, &settings, &options);
    b_settings
        .selection
        .set(CloudSyncCategory::Connections, false);
    let saved = b_settings.clone();
    b.request_fn(StoreDomain::CloudSync, move |store| {
        store.save_cloud_sync_settings(saved)?;
        let mut connection = store.get_connection("server")?.unwrap();
        connection.name = "Local edit".into();
        store.save_connection(&connection)
    })
    .unwrap();
    a.request_fn(StoreDomain::CloudSync, |store| {
        let mut connection = store.get_connection("server")?.unwrap();
        connection.name = "Remote edit".into();
        store.save_connection(&connection)
    })
    .unwrap();
    sync(&a, &settings, &options);
    sync(&b, &b_settings, &b_options);
    b_settings
        .selection
        .set(CloudSyncCategory::Connections, true);
    let saved = b_settings.clone();
    b.request_fn(StoreDomain::CloudSync, move |store| {
        store.save_cloud_sync_settings(saved)
    })
    .unwrap();
    let mut prepared = preview(&b, &b_settings, &b_options, &Default::default()).unwrap();
    let summary = prepared.summary();
    assert!(
        summary
            .conflicts
            .iter()
            .any(|conflict| conflict.field.ends_with(" / name"))
    );
    let decisions = summary
        .conflicts
        .iter()
        .map(|conflict| (conflict.index, conflict.local_candidate.unwrap()))
        .collect::<Vec<_>>();
    prepared.resolve_batch(&b, "password", &decisions).unwrap();
    assert!(prepared.summary().conflicts.is_empty());
    let report =
        apply_and_publish(&b, &b_settings, &b_options, prepared, &Default::default()).unwrap();
    assert!(report.verified, "{:?}", report.publication_error);
    sync(&a, &settings, &options);
    assert_eq!(
        a.request_fn(StoreDomain::CloudSync, |store| store
            .get_connection("server"))
            .unwrap()
            .unwrap()
            .name,
        "Local edit"
    );
}

mod publication;

#[test]
fn browser_upgrade_requires_a_new_preview_and_never_exports_browser_passwords() {
    let remote = TestConfigDir::new("nyaterm-browser-sync-remote");
    let source_dir = TestConfigDir::new("nyaterm-browser-sync-source");
    let target_dir = TestConfigDir::new("nyaterm-browser-sync-target");
    let (source, settings, options) = setup(&source_dir, &remote);
    let (target, target_settings, target_options) = setup(&target_dir, &remote);
    sync(&source, &settings, &options);
    assert!(
        !preview(&source, &settings, &options, &Default::default())
            .unwrap()
            .migration
    );
    source.request_fn(StoreDomain::CloudSync, |store| {
        let connection: SavedConnection = serde_json::from_value(json!({
            "id":"browser", "name":"Console", "type":"browser", "url":"https://example.test/", "username":"admin",
            "allow_invalid_certificates":true, "auth":{"mode":"password","password":" browser-local-secret "}
        }))?;
        store.save_connection(&connection)
    }).unwrap();
    let upgrade = preview(&source, &settings, &options, &Default::default()).unwrap();
    assert!(upgrade.migration);
    assert!(upgrade.summary().browser_upgrade);
    let report =
        apply_and_publish(&source, &settings, &options, upgrade, &Default::default()).unwrap();
    assert!(report.verified, "{:?}", report.publication_error);
    assert!(
        std::fs::read_dir(source_dir.path())
            .unwrap()
            .flatten()
            .any(|entry| entry
                .file_name()
                .to_string_lossy()
                .starts_with("cloud-sync-selection-safety-"))
    );
    sync(&target, &target_settings, &target_options);
    target
        .request_fn(StoreDomain::CloudSync, |store| {
            let connection = store.get_connection("browser")?.unwrap();
            assert_eq!(
                connection.config.browser_url(),
                Some("https://example.test/")
            );
            assert!(!connection.config.browser_allow_invalid_certificates());
            assert!(
                connection
                    .auth
                    .as_ref()
                    .is_none_or(|auth| !auth.has_password && auth.password.is_none())
            );
            Ok(())
        })
        .unwrap();
    assert!(
        !preview(&source, &settings, &options, &Default::default())
            .unwrap()
            .migration
    );
    source
        .request_fn(StoreDomain::CloudSync, |store| {
            store.delete_connection("browser")
        })
        .unwrap();
    sync(&source, &settings, &options);
    let key = destination(&settings, &options);
    source
        .request_fn(StoreDomain::CloudSync, move |store| {
            let (record, _) = store.load_selected_replica(&key, "password")?.unwrap();
            assert_eq!(record.state.publication(false).unwrap().schema, 6);
            Ok(())
        })
        .unwrap();
}

#[test]
fn macro_selected_sync_preserves_opt_out_and_rejects_stale_preview_atomically() {
    use nyaterm_core::terminal_macro::{MacroStep, TerminalMacro};
    let remote = TestConfigDir::new("nyaterm-macro-selected-remote");
    let a_dir = TestConfigDir::new("nyaterm-macro-selected-a");
    let b_dir = TestConfigDir::new("nyaterm-macro-selected-b");
    let (a, settings, options) = setup(&a_dir, &remote);
    let (b, mut b_settings, b_options) = setup(&b_dir, &remote);
    assert!(settings.selection.enabled(CloudSyncCategory::Commands));
    a.request_fn(StoreDomain::Commands, |store| {
        let mut document = TerminalMacro::new("macro".into(), "Original".into());
        document.steps.push(
            MacroStep::SendText {
                text_mode: nyaterm_core::terminal_macro::MacroTextMode::Template,
                text: "macro-fixture".into(),
                enter: true,
            }
            .value(),
        );
        store.upsert_terminal_macro(document, None).map(|_| ())
    })
    .unwrap();
    sync(&a, &settings, &options);
    b_settings.selection.set(CloudSyncCategory::Commands, false);
    let saved = b_settings.clone();
    b.request_fn(StoreDomain::CloudSync, move |store| {
        store.save_cloud_sync_settings(saved)
    })
    .unwrap();
    sync(&b, &b_settings, &b_options);
    assert!(
        b.request_fn(StoreDomain::Commands, |store| store.load_terminal_macros())
            .unwrap()
            .macros
            .is_empty()
    );
    b_settings.selection.set(CloudSyncCategory::Commands, true);
    let saved = b_settings.clone();
    b.request_fn(StoreDomain::CloudSync, move |store| {
        store.save_cloud_sync_settings(saved)
    })
    .unwrap();
    sync(&b, &b_settings, &b_options);
    assert_eq!(
        b.request_fn(StoreDomain::Commands, |store| store.load_terminal_macros())
            .unwrap()
            .macros[0]
            .name,
        "Original"
    );
    a.request_fn(StoreDomain::Commands, |store| {
        let old = store.load_terminal_macros()?.macros.remove(0);
        let mut changed = old.clone();
        changed.name = "Remote edit".into();
        store.upsert_terminal_macro(changed, Some(&old)).map(|_| ())
    })
    .unwrap();
    sync(&a, &settings, &options);
    let control = Default::default();
    let pending = preview(&b, &b_settings, &b_options, &control).unwrap();
    b.request_fn(StoreDomain::Commands, |store| {
        let old = store.load_terminal_macros()?.macros.remove(0);
        let mut changed = old.clone();
        changed.name = "Local edit".into();
        store.upsert_terminal_macro(changed, Some(&old)).map(|_| ())
    })
    .unwrap();
    assert!(apply_and_publish(&b, &b_settings, &b_options, pending, &control).is_err());
    assert_eq!(
        b.request_fn(StoreDomain::Commands, |store| store.load_terminal_macros())
            .unwrap()
            .macros[0]
            .name,
        "Local edit"
    );
    let mut pending = preview(&b, &b_settings, &b_options, &Default::default()).unwrap();
    assert_eq!(pending.macros.as_ref().unwrap().plan.conflicts.len(), 1);
    let summary = pending.presentation.conflicts.last().unwrap();
    let choice = summary
        .choices
        .iter()
        .position(|value| value.contains("Remote edit"))
        .unwrap();
    let index = summary.index;
    pending
        .resolve_batch(
            &b,
            b_options.master_password.expose_secret(),
            &[(index, choice)],
        )
        .unwrap();
    let report =
        apply_and_publish(&b, &b_settings, &b_options, pending, &Default::default()).unwrap();
    assert!(report.verified);
    assert_eq!(
        b.request_fn(StoreDomain::Commands, |store| store.load_terminal_macros())
            .unwrap()
            .macros[0]
            .name,
        "Remote edit"
    );
}

#[test]
fn macro_password_rotation_publishes_readable_history_to_the_new_destination() {
    use nyaterm_core::terminal_macro::{MacroStep, TerminalMacro};
    let remote = TestConfigDir::new("nyaterm-macro-rotation-remote");
    let dir = TestConfigDir::new("nyaterm-macro-rotation-source");
    let (store, settings, options) = setup(&dir, &remote);
    store
        .request_fn(StoreDomain::Commands, |store| {
            let mut document = TerminalMacro::new("macro".into(), "Rotated".into());
            document
                .steps
                .push(MacroStep::Delay { milliseconds: 100 }.value());
            store.upsert_terminal_macro(document, None).map(|_| ())
        })
        .unwrap();
    sync(&store, &settings, &options);
    let rotated = super::rotation::rotate_password(
        &store,
        &settings,
        &options,
        "next-password".into(),
        &Default::default(),
    )
    .unwrap();
    let mut rotated_options = options.clone();
    rotated_options.remote_root = rotated.remote_root.clone();
    rotated_options.master_password = "next-password".into();
    let key = destination(&rotated, &rotated_options);
    let preview = super::macros::preview(
        &store,
        &rotated,
        &rotated_options,
        &key,
        &Default::default(),
    )
    .unwrap();
    assert!(!preview.signature.is_empty());
    assert_eq!(preview.plan.catalog().unwrap().macros[0].name, "Rotated");
    let mut wrong = rotated_options;
    wrong.master_password = "password".into();
    assert!(super::macros::preview(&store, &rotated, &wrong, &key, &Default::default()).is_err());
}

#[test]
fn protocol4_macro_selected_sync_round_trip_is_not_blocked_as_legacy_writing() {
    use nyaterm_core::terminal_macro::{MacroStep, TerminalMacro};
    let remote = TestConfigDir::new("nyaterm-macro-protocol4-remote");
    let a_dir = TestConfigDir::new("nyaterm-macro-protocol4-a");
    let b_dir = TestConfigDir::new("nyaterm-macro-protocol4-b");
    let (a, mut settings, options) = setup(&a_dir, &remote);
    let (b, mut b_settings, b_options) = setup(&b_dir, &remote);
    // Users who opted into the current protocol before the version selector
    // was removed keep `protocol_version: 4` in their persisted settings.
    // Their selected sync must not be rejected as legacy writing.
    settings.protocol_version = 4;
    let saved = settings.clone();
    a.request_fn(StoreDomain::CloudSync, move |store| {
        store.save_cloud_sync_settings(saved)
    })
    .unwrap();
    b_settings.protocol_version = 4;
    let saved = b_settings.clone();
    b.request_fn(StoreDomain::CloudSync, move |store| {
        store.save_cloud_sync_settings(saved)
    })
    .unwrap();
    assert!(settings.selection.enabled(CloudSyncCategory::Commands));
    a.request_fn(StoreDomain::Commands, |store| {
        let mut document = TerminalMacro::new("macro".into(), "Original".into());
        document.steps.push(
            MacroStep::SendText {
                text_mode: nyaterm_core::terminal_macro::MacroTextMode::Template,
                text: "protocol4-fixture".into(),
                enter: true,
            }
            .value(),
        );
        store.upsert_terminal_macro(document, None).map(|_| ())
    })
    .unwrap();
    sync(&a, &settings, &options);
    sync(&b, &b_settings, &b_options);
    assert_eq!(
        b.request_fn(StoreDomain::Commands, |store| store.load_terminal_macros())
            .unwrap()
            .macros[0]
            .name,
        "Original"
    );
}

#[test]
fn manual_check_requires_an_acknowledged_publication_even_without_local_apply_changes() {
    let remote = TestConfigDir::new("nyaterm-selected-check-remote");
    let dir = TestConfigDir::new("nyaterm-selected-check");
    let (store, settings, options) = setup(&dir, &remote);
    let check = || preview(&store, &settings, &options, &Default::default()).unwrap();
    assert!(!check().up_to_date());
    sync(&store, &settings, &options);
    assert!(check().up_to_date());
    store.request_fn(StoreDomain::CloudSync, |store| {
        let connection: SavedConnection = serde_json::from_value(json!({"id":"test","name":"Server","type":"ssh","host":"example.test","port":22,"username":"root"}))?;
        store.save_connection(&connection)
    }).unwrap();
    let changed = check();
    assert!(changed.apply.plan.effective == changed.apply.plan.expected_local.values);
    assert!(!changed.up_to_date());
    sync(&store, &settings, &options);
    assert!(check().up_to_date());
    store
        .request_fn(StoreDomain::CloudSync, |store| {
            store.save_password(serde_json::from_value(
                json!({"id":"account", "name":"Shared account", "password":"fixture-secret"}),
            )?)
        })
        .unwrap();
    sync(&store, &settings, &options);
    assert!(check().up_to_date());
    let extensions = remote.path().join("space/sync/extensions");
    std::fs::rename(&extensions, remote.path().join("offline")).unwrap();
    assert!(!check().up_to_date());
}

#[test]
fn first_restore_is_read_only_until_a_real_local_edit() {
    let a = TestConfigDir::new("nyaterm-selected-restore-source");
    let b = TestConfigDir::new("nyaterm-selected-restore-target");
    let remote = TestConfigDir::new("nyaterm-selected-restore-remote");
    let (source, mut settings, oa) = setup(&a, &remote);
    let (runtime, target, _, ob) = setup_runtime(&b, &remote);
    let server = crate::http::cloud_sync::CloudStorageFixture::storage();
    settings.provider = "s3".into();
    settings.s3 = server.s3();
    for category in CloudSyncCategory::ALL {
        settings.selection.set(category, category.default_enabled());
    }
    for store in [&source, &target] {
        let settings = settings.clone();
        store
            .request_fn(StoreDomain::CloudSync, move |s| {
                s.save_cloud_sync_settings(settings)
            })
            .unwrap();
    }
    source.request_fn(StoreDomain::CloudSync, |s| {
        s.save_connection(&serde_json::from_value(json!({"id":"host","type":"ssh","name":"Server","username":"a","host":"example.test","port":22}))?)
    }).unwrap();
    sync(&source, &settings, &oa);
    let control = Default::default();
    server.requests.lock().unwrap().clear();
    let check = || preview(&target, &settings, &ob, &control).unwrap();
    let incoming = check();
    assert!(
        incoming.summary().can_restore,
        "local edits {}",
        incoming.summary().local_edits
    );
    let signature = incoming.signature.clone();
    let result = super::apply_reviewed(&target, &settings, &ob, incoming, &control, true).unwrap();
    assert!(result.restored && !result.published);
    runtime.close_blocking().unwrap();
    drop(target);
    let target = blocking_test_store(b.path());
    let check = || preview(&target, &settings, &ob, &control).unwrap();
    assert_eq!(check().signature, signature);
    assert!(check().up_to_date());
    assert!(
        !apply_and_publish(&target, &settings, &ob, check(), &control)
            .unwrap()
            .published
    );
    assert_eq!(check().signature, signature);
    assert!(!server.requests.lock().unwrap().is_empty());
    for request in server.requests.lock().unwrap().iter() {
        assert!(
            matches!(request.method.as_str(), "GET" | "HEAD"),
            "unexpected {}",
            request.method
        );
    }
    target
        .request_fn(StoreDomain::CloudSync, |s| {
            let mut c = s.get_connection("host")?.unwrap();
            c.name = "Edited".into();
            s.save_connection(&c)
        })
        .unwrap();
    assert!(!check().up_to_date());
    sync(&target, &settings, &ob);
    assert_ne!(check().signature, signature);
}
