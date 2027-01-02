pub mod action_layout;
pub mod connection_type_layout;
pub mod panel_visibility;

/// Only the switch and the local egress URL are user preferences.
/// Preserve legacy local allowlists and unknown fields when saving.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct DockerRelaySettings {
    #[serde(rename = "auto_enable", alias = "enabled")]
    pub enabled: bool,
    pub proxy: crate::secret::SecretString,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub approved_registries: Vec<String>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl std::fmt::Debug for DockerRelaySettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DockerRelaySettings")
            .field("enabled", &self.enabled)
            .finish_non_exhaustive()
    }
}

impl DockerRelaySettings {
    pub fn normalized(&self) -> Self {
        let mut out = self.clone();
        out.proxy = self.proxy.trim().into();
        out
    }
}

/// Display policy only; applications retain control of the terminal's VT modes.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum TerminalWrapMode {
    #[default]
    Character,
    None,
}

impl TerminalWrapMode {
    pub fn from_compat_value(value: &str) -> Self {
        match value {
            "none" => Self::None,
            _ => Self::Character,
        }
    }

    pub const fn compat_value(self) -> &'static str {
        match self {
            Self::Character => "character",
            Self::None => "none",
        }
    }
}

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::default_true;
use super::window_decoration::WindowDecoration;
use super::window_material::{WindowMaterial, default_window_background_opacity};
use crate::regex_engine::RegexEnginePolicy;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum TransferBrowserViewMode {
    #[default]
    List,
    Tree,
}

impl TransferBrowserViewMode {
    pub fn from_compat_value(value: &str) -> Self {
        if value.trim().eq_ignore_ascii_case("tree") {
            Self::Tree
        } else {
            Self::List
        }
    }

