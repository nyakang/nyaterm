use gpui::{AppContext as _, Entity, TestAppContext};
use nyaterm_core::models::workspace_layout::{BaseLayoutMode, WorkspaceLayoutProfiles};
use nyaterm_core::{
    AppRuntime, RuntimeMode, WorkspaceId, WorkspaceRestoreManifest, WorkspaceRestoreState,
};
use nyaterm_store::{ConnectionStore, LoadBootstrap, StoreConfig, StoreDomain, StoreRuntime};

use crate::app_shell::{AppShellStartup, DesktopController};
use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
use crate::features::NyaTermApp;
use crate::features::settings::{SettingsPersistenceDomain, SettingsSaveKind};
use crate::features::test_support::app_with_visible_local_session;
use crate::models::{BottomPanelMode, NavItem};
use crate::test_support::{TestAppCleanup, TestConfigDir};

fn app_from_store(
    cx: &mut TestAppContext,
    root: &std::path::Path,
    store: &StoreRuntime,
) -> Entity<NyaTermApp> {
    let runtime = AppRuntime::from_parts_for_test(
        RuntimeMode::Portable,
        root.into(),
        root.join("config"),
        root.join("logs"),
        root.join("cache"),
        None,
    );
    let stores = UiStoreHandles {
        startup_restore: cx.new(|_| StartupRestoreStore::default()),
        overlays: cx.new(|_| OverlayStore::default()),
    };
    cx.new(|cx| NyaTermApp::new_with_test_store(runtime, stores, store, cx))
}

