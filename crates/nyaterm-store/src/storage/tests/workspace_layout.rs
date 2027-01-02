use nyaterm_core::RestorableOpenTab;
use nyaterm_core::models::workspace_layout::{BaseLayoutMode, WorkspaceLayoutProfiles};
use nyaterm_core::models::workspace_manifest::{
    WorkspaceId, WorkspaceRestoreManifest, WorkspaceRestoreState, WorkspaceUiState,
};
use nyaterm_core::test_support::TestTempDir;
use serde_json::json;

use crate::runtime::{StoreDomain, StoreRuntime};
use crate::storage::ConnectionStore;

#[test]
fn queued_workspace_layout_and_session_saves_preserve_each_others_latest_state() {
    let root = TestTempDir::new("nyaterm-workspace-layout-queued-saves");
    let store = ConnectionStore::open(root.path()).unwrap();
    let id = WorkspaceId::legacy();
    store
        .save_workspace_restore_manifest(&WorkspaceRestoreManifest::single(
            WorkspaceRestoreState::empty(id),
        ))
        .unwrap();
    let runtime = StoreRuntime::spawn_opened(store).unwrap();
    let layout_client = runtime.blocking_client();
    let session_client = runtime.blocking_client();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            for iteration in 0..8 {
                let mut profiles = WorkspaceLayoutProfiles::default();
                profiles.active_mode = BaseLayoutMode::Compact;
                profiles.compact.panels.left_panel_width = 250 + iteration;
                let ui = WorkspaceUiState {
                    layout_profiles: Some(profiles),
                    ..Default::default()
                };
                layout_client
                    .request_fn(StoreDomain::Settings, move |store| {
                        store.save_workspace_ui_state(id, ui)
                    })
                    .unwrap();
            }
        });
        scope.spawn(move || {
            for iteration in 0..8 {
                session_client
                    .request_fn(StoreDomain::Sessions, move |store| {
                        let mut manifest = store.load_workspace_restore_manifest()?;
                        manifest.workspaces[0].sessions.open_tabs =
                            vec![RestorableOpenTab::with_leaf_root(
                                format!("session-{iteration}"),
                                "Local",
                                None,
                                None,
                                None,
                            )];
                        store.save_workspace_restore_manifest(&manifest)
                    })
                    .unwrap();
            }
        });
    });
    let saved = runtime
        .blocking_client()
        .request_fn(StoreDomain::Sessions, |store| {
            store.load_workspace_restore_manifest()
        })
        .unwrap();
    assert_eq!(saved.workspaces[0].ui.left_panel_width, 257);
    assert_eq!(
        saved.workspaces[0].sessions.open_tabs,
        vec![RestorableOpenTab::with_leaf_root(
            "session-7",
            "Local",
            None,
            None,
            None,
        )]
    );
    runtime.close_blocking().unwrap();
}

#[test]
fn workspace_layout_saves_preserve_other_windows_and_all_session_data() {
    let root = TestTempDir::new("nyaterm-workspace-layout-independent-windows");
    let store = ConnectionStore::open(root.path()).unwrap();
    let first = WorkspaceId::new();
    let second = WorkspaceId::new();
    let mut a = WorkspaceRestoreState::empty(first);
    a.sessions.open_tabs.push(RestorableOpenTab::with_leaf_root(
        "session-a",
        "Local",
        None,
        None,
        None,
    ));
    a.sessions
        .extra
        .insert("future_sessions".into(), json!([3]));
    let mut b = WorkspaceRestoreState::empty(second);
    b.ui.layout_profiles = Some(WorkspaceLayoutProfiles::default());
    let mut manifest = WorkspaceRestoreManifest::single(a.clone());
    manifest.workspaces.push(b.clone());
    store.save_workspace_restore_manifest(&manifest).unwrap();

    let mut profiles = WorkspaceLayoutProfiles::default();
    profiles.standard.panels.left_panel_width = 390;
    profiles.compact.panels.left_panel_width = 270;
    profiles.active_mode = BaseLayoutMode::Compact;
    use nyaterm_core::models::workspace_layout::StatsViewMode;
    let ui = WorkspaceUiState {
        stats_view_mode: StatsViewMode::Trend,
        layout_profiles: Some(profiles.clone()),
        ..a.ui.clone()
    };
    store.save_workspace_ui_state(first, ui).unwrap();

    let saved = store.load_workspace_restore_manifest().unwrap();
    assert_eq!(saved.workspaces[1], b);
    assert_eq!(saved.workspaces[0].sessions, a.sessions);
    assert_eq!(saved.workspaces[0].ui.stats_view_mode, StatsViewMode::Trend);
    assert_eq!(
        saved.workspaces[1].ui.stats_view_mode,
        StatsViewMode::Overview
    );
    assert_eq!(saved.workspaces[0].ui.left_panel_width, 270);
    assert_eq!(saved.workspaces[0].ui.layout_profiles, Some(profiles));
    assert_eq!(
        store
            .load_app_settings_summary()
            .unwrap()
            .ui_left_panel_width,
        270
    );
}