    pub const fn compat_value(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Tree => "tree",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum FileExplorerTypingMode {
    #[default]
    Search,
    Select,
}

impl FileExplorerTypingMode {
    pub fn from_compat_value(value: &str) -> Self {
        if value.trim().eq_ignore_ascii_case("select") {
            Self::Select
        } else {
            Self::Search
        }
    }

    pub const fn compat_value(self) -> &'static str {
        match self {
            Self::Search => "search",
            Self::Select => "select",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileManagerUiSettings {
    #[serde(default)]
    pub open: bool,
    #[serde(default)]
    pub left: FileManagerPaneRestore,
    #[serde(default)]
    pub right: FileManagerPaneRestore,
    #[serde(default = "default_file_manager_split_percent")]
    pub split_percent: u8,
    #[serde(default)]
    pub active_pane: FileManagerPaneSide,
    #[serde(default)]
    pub queue_expanded: bool,
    #[serde(default = "default_file_manager_queue_height")]
    pub queue_height: u32,
    #[serde(default = "default_true")]
    pub auto_collapse_sidebar: bool,
    #[serde(default = "default_true")]
    pub remember_layout: bool,
    #[serde(default)]
    pub left_view: FileManagerPaneUiSettings,
    #[serde(default)]
    pub right_view: FileManagerPaneUiSettings,
}

impl FileManagerUiSettings {
    /// Read each preference independently so a damaged layout value cannot erase
    /// valid source memories. The store retains the original extension fields.
    pub fn from_compat_value(value: &serde_json::Value) -> Self {
        let mut result = Self::default();
        macro_rules! read {
            ($($field:ident),* $(,)?) => { $(
                if let Some(value) = value.get(stringify!($field))
                    && let Ok(parsed) = serde_json::from_value(value.clone()) {
                    result.$field = parsed;
                }
            )* };
        }
        read!(
            open,
            left,
            right,
            active_pane,
            queue_expanded,
            auto_collapse_sidebar,
            remember_layout
        );
        if let Some(split) = value
            .get("split_percent")
            .and_then(serde_json::Value::as_i64)
        {
            result.split_percent = split.clamp(20, 80) as u8;
        }
        if let Some(height) = value
            .get("queue_height")
            .and_then(serde_json::Value::as_i64)
        {
            result.queue_height = height.clamp(80, 600) as u32;
        }
        for (key, target) in [
            ("left_view", &mut result.left_view),
            ("right_view", &mut result.right_view),
        ] {
            let Some(view) = value.get(key) else {
                continue;
            };
            target.fixed_column_widths = view
                .get("fixed_column_widths")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or_default();
            if let Some(widths) = view
                .get("column_widths")
                .and_then(serde_json::Value::as_object)
            {
                for (key, width) in widths {
                    if let Some(width) = width.as_i64() {
                        target
                            .column_widths
                            .insert(key.clone(), width.clamp(72, 2000) as u32);
                    }
                }
            }
            if let Some(columns) = view
                .get("visible_columns")
                .and_then(serde_json::Value::as_array)
            {
                target.visible_columns = columns
                    .iter()
                    .filter_map(|column| column.as_str().map(str::to_owned))
                    .collect();
                if !target.visible_columns.iter().any(|key| key == "name") {
                    target.visible_columns.insert(0, "name".into());
                }
            }
            if let Some(sort) = view.get("sort_column").and_then(serde_json::Value::as_str) {
                target.sort_column = sort.into();
            }
            if let Some(descending) = view.get("descending").and_then(serde_json::Value::as_bool) {
                target.descending = descending;
            }
            target.row_height =
                if view.get("row_height").and_then(serde_json::Value::as_u64) == Some(28) {
                    28
                } else {
                    30
                };
            if let Some(directories) = view
                .get("directories")
                .and_then(serde_json::Value::as_array)
            {
                target.directories = directories
                    .iter()
                    .filter_map(|directory| serde_json::from_value(directory.clone()).ok())
                    .collect();
            }
        }
        result
    }
}

impl Default for FileManagerUiSettings {
    fn default() -> Self {
        Self {
            open: false,
            left: FileManagerPaneRestore::default(),
            right: FileManagerPaneRestore::default(),
            split_percent: default_file_manager_split_percent(),
            active_pane: FileManagerPaneSide::Left,
            queue_expanded: false,
            queue_height: default_file_manager_queue_height(),
            auto_collapse_sidebar: true,
            remember_layout: true,
            left_view: FileManagerPaneUiSettings::default(),
            right_view: FileManagerPaneUiSettings::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct FileManagerPaneRestore {
    #[serde(default)]
    pub source: FileManagerSourceRestore,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub raw_path_token: Option<String>,
}

/// Presentation preferences and successful directories only; never live listings
/// or credentials. String column keys allow newer versions to retain extra columns.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct FileManagerPaneUiSettings {
    pub fixed_column_widths: bool,
    pub column_widths: HashMap<String, u32>,
    pub visible_columns: Vec<String>,
    pub sort_column: String,
    pub descending: bool,
    pub row_height: u32,
    pub directories: Vec<FileManagerPaneRestore>,
}

impl Default for FileManagerPaneUiSettings {
    fn default() -> Self {
        Self {
            fixed_column_widths: false,
            column_widths: HashMap::new(),
            visible_columns: ["name", "size", "modified", "permissions"]
                .map(str::to_string)
                .to_vec(),
            sort_column: "name".into(),
            descending: false,
            row_height: 30,
            directories: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FileManagerSourceRestore {
    #[default]
    Local,
    Connection {
        #[serde(default)]
        id: String,
    },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum FileManagerPaneSide {
    #[default]
    Left,
    Right,
}

fn default_file_manager_split_percent() -> u8 {
    50
}

fn default_file_manager_queue_height() -> u32 {
    160
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum TerminalRightClickAction {
    None,
    #[default]
    Menu,
    Paste,
}

impl TerminalRightClickAction {
    pub fn from_compat_value(value: &str) -> Self {
        match value {
            "none" => Self::None,
            "paste" => Self::Paste,
            _ => Self::Menu,
        }
    }

    pub const fn compat_value(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Menu => "menu",
            Self::Paste => "paste",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum InternalEditorDisplay {
    Workspace,
    #[default]
    Window,
}

impl InternalEditorDisplay {
    pub fn from_compat_value(value: &str) -> Self {
        if value == "workspace" {
            Self::Workspace
        } else {
            Self::Window
        }
    }

    pub const fn compat_value(self) -> &'static str {
        match self {
            Self::Workspace => "workspace",
            Self::Window => "window",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ActionLinksMatcherSettings {
    #[serde(default = "default_true_action_link")]
    pub mac: bool,
    #[serde(default = "default_true_action_link")]
    pub ipv4: bool,
    #[serde(default = "default_true_action_link")]
    pub archive: bool,
    #[serde(default = "default_true_action_link")]
    pub host_port: bool,
}

fn default_true_action_link() -> bool {
    true
}

impl Default for ActionLinksMatcherSettings {
    fn default() -> Self {
        Self {
            mac: true,
            ipv4: true,
            archive: true,
            host_port: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SearchEngineConfig {
    pub name: String,
    pub url_template: String,
    /// Optional icon key (Tauri SEARCH_ICONS: google/bing/github/...).
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default = "default_true_search_menu")]
    pub show_in_menu: bool,
}

fn default_true_search_menu() -> bool {
    true
}

pub fn default_search_engines() -> Vec<SearchEngineConfig> {
    vec![
        SearchEngineConfig {
            name: "Google".to_string(),
            url_template: "https://www.google.com/search?q=%s".to_string(),
            icon: Some("google".to_string()),
            show_in_menu: true,
        },
        SearchEngineConfig {
            name: "Bing".to_string(),
            url_template: "https://www.bing.com/search?q=%s".to_string(),
            icon: Some("bing".to_string()),
            show_in_menu: true,
        },
        SearchEngineConfig {
            name: "GitHub".to_string(),
            url_template: "https://github.com/search?q=%s".to_string(),
            icon: Some("github".to_string()),
            show_in_menu: true,
        },
    ]
}

pub const DEFAULT_RECORDING_PATH_TEMPLATE: &str =
    "{group}/{session}/{yyyy}-{MM}-{dd}/{HH}-{mm}-{ss}-{SSS}-{session_short_id}.log";
pub const DEFAULT_TERMINAL_TIMESTAMP_FORMAT: &str = "[HH:mm:ss]";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum RecordingMode {
    #[default]
    Transcript,
    Raw,
    Asciicast,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ExistingFileBehavior {
    #[default]
    Unique,
    Append,
    Overwrite,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum RecordingRotationPolicy {
    #[default]
    Session,
    Daily,
    Size {
        max_bytes: u64,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppSettingsSummary {
    pub theme: String,
    #[serde(default)]
    pub app_icon_color: crate::themes::appearance::AppIconColor,
    #[serde(default)]
    pub theme_mode: crate::themes::appearance::ThemeMode,
    #[serde(default = "crate::themes::appearance::default_light_theme")]
    pub light_theme: String,
    #[serde(default = "crate::themes::appearance::default_dark_theme")]
    pub dark_theme: String,
    #[serde(default)]
    pub custom_themes: crate::themes::ThemeCatalog,
    #[serde(default)]
    pub background_image_path: Option<String>,
    #[serde(default = "default_background_image_fit")]
    pub background_image_fit: String,
    /// Wallpaper opacity percent (0..=100).
    #[serde(default = "default_background_image_opacity")]
    pub background_image_opacity: u8,
    #[serde(default)]
    pub window_material: WindowMaterial,
    /// Device-local Linux window decoration preference.
    #[serde(default)]
    pub window_decorations: WindowDecoration,
    /// Theme tint below wallpaper and content surfaces, in percent (0..=100).
    #[serde(default = "default_window_background_opacity")]
    pub window_background_opacity: u8,
    /// Shell chrome opacity percent when wallpaper or native transparency is active (0..=100).
    #[serde(default = "default_background_content_opacity")]
    pub background_content_opacity: u8,
    pub language: String,
    pub terminal_font_family: String,
    pub terminal_font_size: u16,
    /// Terminal cursor style: block | underline | bar (Tauri appearance.cursor_style).
    #[serde(default = "default_cursor_style")]
    pub cursor_style: String,
    /// Whether the terminal caret blinks (Tauri appearance.cursor_blink).
    #[serde(default = "default_cursor_blink")]
    pub cursor_blink: bool,
    /// Optional terminal color theme id; None / empty follows UI theme (Tauri appearance.terminal_theme).
    #[serde(default)]
    pub terminal_theme: Option<String>,
    /// Minimum contrast ratio for terminal colors (Tauri appearance.minimum_contrast_ratio).
    /// Stored as a display string: "1", "3", "4.5", "7", or "21".
    #[serde(default = "default_minimum_contrast_ratio")]
    pub minimum_contrast_ratio: String,
    /// UI chrome font family (Tauri appearance.ui_font_family).
    #[serde(default = "default_ui_font_family")]
    pub ui_font_family: String,
    /// UI chrome font size in px (Tauri appearance.ui_font_size).
    #[serde(default = "default_ui_font_size")]
    pub ui_font_size: u16,
    /// Percentage of the unmodified terminal row height.
    #[serde(default = "default_terminal_line_height_percent")]
    pub terminal_line_height_percent: u16,
    /// Extra logical pixels per terminal column in tenths of a pixel.
    #[serde(default)]
    pub terminal_letter_spacing_tenths: i16,
    /// Terminal regular font weight (Tauri appearance.font_weight).
    #[serde(default = "default_terminal_font_weight")]
    pub terminal_font_weight: u16,
    /// Terminal bold font weight (Tauri appearance.font_weight_bold).
    #[serde(default = "default_terminal_font_weight_bold")]
    pub terminal_font_weight_bold: u16,
    /// Use the intense default foreground for bold cells without an explicit ANSI color.
    #[serde(default)]
    pub bold_default_foreground: bool,
    /// Thinner macOS glyph strokes without the system's stroke dilation;
    /// antialiasing remains enabled. Device-local rendering concern;
    /// only applied on macOS and excluded from cloud-synced preferences.
    #[serde(default)]
    pub font_smoothing: bool,
    #[serde(default)]
    pub default_local_shell: String,
    #[serde(default)]
    pub default_local_shell_args: crate::secret::SecretString,
    pub x11_display: String,
    #[serde(default)]
    pub x11_mode: crate::x11::X11Mode,
    #[serde(default)]
    pub x11_clipboard: bool,
    pub terminal_scrollback_lines: u32,
    #[serde(default = "default_true")]
    pub terminal_bell_enabled: bool,
    #[serde(default = "default_true")]
    pub terminal_tab_bell_enabled: bool,
    #[serde(default)]
    pub terminal_tab_activity_enabled: bool,
    #[serde(default = "default_true")]
    pub terminal_taskbar_flash_enabled: bool,
    #[serde(default = "default_terminal_keep_alive_mode")]
    pub terminal_keep_alive_mode: String,
    pub terminal_keep_alive_interval: u32,
    #[serde(default = "default_terminal_timestamp_format")]
    pub terminal_timestamp_format: String,
    /// Retained only to round-trip legacy settings; GPUI owns renderer selection.
    pub terminal_hardware_acceleration: bool,
    pub terminal_show_workspace_padding: bool,
    #[serde(default = "default_true")]
    pub terminal_show_command_blocks: bool,
    pub terminal_show_line_numbers: bool,
    pub terminal_show_timestamps: bool,
    #[serde(default)]
    pub terminal_wrap_mode: TerminalWrapMode,
    #[serde(default)]
    pub terminal_show_wrap_markers: bool,
    pub terminal_show_multi_line_paste_dialog: bool,
    pub terminal_paste_image_as_path: bool,
    #[serde(default)]
    pub terminal_reconnect_restore_cwd: bool,
    #[serde(default)]
    pub terminal_duplicate_inherit_cwd: bool,
    /// After a serial reconnect succeeds, send one Enter so consoles that only
    /// print a prompt on input come straight back to the command line.
    #[serde(default = "default_serial_reconnect_send_enter")]
    pub terminal_serial_reconnect_send_enter: bool,
    /// Retained only to round-trip legacy settings; no longer affects terminal behavior.
    #[serde(default)]
    pub terminal_low_latency_mode: bool,
    #[serde(default = "default_terminal_zebra_stripes_enabled")]
    pub terminal_zebra_stripes_enabled: bool,
    #[serde(default)]
    pub terminal_zebra_stripes_by_row: bool,
    /// Detect clickable entities (IP/MAC/host:port/archive) in terminal output (Tauri action_links_enabled).
    #[serde(default)]
    pub terminal_action_links_enabled: bool,
    /// Insert action-link command targets into the terminal input line instead
    /// of submitting them immediately. Open, copy and paste actions are not
    /// affected. Defaults off so existing click-to-run behavior is unchanged.
    #[serde(default)]
    pub terminal_action_links_insert_commands: bool,
    #[serde(default)]
    pub terminal_action_links_matchers: ActionLinksMatcherSettings,
    /// Online search engines for terminal selection context menu (Tauri search.custom_engines).
    #[serde(default = "default_search_engines")]
    pub search_custom_engines: Vec<SearchEngineConfig>,
    pub ui_remote_stats_interval: u32,
    /// Show `who` sessions in the resource monitor and the host header reading.
    #[serde(default)]
    pub ui_remote_stats_show_users: bool,
    #[serde(default = "default_hardware_monitor_interval")]
    pub ui_gpu_monitor_interval: u32,
    #[serde(default = "default_hardware_monitor_interval")]
    pub ui_ascend_npu_monitor_interval: u32,
    pub ui_process_manager_interval: u32,
    pub ui_docker_manager_interval: u32,
    #[serde(default = "default_quick_cmd_view_mode")]
    pub ui_quick_cmd_view_mode: String,
    #[serde(default = "default_quick_cmd_sort_mode")]
    pub ui_quick_cmd_sort_mode: String,
    #[serde(default = "default_quick_cmd_selected_category")]
    pub ui_quick_cmd_selected_category: String,
    #[serde(default)]
    pub ui_quick_cmd_sidebar_expanded_category_ids: Vec<String>,
    #[serde(default = "default_saved_connections_sort_mode")]
    pub ui_saved_connections_sort_mode: String,
    #[serde(default)]
    pub ui_saved_connections_expanded_group_ids: Vec<String>,
    /// Which surface opens on launch: `workbench` or `assets` (Tauri
    /// `ui.start_workspace_mode`). Normalized on read/write.
    #[serde(default = "default_start_workspace_mode")]
    pub ui_start_workspace_mode: String,
    /// Asset workspace sort column key (Tauri `ui.asset_sort_key`); `None`
    /// leaves the column unset so older data round-trips unchanged.
    #[serde(default)]
    pub ui_asset_sort_key: Option<String>,
    /// Asset workspace sort direction (`asc` / `desc`, Tauri
    /// `ui.asset_sort_direction`); `None` leaves it unset.
    #[serde(default)]
    pub ui_asset_sort_direction: Option<String>,
    /// Which reading the title bar's centre shows: `session`, `resources`,
    /// `host` or `datetime`.
    #[serde(default = "default_header_status_mode")]
    pub ui_header_status_mode: String,
    #[serde(default = "default_true")]
    pub ui_header_status_visible: bool,
    #[serde(default = "default_true")]
    pub ui_file_explorer_show_hidden_files: bool,
    #[serde(default)]
    pub ui_file_explorer_view_mode: TransferBrowserViewMode,
    #[serde(default)]
    pub ui_file_explorer_typing_mode: FileExplorerTypingMode,
    #[serde(default)]
    pub ui_file_explorer_auto_sync_cwd_connection_ids: Vec<String>,
    /// Highlight recognised command output (ip addr / ls -l / ps aux / git status /
    /// docker ps / systemctl) by parsing fields instead of running generic rules.
    #[serde(default = "default_true")]
    pub ui_highlight_line_roles: bool,
    #[serde(default)]
    pub ui_file_explorer_favorite_dirs_by_connection_id: HashMap<String, Vec<String>>,
    /// Dual-pane file manager layout. Independent of the sidebar explorer.
    #[serde(default)]
    pub ui_file_manager: FileManagerUiSettings,
    #[serde(default = "default_left_panel_width")]
    pub ui_left_panel_width: u32,
    #[serde(default = "default_right_panel_width")]
    pub ui_right_panel_width: u32,
    #[serde(default = "default_transfer_height")]
    pub ui_transfer_height: u32,
    #[serde(default = "default_quick_cmd_height")]
    pub ui_quick_cmd_height: u32,
    /// Whether the Tauri-compatible Quick Commands bottom panel is visible.
    #[serde(default = "default_true")]
    pub ui_quick_cmd_visible: bool,
    #[serde(default = "default_serial_send_height")]
    pub ui_serial_send_height: u32,
    #[serde(default)]
    pub ui_serial_send_clear_after_send: bool,
    /// Whether the Tauri-compatible Command Send bottom panel is visible.
    #[serde(default)]
    pub ui_serial_send_visible: bool,
    #[serde(default)]
    pub ui_active_left_panel: Option<String>,
    #[serde(default)]
    pub ui_active_right_panel: Option<String>,
    #[serde(default)]
    pub ui_left_panel_collapsed: bool,
    #[serde(default)]
    pub ui_right_panel_collapsed: bool,
    #[serde(default = "default_activity_left_top")]
    pub ui_activity_bar_left_top: Vec<String>,
    #[serde(default = "default_activity_left_bottom")]
    pub ui_activity_bar_left_bottom: Vec<String>,
    #[serde(default = "default_activity_right_top")]
    pub ui_activity_bar_right_top: Vec<String>,
    #[serde(default = "default_activity_right_bottom")]
    pub ui_activity_bar_right_bottom: Vec<String>,
    #[serde(default)]
    pub ui_activity_bar_show_labels: bool,
    /// Hidden activity-bar entries. Legacy switches are migrated by the store.
    #[serde(default = "panel_visibility::default_hidden_items")]
    pub ui_activity_bar_hidden_items: Vec<String>,
    /// Docked multi-open preference. This is independent from
    /// `ui_panel_open_mode`: main keeps multi-open configured while floating
    /// panels are active and applies it again after returning to docked mode.
    #[serde(default)]
    pub ui_panel_multi_open: bool,
    /// Tauri-compatible panel presentation mode: `"docked"` or `"floating"`.
    #[serde(default = "default_panel_open_mode")]
    pub ui_panel_open_mode: String,
    #[serde(default)]
    pub ui_left_open_panels: Vec<String>,
    #[serde(default)]
    pub ui_right_open_panels: Vec<String>,
    #[serde(default)]
    pub ui_panel_stack_sizes: HashMap<String, u32>,
    pub interaction_copy_on_select: bool,
    #[serde(default = "default_true")]
    pub interaction_free_type_enabled: bool,
    #[serde(default = "default_true")]
    pub interaction_allow_osc52_clipboard_write: bool,
    pub interaction_right_click_paste: bool,
    #[serde(default)]
    pub interaction_terminal_right_click_action: TerminalRightClickAction,
    #[serde(default)]
    pub interaction_mouse_events_require_alt: bool,
    /// xterm alternate-scroll emulation: on the alternate screen without mouse
    /// reporting, the wheel is sent as Up/Down cursor keys (DECSET 1007).
    #[serde(default = "default_true")]
    pub interaction_alternate_scroll: bool,
    /// Host policy: keep future full-screen output on the primary screen.
    #[serde(default)]
    pub interaction_disable_alternate_screen: bool,
    /// Lines kept visible between two consecutive pages when the system wheel
    /// setting scrolls one screen at a time. Zero scrolls exactly one viewport.
    #[serde(default = "default_page_scroll_overlap_lines")]
    pub interaction_page_scroll_overlap_lines: u32,
    #[serde(default = "default_true")]
    pub interaction_terminal_zoom_enabled: bool,
    pub interaction_command_suggestions_enabled: bool,
    /// Gates terminal credential suggestions and pending password autofill.
    /// Defaults on for existing data that predates the field.
    #[serde(default = "default_true")]
    pub interaction_credential_autofill_enabled: bool,
    pub interaction_command_suggestion_min_chars: u32,
    pub interaction_command_suggestion_max_chars: u32,
    pub interaction_word_separators: String,
    pub interaction_duplicate_session_command_delay_ms: u32,
    pub interaction_alt_as_meta: bool,
    /// Retained only to round-trip legacy settings. Native terminal IME is always enabled.
    pub interaction_mac_ime_compatibility: bool,
    pub interaction_tab_double_click_action: String,
    pub interaction_tab_middle_click_action: String,
    pub interaction_tab_right_click_action: String,
    pub interaction_default_encoding: String,
    pub host_key_policy: String,
    pub transfer_download_path: String,
    pub transfer_ask_save_location: bool,
    #[serde(default)]
    pub transfer_external_editor_auto_upload: bool,
    pub transfer_duplicate_strategy: String,
    pub transfer_editor_type: String,
    #[serde(default)]
    pub transfer_internal_editor_display: InternalEditorDisplay,
    #[serde(default = "default_internal_editor_font_size")]
    pub transfer_internal_editor_font_size: u16,
    pub transfer_default_editor: String,
    pub transfer_download_threads: u32,
    pub transfer_upload_threads: u32,
    pub transfer_max_retries: u32,
    pub transfer_buffer_size: u32,
    pub transfer_default_file_permissions: String,
    pub transfer_preserve_timestamps: bool,
    pub transfer_resume_broken_transfer: bool,
    pub recording_path: String,
    pub recording_auto_start: bool,
    #[serde(default)]
    pub recording_default_mode: RecordingMode,
    #[serde(default = "default_recording_path_template")]
    pub recording_path_template: String,
    pub recording_include_io_labels: bool,
    #[serde(default)]
    pub recording_include_input: bool,
    pub recording_include_timestamps: bool,
    #[serde(default = "default_true")]
    pub recording_include_session_metadata: bool,
    #[serde(default)]
    pub recording_rotation: RecordingRotationPolicy,
    #[serde(default)]
    pub recording_existing_file_behavior: ExistingFileBehavior,
    #[serde(default)]
    pub recording_include_binary_transfer_payloads: bool,
    pub recording_memory_limit_bytes: u64,
    pub diagnostics_level: String,
    pub diagnostics_retention_days: u32,
    /// Per-file diagnostics log budget in bytes. Unset or invalid values fall
    /// back to the 10 MiB default; the log layer clamps it to a supported range.
    #[serde(default = "default_diagnostics_log_shard_bytes")]
    pub diagnostics_log_shard_bytes: u64,
    #[serde(default, alias = "startup_restore")]
    pub startup_mode: crate::models::startup::StartupMode,
    #[serde(default)]
    pub startup_targets: Vec<crate::models::startup::StartupTarget>,
    /// When true (default), restore multi-leaf tab window layout with sessions.
    #[serde(default = "default_true")]
    pub startup_restore_window_layout: bool,
    /// When true, minimize hides the main window to the system tray (platform-dependent).
    #[serde(default)]
    pub minimize_to_tray: bool,
    /// When true, register NyaTerm to launch after the current Windows user logs in.
    /// This is a device-local preference and is ignored on platforms without a
    /// native per-user login registration mechanism.
    #[serde(default)]
    pub launch_at_login: bool,
    /// Device-local global shortcut used to toggle the Quake Mode windows.
    /// An empty value disables the shortcut.
    #[serde(default)]
    pub quake_mode_hotkey: String,
    pub confirm_on_close: bool,
    /// When true, saving a newly created connection starts it immediately.
    /// Editing an existing connection is unaffected. Defaults off so existing
    /// data keeps saving without opening.
    #[serde(default)]
    pub open_new_connection_after_save: bool,
    /// How many embedded browser pages may stay live at the same time.
    ///
    /// A live page is a separate renderer process, so this is a memory budget:
    /// beyond it the least recently used page is stopped and reloads when it is
    /// shown again. Normalized by [`normalize_browser_max_live_tabs`].
    #[serde(default = "default_browser_max_live_tabs")]
    pub browser_max_live_tabs: u8,
    #[serde(default)]
    pub docker_relay: DockerRelaySettings,
    #[serde(default)]
    pub connection_type_layout: connection_type_layout::ConnectionTypeLayout,
    #[serde(default)]
    pub action_layouts: action_layout::ActionLayouts,
    pub enable_screen_lock: bool,
    #[serde(default)]
    pub enable_startup_lock: bool,
    #[serde(default)]
    pub enable_idle_lock: bool,
    pub idle_lock_minutes: u32,
    pub has_master_password: bool,
    pub keybindings: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct KeywordHighlightRule {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub patterns: Vec<String>,
    #[serde(default = "default_highlight_color_dark")]
    pub color_dark: String,
    #[serde(default = "default_highlight_color_light")]
    pub color_light: String,
    /// Optional dark-theme highlight background. Empty string means "no
    /// explicit background" (terminal background or quick-highlight fallback).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub bg_color_dark: String,
    /// Optional light-theme highlight background. Empty string means "no
    /// explicit background".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub bg_color_light: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Match the pattern case sensitively. The default is a case insensitive
    /// match.
    #[serde(default, skip_serializing_if = "is_false")]
    pub case_sensitive: bool,
    /// Only match when the pattern is surrounded by word boundaries.
    #[serde(default, skip_serializing_if = "is_false")]
    pub whole_word: bool,
    /// Interpret the pattern as a regular expression. The default keeps the
    /// historic behaviour where every pattern is a regular expression.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub use_regex: bool,
}

/// Skip a boolean that still holds its default so configurations written
/// before an option existed keep their original shape on disk.
fn is_false(value: &bool) -> bool {
    !value
}

fn is_true(value: &bool) -> bool {
    *value
}

/// Skip an engine policy that still holds its default, so configurations
/// written before the policy existed keep their original shape on disk.
fn is_default_engine_policy(value: &RegexEnginePolicy) -> bool {
    *value == RegexEnginePolicy::default()
}

impl Default for KeywordHighlightRule {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            patterns: Vec::new(),
            color_dark: default_highlight_color_dark(),
            color_light: default_highlight_color_light(),
            bg_color_dark: String::new(),
            bg_color_light: String::new(),
            enabled: true,
            case_sensitive: false,
            whole_word: false,
            use_regex: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct KeywordHighlightConfig {
    #[serde(default)]
    pub enabled: bool,
    /// Legacy Tauri setting retained for round trips. Native highlighting always
    /// matches soft-wrapped logical lines and stops at actual line breaks.
    #[serde(default)]
    pub across_wrapped_lines: bool,
    /// Per built-in rule enable map (Tauri `keyword_highlight_builtin_rules`).
    #[serde(default)]
    pub builtin_rules: std::collections::HashMap<String, bool>,
    /// Which engines a user pattern may use. The default falls back to the
    /// enhanced engine for the patterns the linear engine rejects, so a rule
    /// with a look-around keeps working.
    ///
    /// The default policy is left out of the serialized form, so a config
    /// written before the policy existed still round trips unchanged.
    #[serde(default, skip_serializing_if = "is_default_engine_policy")]
    pub engine_policy: RegexEnginePolicy,
    #[serde(default)]
    pub rules: Vec<KeywordHighlightRule>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeywordHighlightImportResult {
    pub imported_rules: usize,
    pub updated_rules: usize,
    pub total_rules: usize,
    /// Rules the import path refused because a pattern does not compile.
    pub skipped_rules: usize,
    /// The first refused rule, so the user learns why it was skipped.
    pub first_rejection: Option<KeywordHighlightImportRejection>,
}

/// A rule the import path refused.
///
/// The pattern does not compile on the current engine policy, so the rule
/// would have landed in the settings as a rule that never matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeywordHighlightImportRejection {
    pub rule_name: String,
    pub pattern: String,
    pub message: String,
    /// The pattern needs the enhanced engine, which the policy disabled.
    pub needs_enhanced: bool,
}

// Grid line indices are signed 32-bit values. Leave room for the visible rows.
pub const MAX_TERMINAL_SCROLLBACK_LINES: u32 = i32::MAX as u32 - u16::MAX as u32;

/// Smallest allowed embedded-browser live-page budget.
pub const MIN_BROWSER_MAX_LIVE_TABS: u8 = 1;
/// Largest allowed embedded-browser live-page budget.
///
/// Each live page is its own renderer process (120–200 MB), so the ceiling is a
/// memory guard rather than a product limit.
pub const MAX_BROWSER_MAX_LIVE_TABS: u8 = 16;
/// Default embedded-browser live-page budget.
pub const DEFAULT_BROWSER_MAX_LIVE_TABS: u8 = 8;

fn default_browser_max_live_tabs() -> u8 {
    DEFAULT_BROWSER_MAX_LIVE_TABS
}

/// Keeps the browser page budget inside the range the supervisor accepts.
pub fn normalize_browser_max_live_tabs(tabs: u8) -> u8 {
    tabs.clamp(MIN_BROWSER_MAX_LIVE_TABS, MAX_BROWSER_MAX_LIVE_TABS)
}

/// Smallest allowed overlap between two pages of a one-screen wheel scroll.
pub const MIN_PAGE_SCROLL_OVERLAP_LINES: u32 = 0;
/// Largest allowed overlap between two pages of a one-screen wheel scroll.
///
/// The overlap is capped at half the viewport at scroll time, so a bigger value
/// buys nothing while still being reachable from a hand-edited configuration.
pub const MAX_PAGE_SCROLL_OVERLAP_LINES: u32 = 8;
/// Default overlap between two pages, matching the GPUI default.
pub const DEFAULT_PAGE_SCROLL_OVERLAP_LINES: u32 = 3;

fn default_page_scroll_overlap_lines() -> u32 {
    DEFAULT_PAGE_SCROLL_OVERLAP_LINES
}

/// Keeps the page-scroll overlap inside the supported range.
pub fn normalize_page_scroll_overlap_lines(lines: u32) -> u32 {
    lines.clamp(MIN_PAGE_SCROLL_OVERLAP_LINES, MAX_PAGE_SCROLL_OVERLAP_LINES)
}

pub fn normalize_terminal_scrollback_lines(lines: u32) -> u32 {
    match lines {
        0 => 0,
        _ => lines.clamp(100, MAX_TERMINAL_SCROLLBACK_LINES),
    }
}

impl AppSettingsSummary {
    /// Zero requests unlimited history. The grid grows on demand up to its index limit.
    pub fn terminal_scrollback_limit(&self) -> usize {
        match normalize_terminal_scrollback_lines(self.terminal_scrollback_lines) {
            0 => MAX_TERMINAL_SCROLLBACK_LINES as usize,
            lines => lines as usize,
        }
    }
}

impl Default for AppSettingsSummary {
    fn default() -> Self {
        Self {
            theme: "github-dark".to_string(),
            app_icon_color: Default::default(),
            theme_mode: Default::default(),
            light_theme: crate::themes::appearance::default_light_theme(),
            dark_theme: crate::themes::appearance::default_dark_theme(),
            background_image_path: None,
            background_image_fit: default_background_image_fit(),
            background_image_opacity: default_background_image_opacity(),
            background_content_opacity: default_background_content_opacity(),
            window_material: WindowMaterial::default(),
            window_decorations: WindowDecoration::default(),
            window_background_opacity: default_window_background_opacity(),
            language: "zh-CN".to_string(),
            terminal_font_family: "JetBrains Mono".to_string(),
            terminal_font_size: 16,
            cursor_style: default_cursor_style(),
            cursor_blink: default_cursor_blink(),
            custom_themes: crate::themes::ThemeCatalog::default(),
            terminal_theme: None,
            minimum_contrast_ratio: default_minimum_contrast_ratio(),
            ui_font_family: default_ui_font_family(),
            ui_font_size: default_ui_font_size(),
            terminal_line_height_percent: default_terminal_line_height_percent(),
            terminal_letter_spacing_tenths: 0,
            terminal_font_weight: default_terminal_font_weight(),
            terminal_font_weight_bold: default_terminal_font_weight_bold(),
            bold_default_foreground: false,
            font_smoothing: false,
            default_local_shell: String::new(),
            default_local_shell_args: Default::default(),
            x11_display: String::new(),
            x11_mode: Default::default(),
            x11_clipboard: false,
            terminal_scrollback_lines: 5000,
            terminal_bell_enabled: true,
            terminal_tab_bell_enabled: true,
            terminal_tab_activity_enabled: false,
            terminal_taskbar_flash_enabled: true,
            terminal_keep_alive_mode: default_terminal_keep_alive_mode(),
            terminal_keep_alive_interval: 30,
            terminal_timestamp_format: default_terminal_timestamp_format(),
            terminal_hardware_acceleration: true,
            terminal_show_workspace_padding: false,
            terminal_show_command_blocks: true,
            terminal_show_line_numbers: false,
            terminal_show_timestamps: false,
            terminal_wrap_mode: TerminalWrapMode::Character,
            terminal_show_wrap_markers: false,
            terminal_show_multi_line_paste_dialog: true,
            terminal_paste_image_as_path: true,
            terminal_reconnect_restore_cwd: false,
            terminal_duplicate_inherit_cwd: false,
            terminal_serial_reconnect_send_enter: default_serial_reconnect_send_enter(),
            terminal_low_latency_mode: false,
            terminal_zebra_stripes_enabled: default_terminal_zebra_stripes_enabled(),
            terminal_zebra_stripes_by_row: false,
            terminal_action_links_enabled: false,
            terminal_action_links_insert_commands: false,
            terminal_action_links_matchers: ActionLinksMatcherSettings::default(),
            search_custom_engines: default_search_engines(),
            ui_remote_stats_interval: 3,
            ui_remote_stats_show_users: false,
            ui_gpu_monitor_interval: 3,
            ui_ascend_npu_monitor_interval: 3,
            ui_process_manager_interval: 5,
            ui_docker_manager_interval: 10,
            ui_quick_cmd_view_mode: default_quick_cmd_view_mode(),
            ui_quick_cmd_sort_mode: default_quick_cmd_sort_mode(),
            ui_quick_cmd_selected_category: default_quick_cmd_selected_category(),
            ui_quick_cmd_sidebar_expanded_category_ids: Vec::new(),
            ui_saved_connections_sort_mode: default_saved_connections_sort_mode(),
            ui_saved_connections_expanded_group_ids: Vec::new(),
            ui_start_workspace_mode: default_start_workspace_mode(),
            ui_asset_sort_key: None,
            ui_asset_sort_direction: None,
            ui_header_status_mode: default_header_status_mode(),
            ui_header_status_visible: true,
            ui_file_explorer_show_hidden_files: true,
            ui_file_explorer_view_mode: TransferBrowserViewMode::List,
            ui_file_explorer_typing_mode: FileExplorerTypingMode::Search,
            ui_file_explorer_auto_sync_cwd_connection_ids: Vec::new(),
            ui_highlight_line_roles: true,
            ui_file_explorer_favorite_dirs_by_connection_id: HashMap::new(),
            ui_file_manager: FileManagerUiSettings::default(),
            ui_left_panel_width: 256,
            ui_right_panel_width: 288,
            ui_transfer_height: 180,
            ui_quick_cmd_height: 180,
            ui_quick_cmd_visible: true,
            ui_serial_send_height: 180,
            ui_serial_send_clear_after_send: false,
            ui_serial_send_visible: false,
            ui_active_left_panel: Some("fileExplorer".to_string()),
            ui_active_right_panel: Some("savedConnections".to_string()),
            ui_left_panel_collapsed: false,
            ui_right_panel_collapsed: false,
            ui_activity_bar_left_top: default_activity_left_top(),
            ui_activity_bar_left_bottom: default_activity_left_bottom(),
            ui_activity_bar_right_top: default_activity_right_top(),
            ui_activity_bar_right_bottom: default_activity_right_bottom(),
            ui_activity_bar_show_labels: false,
            ui_activity_bar_hidden_items: panel_visibility::default_hidden_items(),
            ui_panel_multi_open: false,
            ui_panel_open_mode: default_panel_open_mode(),
            ui_left_open_panels: Vec::new(),
            ui_right_open_panels: Vec::new(),
            ui_panel_stack_sizes: HashMap::new(),
            interaction_copy_on_select: false,
            interaction_free_type_enabled: true,
            interaction_allow_osc52_clipboard_write: true,
            interaction_right_click_paste: false,
            interaction_terminal_right_click_action: TerminalRightClickAction::Menu,
            interaction_mouse_events_require_alt: false,
            interaction_alternate_scroll: true,
            interaction_page_scroll_overlap_lines: DEFAULT_PAGE_SCROLL_OVERLAP_LINES,
            interaction_disable_alternate_screen: false,
            interaction_terminal_zoom_enabled: true,
            interaction_command_suggestions_enabled: true,
            interaction_credential_autofill_enabled: true,
            interaction_command_suggestion_min_chars: 2,
            interaction_command_suggestion_max_chars: 64,
            interaction_word_separators: " \t\r\n()[]{}\"':=,;|&<>".to_string(),
            interaction_duplicate_session_command_delay_ms: 1000,
            interaction_alt_as_meta: false,
            interaction_mac_ime_compatibility: true,
            interaction_tab_double_click_action: "disconnect_session".to_string(),
            interaction_tab_middle_click_action: "rename_tab".to_string(),
            interaction_tab_right_click_action: "none".to_string(),
            interaction_default_encoding: "UTF-8".to_string(),
            host_key_policy: "prompt".to_string(),
            transfer_download_path: String::new(),
            transfer_ask_save_location: false,
            transfer_external_editor_auto_upload: false,
            transfer_duplicate_strategy: "ask".to_string(),
            transfer_editor_type: "external".to_string(),
            transfer_internal_editor_display: InternalEditorDisplay::Window,
            transfer_internal_editor_font_size: default_internal_editor_font_size(),
            transfer_default_editor: String::new(),
            transfer_download_threads: 3,
            transfer_upload_threads: 3,
            transfer_max_retries: 2,
            transfer_buffer_size: 32,
            transfer_default_file_permissions: "644".to_string(),
            transfer_preserve_timestamps: true,
            transfer_resume_broken_transfer: true,
            recording_path: String::new(),
            recording_auto_start: false,
            recording_default_mode: RecordingMode::Transcript,
            recording_path_template: default_recording_path_template(),
            recording_include_io_labels: true,
            recording_include_input: false,
            recording_include_timestamps: true,
            recording_include_session_metadata: true,
            recording_rotation: RecordingRotationPolicy::Session,
            recording_existing_file_behavior: ExistingFileBehavior::Unique,
            recording_include_binary_transfer_payloads: false,
            recording_memory_limit_bytes: 5 * 1024 * 1024,
            diagnostics_level: "info".to_string(),
            diagnostics_retention_days: 7,
            diagnostics_log_shard_bytes: default_diagnostics_log_shard_bytes(),
            startup_mode: Default::default(),
            startup_targets: Vec::new(),
            startup_restore_window_layout: true,
            minimize_to_tray: false,
            launch_at_login: false,
            quake_mode_hotkey: String::new(),
            confirm_on_close: true,
            open_new_connection_after_save: false,
            browser_max_live_tabs: default_browser_max_live_tabs(),
            docker_relay: DockerRelaySettings::default(),
            connection_type_layout: Default::default(),
            action_layouts: Default::default(),
            enable_screen_lock: false,
            enable_startup_lock: false,
            enable_idle_lock: false,
            idle_lock_minutes: 0,
            has_master_password: false,
            keybindings: HashMap::new(),
        }
    }
}

fn default_activity_left_top() -> Vec<String> {
    vec![
        "fileExplorer".to_string(),
        "notes".to_string(),
        "network".to_string(),
        "securityAuth".to_string(),
    ]
}

fn default_activity_left_bottom() -> Vec<String> {
    vec![
        "syncBackupHistory".to_string(),
        "plugins".to_string(),
        "settings".to_string(),
    ]
}

fn default_activity_right_top() -> Vec<String> {
    vec![
        "savedConnections".to_string(),
        "aiAssistant".to_string(),
        "activeSessions".to_string(),
        "commandHistory".to_string(),
        "resourceMonitor".to_string(),
        "gpuMonitor".to_string(),
        "ascendNpuMonitor".to_string(),
        "processManager".to_string(),
        "dockerManager".to_string(),
    ]
}

fn default_activity_right_bottom() -> Vec<String> {
    vec![
        "quickCmdBar".to_string(),
        "serialSend".to_string(),
        "recording".to_string(),
        "lock".to_string(),
    ]
}

fn default_left_panel_width() -> u32 {
    256
}

fn default_right_panel_width() -> u32 {
    288
}

fn default_transfer_height() -> u32 {
    180
}

fn default_quick_cmd_height() -> u32 {
    180
}

fn default_serial_send_height() -> u32 {
    180
}

fn default_diagnostics_log_shard_bytes() -> u64 {
    crate::diagnostics::DEFAULT_LOG_SHARD_BYTES
}

fn default_quick_cmd_view_mode() -> String {
    "tile".to_string()
}

fn default_quick_cmd_sort_mode() -> String {
    "created".to_string()
}

fn default_quick_cmd_selected_category() -> String {
    "all".to_string()
}

fn default_header_status_mode() -> String {
    "session".to_string()
}

/// Tauri defaults panel presentation to docked. Multi-open is a separate
/// appearance preference and must not be encoded into this field.
pub fn default_panel_open_mode() -> String {
    "docked".to_string()
}

/// Only the explicit `floating` value enables floating presentation. Legacy,
/// unknown and obsolete values safely fall back to docked.
pub fn normalize_panel_open_mode(raw: &str) -> String {
    if raw.trim().eq_ignore_ascii_case("floating") {
        "floating".to_string()
    } else {
        "docked".to_string()
    }
}

fn default_terminal_keep_alive_mode() -> String {
    "compatible".to_string()
}

pub fn default_internal_editor_font_size() -> u16 {
    13
}

fn default_terminal_timestamp_format() -> String {
    DEFAULT_TERMINAL_TIMESTAMP_FORMAT.to_string()
}

fn default_serial_reconnect_send_enter() -> bool {
    false
}

fn default_terminal_zebra_stripes_enabled() -> bool {
    true
}

fn default_hardware_monitor_interval() -> u32 {
    3
}

fn default_recording_path_template() -> String {
    DEFAULT_RECORDING_PATH_TEMPLATE.to_string()
}

fn default_saved_connections_sort_mode() -> String {
    "default".to_string()
}

fn default_start_workspace_mode() -> String {
    "workbench".to_string()
}

fn default_background_image_fit() -> String {
    "cover".to_string()
}

fn default_minimum_contrast_ratio() -> String {
    "1".to_string()
}

fn default_ui_font_family() -> String {
    "Inter".to_string()
}

fn default_ui_font_size() -> u16 {
    16
}

pub const TERMINAL_LINE_HEIGHT_PERCENT: std::ops::RangeInclusive<u16> = 80..=200;
pub const TERMINAL_LETTER_SPACING_TENTHS: std::ops::RangeInclusive<i16> = -20..=50;

pub fn default_terminal_line_height_percent() -> u16 {
    100
}

fn default_terminal_font_weight() -> u16 {
    400
}

fn default_terminal_font_weight_bold() -> u16 {
    700
}

fn default_cursor_style() -> String {
    "block".to_string()
}

fn default_cursor_blink() -> bool {
    true
}

fn default_background_image_opacity() -> u8 {
    45
}

fn default_background_content_opacity() -> u8 {
    82
}

fn default_highlight_color_dark() -> String {
    "#79c0ff".to_string()
}

fn default_highlight_color_light() -> String {
    "#0969da".to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn alternate_screen_policy_defaults_off_independently_of_wheel_setting() {
        use super::AppSettingsSummary;

        assert!(!AppSettingsSummary::default().interaction_disable_alternate_screen);
        for wheel in [false, true] {
            let mut raw = serde_json::to_value(AppSettingsSummary::default()).unwrap();
            raw.as_object_mut()
                .unwrap()
                .remove("interaction_disable_alternate_screen");
            raw["interaction_alternate_scroll"] = serde_json::json!(wheel);
            let mut settings: AppSettingsSummary = serde_json::from_value(raw).unwrap();
            assert!(!settings.interaction_disable_alternate_screen);
            assert_eq!(settings.interaction_alternate_scroll, wheel);
            settings.interaction_disable_alternate_screen = true;
            let saved = serde_json::to_value(&settings).unwrap();
            let loaded: AppSettingsSummary = serde_json::from_value(saved).unwrap();
            assert!(loaded.interaction_disable_alternate_screen);
            assert_eq!(loaded.interaction_alternate_scroll, wheel);
        }
    }

    #[test]
    fn browser_live_tabs_default_to_eight_and_are_clamped() {
        use super::{
            AppSettingsSummary, MAX_BROWSER_MAX_LIVE_TABS, MIN_BROWSER_MAX_LIVE_TABS,
            normalize_browser_max_live_tabs,
        };

        assert_eq!(AppSettingsSummary::default().browser_max_live_tabs, 8);
        // A summary serialized before the field existed must still load with the
        // shipped default instead of failing.
        let mut legacy = serde_json::to_value(AppSettingsSummary::default()).unwrap();
        legacy
            .as_object_mut()
            .unwrap()
            .remove("browser_max_live_tabs");
        let settings: AppSettingsSummary = serde_json::from_value(legacy).unwrap();
        assert_eq!(settings.browser_max_live_tabs, 8);

        assert_eq!(
            normalize_browser_max_live_tabs(0),
            MIN_BROWSER_MAX_LIVE_TABS
        );
        assert_eq!(normalize_browser_max_live_tabs(1), 1);
        assert_eq!(normalize_browser_max_live_tabs(8), 8);
        assert_eq!(normalize_browser_max_live_tabs(16), 16);
        assert_eq!(
            normalize_browser_max_live_tabs(u8::MAX),
            MAX_BROWSER_MAX_LIVE_TABS
        );
    }

    #[test]
    fn page_scroll_overlap_defaults_on_for_legacy_settings_and_clamps() {
        use super::{
            AppSettingsSummary, DEFAULT_PAGE_SCROLL_OVERLAP_LINES, MAX_PAGE_SCROLL_OVERLAP_LINES,
            normalize_page_scroll_overlap_lines,
        };

        let mut legacy = serde_json::to_value(AppSettingsSummary::default()).unwrap();
        legacy
            .as_object_mut()
            .unwrap()
            .remove("interaction_page_scroll_overlap_lines");
        let settings: AppSettingsSummary = serde_json::from_value(legacy).unwrap();
        assert_eq!(
            settings.interaction_page_scroll_overlap_lines,
            DEFAULT_PAGE_SCROLL_OVERLAP_LINES
        );

        assert_eq!(normalize_page_scroll_overlap_lines(0), 0);
        assert_eq!(normalize_page_scroll_overlap_lines(3), 3);
        assert_eq!(
            normalize_page_scroll_overlap_lines(u32::MAX),
            MAX_PAGE_SCROLL_OVERLAP_LINES
        );
    }

    #[test]
    fn mac_matcher_defaults_on_for_legacy_settings_and_preserves_explicit_false() {
        for value in [serde_json::json!({}), serde_json::json!({"ipv4": false})] {
            let matchers: super::ActionLinksMatcherSettings =
                serde_json::from_value(value).unwrap();
            assert!(matchers.mac);
        }
        let matchers: super::ActionLinksMatcherSettings =
            serde_json::from_value(serde_json::json!({"mac": false})).unwrap();
        assert!(!matchers.mac);
        assert_eq!(serde_json::to_value(matchers).unwrap()["mac"], false);
        assert!(!super::AppSettingsSummary::default().terminal_action_links_enabled);
    }

    #[test]
    fn legacy_and_unknown_encoding_labels_round_trip_unchanged() {
        for label in ["UTF8", " CP936 ", "shift-jis", "euckr", "unknown", ""] {
            let mut document = serde_json::to_value(super::AppSettingsSummary::default()).unwrap();
            document["interaction_default_encoding"] = serde_json::json!(label);
            let settings: super::AppSettingsSummary = serde_json::from_value(document).unwrap();
            assert_eq!(
                serde_json::to_value(settings).unwrap()["interaction_default_encoding"],
                label
            );
        }
    }

    use super::{
        AppSettingsSummary, FileExplorerTypingMode, TransferBrowserViewMode,
        default_panel_open_mode, normalize_panel_open_mode,
    };

    #[test]
    fn file_explorer_view_mode_uses_tauri_compatible_values() {
        assert_eq!(
            TransferBrowserViewMode::from_compat_value("tree"),
            TransferBrowserViewMode::Tree
        );
        assert_eq!(
            TransferBrowserViewMode::from_compat_value(" TREE "),
            TransferBrowserViewMode::Tree
        );
        assert_eq!(
            TransferBrowserViewMode::from_compat_value("invalid"),
            TransferBrowserViewMode::List
        );
        assert_eq!(TransferBrowserViewMode::Tree.compat_value(), "tree");
        assert_eq!(TransferBrowserViewMode::List.compat_value(), "list");
    }

    #[test]
    fn file_explorer_typing_mode_defaults_to_search_and_accepts_compat_values() {
        assert_eq!(
            FileExplorerTypingMode::from_compat_value(" SELECT "),
            FileExplorerTypingMode::Select
        );
        assert_eq!(
            FileExplorerTypingMode::from_compat_value("unknown"),
            FileExplorerTypingMode::Search
        );
        assert_eq!(FileExplorerTypingMode::Select.compat_value(), "select");
        assert_eq!(
            AppSettingsSummary::default().ui_file_explorer_typing_mode,
            FileExplorerTypingMode::Search
        );
    }

    #[test]
    fn default_panel_open_mode_is_docked() {
        assert_eq!(default_panel_open_mode(), "docked");
    }

    #[test]
    fn normalize_panel_open_mode_accepts_only_floating() {
        assert_eq!(normalize_panel_open_mode("floating"), "floating");
        assert_eq!(normalize_panel_open_mode(" FLOATING "), "floating");
    }

    #[test]
    fn normalize_panel_open_mode_falls_back_to_docked() {
        assert_eq!(normalize_panel_open_mode("docked"), "docked");
        assert_eq!(normalize_panel_open_mode("multi"), "docked");
        assert_eq!(normalize_panel_open_mode(""), "docked");
        assert_eq!(normalize_panel_open_mode("unknown"), "docked");
    }

    #[test]
    fn summary_default_has_empty_hidden_items_and_docked_mode() {
        let summary = AppSettingsSummary::default();
        assert_eq!(
            summary.ui_activity_bar_hidden_items,
            crate::models::settings::panel_visibility::default_hidden_items()
        );
        assert_eq!(summary.ui_panel_open_mode, "docked");
        assert!(!summary.ui_panel_multi_open);
        assert_eq!(
            summary.ui_file_explorer_view_mode,
            TransferBrowserViewMode::List
        );
    }

    #[test]
    fn host_tools_are_absent_from_new_and_legacy_default_activity_layouts() {
        let defaults = AppSettingsSummary::default();
        let mut legacy = serde_json::to_value(&defaults).unwrap();
        legacy
            .as_object_mut()
            .unwrap()
            .remove("ui_activity_bar_right_top");
        let restored: AppSettingsSummary = serde_json::from_value(legacy).unwrap();
        for summary in [defaults, restored] {
            assert!(
                !summary
                    .ui_activity_bar_right_top
                    .iter()
                    .any(|id| matches!(id.as_str(), "portsManager" | "servicesManager"))
            );
        }
    }

    #[test]
    fn free_type_and_osc52_write_default_on_and_round_trip_false() {
        let defaults = AppSettingsSummary::default();
        assert!(defaults.interaction_free_type_enabled);
        assert!(defaults.interaction_allow_osc52_clipboard_write);
        let mut legacy = serde_json::to_value(defaults).unwrap();
        let fields = legacy.as_object_mut().unwrap();
        fields.remove("interaction_free_type_enabled");
        fields.remove("interaction_allow_osc52_clipboard_write");
        let mut restored: AppSettingsSummary = serde_json::from_value(legacy).unwrap();
        assert!(restored.interaction_free_type_enabled);
        assert!(restored.interaction_allow_osc52_clipboard_write);
        restored.interaction_free_type_enabled = false;
        restored.interaction_allow_osc52_clipboard_write = false;
        let restored: AppSettingsSummary =
            serde_json::from_value(serde_json::to_value(restored).unwrap()).unwrap();
        assert!(!restored.interaction_free_type_enabled);
        assert!(!restored.interaction_allow_osc52_clipboard_write);
    }

    #[test]
    fn summary_deserializes_missing_new_fields_to_defaults() {
        // A minimal JSON document (legacy shape) must fill the new fields with
        // serde defaults rather than failing to deserialize. Built from a raw
        // string to avoid the `json!` macro recursion limit on this many keys.
        let json = r#"{
            "theme": "github-dark",
            "language": "en",
            "terminal_font_family": "JetBrains Mono",
            "terminal_font_size": 16,
            "x11_display": "",
            "terminal_scrollback_lines": 5000,
            "terminal_keep_alive_interval": 30,
            "terminal_hardware_acceleration": true,
            "terminal_show_workspace_padding": false,
            "terminal_show_line_numbers": false,
            "terminal_show_timestamps": false,
            "terminal_show_multi_line_paste_dialog": true,
            "terminal_paste_image_as_path": true,
            "ui_show_remote_stats": true,
            "ui_remote_stats_interval": 3,
            "ui_show_process_manager": true,
            "ui_process_manager_interval": 5,
            "ui_show_docker_manager": true,
            "ui_docker_manager_interval": 10,
            "interaction_copy_on_select": false,
            "interaction_right_click_paste": false,
            "interaction_command_suggestions_enabled": true,
            "interaction_command_suggestion_min_chars": 2,
            "interaction_command_suggestion_max_chars": 64,
            "interaction_word_separators": " ",
            "interaction_duplicate_session_command_delay_ms": 1000,
            "interaction_alt_as_meta": false,
            "interaction_mac_ime_compatibility": true,
            "interaction_tab_double_click_action": "disconnect_session",
            "interaction_tab_middle_click_action": "rename_tab",
            "interaction_tab_right_click_action": "none",
            "interaction_default_encoding": "UTF-8",
            "host_key_policy": "prompt",
            "transfer_download_path": "",
            "transfer_ask_save_location": false,
            "transfer_duplicate_strategy": "ask",
            "transfer_editor_type": "external",
            "transfer_default_editor": "",
            "transfer_download_threads": 3,
            "transfer_upload_threads": 3,
            "transfer_max_retries": 2,
            "transfer_buffer_size": 32,
            "transfer_default_file_permissions": "644",
            "transfer_preserve_timestamps": true,
            "transfer_resume_broken_transfer": true,
            "recording_path": "",
            "recording_auto_start": false,
            "recording_include_io_labels": true,
            "recording_include_timestamps": true,
            "recording_memory_limit_bytes": 5242880,
            "diagnostics_level": "info",
            "diagnostics_retention_days": 7,
            "startup_restore": false,
            "confirm_on_close": true,
            "enable_screen_lock": false,
            "idle_lock_minutes": 0,
            "has_master_password": false,
            "keybindings": {}
        }"#;

        let summary: AppSettingsSummary =
            serde_json::from_str(json).expect("legacy summary deserializes");
        assert!(summary.default_local_shell.is_empty());
        assert!(summary.default_local_shell_args.is_empty());
        assert!(summary.terminal_bell_enabled);
        assert!(AppSettingsSummary::default().terminal_bell_enabled);
        assert!(summary.terminal_show_command_blocks);
        assert!(AppSettingsSummary::default().terminal_show_command_blocks);
        assert_eq!(
            summary.ui_activity_bar_hidden_items,
            crate::models::settings::panel_visibility::default_hidden_items()
        );
        assert_eq!(summary.ui_panel_open_mode, "docked");
        assert!(!summary.ui_panel_multi_open);
        // Legacy documents lack the asset/start-workspace UI settings; they must
        // fall back to their serde defaults instead of failing to load.
        assert_eq!(summary.ui_start_workspace_mode, "workbench");
        assert!(summary.ui_asset_sort_key.is_none());
        assert!(summary.ui_asset_sort_direction.is_none());
        assert!(!summary.terminal_reconnect_restore_cwd);
        assert!(!summary.terminal_duplicate_inherit_cwd);
        assert!(!AppSettingsSummary::default().terminal_duplicate_inherit_cwd);
        assert!(!summary.terminal_serial_reconnect_send_enter);
        assert!(!summary.ui_remote_stats_show_users);
        assert_eq!(summary.transfer_internal_editor_font_size, 13);
        assert!(!summary.transfer_external_editor_auto_upload);
        // The credential autofill switch joins the command-suggestion switch in
        // defaulting on, so legacy documents keep the panel enabled.
        assert!(summary.interaction_credential_autofill_enabled);
        // The new connection switch is opt-in: legacy documents keep saving
        // without opening.
        assert!(!summary.open_new_connection_after_save);
        // Action-link command insertion is opt-in too; legacy documents keep
        // submitting commands immediately.
        assert!(!summary.terminal_action_links_insert_commands);
        assert_eq!(
            summary.diagnostics_log_shard_bytes,
            crate::diagnostics::DEFAULT_LOG_SHARD_BYTES,
            "legacy documents without a shard size must log into 10 MiB files"
        );
    }

    #[test]
    fn terminal_bell_summary_defaults_on_and_round_trips_disabled() {
        let mut value = serde_json::to_value(AppSettingsSummary::default()).unwrap();
        assert_eq!(value["terminal_bell_enabled"], true);
        value
            .as_object_mut()
            .unwrap()
            .remove("terminal_bell_enabled");
        let mut settings: AppSettingsSummary = serde_json::from_value(value).unwrap();
        assert!(settings.terminal_bell_enabled);
        settings.terminal_bell_enabled = false;
        let restored: AppSettingsSummary =
            serde_json::from_value(serde_json::to_value(settings).unwrap()).unwrap();
        assert!(!restored.terminal_bell_enabled);
    }

    #[test]
    fn action_layouts_defaults_for_legacy_summaries() {
        let mut value = serde_json::to_value(AppSettingsSummary::default()).unwrap();
        value.as_object_mut().unwrap().remove("action_layouts");
        let legacy: AppSettingsSummary = serde_json::from_value(value).unwrap();
        assert_eq!(legacy.action_layouts, Default::default());
    }

    #[test]
    fn connection_type_layout_defaults_for_legacy_summaries() {
        let mut value = serde_json::to_value(AppSettingsSummary::default()).unwrap();
        value
            .as_object_mut()
            .unwrap()
            .remove("connection_type_layout");
        let legacy: AppSettingsSummary = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(legacy.connection_type_layout, Default::default());
        value["connection_type_layout"] =
            serde_json::json!({"order": ["ftp", "ssh"], "hidden": ["telnet"], "future": 42});
        let settings: AppSettingsSummary = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(
            serde_json::to_value(settings).unwrap()["connection_type_layout"],
            value["connection_type_layout"]
        );
    }

    #[test]
    fn new_connection_auto_open_is_opt_in() {
        let mut value = serde_json::to_value(AppSettingsSummary::default()).unwrap();
        value
            .as_object_mut()
            .unwrap()
            .remove("open_new_connection_after_save");
        let legacy: AppSettingsSummary = serde_json::from_value(value.clone()).unwrap();
        assert!(!legacy.open_new_connection_after_save);

        for enabled in [true, false] {
            value["open_new_connection_after_save"] = serde_json::json!(enabled);
            let restored: AppSettingsSummary = serde_json::from_value(value.clone()).unwrap();
            assert_eq!(restored.open_new_connection_after_save, enabled);
            let round_trip: AppSettingsSummary =
                serde_json::from_str(&serde_json::to_string(&restored).unwrap()).unwrap();
            assert_eq!(round_trip.open_new_connection_after_save, enabled);
        }
    }

    #[test]
    fn action_link_insert_commands_is_opt_in() {
        let mut value = serde_json::to_value(AppSettingsSummary::default()).unwrap();
        value
            .as_object_mut()
            .unwrap()
            .remove("terminal_action_links_insert_commands");
        let legacy: AppSettingsSummary = serde_json::from_value(value.clone()).unwrap();
        assert!(!legacy.terminal_action_links_insert_commands);

        for enabled in [true, false] {
            value["terminal_action_links_insert_commands"] = serde_json::json!(enabled);
            let restored: AppSettingsSummary = serde_json::from_value(value.clone()).unwrap();
            assert_eq!(restored.terminal_action_links_insert_commands, enabled);
            let round_trip: AppSettingsSummary =
                serde_json::from_str(&serde_json::to_string(&restored).unwrap()).unwrap();
            assert_eq!(round_trip.terminal_action_links_insert_commands, enabled);
        }
    }

    #[test]
    fn serial_reconnect_enter_is_opt_in_and_preserves_saved_values() {
        let mut value = serde_json::to_value(AppSettingsSummary::default()).unwrap();
        assert_eq!(value["terminal_serial_reconnect_send_enter"], false);
        value
            .as_object_mut()
            .unwrap()
            .remove("terminal_serial_reconnect_send_enter");
        let legacy: AppSettingsSummary = serde_json::from_value(value.clone()).unwrap();
        assert!(!legacy.terminal_serial_reconnect_send_enter);
        for enabled in [true, false] {
            value["terminal_serial_reconnect_send_enter"] = serde_json::json!(enabled);
            let restored: AppSettingsSummary = serde_json::from_value(value.clone()).unwrap();
            assert_eq!(restored.terminal_serial_reconnect_send_enter, enabled);
            let round_trip: AppSettingsSummary =
                serde_json::from_str(&serde_json::to_string(&restored).unwrap()).unwrap();
            assert_eq!(round_trip.terminal_serial_reconnect_send_enter, enabled);
        }
    }

    #[test]
    fn login_monitoring_is_opt_in_for_legacy_settings_and_roundtrips() {
        let mut value = serde_json::to_value(AppSettingsSummary::default()).unwrap();
        value
            .as_object_mut()
            .unwrap()
            .remove("ui_remote_stats_show_users");
        let mut summary: AppSettingsSummary = serde_json::from_value(value).unwrap();
        assert!(!summary.ui_remote_stats_show_users);
        summary.ui_remote_stats_show_users = true;
        let restored: AppSettingsSummary =
            serde_json::from_str(&serde_json::to_string(&summary).unwrap()).unwrap();
        assert!(restored.ui_remote_stats_show_users);
    }

    #[test]
    fn summary_default_start_workspace_and_asset_sort() {
        let summary = AppSettingsSummary::default();
        assert_eq!(summary.ui_quick_cmd_selected_category, "all");
        assert!(
            summary
                .ui_quick_cmd_sidebar_expanded_category_ids
                .is_empty()
        );
        assert_eq!(summary.ui_start_workspace_mode, "workbench");
        assert!(summary.ui_asset_sort_key.is_none());
        assert!(summary.ui_asset_sort_direction.is_none());
    }

    #[test]
    fn missing_activity_layout_defaults_to_plugins_before_settings() {
        let mut value = serde_json::to_value(AppSettingsSummary::default()).expect("serializes");
        value
            .as_object_mut()
            .expect("object")
            .remove("ui_activity_bar_left_bottom");
        let summary: AppSettingsSummary = serde_json::from_value(value).expect("legacy settings");
        assert_eq!(
            summary.ui_activity_bar_left_bottom,
            ["syncBackupHistory", "plugins", "settings"]
        );
    }

    #[test]
    fn recording_input_is_explicit_opt_in_for_current_and_legacy_settings() {
        let mut value = serde_json::to_value(AppSettingsSummary::default()).unwrap();
        assert_eq!(value["recording_include_input"], false);
        value
            .as_object_mut()
            .unwrap()
            .remove("recording_include_input");
        let mut decoded: AppSettingsSummary = serde_json::from_value(value).unwrap();
        assert!(!decoded.recording_include_input);
        decoded.recording_include_input = true;
        let roundtrip: AppSettingsSummary =
            serde_json::from_str(&serde_json::to_string(&decoded).unwrap()).unwrap();
        assert!(roundtrip.recording_include_input);
    }

    #[test]
    fn summary_roundtrips_asset_and_start_workspace_settings() {
        let summary = AppSettingsSummary {
            ui_start_workspace_mode: "assets".to_string(),
            ui_asset_sort_key: Some("hostname".to_string()),
            ui_asset_sort_direction: Some("desc".to_string()),
            ..AppSettingsSummary::default()
        };

        let encoded = serde_json::to_string(&summary).expect("serializes");
        let decoded: AppSettingsSummary = serde_json::from_str(&encoded).expect("round-trips");
        assert_eq!(decoded.ui_start_workspace_mode, "assets");
        assert_eq!(decoded.ui_asset_sort_key.as_deref(), Some("hostname"));
        assert_eq!(decoded.ui_asset_sort_direction.as_deref(), Some("desc"));
    }

    #[test]
    fn row_stripes_are_opt_in_for_current_and_legacy_settings() {
        let mut value = serde_json::to_value(AppSettingsSummary::default()).unwrap();
        assert_eq!(value["terminal_zebra_stripes_by_row"], false);
        value
            .as_object_mut()
            .unwrap()
            .remove("terminal_zebra_stripes_by_row");
        let mut settings: AppSettingsSummary = serde_json::from_value(value).unwrap();
        assert!(!settings.terminal_zebra_stripes_by_row);
        settings.terminal_zebra_stripes_by_row = true;
        let roundtrip: AppSettingsSummary =
            serde_json::from_value(serde_json::to_value(settings).unwrap()).unwrap();
        assert!(roundtrip.terminal_zebra_stripes_by_row);
    }

    #[test]
    fn summary_missing_quick_command_category_defaults_to_all() {
        let mut value = serde_json::to_value(AppSettingsSummary::default()).expect("serializes");
        value
            .as_object_mut()
            .expect("settings object")
            .remove("ui_quick_cmd_selected_category");
        let summary: AppSettingsSummary = serde_json::from_value(value).expect("legacy settings");
        assert_eq!(summary.ui_quick_cmd_selected_category, "all");
        assert!(
            summary
                .ui_quick_cmd_sidebar_expanded_category_ids
                .is_empty()
        );
    }
}

#[cfg(test)]
mod file_manager_tests {
    use super::{FileManagerPaneRestore, FileManagerSourceRestore, FileManagerUiSettings};
    use serde_json::json;

    #[test]
    fn old_file_manager_settings_load_with_new_defaults() {
        let settings: FileManagerUiSettings =
            serde_json::from_value(json!({"left": {"path": "/tmp"}, "split_percent": 40})).unwrap();
        assert_eq!(settings.left.path, "/tmp");
        assert_eq!(settings.left.raw_path_token, None);
        assert_eq!(settings.left_view.row_height, 30);
        assert_eq!(
            settings.left_view.visible_columns,
            ["name", "size", "modified", "permissions"]
        );
        assert!(settings.right_view.directories.is_empty());
    }

    #[test]
    fn file_manager_raw_directory_and_column_preferences_round_trip() {
        let mut settings = FileManagerUiSettings::default();
        settings.left_view.fixed_column_widths = true;
        settings.left_view.column_widths.insert("name".into(), 400);
        settings.left_view.row_height = 28;
        settings.left_view.directories.push(FileManagerPaneRestore {
            source: FileManagerSourceRestore::Connection {
                id: "saved-ssh".into(),
            },
            path: "/目录".into(),
            raw_path_token: Some("opaque".into()),
        });
        let json = serde_json::to_value(&settings).unwrap();
        assert_eq!(FileManagerUiSettings::from_compat_value(&json), settings);
    }

    #[test]
    fn damaged_file_manager_layout_keeps_valid_directory_memories() {
        let value = json!({
            "split_percent": -50, "queue_height": 999999,
            "left_view": {"row_height": 600, "column_widths": {"size": -1, "modified": 50000, "permissions": "bad"},
                "visible_columns": ["size"], "directories": [{"source": {"kind": "local"}, "path": "/kept"}]},
            "right_view": {"directories": [{"source": {"kind": "future"}, "path": "/unknown"}, {"source": {"kind": "local"}, "path": "/valid"}]}
        });
        let settings = FileManagerUiSettings::from_compat_value(&value);
        assert_eq!(settings.split_percent, 20);
        assert_eq!(settings.queue_height, 600);
        assert_eq!(settings.left_view.row_height, 30);
        assert_eq!(settings.left_view.column_widths["size"], 72);
        assert_eq!(settings.left_view.column_widths["modified"], 2000);
        assert_eq!(settings.left_view.visible_columns, ["name", "size"]);
        assert_eq!(settings.left_view.directories[0].path, "/kept");
        assert_eq!(settings.right_view.directories[0].path, "/valid");
    }
}
