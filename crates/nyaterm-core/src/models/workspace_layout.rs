//! Window-local auxiliary layouts. Session trees and document state stay separate.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::models::settings::AppSettingsSummary;
use crate::models::workspace_manifest::WorkspaceUiState;

macro_rules! layout_choice {
    ($name:ident, $default:ident, {$($variant:ident => $value:literal),+ $(,)?}) => {
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub enum $name {
            $($variant,)+
            Unknown(String),
        }

        impl Default for $name {
            fn default() -> Self { Self::$default }
        }

        impl $name {
            pub fn as_str(&self) -> &str {
                match self {
                    $(Self::$variant => $value,)+
                    Self::Unknown(value) => value,
                }
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let value = String::deserialize(deserializer)?;
                Ok(match value.as_str() {
                    $($value => Self::$variant,)+
                    _ => Self::Unknown(value),
                })
            }
        }
    };
}

layout_choice!(StatsViewMode, Overview, { Overview => "overview", Trend => "trend" });
layout_choice!(AssetWorkspaceViewMode, List, { List => "list", Cards => "cards" });
layout_choice!(BaseLayoutMode, Standard, {
    Standard => "standard", Compact => "compact", Modern => "modern"
});
layout_choice!(LayoutTitleBar, Auto, {
    Auto => "auto", Separate => "separate", Integrated => "integrated"
});
layout_choice!(LayoutActivityBars, Auto, {
    Auto => "auto", Both => "both", Left => "left", Right => "right"
});
layout_choice!(LayoutBottomPanel, Auto, {
    Auto => "auto", Visible => "visible", Hidden => "hidden"
});