#[test]
fn encrypted_backup_restores_legacy_layout_and_profiles_through_refresh_and_restart() {
    for with_profiles in [false, true] {
        let source_root = TestConfigDir::new("nyaterm-backup-layout-source");
        let target_root = TestConfigDir::new("nyaterm-backup-layout-target");
        let source = ConnectionStore::open(source_root.path()).unwrap();
        let mut settings = source.load_app_settings_summary().unwrap();
        settings.ui_left_panel_width = 355;
        settings.ui_right_panel_width = 455;
        settings.ui_active_left_panel = Some("notes".into());
        settings.ui_left_panel_collapsed = false;
        settings.ui_quick_cmd_visible = true;
        settings.ui_quick_cmd_view_mode = "tile".into();
        settings.ui_activity_bar_left_top = vec!["notes".into(), "connections".into()];
        source.save_ui_layout_settings(&settings).unwrap();
        source.save_quick_command_ui_settings(&settings).unwrap();
        let mut manifest = source.load_workspace_restore_manifest().unwrap();
        // A 2.0.9-style workspace has the legacy panel fields and no profiles.
        let ui = &mut manifest.workspaces[0].ui;
        if with_profiles {
            let mut profiles = WorkspaceLayoutProfiles::from_legacy(ui, &settings);
            profiles.active_mode = BaseLayoutMode::Compact;
            profiles.compact.panels.left_panel_width = 277;
            profiles.compact.activity_bar.left_top = vec!["connections".into(), "notes".into()];
            ui.layout_profiles = Some(profiles);
        }
        source.save_workspace_restore_manifest(&manifest).unwrap();
        let backup = source_root.join("layout.nya");
        source
            .export_encrypted_portable_snapshot_from_open_store(
                &backup,
                "fixture",
                if with_profiles { "2.1.0" } else { "2.0.9" },
                "fixture-password",
            )
            .unwrap();

        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let runtime = StoreRuntime::spawn(StoreConfig {
            config_dir: target_root.join("config"),
            portable_key_path: None,
        })
        .unwrap();
        let app = app_from_store(&mut cx, target_root.path(), &runtime);
        let (lease, store, stale_generation) = app.update(&mut cx, |app, cx| {
            // A new installation need not have any workspace IDs from the backup.
            app.workspace_id = WorkspaceId::new();
            app.shell.set_left_panel_width_for_test(600.);
            app.toggle_workspace_focus(cx);
            app.begin_settings_draft(cx);
            let (generation, _) = app
                .settings
                .queue_persistence(SettingsPersistenceDomain::UiLayout)
                .unwrap();
            assert!(
                app.settings
                    .queue_persistence(SettingsPersistenceDomain::UiLayout)
                    .is_none()
            );
            let lease = app
                .begin_configuration_replacement("settings.closeActiveSessionBeforeImport", cx)
                .unwrap();
            lease.begin_backup_layout_restore(app.workspace_id);
            (lease, app.store_blocking_client(), generation)
        });
        lease.require_refresh();
        let worker = lease.clone();
        store
            .request_mutation_fn(StoreDomain::Settings, move |database| {
                database.import_encrypted_portable_snapshot_into_open_store(
                    &backup,
                    "fixture-password",
                )?;
                worker.backup_layout_imported(
                    database.load_app_settings_summary()?,
                    database.load_workspace_restore_manifest()?,
                );
                Ok(())
            })
            .unwrap();
        app.update(&mut cx, |app, cx| {
            // A resize during replacement must not submit a stale layout write.
            app.queue_settings_save(SettingsSaveKind::UiLayout, cx);
            app.refresh_configuration_replacement(lease, cx);
        });
        let imported_manifest = store
            .request_fn(StoreDomain::Settings, |database| {
                database.load_workspace_restore_manifest()
            })
            .unwrap();
        assert_eq!(imported_manifest.workspaces.len(), 1);
        assert_eq!(imported_manifest.workspaces[0].id, WorkspaceId::legacy());
        let gate = app.update(&mut cx, |app, _| {
            app.cloud_sync.operations.replacement_gate().clone()
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while gate.block_reason().is_some() {
            assert!(
                std::time::Instant::now() < deadline,
                "backup refresh completed"
            );
            cx.run_until_parked();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let expected_width = if with_profiles { 277. } else { 355. };
        let snapshot = app.update(&mut cx, |app, _| {
            assert_eq!(app.shell.left_panel_width(), expected_width);
            assert_eq!(app.shell.right_panel_width(), 455.);
            assert_eq!(app.shell.active_left_panel(), Some(NavItem::Notes));
            assert!(!app.workspace_focus_active());
            assert!(!app.settings_draft_dirty());
            let saved_order = app
                .shell
                .activity_bar_layout()
                .left_top
                .iter()
                .filter(|id| matches!(id.as_str(), "notes" | "connections"))
                .map(String::as_str)
                .collect::<Vec<_>>();
            assert_eq!(
                saved_order,
                if with_profiles {
                    vec!["connections", "notes"]
                } else {
                    vec!["notes", "connections"]
                }
            );
            assert_eq!(
                app.workspace_layout_mode(),
                if with_profiles {
                    BaseLayoutMode::Compact
                } else {
                    BaseLayoutMode::Standard
                }
            );
            if with_profiles {
                assert_eq!(app.shell.bottom_panel_mode(), BottomPanelMode::Hidden);
                assert_eq!(
                    app.workspace_layout_profile(BaseLayoutMode::Standard)
                        .panels
                        .left_panel_width,
                    355
                );
            }
            let completion = app.settings.finish_persistence(
                SettingsPersistenceDomain::UiLayout,
                stale_generation,
                true,
            );
            assert!(!completion.apply_result);
            assert!(completion.next.is_none());
            app.capture_workspace_close_snapshot()
        });
        let id = snapshot.workspace_id;
        store
            .request_fn(StoreDomain::Shutdown, move |database| {
                let mut manifest = database.load_workspace_restore_manifest()?;
                let mut workspace = WorkspaceRestoreState::empty(id);
                snapshot.apply_to(&mut workspace);
                manifest.workspaces.push(workspace);
                manifest.most_recent_workspace_id = Some(id);
                database.save_workspace_restore_manifest(&manifest)
            })
            .unwrap();
        let bootstrap = store.request(0, LoadBootstrap).unwrap().outcome.unwrap();
        let restored = bootstrap.workspace_restore.most_recent().unwrap();
        assert_eq!(restored.ui.left_panel_width, expected_width as u32);
        assert_eq!(restored.ui.right_panel_width, 455);
        let restored_profiles = restored.ui.layout_profiles.as_ref().unwrap();
        assert_eq!(restored_profiles.standard.panels.left_panel_width, 355);
        // Recreate the view from persisted data, as on the next application launch.
        let restarted = app_from_store(&mut cx, target_root.path(), &runtime);
        restarted.update(&mut cx, |app, _| {
            assert_eq!(app.shell.left_panel_width(), expected_width);
            assert_eq!(app.shell.active_left_panel(), Some(NavItem::Notes));
        });
    }
}

#[test]
fn controller_backup_refresh_restores_matching_windows_without_copying_over_unrelated_layouts() {
    let root = TestConfigDir::new("nyaterm-backup-layout-controller");
    let runtime = AppRuntime::from_parts_for_test(
        RuntimeMode::Portable,
        root.path().into(),
        root.join("config"),
        root.join("logs"),
        root.join("cache"),
        None,
    );
    let startup = AppShellStartup::prepare(&runtime);
    let store = startup.shared_store_runtime().unwrap();
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let controller = cx.new(|cx| DesktopController::new(runtime, startup, cx));
    let origin = app_from_store(&mut cx, root.path(), &store);
    let matching = app_from_store(&mut cx, root.path(), &store);
    let unrelated = app_from_store(&mut cx, root.path(), &store);
    let operations = cx.read(|cx| controller.read(cx).sync_operations());
    let mut ids = Vec::new();
    for app in [&origin, &matching, &unrelated] {
        let id = WorkspaceId::new();
        ids.push(id);
        app.update(&mut cx, |app, _| {
            app.workspace_id = id;
            app.desktop_controller = Some(controller.downgrade());
            app.cloud_sync.operations = operations.clone();
            app.shell.set_left_panel_width_for_test(600.);
            app.persist_ui_layout();
        });
        controller.update(&mut cx, |controller, cx| {
            controller.attach_configuration_test_window(id, app.clone(), cx)
        });
    }
    let mut workspace = WorkspaceRestoreState::empty(ids[1]);
    workspace.ui.left_panel_width = 370;
    let manifest = WorkspaceRestoreManifest::single(workspace);
    let lease = origin.update(&mut cx, |app, cx| {
        let lease = app
            .begin_configuration_replacement("settings.closeActiveSessionBeforeImport", cx)
            .unwrap();
        lease.begin_backup_layout_restore(app.workspace_id);
        lease.require_refresh();
        lease
    });
    let worker = lease.clone();
    store
        .blocking_client()
        .request_fn(StoreDomain::Settings, move |database| {
            database.save_workspace_restore_manifest(&manifest)?;
            worker.backup_layout_imported(database.load_app_settings_summary()?, manifest);
            Ok(())
        })
        .unwrap();
    // Simulate a failed post-commit refresh, then a close before the retry.
    drop(lease);
    let (save, snapshot) = origin.update(&mut cx, |app, _| {
        (
            app.submit_shutdown_persistence(true).unwrap(),
            app.capture_workspace_close_snapshot(),
        )
    });
    futures::executor::block_on(save).outcome.unwrap();
    let save = controller.update(&mut cx, |controller, cx| {
        controller
            .submit_process_restore_snapshot(ids[0], snapshot, None, cx)
            .unwrap()
    });
    futures::executor::block_on(save).outcome.unwrap();
    let saved = store
        .blocking_client()
        .request_fn(StoreDomain::Settings, |database| {
            database.load_workspace_restore_manifest()
        })
        .unwrap();
    assert_eq!(saved.workspaces.len(), 1);
    assert_eq!(saved.most_recent().unwrap().id, ids[1]);
    assert_eq!(saved.workspaces[0].ui.left_panel_width, 370);
    let lease = operations.replacement_gate().try_recover().unwrap();
    controller.update(&mut cx, |controller, cx| {
        controller.refresh_after_configuration_replacement(lease, cx)
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while operations.replacement_gate().block_reason().is_some() {
        assert!(
            std::time::Instant::now() < deadline,
            "all windows refreshed"
        );
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    for (app, expected) in [(&origin, 370.), (&matching, 370.), (&unrelated, 600.)] {
        app.update(&mut cx, |app, _| {
            assert_eq!(app.shell.left_panel_width(), expected)
        });
    }
}

#[test]
fn ordinary_refresh_keeps_window_layout_and_import_keeps_future_profile_documents() {
    let root = TestConfigDir::new("nyaterm-backup-layout-future");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    let raw = serde_json::json!({"version": 100, "future": {"panels": [1, 2, 3]}});
    app.update(&mut cx, |app, cx| {
        app.shell.set_left_panel_width_for_test(510.);
        app.persist_ui_layout();
        let snapshot = app
            .store_blocking_client()
            .request(0, LoadBootstrap)
            .unwrap()
            .outcome
            .unwrap();
        app.apply_store_refresh(snapshot, cx);
        assert_eq!(app.shell.left_panel_width(), 510.);
        let lease = app
            .begin_configuration_replacement("settings.closeActiveSessionBeforeImport", cx)
            .unwrap();
        lease.begin_backup_layout_restore(app.workspace_id);
        let mut workspace = WorkspaceRestoreState::empty(app.workspace_id);
        workspace.ui.left_panel_width = 390;
        workspace.ui.layout_profiles = Some(serde_json::from_value(raw.clone()).unwrap());
        lease.backup_layout_imported(
            app.settings.summary().clone(),
            WorkspaceRestoreManifest::single(workspace),
        );
        app.restore_imported_workspace_layout(&lease, cx);
        assert_eq!(app.shell.left_panel_width(), 390.);
        assert_eq!(
            serde_json::to_value(app.capture_workspace_ui_state().layout_profiles.unwrap())
                .unwrap(),
            raw
        );
        lease.refresh_completed();
    });
}
