use std::collections::BTreeMap;

use serde_json::json;

use crate::models::settings::AppSettingsSummary;
use crate::models::workspace_layout::{
    BaseLayoutMode, LayoutTitleBar, WorkspaceLayoutProfiles, WorkspacePanelLayout,
};
use crate::models::workspace_manifest::WorkspaceUiState;

#[test]
fn legacy_layout_becomes_standard_without_changing_its_panels_or_activity_order() {
    let ui = WorkspaceUiState {
        left_panel_width: 377,
        right_panel_width: 433,
        bottom_panel_mode: "command_send".into(),
        panel_open_mode: "floating".into(),
        active_left_panel: Some("notes".into()),
        panel_multi_open: true,
        ..WorkspaceUiState::default()
    };
    let settings = AppSettingsSummary {
        ui_activity_bar_left_top: vec!["notes".into(), "fileExplorer".into()],
        ui_activity_bar_hidden_items: vec!["gpuMonitor".into()],
        ..AppSettingsSummary::default()
    };
    let profiles = WorkspaceLayoutProfiles::from_legacy(&ui, &settings);

    assert_eq!(profiles.effective_mode(), BaseLayoutMode::Standard);
    assert_eq!(profiles.standard.panels, WorkspacePanelLayout::from_ui(&ui));
    assert_eq!(
        profiles.standard.activity_bar.left_top,
        settings.ui_activity_bar_left_top
    );
    assert_eq!(
        profiles.compact.activity_bar,
        profiles.standard.activity_bar
    );
    assert_eq!(profiles.compact.panels.panel_open_mode, "docked");
    assert_eq!(profiles.compact.panels.bottom_panel_mode, "hidden");
    assert_eq!(profiles.compact.panels.quick_commands_visible, Some(false));
    assert_eq!(profiles.compact.panels.left_panel_width, 377);
}

#[test]
fn profile_round_trip_preserves_unknown_options_and_fields_at_every_level() {
    let mut raw = serde_json::to_value(WorkspaceLayoutProfiles::default()).unwrap();
    raw["active_mode"] = json!("future_mode");
    raw["future_profiles"] = json!({"policy": true});
    raw["standard"]["future_profile"] = json!([1, 2]);
    raw["standard"]["panels"]["future_panel"] = json!(19);
    raw["standard"]["activity_bar"]["future_activity"] = json!(false);
    raw["standard"]["overrides"]["title_bar"] = json!("future_title_bar");
    raw["standard"]["overrides"]["future_override"] = json!("keep");

    let profiles: WorkspaceLayoutProfiles = serde_json::from_value(raw.clone()).unwrap();
    assert!(profiles.is_supported());
    assert_eq!(profiles.effective_mode(), BaseLayoutMode::Standard);
    assert_eq!(
        profiles.standard.overrides.title_bar,
        LayoutTitleBar::Unknown("future_title_bar".into())
    );
    assert_eq!(serde_json::to_value(profiles).unwrap(), raw);
}

#[test]
fn future_version_and_unsupported_shapes_remain_opaque_during_ordinary_saves() {
    for raw in [
        json!({"version": 9, "standard": ["a", "b"], "future": true}),
        json!({"version": 1, "standard": {"panels": "future_shape"}}),
        json!(["future_document"]),
    ] {
        let mut profiles: WorkspaceLayoutProfiles = serde_json::from_value(raw.clone()).unwrap();
        assert!(!profiles.is_supported());
        assert_eq!(profiles.effective_mode(), BaseLayoutMode::Standard);
        profiles.standard.panels.left_panel_width = 400;
        assert_eq!(serde_json::to_value(profiles).unwrap(), raw);
    }
}