impl BaseLayoutMode {
    pub fn effective(&self) -> Self {
        match self {
            Self::Compact => Self::Compact,
            Self::Modern => Self::Modern,
            Self::Standard | Self::Unknown(_) => Self::Standard,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(default)]
pub struct WorkspaceLayoutOverrides {
    pub title_bar: LayoutTitleBar,
    pub activity_bars: LayoutActivityBars,
    pub bottom_panel: LayoutBottomPanel,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct WorkspaceActivityBarLayout {
    pub left_top: Vec<String>,
    pub left_bottom: Vec<String>,
    pub right_top: Vec<String>,
    pub right_bottom: Vec<String>,
    pub hidden_items: Vec<String>,
    pub show_labels: bool,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for WorkspaceActivityBarLayout {
    fn default() -> Self {
        Self::from_settings(&AppSettingsSummary::default())
    }
}

impl WorkspaceActivityBarLayout {
    pub fn from_settings(settings: &AppSettingsSummary) -> Self {
        Self {
            left_top: settings.ui_activity_bar_left_top.clone(),
            left_bottom: settings.ui_activity_bar_left_bottom.clone(),
            right_top: settings.ui_activity_bar_right_top.clone(),
            right_bottom: settings.ui_activity_bar_right_bottom.clone(),
            hidden_items: settings.ui_activity_bar_hidden_items.clone(),
            show_labels: settings.ui_activity_bar_show_labels,
            extra: BTreeMap::new(),
        }
    }

    pub fn apply_to_settings(&self, settings: &mut AppSettingsSummary) {
        settings.ui_activity_bar_left_top.clone_from(&self.left_top);
        settings
            .ui_activity_bar_left_bottom
            .clone_from(&self.left_bottom);
        settings
            .ui_activity_bar_right_top
            .clone_from(&self.right_top);
        settings
            .ui_activity_bar_right_bottom
            .clone_from(&self.right_bottom);
        settings
            .ui_activity_bar_hidden_items
            .clone_from(&self.hidden_items);
        settings.ui_activity_bar_show_labels = self.show_labels;
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct WorkspacePanelLayout {
    pub left_panel_width: u32,
    pub right_panel_width: u32,
    pub bottom_panel_height: u32,
    pub transfer_panel_height: u32,
    pub serial_send_panel_height: u32,
    pub bottom_panel_mode: String,
    pub quick_commands_visible: Option<bool>,
    pub active_left_panel: Option<String>,
    pub active_right_panel: Option<String>,
    pub left_panel_collapsed: bool,
    pub right_panel_collapsed: bool,
    pub panel_multi_open: bool,
    pub panel_open_mode: String,
    pub left_open_panels: Vec<String>,
    pub right_open_panels: Vec<String>,
    pub panel_stack_sizes: BTreeMap<String, u32>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for WorkspacePanelLayout {
    fn default() -> Self {
        Self::from_ui(&WorkspaceUiState::default())
    }
}

impl WorkspacePanelLayout {
    pub fn from_ui(ui: &WorkspaceUiState) -> Self {
        Self {
            left_panel_width: ui.left_panel_width,
            right_panel_width: ui.right_panel_width,
            bottom_panel_height: ui.bottom_panel_height,
            transfer_panel_height: ui.transfer_panel_height,
            serial_send_panel_height: ui.serial_send_panel_height,
            bottom_panel_mode: ui.bottom_panel_mode.clone(),
            quick_commands_visible: ui.quick_commands_visible,
            active_left_panel: ui.active_left_panel.clone(),
            active_right_panel: ui.active_right_panel.clone(),
            left_panel_collapsed: ui.left_panel_collapsed,
            right_panel_collapsed: ui.right_panel_collapsed,
            panel_multi_open: ui.panel_multi_open,
            panel_open_mode: ui.panel_open_mode.clone(),
            left_open_panels: ui.left_open_panels.clone(),
            right_open_panels: ui.right_open_panels.clone(),
            panel_stack_sizes: ui.panel_stack_sizes.clone(),
            extra: BTreeMap::new(),
        }
    }

    /// Applies auxiliary geometry only; the current page and future UI fields stay intact.
    pub fn apply_to_ui(&self, ui: &mut WorkspaceUiState) {
        ui.left_panel_width = self.left_panel_width.clamp(160, 720);
        ui.right_panel_width = self.right_panel_width.clamp(200, 720);
        ui.bottom_panel_height = self.bottom_panel_height.clamp(36, 520);
        ui.transfer_panel_height = self.transfer_panel_height.clamp(60, 600);
        ui.serial_send_panel_height = self.serial_send_panel_height.clamp(120, 520);
        ui.bottom_panel_mode.clone_from(&self.bottom_panel_mode);
        ui.quick_commands_visible = self.quick_commands_visible;
        ui.active_left_panel.clone_from(&self.active_left_panel);
        ui.active_right_panel.clone_from(&self.active_right_panel);
        ui.left_panel_collapsed = self.left_panel_collapsed;
        ui.right_panel_collapsed = self.right_panel_collapsed;
        ui.panel_multi_open = self.panel_multi_open;
        ui.panel_open_mode.clone_from(&self.panel_open_mode);
        ui.left_open_panels.clone_from(&self.left_open_panels);
        ui.right_open_panels.clone_from(&self.right_open_panels);
        ui.panel_stack_sizes.clone_from(&self.panel_stack_sizes);
    }

    pub fn apply_to_settings(&self, settings: &mut AppSettingsSummary) {
        settings.ui_left_panel_width = self.left_panel_width.clamp(160, 720);
        settings.ui_right_panel_width = self.right_panel_width.clamp(200, 720);
        settings.ui_quick_cmd_height = self.bottom_panel_height.clamp(36, 520);
        settings.ui_transfer_height = self.transfer_panel_height.clamp(60, 600);
        settings.ui_serial_send_height = self.serial_send_panel_height.clamp(120, 520);
        settings.ui_quick_cmd_visible = self
            .quick_commands_visible
            .unwrap_or_else(|| self.bottom_panel_mode == "quick_commands");
        settings.ui_serial_send_visible = self.bottom_panel_mode == "command_send";
        settings
            .ui_active_left_panel
            .clone_from(&self.active_left_panel);
        settings
            .ui_active_right_panel
            .clone_from(&self.active_right_panel);
        settings.ui_left_panel_collapsed = self.left_panel_collapsed;
        settings.ui_right_panel_collapsed = self.right_panel_collapsed;
        settings.ui_panel_multi_open = self.panel_multi_open;
        settings
            .ui_panel_open_mode
            .clone_from(&self.panel_open_mode);
        settings
            .ui_left_open_panels
            .clone_from(&self.left_open_panels);
        settings
            .ui_right_open_panels
            .clone_from(&self.right_open_panels);
        settings.ui_panel_stack_sizes = self.panel_stack_sizes.clone().into_iter().collect();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(default)]
pub struct WorkspaceLayoutProfile {
    pub panels: WorkspacePanelLayout,
    pub activity_bar: WorkspaceActivityBarLayout,
    pub overrides: WorkspaceLayoutOverrides,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl WorkspaceLayoutProfile {
    pub fn from_ui_and_settings(ui: &WorkspaceUiState, settings: &AppSettingsSummary) -> Self {
        Self {
            panels: WorkspacePanelLayout::from_ui(ui),
            activity_bar: WorkspaceActivityBarLayout::from_settings(settings),
            ..Self::default()
        }
    }

    pub fn apply_to_settings(&self, settings: &mut AppSettingsSummary) {
        self.panels.apply_to_settings(settings);
        self.activity_bar.apply_to_settings(settings);
    }

    fn preserve_unknown_from(&mut self, previous: &Self) {
        merge_extra(&mut self.extra, &previous.extra);
        merge_extra(&mut self.panels.extra, &previous.panels.extra);
        merge_extra(&mut self.activity_bar.extra, &previous.activity_bar.extra);
        merge_extra(&mut self.overrides.extra, &previous.overrides.extra);
    }
}

/// Future versions remain opaque, including future shapes of currently known fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceLayoutProfiles {
    pub version: u32,
    pub active_mode: BaseLayoutMode,
    pub standard: WorkspaceLayoutProfile,
    pub compact: WorkspaceLayoutProfile,
    pub modern: WorkspaceLayoutProfile,
    pub extra: BTreeMap<String, Value>,
    future: Option<Value>,
}

#[derive(Serialize, Deserialize)]
struct LayoutProfilesDocument {
    version: u32,
    #[serde(default)]
    active_mode: BaseLayoutMode,
    #[serde(default)]
    standard: WorkspaceLayoutProfile,
    #[serde(default)]
    compact: WorkspaceLayoutProfile,
    #[serde(default)]
    modern: Option<WorkspaceLayoutProfile>,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}

impl Default for WorkspaceLayoutProfiles {
    fn default() -> Self {
        Self::from_legacy(&WorkspaceUiState::default(), &AppSettingsSummary::default())
    }
}

impl WorkspaceLayoutProfiles {
    pub fn from_legacy(ui: &WorkspaceUiState, settings: &AppSettingsSummary) -> Self {
        let standard = WorkspaceLayoutProfile::from_ui_and_settings(ui, settings);
        let mut compact = standard.clone();
        compact.panels.panel_open_mode = "docked".into();
        compact.panels.bottom_panel_mode = "hidden".into();
        compact.panels.quick_commands_visible = Some(false);
        let modern = standard.clone();
        Self {
            version: 1,
            active_mode: BaseLayoutMode::Standard,
            standard,
            compact,
            modern,
            extra: BTreeMap::new(),
            future: None,
        }
    }

    pub fn is_supported(&self) -> bool {
        self.future.is_none() && self.version == 1
    }

    pub fn effective_mode(&self) -> BaseLayoutMode {
        if self.is_supported() {
            self.active_mode.effective()
        } else {
            BaseLayoutMode::Standard
        }
    }

    pub fn profile(&self, mode: &BaseLayoutMode) -> &WorkspaceLayoutProfile {
        match mode {
            BaseLayoutMode::Compact => &self.compact,
            BaseLayoutMode::Modern => &self.modern,
            BaseLayoutMode::Standard | BaseLayoutMode::Unknown(_) => &self.standard,
        }
    }

    pub fn profile_mut(&mut self, mode: &BaseLayoutMode) -> &mut WorkspaceLayoutProfile {
        match mode {
            BaseLayoutMode::Compact => &mut self.compact,
            BaseLayoutMode::Modern => &mut self.modern,
            BaseLayoutMode::Standard | BaseLayoutMode::Unknown(_) => &mut self.standard,
        }
    }

    pub fn preserve_unknown_from(&mut self, previous: &Self) {
        if previous.future.is_some() {
            // A queued snapshot from an older reader cannot replace a future
            // document installed after that snapshot was captured.
            self.future = previous.future.clone();
        }
        merge_extra(&mut self.extra, &previous.extra);
        self.standard.preserve_unknown_from(&previous.standard);
        self.compact.preserve_unknown_from(&previous.compact);
        self.modern.preserve_unknown_from(&previous.modern);
    }
}

impl Serialize for WorkspaceLayoutProfiles {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(raw) = &self.future {
            return raw.serialize(serializer);
        }
        LayoutProfilesDocument {
            version: self.version,
            active_mode: self.active_mode.clone(),
            standard: self.standard.clone(),
            compact: self.compact.clone(),
            modern: Some(self.modern.clone()),
            extra: self.extra.clone(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for WorkspaceLayoutProfiles {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = Value::deserialize(deserializer)?;
        if raw.get("version").and_then(Value::as_u64) == Some(1)
            && let Ok(document) = serde_json::from_value::<LayoutProfilesDocument>(raw.clone())
        {
            let modern = document.modern.unwrap_or_else(|| {
                let mut profile = document.standard.clone();
                profile.overrides = WorkspaceLayoutOverrides::default();
                profile
            });
            return Ok(Self {
                version: document.version,
                active_mode: document.active_mode,
                standard: document.standard,
                compact: document.compact,
                modern,
                extra: document.extra,
                future: None,
            });
        }
        Ok(Self {
            future: Some(raw),
            ..Self::default()
        })
    }
}

fn merge_extra(target: &mut BTreeMap<String, Value>, previous: &BTreeMap<String, Value>) {
    for (key, value) in previous {
        target.entry(key.clone()).or_insert_with(|| value.clone());
    }
}

#[cfg(test)]
mod tests;