#[test]
fn future_workspace_layout_document_survives_window_saves_and_legacy_writes() {
    let root = TestTempDir::new("nyaterm-workspace-layout-future-compatibility");
    let store = ConnectionStore::open(root.path()).unwrap();
    let id = WorkspaceId::legacy();
    let raw_profile = json!({
        "version": 8,
        "active_mode": {"future_mode": true},
        "standard": ["future_profile_shape"],
        "future_field": {"value": 1}
    });
    let mut manifest = WorkspaceRestoreManifest::single(WorkspaceRestoreState::empty(id));
    manifest.workspaces[0].ui.layout_profiles =
        Some(serde_json::from_value(raw_profile.clone()).unwrap());
    manifest.workspaces[0]
        .ui
        .extra
        .insert("future_ui".into(), json!(true));
    store.save_workspace_restore_manifest(&manifest).unwrap();

    let mut ui = store.load_workspace_restore_manifest().unwrap().workspaces[0]
        .ui
        .clone();
    ui.left_panel_width = 410;
    ui.extra.clear();
    store.save_workspace_ui_state(id, ui).unwrap();
    let settings = store.load_app_settings_summary().unwrap();
    store.save_workspace_layout_settings(&settings).unwrap();

    let saved = store.load_workspace_restore_manifest().unwrap();
    assert_eq!(saved.workspaces[0].ui.extra["future_ui"], json!(true));
    assert_eq!(
        serde_json::to_value(saved.workspaces[0].ui.layout_profiles.as_ref().unwrap()).unwrap(),
        raw_profile
    );
}

#[test]
fn legacy_layout_migration_keeps_existing_values_and_serializes_profiles_without_focus() {
    let root = TestTempDir::new("nyaterm-workspace-layout-legacy-migration");
    let store = ConnectionStore::open(root.path()).unwrap();
    let mut settings = store.load_app_settings_summary().unwrap();
    settings.ui_left_panel_width = 355;
    settings.ui_right_panel_width = 455;
    settings.ui_activity_bar_left_top = vec!["notes".into(), "fileExplorer".into()];
    store.save_ui_layout_settings(&settings).unwrap();
    let mut ui = store.load_workspace_restore_manifest().unwrap().workspaces[0]
        .ui
        .clone();
    assert!(ui.layout_profiles.is_none());
    ui.layout_profiles = Some(WorkspaceLayoutProfiles::from_legacy(&ui, &settings));
    store
        .save_workspace_ui_state(WorkspaceId::legacy(), ui)
        .unwrap();

    let saved = store.load_workspace_restore_manifest().unwrap();
    let profiles = saved.workspaces[0].ui.layout_profiles.as_ref().unwrap();
    assert_eq!(profiles.standard.panels.left_panel_width, 355);
    assert_eq!(profiles.standard.panels.right_panel_width, 455);
    assert_eq!(
        profiles.standard.activity_bar.left_top,
        settings.ui_activity_bar_left_top
    );
    let encoded = serde_json::to_value(&saved).unwrap();
    assert!(
        encoded["workspaces"][0]["ui"]["layout_profiles"]
            .get("focus")
            .is_none()
    );
}

#[test]
fn modern_workspace_layout_persists_independently_across_reloads() {
    let root = TestTempDir::new("nyaterm-workspace-layout-modern-store");
    let store = ConnectionStore::open(root.path()).unwrap();
    let id = WorkspaceId::legacy();
    store
        .save_workspace_restore_manifest(&WorkspaceRestoreManifest::single(
            WorkspaceRestoreState::empty(id),
        ))
        .unwrap();

    let mut profiles = WorkspaceLayoutProfiles::default();
    profiles.standard.panels.left_panel_width = 320;
    profiles.modern.panels.left_panel_width = 388;
    profiles.active_mode = BaseLayoutMode::Modern;
    let ui = WorkspaceUiState {
        layout_profiles: Some(profiles.clone()),
        ..Default::default()
    };
    store.save_workspace_ui_state(id, ui).unwrap();

    let saved = store.load_workspace_restore_manifest().unwrap();
    let loaded = saved.workspaces[0].ui.layout_profiles.as_ref().unwrap();
    assert_eq!(loaded.effective_mode(), BaseLayoutMode::Modern);
    assert_eq!(loaded.standard.panels.left_panel_width, 320);
    assert_eq!(loaded.modern.panels.left_panel_width, 388);
    assert_eq!(saved.workspaces[0].ui.left_panel_width, 388);
}