#[test]
fn stale_supported_snapshot_cannot_overwrite_a_newer_opaque_layout_document() {
    let raw = json!({"version": 9, "panels": ["future"], "future": {"retain": true}});
    let previous = WorkspaceUiState {
        layout_profiles: Some(serde_json::from_value(raw.clone()).unwrap()),
        ..Default::default()
    };
    let mut queued = WorkspaceUiState {
        layout_profiles: Some(WorkspaceLayoutProfiles::default()),
        ..Default::default()
    };
    queued.preserve_unknown_from(&previous);
    assert_eq!(
        serde_json::to_value(queued.layout_profiles.unwrap()).unwrap(),
        raw
    );
}

#[test]
fn applying_panel_layout_preserves_current_page_profiles_and_future_ui_data() {
    let mut ui = WorkspaceUiState {
        current_page: "notes".into(),
        layout_profiles: Some(WorkspaceLayoutProfiles::default()),
        extra: BTreeMap::from([("future_ui".into(), json!(7))]),
        ..WorkspaceUiState::default()
    };
    let profiles = ui.layout_profiles.clone();
    let panels = WorkspacePanelLayout {
        left_panel_width: 0,
        right_panel_width: 900,
        active_left_panel: Some("fileExplorer".into()),
        ..WorkspacePanelLayout::default()
    };
    panels.apply_to_ui(&mut ui);

    assert_eq!(ui.left_panel_width, 160);
    assert_eq!(ui.right_panel_width, 720);
    assert_eq!(ui.current_page, "notes");
    assert_eq!(ui.layout_profiles, profiles);
    assert_eq!(ui.extra["future_ui"], json!(7));
}

#[test]
fn standard_and_compact_profiles_are_independent_and_no_focus_state_is_serialized() {
    let mut profiles = WorkspaceLayoutProfiles::default();
    let standard = profiles.standard.clone();
    profiles.active_mode = BaseLayoutMode::Compact;
    profiles
        .profile_mut(&BaseLayoutMode::Compact)
        .panels
        .left_panel_width = 501;
    let encoded = serde_json::to_value(&profiles).unwrap();
    let decoded: WorkspaceLayoutProfiles = serde_json::from_value(encoded.clone()).unwrap();
    assert_eq!(decoded.standard, standard);
    assert_eq!(
        decoded
            .profile(&BaseLayoutMode::Compact)
            .panels
            .left_panel_width,
        501
    );
    assert!(encoded.get("focus").is_none());
    assert!(encoded["standard"].get("current_page").is_none());
    assert!(encoded["standard"].get("sessions").is_none());
}

#[test]
fn modern_profile_persists_independently_and_upgrades_v1_documents_without_modern() {
    let mut profiles = WorkspaceLayoutProfiles::default();
    profiles.standard.panels.left_panel_width = 340;
    profiles.standard.overrides.title_bar = LayoutTitleBar::Integrated;
    profiles.modern.panels.left_panel_width = 412;
    profiles.active_mode = BaseLayoutMode::Modern;

    let encoded = serde_json::to_value(&profiles).unwrap();
    assert_eq!(encoded["active_mode"], json!("modern"));
    let decoded: WorkspaceLayoutProfiles = serde_json::from_value(encoded.clone()).unwrap();
    assert_eq!(decoded.effective_mode(), BaseLayoutMode::Modern);
    assert_eq!(decoded.standard.panels.left_panel_width, 340);
    assert_eq!(decoded.modern.panels.left_panel_width, 412);

    // Existing v1 JSON saved before Modern existed derives modern from standard
    // while keeping modern overrides at Auto.
    let mut legacy_v1 = encoded;
    legacy_v1.as_object_mut().unwrap().remove("modern");
    legacy_v1["active_mode"] = json!("standard");
    let upgraded: WorkspaceLayoutProfiles = serde_json::from_value(legacy_v1).unwrap();
    assert!(upgraded.is_supported());
    assert_eq!(upgraded.modern.panels.left_panel_width, 340);
    assert_eq!(upgraded.modern.overrides.title_bar, LayoutTitleBar::Auto);
}
