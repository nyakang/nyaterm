//! Application settings document persistence.
//!
//! Split out of `storage.rs` by domain. Every method here reads or writes the
//! single app settings document and returns the refreshed
//! [`AppSettingsSummary`]; document keys, field names and defaults are
//! unchanged.

use nyaterm_core::models::settings::{
    TERMINAL_LETTER_SPACING_TENTHS, TERMINAL_LINE_HEIGHT_PERCENT, TerminalWrapMode,
    default_terminal_line_height_percent, normalize_terminal_scrollback_lines,
};
use nyaterm_core::models::window_decoration::WindowDecoration;
use nyaterm_core::models::window_material::{WindowMaterial, default_window_background_opacity};
use nyaterm_core::themes::appearance::{ThemeMode, default_dark_theme, default_light_theme};
use redb::{ReadableTable, ReadableTableMetadata};
use std::collections::HashMap;

use super::{
    ConnectionStore, LEGACY_TEXT_MASTER_KEY, META_MASTER_KEY, META_TABLE, SETTINGS_DEFAULT,
    SETTINGS_DEVICE_WINDOW_MANIFEST, SETTINGS_MAIN_WINDOW_STATE, SETTINGS_TABLE, StorageError,
    TEXT_DOCS_TABLE, json_bool, json_path, json_string_vec, set_nested_json_value,
    write_json_in_txn,
};

use nyaterm_core::models::workspace_manifest::DeviceWindowManifest;
use nyaterm_core::{
    AppSettingsSummary, CredentialCrypto, DEFAULT_RECORDING_PATH_TEMPLATE,
    DEFAULT_TERMINAL_TIMESTAMP_FORMAT, ExistingFileBehavior, FileExplorerTypingMode,
    FileManagerUiSettings, InternalEditorDisplay, RecordingMode, RecordingRotationPolicy,
    SearchEngineConfig, TerminalRightClickAction, TransferBrowserViewMode, WorkspaceId,
    WorkspaceRestoreManifest, WorkspaceRestoreState, WorkspaceSessionState, WorkspaceUiState,
    default_panel_open_mode, default_search_engines, normalize_panel_open_mode,
};

/// Read-only provenance for startup; never serialized into user settings.
#[derive(Debug, Clone)]
pub struct WorkspaceStartupRestore {
    pub manifest: WorkspaceRestoreManifest,
    pub is_default_workspace: bool,
    pub startup_mode: nyaterm_core::models::startup::StartupMode,
}

fn startup_mode_from_document(
    value: &serde_json::Value,
) -> nyaterm_core::models::startup::StartupMode {
    json_path(value, &["general", "startup_mode"])
        .cloned()
        .unwrap_or_else(|| {
            serde_json::Value::Bool(json_bool(value, &["general", "startup_restore"], false))
        })
        .into()
}

fn read_app_icon_color(
    value: &serde_json::Value,
) -> Result<nyaterm_core::themes::appearance::AppIconColor, StorageError> {
    match json_path(value, &["appearance", "app_icon_color"]) {
        None => Ok(Default::default()),
        Some(serde_json::Value::String(raw)) => Ok(raw.clone().into()),
        Some(_) => Err(StorageError::InvalidData(
            "appearance.app_icon_color must be a string".into(),
        )),
    }
}

pub(super) fn read_theme_preferences(
    value: &serde_json::Value,
) -> Result<(ThemeMode, String, String), StorageError> {
    let read = |key: &str, fallback: String| match json_path(value, &["appearance", key]) {
        None => Ok(fallback),
        Some(serde_json::Value::String(value)) => Ok(value.clone()),
        Some(_) => Err(StorageError::InvalidData(format!(
            "appearance.{key} must be a string"
        ))),
    };
    Ok((
        ThemeMode::from(read("theme_mode", "manual".into())?),
        read("light_theme", default_light_theme())?,
        read("dark_theme", default_dark_theme())?,
    ))
}

// Reject malformed known fields before an unrelated save can replace their data.
fn read_window_appearance(
    value: &serde_json::Value,
) -> Result<(WindowMaterial, u8, WindowDecoration), StorageError> {
    let decorations = match json_path(value, &["appearance", "window_decorations"]) {
        None => WindowDecoration::default(),
        Some(serde_json::Value::String(value)) => WindowDecoration::from(value.clone()),
        Some(_) => {
            return Err(StorageError::InvalidData(
                "window decorations must be a string".into(),
            ));
        }
    };
    let material = match json_path(value, &["appearance", "window_material"]) {
        None => WindowMaterial::Opaque,
        Some(serde_json::Value::String(material)) => WindowMaterial::from(material.clone()),
        Some(_) => {
            return Err(StorageError::InvalidData(
                "window material must be a string".into(),
            ));
        }
    };
    let opacity = match json_path(value, &["appearance", "window_background_opacity"]) {
        None => default_window_background_opacity(),
        Some(value) => value
            .as_u64()
            .map(|value| value.min(100) as u8)
            .or_else(|| value.as_i64().map(|value| value.clamp(0, 100) as u8))
            .ok_or_else(|| {
                StorageError::InvalidData("window background opacity must be an integer".into())
            })?,
    };
    Ok((material, opacity, decorations))
}

impl ConnectionStore {
    pub(super) fn migrate_legacy_panel_visibility(&self) -> Result<(), StorageError> {
        let mut value = self.load_settings_value()?;
        if nyaterm_core::models::settings::panel_visibility::migrate_legacy_panel_visibility(
            &mut value,
        )
        .map_err(StorageError::InvalidData)?
        {
            self.save_settings_value(&value)?;
        }
        Ok(())
    }

    pub fn load_app_settings_summary(&self) -> Result<AppSettingsSummary, StorageError> {
        let mut value = self.load_settings_value()?;
        nyaterm_core::models::settings::panel_visibility::migrate_legacy_panel_visibility(
            &mut value,
        )
        .map_err(StorageError::InvalidData)?;
        let (window_material, window_background_opacity, window_decorations) =
            read_window_appearance(&value)?;
        let (theme_mode, light_theme, dark_theme) = read_theme_preferences(&value)?;
        Ok(AppSettingsSummary {
            app_icon_color: read_app_icon_color(&value)?,
            theme_mode,
            light_theme,
            dark_theme,
            window_material,
            window_decorations,
            window_background_opacity,
            theme: json_string(&value, &["appearance", "theme"], "github-dark"),
            custom_themes: json_path(&value, &["appearance", "custom_themes"])
                .cloned()
                .map(nyaterm_core::themes::ThemeCatalog)
                .unwrap_or_default(),
            background_image_path: json_path(&value, &["appearance", "background_image_path"])
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string()),
            background_image_fit: json_string(
                &value,
                &["appearance", "background_image_fit"],
                "cover",
            ),
            background_image_opacity: {
                let raw = json_path(&value, &["appearance", "background_image_opacity"]);
                raw.and_then(|v| v.as_f64())
                    .map(|v| {
                        // Accept both 0..1 float (Tauri) and 0..100 percent.
                        if v <= 1.0 {
                            (v * 100.0).round() as u8
                        } else {
                            v.round() as u8
                        }
                    })
                    .unwrap_or(45)
                    .clamp(0, 100)
            },
            background_content_opacity: {
                let raw = json_path(&value, &["appearance", "background_opacity"]);
                raw.and_then(|v| v.as_f64())
                    .map(|v| {
                        if v <= 1.0 {
                            (v * 100.0).round() as u8
                        } else {
                            v.round() as u8
                        }
                    })
                    .unwrap_or(82)
                    .clamp(0, 100)
            },
            // Tauri UiConfig.language (not translation.target_language).
            language: json_string(&value, &["ui", "language"], "en"),
            terminal_font_family: json_string(
                &value,
                &["appearance", "font_family"],
                "JetBrains Mono",
            ),
            terminal_font_size: json_u16(&value, &["appearance", "font_size"], 16),
            cursor_style: {
                let raw = json_string(&value, &["appearance", "cursor_style"], "block");
                match raw.as_str() {
                    "underline" | "bar" | "block" => raw,
                    _ => "block".to_string(),
                }
            },
            cursor_blink: json_bool(&value, &["appearance", "cursor_blink"], true),
            terminal_theme: {
                json_path(&value, &["appearance", "terminal_theme"])
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string())
            },
            minimum_contrast_ratio: {
                let raw = json_path(&value, &["appearance", "minimum_contrast_ratio"]);
                let num = raw.and_then(|v| {
                    v.as_f64()
                        .or_else(|| v.as_str().and_then(|s| s.parse::<f64>().ok()))
                });
                match num {
                    Some(1.0) => "1".to_string(),
                    Some(3.0) => "3".to_string(),
                    Some(4.5) => "4.5".to_string(),
                    Some(7.0) => "7".to_string(),
                    Some(21.0) => "21".to_string(),
                    _ => "1".to_string(),
                }
            },
            ui_font_family: json_string(&value, &["appearance", "ui_font_family"], "Inter"),
            ui_font_size: json_u16(&value, &["appearance", "ui_font_size"], 16).clamp(12, 24),
            terminal_line_height_percent: json_u16(
                &value,
                &["appearance", "line_height_percent"],
                default_terminal_line_height_percent(),
            )
            .clamp(
                *TERMINAL_LINE_HEIGHT_PERCENT.start(),
                *TERMINAL_LINE_HEIGHT_PERCENT.end(),
            ),
            terminal_letter_spacing_tenths: json_path(
                &value,
                &["appearance", "letter_spacing_tenths"],
            )
            .and_then(serde_json::Value::as_i64)
            .and_then(|v| i16::try_from(v).ok())
            .unwrap_or_default()
            .clamp(
                *TERMINAL_LETTER_SPACING_TENTHS.start(),
                *TERMINAL_LETTER_SPACING_TENTHS.end(),
            ),
            terminal_font_weight: {
                let w = json_u16(&value, &["appearance", "font_weight"], 400);
                match w {
                    300 | 400 | 500 | 600 | 700 | 800 => w,
                    _ => 400,
                }
            },
            terminal_font_weight_bold: {
                let w = json_u16(&value, &["appearance", "font_weight_bold"], 700);
                match w {
                    300 | 400 | 500 | 600 | 700 | 800 => w,
                    _ => 700,
                }
            },
            bold_default_foreground: json_bool(
                &value,
                &["appearance", "bold_default_foreground"],
                false,
            ),
            font_smoothing: json_bool(&value, &["appearance", "font_smoothing"], false),
            default_local_shell: json_string(&value, &["terminal", "default_local_shell"], ""),
            default_local_shell_args: json_string(
                &value,
                &["terminal", "default_local_shell_args"],
                "",
            )
            .into(),
            x11_display: json_string(&value, &["terminal", "x11_display"], ""),
            x11_mode: nyaterm_core::x11::X11Mode::parse(&json_string(
                &value,
                &["terminal", "x11_mode"],
                "auto",
            )),
            x11_clipboard: json_bool(&value, &["terminal", "x11_clipboard"], false),
            terminal_scrollback_lines: normalize_terminal_scrollback_lines(json_u32(
                &value,
                &["terminal", "scrollback_lines"],
                5000,
            )),
            terminal_bell_enabled: json_bool(&value, &["terminal", "bell_enabled"], true),
            terminal_tab_bell_enabled: json_bool(&value, &["terminal", "tab_bell_enabled"], true),
            terminal_tab_activity_enabled: json_bool(
                &value,
                &["terminal", "tab_activity_enabled"],
                false,
            ),
            terminal_taskbar_flash_enabled: json_bool(
                &value,
                &["terminal", "taskbar_flash_enabled"],
                true,
            ),
            terminal_keep_alive_mode: normalize_keep_alive_mode(&json_string(
                &value,
                &["terminal", "keep_alive_mode"],
                "compatible",
            )),
            terminal_keep_alive_interval: json_u32(
                &value,
                &["terminal", "keep_alive_interval"],
                30,
            )
            .min(600),
            terminal_timestamp_format: normalize_timestamp_format(&json_string(
                &value,
                &["terminal", "timestamp_format"],
                DEFAULT_TERMINAL_TIMESTAMP_FORMAT,
            )),
            terminal_hardware_acceleration: json_bool(
                &value,
                &["terminal", "hardware_acceleration"],
                true,
            ),
            terminal_show_workspace_padding: json_bool(
                &value,
                &["terminal", "show_workspace_padding"],
                false,
            ),
            terminal_show_command_blocks: json_bool(
                &value,
                &["terminal", "show_command_blocks"],
                true,
            ),
            terminal_show_line_numbers: json_bool(
                &value,
                &["terminal", "show_line_numbers"],
                false,
            ),
            terminal_show_timestamps: json_bool(&value, &["terminal", "show_timestamps"], false),
            terminal_wrap_mode: TerminalWrapMode::from_compat_value(
                json_path(&value, &["terminal", "wrap_mode"])
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("character"),
            ),
            terminal_show_wrap_markers: json_bool(
                &value,
                &["terminal", "show_wrap_markers"],
                false,
            ),
            terminal_show_multi_line_paste_dialog: json_bool(
                &value,
                &["terminal", "show_multi_line_paste_dialog"],
                true,
            ),
            terminal_paste_image_as_path: json_bool(
                &value,
                &["terminal", "paste_image_as_path"],
                true,
            ),
            terminal_reconnect_restore_cwd: json_bool(
                &value,
                &["terminal", "reconnect_restore_cwd"],
                false,
            ),
            terminal_duplicate_inherit_cwd: json_bool(
                &value,
                &["terminal", "duplicate_inherit_cwd"],
                false,
            ),
            terminal_serial_reconnect_send_enter: json_bool(
                &value,
                &["terminal", "serial_reconnect_send_enter"],
                false,
            ),
            terminal_low_latency_mode: json_bool(&value, &["terminal", "low_latency_mode"], false),
            terminal_zebra_stripes_enabled: json_bool(
                &value,
                &["terminal", "zebra_stripes_enabled"],
                true,
            ),
            terminal_zebra_stripes_by_row: json_bool(
                &value,
                &["terminal", "zebra_stripes_by_row"],
                false,
            ),
            terminal_action_links_enabled: json_bool(
                &value,
                &["terminal", "action_links_enabled"],
                false,
            ),
            terminal_action_links_insert_commands: json_bool(
                &value,
                &["terminal", "action_links_insert_commands"],
                false,
            ),
            terminal_action_links_matchers: load_action_links_matchers(&value),
            search_custom_engines: load_search_engines(&value),
            ui_remote_stats_interval: json_u32(&value, &["ui", "remote_stats_interval"], 3)
                .clamp(1, 60),
            ui_remote_stats_show_users: json_bool(
                &value,
                &["ui", "remote_stats_show_users"],
                false,
            ),
            ui_gpu_monitor_interval: json_u32(&value, &["ui", "gpu_monitor_interval"], 3)
                .clamp(3, 120),
            ui_ascend_npu_monitor_interval: json_u32(
                &value,
                &["ui", "ascend_npu_monitor_interval"],
                3,
            )
            .clamp(3, 120),
            ui_process_manager_interval: json_u32(&value, &["ui", "process_manager_interval"], 5)
                .clamp(3, 120),
            ui_docker_manager_interval: json_u32(&value, &["ui", "docker_manager_interval"], 10)
                .clamp(3, 120),
            ui_quick_cmd_view_mode: normalize_quick_cmd_view_mode(&json_string(
                &value,
                &["ui", "quick_cmd_view_mode"],
                "tile",
            )),
            ui_quick_cmd_sort_mode: normalize_quick_cmd_sort_mode(&json_string(
                &value,
                &["ui", "quick_cmd_sort_mode"],
                "created",
            )),
            ui_quick_cmd_selected_category: json_string(
                &value,
                &["ui", "quick_cmd_selected_category"],
                "all",
            ),
            ui_quick_cmd_sidebar_expanded_category_ids: json_string_vec(
                &value,
                &["ui", "quick_cmd_sidebar_expanded_category_ids"],
                512,
            ),
            ui_saved_connections_sort_mode: normalize_saved_connections_sort_mode(&json_string(
                &value,
                &["ui", "saved_connections_sort_mode"],
                "default",
            )),
            ui_saved_connections_expanded_group_ids: json_string_vec(
                &value,
                &["ui", "saved_connections_expanded_group_ids"],
                512,
            ),
            ui_start_workspace_mode: normalize_start_workspace_mode(&json_string(
                &value,
                &["ui", "start_workspace_mode"],
                "workbench",
            )),
            ui_asset_sort_key: json_optional_string(&value, &["ui", "asset_sort_key"]),
            ui_asset_sort_direction: normalize_asset_sort_direction(&json_optional_string(
                &value,
                &["ui", "asset_sort_direction"],
            )),
            ui_header_status_mode: normalize_header_status_mode(&json_string(
                &value,
                &["ui", "header_status_mode"],
                "session",
            )),
            ui_header_status_visible: json_bool(&value, &["ui", "header_status_visible"], true),
            ui_file_explorer_show_hidden_files: json_bool(
                &value,
                &["ui", "file_explorer_show_hidden_files"],
                true,
            ),
            ui_file_explorer_view_mode: TransferBrowserViewMode::from_compat_value(&json_string(
                &value,
                &["ui", "file_explorer_view_mode"],
                "list",
            )),
            ui_file_explorer_typing_mode: FileExplorerTypingMode::from_compat_value(&json_string(
                &value,
                &["ui", "file_explorer_typing_mode"],
                "search",
            )),
            ui_file_explorer_auto_sync_cwd_connection_ids: json_string_vec(
                &value,
                &["ui", "file_explorer_auto_sync_cwd_connection_ids"],
                256,
            ),
            ui_highlight_line_roles: json_bool(&value, &["ui", "highlight_line_roles"], true),
            ui_file_explorer_favorite_dirs_by_connection_id: json_string_vec_map(
                &value,
                &["ui", "file_explorer_favorite_dirs_by_connection_id"],
                12,
            ),
            ui_file_manager: json_path(&value, &["ui", "file_manager"])
                .map(FileManagerUiSettings::from_compat_value)
                .unwrap_or_default(),
            ui_left_panel_width: json_u32(&value, &["ui", "left_width"], 256).clamp(160, 720),
            ui_right_panel_width: json_u32(&value, &["ui", "right_width"], 288).clamp(200, 720),
            ui_transfer_height: json_u32(&value, &["ui", "transfer_height"], 180).clamp(60, 600),
            ui_quick_cmd_height: json_u32(&value, &["ui", "quick_cmd_height"], 180).clamp(36, 520),
            ui_quick_cmd_visible: json_bool(&value, &["ui", "show_quick_cmd_bar"], true),
            ui_serial_send_height: json_u32(&value, &["ui", "serial_send_height"], 180)
                .clamp(120, 520),
            ui_serial_send_clear_after_send: json_bool(
                &value,
                &["ui", "serial_send_clear_after_send"],
                false,
            ),
            ui_serial_send_visible: json_bool(&value, &["ui", "show_serial_send_panel"], false),
            ui_active_left_panel: json_optional_string(&value, &["ui", "active_left_panel"]),
            ui_active_right_panel: json_optional_string(&value, &["ui", "active_right_panel"]),
            ui_left_panel_collapsed: json_bool(&value, &["ui", "left_panel_collapsed"], false),
            ui_right_panel_collapsed: json_bool(&value, &["ui", "right_panel_collapsed"], false),
            ui_activity_bar_left_top: {
                json_string_vec_with_default(
                    &value,
                    &["ui", "activity_bar_layout", "left_top"],
                    32,
                    default_activity_left_top,
                )
            },
            ui_activity_bar_left_bottom: {
                json_string_vec_with_default(
                    &value,
                    &["ui", "activity_bar_layout", "left_bottom"],
                    32,
                    default_activity_left_bottom,
                )
            },
            ui_activity_bar_right_top: {
                json_string_vec_with_default(
                    &value,
                    &["ui", "activity_bar_layout", "right_top"],
                    32,
                    default_activity_right_top,
                )
            },
            ui_activity_bar_right_bottom: {
                json_string_vec_with_default(
                    &value,
                    &["ui", "activity_bar_layout", "right_bottom"],
                    32,
                    default_activity_right_bottom,
                )
            },
            ui_activity_bar_show_labels: json_bool(
                &value,
                &["ui", "activity_bar_layout", "show_labels"],
                false,
            ),
            ui_activity_bar_hidden_items: json_string_vec(
                &value,
                &["ui", "activity_bar_layout", "hidden_items"],
                64,
            ),
            ui_panel_multi_open: json_bool(&value, &["appearance", "panel_multi_open"], false)
                || json_bool(&value, &["ui", "panel_multi_open"], false),
            ui_panel_open_mode: normalize_panel_open_mode(
                &json_optional_string(&value, &["ui", "panel_open_mode"])
                    .unwrap_or_else(default_panel_open_mode),
            ),
            ui_left_open_panels: json_string_vec(&value, &["ui", "left_open_panels"], 32),
            ui_right_open_panels: json_string_vec(&value, &["ui", "right_open_panels"], 32),
            ui_panel_stack_sizes: json_u32_map(&value, &["ui", "panel_stack_sizes"]),
            interaction_copy_on_select: json_bool(
                &value,
                &["interaction", "copy_on_select"],
                false,
            ),
            interaction_free_type_enabled: json_bool(
                &value,
                &["interaction", "free_type_enabled"],
                true,
            ),
            interaction_allow_osc52_clipboard_write: json_bool(
                &value,
                &["interaction", "allow_osc52_clipboard_write"],
                true,
            ),
            interaction_right_click_paste: json_path(
                &value,
                &["interaction", "terminal_right_click_action"],
            )
            .and_then(serde_json::Value::as_str)
            .map(|action| {
                TerminalRightClickAction::from_compat_value(action)
                    == TerminalRightClickAction::Paste
            })
            .unwrap_or_else(|| json_bool(&value, &["interaction", "right_click_paste"], false)),
            interaction_terminal_right_click_action: json_path(
                &value,
                &["interaction", "terminal_right_click_action"],
            )
            .and_then(serde_json::Value::as_str)
            .map(TerminalRightClickAction::from_compat_value)
            .unwrap_or_else(|| {
                if json_bool(&value, &["interaction", "right_click_paste"], false) {
                    TerminalRightClickAction::Paste
                } else {
                    TerminalRightClickAction::Menu
                }
            }),
            interaction_mouse_events_require_alt: json_bool(
                &value,
                &["interaction", "mouse_events_require_alt"],
                false,
            ),
            interaction_alternate_scroll: json_bool(
                &value,
                &["interaction", "alternate_scroll"],
                true,
            ),
            interaction_disable_alternate_screen: json_bool(
                &value,
                &["interaction", "disable_alternate_screen"],
                false,
            ),
            interaction_page_scroll_overlap_lines:
                nyaterm_core::models::settings::normalize_page_scroll_overlap_lines(json_u32(
                    &value,
                    &["interaction", "page_scroll_overlap_lines"],
                    nyaterm_core::models::settings::DEFAULT_PAGE_SCROLL_OVERLAP_LINES,
                )),
            interaction_terminal_zoom_enabled: json_bool(
                &value,
                &["interaction", "terminal_zoom_enabled"],
                true,
            ),
            interaction_command_suggestions_enabled: json_bool(
                &value,
                &["interaction", "command_suggestions_enabled"],
                true,
            ),
            interaction_credential_autofill_enabled: json_bool(
                &value,
                &["interaction", "credential_autofill_enabled"],
                true,
            ),
            interaction_command_suggestion_min_chars: json_u32(
                &value,
                &["interaction", "command_suggestion_min_chars"],
                2,
            )
            .clamp(1, 500),
            interaction_command_suggestion_max_chars: json_u32(
                &value,
                &["interaction", "command_suggestion_max_chars"],
                64,
            )
            .clamp(1, 500),
            interaction_word_separators: json_string(
                &value,
                &["interaction", "word_separators"],
                " \t\r\n\"'`~!@#$%^&*()-=+[{]}\\|;:,<.>/?",
            ),
            interaction_duplicate_session_command_delay_ms: json_u32(
                &value,
                &["interaction", "duplicate_session_command_delay_ms"],
                1000,
            )
            .min(60_000),
            interaction_alt_as_meta: json_bool(&value, &["interaction", "alt_as_meta"], false),
            interaction_mac_ime_compatibility: json_bool(
                &value,
                &["interaction", "mac_ime_compatibility"],
                true,
            ),
            interaction_tab_double_click_action: normalize_tab_mouse_action(&json_string(
                &value,
                &["interaction", "tab_double_click_action"],
                "disconnect_session",
            )),
            interaction_tab_middle_click_action: normalize_tab_mouse_action(&json_string(
                &value,
                &["interaction", "tab_middle_click_action"],
                "rename_tab",
            )),
            interaction_tab_right_click_action: normalize_tab_mouse_action(&json_string(
                &value,
                &["interaction", "tab_right_click_action"],
                "none",
            )),
            interaction_default_encoding: normalize_interaction_encoding(&json_string(
                &value,
                &["interaction", "default_encoding"],
                "UTF-8",
            )),
            host_key_policy: normalize_host_key_policy(&json_string(
                &value,
                &["security", "host_key_policy"],
                "prompt",
            )),
            transfer_download_path: json_string(&value, &["transfer", "download_path"], ""),
            transfer_ask_save_location: json_bool(
                &value,
                &["transfer", "ask_save_location"],
                false,
            ),
            transfer_external_editor_auto_upload: json_bool(
                &value,
                &["transfer", "external_editor_auto_upload"],
                false,
            ),
            transfer_duplicate_strategy: normalize_transfer_duplicate_strategy(&json_string(
                &value,
                &["transfer", "duplicate_strategy"],
                "ask",
            )),
            transfer_editor_type: normalize_transfer_editor_type(&json_string(
                &value,
                &["transfer", "editor_type"],
                "external",
            )),
            transfer_internal_editor_display: InternalEditorDisplay::from_compat_value(
                &json_string(&value, &["transfer", "internal_editor_display"], "window"),
            ),
            transfer_internal_editor_font_size: json_u16(
                &value,
                &["transfer", "internal_editor_font_size"],
                13,
            )
            .clamp(8, 72),
            transfer_default_editor: json_string(&value, &["transfer", "default_editor"], ""),
            transfer_download_threads: json_u32(&value, &["transfer", "download_threads"], 3)
                .clamp(1, 10),
            transfer_upload_threads: json_u32(&value, &["transfer", "upload_threads"], 3)
                .clamp(1, 10),
            transfer_max_retries: json_u32(&value, &["transfer", "max_transfer_retries"], 2)
                .min(10),
            transfer_buffer_size: json_u32(&value, &["transfer", "transfer_buffer_size"], 32)
                .clamp(8, 256),
            transfer_default_file_permissions: normalize_transfer_file_permissions(&json_string(
                &value,
                &["transfer", "default_file_permissions"],
                "644",
            )),
            transfer_preserve_timestamps: json_bool(
                &value,
                &["transfer", "preserve_timestamps"],
                true,
            ),
            transfer_resume_broken_transfer: json_bool(
                &value,
                &["transfer", "resume_broken_transfer"],
                true,
            ),
            recording_path: json_string(&value, &["recording", "base_path"], ""),
            recording_auto_start: json_bool(&value, &["recording", "auto_start"], false),
            recording_default_mode: load_recording_mode(&value),
            recording_path_template: normalize_recording_path_template(&json_string(
                &value,
                &["recording", "path_template"],
                DEFAULT_RECORDING_PATH_TEMPLATE,
            )),
            recording_include_io_labels: json_bool(
                &value,
                &["recording", "include_io_labels"],
                true,
            ),
            recording_include_input: json_bool(&value, &["recording", "include_input"], false),
            recording_include_timestamps: json_bool(
                &value,
                &["recording", "include_timestamps"],
                true,
            ),
            recording_include_session_metadata: json_bool(
                &value,
                &["recording", "include_session_metadata"],
                true,
            ),
            recording_rotation: load_recording_rotation(&value),
            recording_existing_file_behavior: load_existing_file_behavior(&value),
            recording_include_binary_transfer_payloads: json_bool(
                &value,
                &["recording", "include_binary_transfer_payloads"],
                false,
            ),
            recording_memory_limit_bytes: json_u64(
                &value,
                &["recording", "memory_limit_bytes"],
                5 * 1024 * 1024,
            ),
            diagnostics_level: {
                let raw = json_string(&value, &["diagnostics", "level"], "info");
                match raw.as_str() {
                    "warn" | "debug" => raw,
                    _ => "info".to_string(),
                }
            },
            diagnostics_retention_days: {
                let days = u32::from(json_u16(&value, &["diagnostics", "retention_days"], 7));
                match days {
                    3 | 7 | 14 | 30 => days,
                    _ => 7,
                }
            },
            diagnostics_log_shard_bytes: nyaterm_core::diagnostics::normalize_log_shard_bytes(
                json_u64(
                    &value,
                    &["diagnostics", "shard_bytes"],
                    nyaterm_core::diagnostics::DEFAULT_LOG_SHARD_BYTES,
                ),
            ),
            startup_mode: startup_mode_from_document(&value),
            startup_targets: match json_path(&value, &["general", "startup_targets"]) {
                None => Vec::new(),
                Some(targets) => serde_json::from_value(targets.clone()).map_err(|_| {
                    StorageError::InvalidData("startup targets must be an array".into())
                })?,
            },
            startup_restore_window_layout: json_bool(
                &value,
                &["general", "startup_restore_window_layout"],
                true,
            ),
            minimize_to_tray: json_bool(&value, &["general", "minimize_to_tray"], false),
            launch_at_login: json_bool(&value, &["general", "launch_at_login"], false),
            quake_mode_hotkey: json_string(&value, &["general", "quake_mode_hotkey"], ""),
            confirm_on_close: json_bool(&value, &["general", "confirm_on_close"], true),
            action_layouts: json_path(&value, &["general", "action_layouts"])
                .cloned()
                .map(serde_json::from_value)
                .transpose()?
                .unwrap_or_default(),
            connection_type_layout: json_path(&value, &["general", "connection_type_layout"])
                .cloned()
                .map(serde_json::from_value)
                .transpose()?
                .unwrap_or_default(),
            open_new_connection_after_save: json_bool(
                &value,
                &["general", "open_new_connection_after_save"],
                false,
            ),
            // Missing in older configs: the shipped default is what a user who
            // never touched the setting should get.
            browser_max_live_tabs: nyaterm_core::models::settings::normalize_browser_max_live_tabs(
                json_u16(
                    &value,
                    &["browser", "max_live_tabs"],
                    u16::from(nyaterm_core::models::settings::DEFAULT_BROWSER_MAX_LIVE_TABS),
                )
                .min(u16::from(u8::MAX)) as u8,
            ),
            docker_relay: {
                let mut relay =
                    json_path(&value, &["general", "docker_relay"])
                        .cloned()
                        .map(
                            serde_json::from_value::<
                                nyaterm_core::models::settings::DockerRelaySettings,
                            >,
                        )
                        .transpose()?
                        .unwrap_or_default();
                if let Some(token) = relay.proxy.strip_prefix("nyaterm-relay-v1:") {
                    let crypto = CredentialCrypto::new(self.portable_key_path.clone(), None);
                    relay.proxy = crypto.decrypt_settings_secret(token)?.into();
                }
                relay.normalized()
            },
            enable_screen_lock: json_bool(
                &value,
                &["security", "enable_startup_lock"],
                json_bool(&value, &["security", "enable_screen_lock"], false),
            ) || json_bool(
                &value,
                &["security", "enable_idle_lock"],
                json_bool(&value, &["security", "enable_screen_lock"], false),
            ),
            enable_startup_lock: json_bool(
                &value,
                &["security", "enable_startup_lock"],
                json_bool(&value, &["security", "enable_screen_lock"], false),
            ),
            enable_idle_lock: json_bool(
                &value,
                &["security", "enable_idle_lock"],
                json_bool(&value, &["security", "enable_screen_lock"], false),
            ),
            idle_lock_minutes: u32::from(json_u16(&value, &["security", "idle_lock_minutes"], 0)),
            has_master_password: value
                .get("security")
                .and_then(|security| security.get("master_password"))
                .and_then(|master_password| master_password.as_str())
                .is_some_and(|master_password| !master_password.is_empty()),
            keybindings: json_string_map(&value, &["keybindings"]),
        })
    }

    /// Store a first-launch UI language only when the document has none.
    ///
    /// `AppSettingsSummary::language` falls back to `en`, so the summary alone
    /// cannot distinguish a user choice from the default. The caller supplies the
    /// system-derived language after normalizing it; an explicit stored language
    /// always wins.
    pub(crate) fn ensure_ui_language(&self, language: &str) -> Result<(), StorageError> {
        let mut value = self.load_settings_value()?;
        if language_configured(&value) {
            return Ok(());
        }
        let language = language.trim();
        let language = if language.is_empty() { "en" } else { language };
        set_nested_json_string(&mut value, &["ui", "language"], language.to_string());
        self.save_settings_value(&value)
    }

    pub fn verify_master_password(&self, password: &str) -> Result<bool, StorageError> {
        Ok(self.master_password_matches(password)?.unwrap_or(true))
    }

    /// Whether `password` is the stored master password.
    ///
    /// Returns `Ok(None)` when this store has no stored master password, so no
    /// candidate can be checked; callers must not read that as a match.
    pub fn master_password_matches(&self, password: &str) -> Result<Option<bool>, StorageError> {
        let Some(token) = self.load_encrypted_master_password()? else {
            return Ok(None);
        };
        let bootstrap = CredentialCrypto::new(self.portable_key_path.clone(), None);
        let stored = bootstrap.decrypt_settings_secret(&token)?;
        Ok(Some(stored == password))
    }

    pub fn save_master_password(
        &self,
        next_password: Option<&str>,
    ) -> Result<AppSettingsSummary, StorageError> {
        if next_password.is_some_and(str::is_empty) {
            return Err(StorageError::InvalidData(
                "Master password cannot be empty when enabled".to_string(),
            ));
        }

        let bootstrap = CredentialCrypto::new(self.portable_key_path.clone(), None);
        let current_password = self
            .load_encrypted_master_password()?
            .map(|token| bootstrap.decrypt_settings_secret(&token))
            .transpose()?
            .map(Into::into);
        if current_password.as_deref() != next_password {
            let txn = self.db.begin_write()?;
            if txn.open_table(super::cloud_sync_v4::REPLICAS)?.len()? > 0
                || txn
                    .open_table(super::cloud_sync_v4::SELECTED_REPLICAS)?
                    .len()?
                    > 0
            {
                return Err(StorageError::InvalidData(
                    "Cloud Sync V3 requires publishing and verifying a new space before changing the master password".into(),
                ));
            }
        }
        let rewrapped_master_key = self
            .load_master_key_token()?
            .map(|token| {
                CredentialCrypto::new(self.portable_key_path.clone(), current_password.clone())
                    .rewrap_master_key_token(&token, next_password)
            })
            .transpose()?;

        let mut value = self.load_settings_value()?;
        let encoded_password = next_password
            .map(|password| bootstrap.encrypt_settings_secret(password))
            .transpose()?;
        set_nested_json_value(
            &mut value,
            &["security", "master_password"],
            encoded_password
                .map(serde_json::Value::String)
                .unwrap_or(serde_json::Value::Null),
        );

        let txn = self.db.begin_write()?;
        if current_password.as_deref() != next_password
            && (txn.open_table(super::cloud_sync_v4::REPLICAS)?.len()? > 0
                || txn
                    .open_table(super::cloud_sync_v4::SELECTED_REPLICAS)?
                    .len()?
                    > 0)
        {
            return Err(StorageError::CloudSyncLocalChanged);
        }
        write_json_in_txn(&txn, SETTINGS_TABLE, SETTINGS_DEFAULT, &value)?;
        if let Some(token) = rewrapped_master_key.as_deref() {
            txn.open_table(META_TABLE)?.insert(META_MASTER_KEY, token)?;
            txn.open_table(TEXT_DOCS_TABLE)?
                .insert(LEGACY_TEXT_MASTER_KEY, token)?;
        }
        txn.commit()?;
        self.load_app_settings_summary()
    }

    pub fn save_host_key_policy(&self, policy: &str) -> Result<AppSettingsSummary, StorageError> {
        let policy = normalize_host_key_policy(policy);
        let mut value = self.load_settings_value()?;
        set_nested_json_string(&mut value, &["security", "host_key_policy"], policy);
        self.save_settings_value(&value)?;
        self.load_app_settings_summary()
    }

    pub fn save_recording_settings(
        &self,
        settings: &AppSettingsSummary,
    ) -> Result<AppSettingsSummary, StorageError> {
        let mut value = self.load_settings_value()?;
        set_nested_json_string(
            &mut value,
            &["recording", "base_path"],
            settings.recording_path.clone(),
        );
        set_nested_json_value(
            &mut value,
            &["recording", "auto_start"],
            serde_json::Value::Bool(settings.recording_auto_start),
        );
        set_nested_json_string(
            &mut value,
            &["recording", "default_mode"],
            recording_mode_value(settings.recording_default_mode).to_string(),
        );
        set_nested_json_string(
            &mut value,
            &["recording", "path_template"],
            normalize_recording_path_template(&settings.recording_path_template),
        );
        set_nested_json_value(
            &mut value,
            &["recording", "include_io_labels"],
            serde_json::Value::Bool(settings.recording_include_io_labels),
        );
        set_nested_json_value(
            &mut value,
            &["recording", "include_input"],
            serde_json::Value::Bool(settings.recording_include_input),
        );
        set_nested_json_value(
            &mut value,
            &["recording", "include_timestamps"],
            serde_json::Value::Bool(settings.recording_include_timestamps),
        );
        set_nested_json_value(
            &mut value,
            &["recording", "include_session_metadata"],
            serde_json::Value::Bool(settings.recording_include_session_metadata),
        );
        set_nested_json_value(
            &mut value,
            &["recording", "rotation"],
            recording_rotation_value(&settings.recording_rotation),
        );
        set_nested_json_string(
            &mut value,
            &["recording", "existing_file_behavior"],
            existing_file_behavior_value(settings.recording_existing_file_behavior).to_string(),
        );
        set_nested_json_value(
            &mut value,
            &["recording", "include_binary_transfer_payloads"],
            serde_json::Value::Bool(settings.recording_include_binary_transfer_payloads),
        );
        set_nested_json_value(
            &mut value,
            &["recording", "memory_limit_bytes"],
            serde_json::Value::from(settings.recording_memory_limit_bytes),
        );
        self.save_settings_value(&value)?;
        self.load_app_settings_summary()
    }

    pub fn save_transfer_settings(
        &self,
        settings: &AppSettingsSummary,
    ) -> Result<AppSettingsSummary, StorageError> {
        let mut value = self.load_settings_value()?;
        set_nested_json_string(
            &mut value,
            &["transfer", "download_path"],
            settings.transfer_download_path.clone(),
        );
        set_nested_json_value(
            &mut value,
            &["transfer", "ask_save_location"],
            serde_json::Value::Bool(settings.transfer_ask_save_location),
        );
        set_nested_json_value(
            &mut value,
            &["transfer", "external_editor_auto_upload"],
            serde_json::Value::Bool(settings.transfer_external_editor_auto_upload),
        );
        set_nested_json_string(
            &mut value,
            &["transfer", "duplicate_strategy"],
            normalize_transfer_duplicate_strategy(&settings.transfer_duplicate_strategy),
        );
        set_nested_json_string(
            &mut value,
            &["transfer", "editor_type"],
            normalize_transfer_editor_type(&settings.transfer_editor_type),
        );
        set_nested_json_string(
            &mut value,
            &["transfer", "internal_editor_display"],
            settings
                .transfer_internal_editor_display
                .compat_value()
                .to_string(),
        );
        set_nested_json_value(
            &mut value,
            &["transfer", "internal_editor_font_size"],
            serde_json::Value::from(settings.transfer_internal_editor_font_size.clamp(8, 72)),
        );
        set_nested_json_string(
            &mut value,
            &["transfer", "default_editor"],
            settings.transfer_default_editor.clone(),
        );
        set_nested_json_value(
            &mut value,
            &["transfer", "download_threads"],
            serde_json::Value::from(settings.transfer_download_threads.clamp(1, 10)),
        );
        set_nested_json_value(
            &mut value,
            &["transfer", "upload_threads"],
            serde_json::Value::from(settings.transfer_upload_threads.clamp(1, 10)),
        );
        set_nested_json_value(
            &mut value,
            &["transfer", "max_transfer_retries"],
            serde_json::Value::from(settings.transfer_max_retries.min(10)),
        );
        set_nested_json_value(
            &mut value,
            &["transfer", "transfer_buffer_size"],
            serde_json::Value::from(settings.transfer_buffer_size.clamp(8, 256)),
        );
        set_nested_json_string(
            &mut value,
            &["transfer", "default_file_permissions"],
            normalize_transfer_file_permissions(&settings.transfer_default_file_permissions),
        );
        set_nested_json_value(
            &mut value,
            &["transfer", "preserve_timestamps"],
            serde_json::Value::Bool(settings.transfer_preserve_timestamps),
        );
        set_nested_json_value(
            &mut value,
            &["transfer", "resume_broken_transfer"],
            serde_json::Value::Bool(settings.transfer_resume_broken_transfer),
        );
        self.save_settings_value(&value)?;
        self.load_app_settings_summary()
    }

    pub fn save_file_explorer_favorite_dirs(
        &self,
        settings: &AppSettingsSummary,
    ) -> Result<AppSettingsSummary, StorageError> {
        let mut value = self.load_settings_value()?;
        set_nested_json_value(
            &mut value,
            &["ui", "file_explorer_show_hidden_files"],
            serde_json::Value::Bool(settings.ui_file_explorer_show_hidden_files),
        );
        set_nested_json_string(
            &mut value,
            &["ui", "file_explorer_view_mode"],
            settings
                .ui_file_explorer_view_mode
                .compat_value()
                .to_string(),
        );
        set_nested_json_string(
            &mut value,
            &["ui", "file_explorer_typing_mode"],
            settings
                .ui_file_explorer_typing_mode
                .compat_value()
                .to_string(),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "file_explorer_auto_sync_cwd_connection_ids"],
            string_vec_json_value(&settings.ui_file_explorer_auto_sync_cwd_connection_ids, 256),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "file_explorer_favorite_dirs_by_connection_id"],
            string_vec_map_json_value(
                &settings.ui_file_explorer_favorite_dirs_by_connection_id,
                12,
            ),
        );
        let mut file_manager = json_path(&value, &["ui", "file_manager"])
            .cloned()
            .unwrap_or_else(|| serde_json::json!({}));
        merge_file_manager_settings(
            &mut file_manager,
            serde_json::to_value(&settings.ui_file_manager)?,
        );
        set_nested_json_value(&mut value, &["ui", "file_manager"], file_manager);
        self.save_settings_value(&value)?;
        self.load_app_settings_summary()
    }

    pub fn save_quick_command_ui_settings(
        &self,
        settings: &AppSettingsSummary,
    ) -> Result<AppSettingsSummary, StorageError> {
        let mut value = self.load_settings_value()?;
        set_nested_json_string(
            &mut value,
            &["ui", "quick_cmd_view_mode"],
            normalize_quick_cmd_view_mode(&settings.ui_quick_cmd_view_mode),
        );
        set_nested_json_string(
            &mut value,
            &["ui", "quick_cmd_sort_mode"],
            normalize_quick_cmd_sort_mode(&settings.ui_quick_cmd_sort_mode),
        );
        set_nested_json_string(
            &mut value,
            &["ui", "quick_cmd_selected_category"],
            settings.ui_quick_cmd_selected_category.clone(),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "quick_cmd_sidebar_expanded_category_ids"],
            string_vec_json_value(&settings.ui_quick_cmd_sidebar_expanded_category_ids, 512),
        );
        self.save_settings_value(&value)?;
        self.load_app_settings_summary()
    }

    pub fn save_ui_layout_settings(
        &self,
        settings: &AppSettingsSummary,
    ) -> Result<AppSettingsSummary, StorageError> {
        self.save_layout_settings(settings, true)
    }

    /// Workspace debounce writes must not commit a Settings header-status preview.
    pub fn save_workspace_layout_settings(
        &self,
        settings: &AppSettingsSummary,
    ) -> Result<AppSettingsSummary, StorageError> {
        self.save_layout_settings(settings, false)
    }

    fn save_layout_settings(
        &self,
        settings: &AppSettingsSummary,
        include_header_status: bool,
    ) -> Result<AppSettingsSummary, StorageError> {
        let mut value = self.load_settings_value()?;
        set_nested_json_value(
            &mut value,
            &["ui", "left_width"],
            serde_json::Value::from(settings.ui_left_panel_width.clamp(160, 720)),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "right_width"],
            serde_json::Value::from(settings.ui_right_panel_width.clamp(200, 720)),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "transfer_height"],
            serde_json::Value::from(settings.ui_transfer_height.clamp(60, 600)),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "quick_cmd_height"],
            serde_json::Value::from(settings.ui_quick_cmd_height.clamp(36, 520)),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "show_quick_cmd_bar"],
            serde_json::Value::Bool(settings.ui_quick_cmd_visible),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "serial_send_height"],
            serde_json::Value::from(settings.ui_serial_send_height.clamp(120, 520)),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "serial_send_clear_after_send"],
            serde_json::Value::Bool(settings.ui_serial_send_clear_after_send),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "show_serial_send_panel"],
            serde_json::Value::Bool(settings.ui_serial_send_visible),
        );
        match &settings.ui_active_left_panel {
            Some(panel) if !panel.trim().is_empty() => {
                set_nested_json_string(&mut value, &["ui", "active_left_panel"], panel.clone())
            }
            _ => set_nested_json_value(
                &mut value,
                &["ui", "active_left_panel"],
                serde_json::Value::Null,
            ),
        }
        match &settings.ui_active_right_panel {
            Some(panel) if !panel.trim().is_empty() => {
                set_nested_json_string(&mut value, &["ui", "active_right_panel"], panel.clone())
            }
            _ => set_nested_json_value(
                &mut value,
                &["ui", "active_right_panel"],
                serde_json::Value::Null,
            ),
        }
        set_nested_json_value(
            &mut value,
            &["ui", "left_panel_collapsed"],
            serde_json::Value::Bool(settings.ui_left_panel_collapsed),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "right_panel_collapsed"],
            serde_json::Value::Bool(settings.ui_right_panel_collapsed),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "activity_bar_layout", "left_top"],
            string_vec_json_value(&settings.ui_activity_bar_left_top, 32),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "activity_bar_layout", "left_bottom"],
            string_vec_json_value(&settings.ui_activity_bar_left_bottom, 32),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "activity_bar_layout", "right_top"],
            string_vec_json_value(&settings.ui_activity_bar_right_top, 32),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "activity_bar_layout", "right_bottom"],
            string_vec_json_value(&settings.ui_activity_bar_right_bottom, 32),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "activity_bar_layout", "show_labels"],
            serde_json::Value::Bool(settings.ui_activity_bar_show_labels),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "activity_bar_layout", "hidden_items"],
            string_vec_json_value(&settings.ui_activity_bar_hidden_items, 64),
        );
        let panel_open_mode = normalize_panel_open_mode(&settings.ui_panel_open_mode);
        set_nested_json_string(&mut value, &["ui", "panel_open_mode"], panel_open_mode);
        set_nested_json_value(
            &mut value,
            &["ui", "panel_multi_open"],
            serde_json::Value::Bool(settings.ui_panel_multi_open),
        );
        // Keep the appearance key used by current Tauri builds.
        set_nested_json_value(
            &mut value,
            &["appearance", "panel_multi_open"],
            serde_json::Value::Bool(settings.ui_panel_multi_open),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "left_open_panels"],
            string_vec_json_value(&settings.ui_left_open_panels, 32),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "right_open_panels"],
            string_vec_json_value(&settings.ui_right_open_panels, 32),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "panel_stack_sizes"],
            u32_map_json_value(&settings.ui_panel_stack_sizes),
        );
        set_nested_json_string(
            &mut value,
            &["ui", "saved_connections_sort_mode"],
            normalize_saved_connections_sort_mode(&settings.ui_saved_connections_sort_mode),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "saved_connections_expanded_group_ids"],
            string_vec_json_value(&settings.ui_saved_connections_expanded_group_ids, 512),
        );
        set_nested_json_string(
            &mut value,
            &["ui", "start_workspace_mode"],
            normalize_start_workspace_mode(&settings.ui_start_workspace_mode),
        );
        match &settings.ui_asset_sort_key {
            Some(key) if !key.trim().is_empty() => set_nested_json_string(
                &mut value,
                &["ui", "asset_sort_key"],
                key.trim().to_string(),
            ),
            _ => set_nested_json_value(
                &mut value,
                &["ui", "asset_sort_key"],
                serde_json::Value::Null,
            ),
        }
        match normalize_asset_sort_direction(&settings.ui_asset_sort_direction) {
            Some(direction) => {
                set_nested_json_string(&mut value, &["ui", "asset_sort_direction"], direction)
            }
            None => set_nested_json_value(
                &mut value,
                &["ui", "asset_sort_direction"],
                serde_json::Value::Null,
            ),
        }
        if include_header_status {
            write_header_status_settings(&mut value, settings);
        }
        self.save_settings_value(&value)?;
        self.load_app_settings_summary()
    }

    /// Header preferences share the legacy UI document, but own no workspace layout.
    pub fn save_header_status_settings(
        &self,
        settings: &AppSettingsSummary,
    ) -> Result<AppSettingsSummary, StorageError> {
        let mut value = self.load_settings_value()?;
        write_header_status_settings(&mut value, settings);
        self.save_settings_value(&value)?;
        self.load_app_settings_summary()
    }

    pub fn save_appearance_settings(
        &self,
        settings: &AppSettingsSummary,
    ) -> Result<AppSettingsSummary, StorageError> {
        let mut value = self.load_settings_value()?;
        read_window_appearance(&value)?;
        read_theme_preferences(&value)?;
        read_app_icon_color(&value)?;
        // Preserve a newer representation when the safe default is unchanged.
        let unsupported_line_roles =
            json_path(&value, &["ui", "highlight_line_roles"]).is_some_and(|raw| !raw.is_boolean());
        if !unsupported_line_roles || !settings.ui_highlight_line_roles {
            set_nested_json_value(
                &mut value,
                &["ui", "highlight_line_roles"],
                serde_json::Value::Bool(settings.ui_highlight_line_roles),
            );
        }
        set_nested_json_string(
            &mut value,
            &["appearance", "window_decorations"],
            settings.window_decorations.as_str().to_owned(),
        );
        set_nested_json_string(&mut value, &["appearance", "theme"], settings.theme.clone());
        set_nested_json_string(
            &mut value,
            &["appearance", "app_icon_color"],
            settings.app_icon_color.as_str().to_owned(),
        );
        set_nested_json_string(
            &mut value,
            &["appearance", "theme_mode"],
            settings.theme_mode.as_str().to_owned(),
        );
        set_nested_json_string(
            &mut value,
            &["appearance", "light_theme"],
            settings.light_theme.clone(),
        );
        set_nested_json_string(
            &mut value,
            &["appearance", "dark_theme"],
            settings.dark_theme.clone(),
        );
        set_nested_json_string(
            &mut value,
            &["appearance", "window_material"],
            settings.window_material.as_str().to_owned(),
        );
        set_nested_json_value(
            &mut value,
            &["appearance", "window_background_opacity"],
            serde_json::json!(settings.window_background_opacity.min(100)),
        );
        let previous = json_path(&value, &["appearance", "custom_themes"])
            .cloned()
            .unwrap_or_else(|| serde_json::json!([]));
        if settings.custom_themes.0 != previous {
            let records = settings.custom_themes.0.as_array().ok_or_else(|| {
                StorageError::InvalidData("unsupported custom theme catalog".into())
            })?;
            for record in records {
                if previous.as_array().is_some_and(|old| old.contains(record)) {
                    continue;
                }
                let theme: nyaterm_core::themes::ThemeConfig =
                    serde_json::from_value(record.clone())?;
                let errors = theme.validate();
                if !errors.is_empty() || nyaterm_core::themes::is_builtin(&theme.id) {
                    return Err(StorageError::InvalidData(format!(
                        "invalid custom theme: {}",
                        errors.join(", ")
                    )));
                }
            }
        }
        set_nested_json_value(
            &mut value,
            &["appearance", "custom_themes"],
            settings.custom_themes.0.clone(),
        );
        match settings
            .background_image_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(path) => set_nested_json_string(
                &mut value,
                &["appearance", "background_image_path"],
                path.to_string(),
            ),
            None => set_nested_json_value(
                &mut value,
                &["appearance", "background_image_path"],
                serde_json::Value::Null,
            ),
        }
        set_nested_json_string(
            &mut value,
            &["appearance", "background_image_fit"],
            settings.background_image_fit.clone(),
        );
        set_nested_json_value(
            &mut value,
            &["appearance", "background_image_opacity"],
            serde_json::Value::from(settings.background_image_opacity as f64 / 100.0),
        );
        set_nested_json_value(
            &mut value,
            &["appearance", "background_opacity"],
            serde_json::Value::from(settings.background_content_opacity as f64 / 100.0),
        );
        set_nested_json_string(
            &mut value,
            &["appearance", "font_family"],
            settings.terminal_font_family.clone(),
        );
        set_nested_json_value(
            &mut value,
            &["appearance", "font_size"],
            serde_json::Value::from(settings.terminal_font_size),
        );
        set_nested_json_string(
            &mut value,
            &["appearance", "cursor_style"],
            match settings.cursor_style.as_str() {
                "underline" | "bar" => settings.cursor_style.clone(),
                _ => "block".to_string(),
            },
        );
        set_nested_json_value(
            &mut value,
            &["appearance", "cursor_blink"],
            serde_json::Value::from(settings.cursor_blink),
        );
        match settings
            .terminal_theme
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(theme) => set_nested_json_string(
                &mut value,
                &["appearance", "terminal_theme"],
                theme.to_string(),
            ),
            None => set_nested_json_value(
                &mut value,
                &["appearance", "terminal_theme"],
                serde_json::Value::Null,
            ),
        }
        let contrast = match settings.minimum_contrast_ratio.as_str() {
            "3" => 3.0,
            "4.5" => 4.5,
            "7" => 7.0,
            "21" => 21.0,
            _ => 1.0,
        };
        set_nested_json_value(
            &mut value,
            &["appearance", "minimum_contrast_ratio"],
            serde_json::Value::from(contrast),
        );
        set_nested_json_string(
            &mut value,
            &["appearance", "ui_font_family"],
            if settings.ui_font_family.trim().is_empty() {
                "Inter".to_string()
            } else {
                settings.ui_font_family.clone()
            },
        );
        set_nested_json_value(
            &mut value,
            &["appearance", "ui_font_size"],
            serde_json::Value::from(settings.ui_font_size.clamp(12, 24)),
        );
        set_nested_json_value(
            &mut value,
            &["appearance", "line_height_percent"],
            settings
                .terminal_line_height_percent
                .clamp(
                    *TERMINAL_LINE_HEIGHT_PERCENT.start(),
                    *TERMINAL_LINE_HEIGHT_PERCENT.end(),
                )
                .into(),
        );
        set_nested_json_value(
            &mut value,
            &["appearance", "letter_spacing_tenths"],
            settings
                .terminal_letter_spacing_tenths
                .clamp(
                    *TERMINAL_LETTER_SPACING_TENTHS.start(),
                    *TERMINAL_LETTER_SPACING_TENTHS.end(),
                )
                .into(),
        );
        let font_weight = match settings.terminal_font_weight {
            300 | 400 | 500 | 600 | 700 | 800 => settings.terminal_font_weight,
            _ => 400,
        };
        let font_weight_bold = match settings.terminal_font_weight_bold {
            300 | 400 | 500 | 600 | 700 | 800 => settings.terminal_font_weight_bold,
            _ => 700,
        };
        set_nested_json_value(
            &mut value,
            &["appearance", "font_weight"],
            serde_json::Value::from(font_weight),
        );
        set_nested_json_value(
            &mut value,
            &["appearance", "font_weight_bold"],
            serde_json::Value::from(font_weight_bold),
        );
        if settings.bold_default_foreground {
            set_nested_json_bool(&mut value, &["appearance", "bold_default_foreground"], true);
        } else {
            remove_nested_json_value(&mut value, &["appearance", "bold_default_foreground"]);
        }
        if settings.font_smoothing {
            set_nested_json_bool(&mut value, &["appearance", "font_smoothing"], true);
        } else {
            remove_nested_json_value(&mut value, &["appearance", "font_smoothing"]);
        }
        set_nested_json_string(
            &mut value,
            &["terminal", "x11_display"],
            settings.x11_display.clone(),
        );
        set_nested_json_string(
            &mut value,
            &["terminal", "x11_mode"],
            settings.x11_mode.as_str().to_owned(),
        );
        set_nested_json_bool(
            &mut value,
            &["terminal", "x11_clipboard"],
            settings.x11_clipboard,
        );
        self.save_settings_value(&value)?;
        self.load_app_settings_summary()
    }

    pub fn save_terminal_settings(
        &self,
        settings: &AppSettingsSummary,
    ) -> Result<AppSettingsSummary, StorageError> {
        let mut value = self.load_settings_value()?;
        for (key, text) in [
            ("default_local_shell", settings.default_local_shell.as_str()),
            (
                "default_local_shell_args",
                settings.default_local_shell_args.expose_secret(),
            ),
        ] {
            let path = ["terminal", key];
            if !text.is_empty() || json_path(&value, &path).is_some_and(|raw| raw.is_string()) {
                set_nested_json_string(&mut value, &path, text.to_owned());
            }
        }
        // An unsupported future value must survive unrelated terminal edits.
        for (key, enabled, default) in [
            ("bell_enabled", settings.terminal_bell_enabled, true),
            ("tab_bell_enabled", settings.terminal_tab_bell_enabled, true),
            (
                "tab_activity_enabled",
                settings.terminal_tab_activity_enabled,
                false,
            ),
            (
                "taskbar_flash_enabled",
                settings.terminal_taskbar_flash_enabled,
                true,
            ),
        ] {
            let path = ["terminal", key];
            if enabled != default || json_path(&value, &path).is_none_or(|raw| raw.is_boolean()) {
                set_nested_json_bool(&mut value, &path, enabled);
            }
        }
        set_nested_json_string(
            &mut value,
            &["terminal", "x11_display"],
            settings.x11_display.clone(),
        );
        set_nested_json_string(
            &mut value,
            &["terminal", "x11_mode"],
            settings.x11_mode.as_str().to_owned(),
        );
        set_nested_json_bool(
            &mut value,
            &["terminal", "x11_clipboard"],
            settings.x11_clipboard,
        );
        set_nested_json_value(
            &mut value,
            &["terminal", "scrollback_lines"],
            serde_json::Value::from(normalize_terminal_scrollback_lines(
                settings.terminal_scrollback_lines,
            )),
        );
        set_nested_json_string(
            &mut value,
            &["terminal", "keep_alive_mode"],
            normalize_keep_alive_mode(&settings.terminal_keep_alive_mode),
        );
        set_nested_json_value(
            &mut value,
            &["terminal", "keep_alive_interval"],
            serde_json::Value::from(settings.terminal_keep_alive_interval.min(600)),
        );
        set_nested_json_string(
            &mut value,
            &["terminal", "timestamp_format"],
            normalize_timestamp_format(&settings.terminal_timestamp_format),
        );
        set_nested_json_value(
            &mut value,
            &["terminal", "hardware_acceleration"],
            serde_json::Value::Bool(settings.terminal_hardware_acceleration),
        );
        set_nested_json_value(
            &mut value,
            &["terminal", "show_workspace_padding"],
            serde_json::Value::Bool(settings.terminal_show_workspace_padding),
        );
        // Preserve unsupported future values on unrelated settings saves.
        let unsupported_command_blocks = json_path(&value, &["terminal", "show_command_blocks"])
            .is_some_and(|raw| !raw.is_boolean());
        if !unsupported_command_blocks || !settings.terminal_show_command_blocks {
            set_nested_json_value(
                &mut value,
                &["terminal", "show_command_blocks"],
                settings.terminal_show_command_blocks.into(),
            );
        }
        set_nested_json_value(
            &mut value,
            &["terminal", "show_line_numbers"],
            serde_json::Value::Bool(settings.terminal_show_line_numbers),
        );
        set_nested_json_value(
            &mut value,
            &["terminal", "show_timestamps"],
            serde_json::Value::Bool(settings.terminal_show_timestamps),
        );
        // Leave newer, unsupported values intact when their safe fallback has
        // not been changed. An unrelated settings save must not downgrade them.
        let raw_mode = json_path(&value, &["terminal", "wrap_mode"]);
        let unsupported_mode =
            raw_mode.is_some_and(|raw| !matches!(raw.as_str(), Some("character" | "none")));
        if !unsupported_mode || settings.terminal_wrap_mode != TerminalWrapMode::Character {
            set_nested_json_string(
                &mut value,
                &["terminal", "wrap_mode"],
                settings.terminal_wrap_mode.compat_value().into(),
            );
        }
        let unsupported_marker = json_path(&value, &["terminal", "show_wrap_markers"])
            .is_some_and(|raw| !raw.is_boolean());
        if !unsupported_marker || settings.terminal_show_wrap_markers {
            set_nested_json_value(
                &mut value,
                &["terminal", "show_wrap_markers"],
                settings.terminal_show_wrap_markers.into(),
            );
        }
        set_nested_json_value(
            &mut value,
            &["terminal", "show_multi_line_paste_dialog"],
            serde_json::Value::Bool(settings.terminal_show_multi_line_paste_dialog),
        );
        set_nested_json_value(
            &mut value,
            &["terminal", "paste_image_as_path"],
            serde_json::Value::Bool(settings.terminal_paste_image_as_path),
        );
        set_nested_json_value(
            &mut value,
            &["terminal", "reconnect_restore_cwd"],
            serde_json::Value::Bool(settings.terminal_reconnect_restore_cwd),
        );
        let unsupported_inherit_cwd = json_path(&value, &["terminal", "duplicate_inherit_cwd"])
            .is_some_and(|raw| !raw.is_boolean());
        if !unsupported_inherit_cwd || settings.terminal_duplicate_inherit_cwd {
            set_nested_json_value(
                &mut value,
                &["terminal", "duplicate_inherit_cwd"],
                settings.terminal_duplicate_inherit_cwd.into(),
            );
        }
        set_nested_json_value(
            &mut value,
            &["terminal", "serial_reconnect_send_enter"],
            serde_json::Value::Bool(settings.terminal_serial_reconnect_send_enter),
        );
        set_nested_json_value(
            &mut value,
            &["terminal", "low_latency_mode"],
            serde_json::Value::Bool(settings.terminal_low_latency_mode),
        );
        set_nested_json_value(
            &mut value,
            &["terminal", "zebra_stripes_enabled"],
            serde_json::Value::Bool(settings.terminal_zebra_stripes_enabled),
        );
        set_nested_json_value(
            &mut value,
            &["terminal", "zebra_stripes_by_row"],
            serde_json::Value::Bool(settings.terminal_zebra_stripes_by_row),
        );
        set_nested_json_value(
            &mut value,
            &["terminal", "action_links_enabled"],
            serde_json::Value::Bool(settings.terminal_action_links_enabled),
        );
        set_nested_json_value(
            &mut value,
            &["terminal", "action_links_insert_commands"],
            serde_json::Value::Bool(settings.terminal_action_links_insert_commands),
        );
        // Update only known keys so future matcher options survive older readers.
        for (key, enabled) in [
            ("mac", settings.terminal_action_links_matchers.mac),
            ("ipv4", settings.terminal_action_links_matchers.ipv4),
            ("archive", settings.terminal_action_links_matchers.archive),
            (
                "host_port",
                settings.terminal_action_links_matchers.host_port,
            ),
        ] {
            set_nested_json_value(
                &mut value,
                &["terminal", "action_links_matchers", key],
                serde_json::Value::Bool(enabled),
            );
        }
        set_nested_json_value(
            &mut value,
            &["search", "custom_engines"],
            search_engines_to_json(&settings.search_custom_engines),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "remote_stats_interval"],
            serde_json::Value::from(settings.ui_remote_stats_interval.clamp(1, 60)),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "remote_stats_show_users"],
            serde_json::Value::Bool(settings.ui_remote_stats_show_users),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "gpu_monitor_interval"],
            serde_json::Value::from(settings.ui_gpu_monitor_interval.clamp(3, 120)),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "ascend_npu_monitor_interval"],
            serde_json::Value::from(settings.ui_ascend_npu_monitor_interval.clamp(3, 120)),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "process_manager_interval"],
            serde_json::Value::from(settings.ui_process_manager_interval.clamp(3, 120)),
        );
        set_nested_json_value(
            &mut value,
            &["ui", "docker_manager_interval"],
            serde_json::Value::from(settings.ui_docker_manager_interval.clamp(3, 120)),
        );
        self.save_settings_value(&value)?;
        self.load_app_settings_summary()
    }

    pub fn save_interaction_settings(
        &self,
        settings: &AppSettingsSummary,
    ) -> Result<AppSettingsSummary, StorageError> {
        let mut value = self.load_settings_value()?;
        let min_chars = settings
            .interaction_command_suggestion_min_chars
            .clamp(1, 500);
        let max_chars = settings
            .interaction_command_suggestion_max_chars
            .clamp(min_chars, 500);
        set_nested_json_value(
            &mut value,
            &["interaction", "copy_on_select"],
            serde_json::Value::Bool(settings.interaction_copy_on_select),
        );
        set_nested_json_value(
            &mut value,
            &["interaction", "free_type_enabled"],
            serde_json::Value::Bool(settings.interaction_free_type_enabled),
        );
        set_nested_json_value(
            &mut value,
            &["interaction", "allow_osc52_clipboard_write"],
            serde_json::Value::Bool(settings.interaction_allow_osc52_clipboard_write),
        );
        set_nested_json_value(
            &mut value,
            &["interaction", "right_click_paste"],
            serde_json::Value::Bool(
                settings.interaction_terminal_right_click_action == TerminalRightClickAction::Paste,
            ),
        );
        set_nested_json_string(
            &mut value,
            &["interaction", "terminal_right_click_action"],
            settings
                .interaction_terminal_right_click_action
                .compat_value()
                .to_string(),
        );
        set_nested_json_value(
            &mut value,
            &["interaction", "mouse_events_require_alt"],
            serde_json::Value::Bool(settings.interaction_mouse_events_require_alt),
        );
        set_nested_json_value(
            &mut value,
            &["interaction", "alternate_scroll"],
            serde_json::Value::Bool(settings.interaction_alternate_scroll),
        );
        set_nested_json_value(
            &mut value,
            &["interaction", "disable_alternate_screen"],
            serde_json::Value::Bool(settings.interaction_disable_alternate_screen),
        );
        set_nested_json_value(
            &mut value,
            &["interaction", "page_scroll_overlap_lines"],
            serde_json::Value::from(
                nyaterm_core::models::settings::normalize_page_scroll_overlap_lines(
                    settings.interaction_page_scroll_overlap_lines,
                ),
            ),
        );
        set_nested_json_value(
            &mut value,
            &["interaction", "terminal_zoom_enabled"],
            serde_json::Value::Bool(settings.interaction_terminal_zoom_enabled),
        );
        set_nested_json_value(
            &mut value,
            &["interaction", "command_suggestions_enabled"],
            serde_json::Value::Bool(settings.interaction_command_suggestions_enabled),
        );
        set_nested_json_value(
            &mut value,
            &["interaction", "credential_autofill_enabled"],
            serde_json::Value::Bool(settings.interaction_credential_autofill_enabled),
        );
        set_nested_json_value(
            &mut value,
            &["interaction", "command_suggestion_min_chars"],
            serde_json::Value::from(min_chars),
        );
        set_nested_json_value(
            &mut value,
            &["interaction", "command_suggestion_max_chars"],
            serde_json::Value::from(max_chars),
        );
        set_nested_json_string(
            &mut value,
            &["interaction", "word_separators"],
            settings.interaction_word_separators.clone(),
        );
        set_nested_json_value(
            &mut value,
            &["interaction", "duplicate_session_command_delay_ms"],
            serde_json::Value::from(
                settings
                    .interaction_duplicate_session_command_delay_ms
                    .min(60_000),
            ),
        );
        set_nested_json_value(
            &mut value,
            &["interaction", "alt_as_meta"],
            serde_json::Value::Bool(settings.interaction_alt_as_meta),
        );
        set_nested_json_value(
            &mut value,
            &["interaction", "mac_ime_compatibility"],
            serde_json::Value::Bool(settings.interaction_mac_ime_compatibility),
        );
        set_nested_json_string(
            &mut value,
            &["interaction", "tab_double_click_action"],
            normalize_tab_mouse_action(&settings.interaction_tab_double_click_action),
        );
        set_nested_json_string(
            &mut value,
            &["interaction", "tab_middle_click_action"],
            normalize_tab_mouse_action(&settings.interaction_tab_middle_click_action),
        );
        set_nested_json_string(
            &mut value,
            &["interaction", "tab_right_click_action"],
            normalize_tab_mouse_action(&settings.interaction_tab_right_click_action),
        );
        set_nested_json_string(
            &mut value,
            &["interaction", "default_encoding"],
            normalize_interaction_encoding(&settings.interaction_default_encoding),
        );
        self.save_settings_value(&value)?;
        self.load_app_settings_summary()
    }

    pub fn save_general_settings(
        &self,
        settings: &AppSettingsSummary,
    ) -> Result<AppSettingsSummary, StorageError> {
        let mut value = self.load_settings_value()?;
        set_nested_json_value(
            &mut value,
            &["general", "startup_mode"],
            serde_json::to_value(&settings.startup_mode)?,
        );
        set_nested_json_value(
            &mut value,
            &["general", "startup_targets"],
            serde_json::to_value(&settings.startup_targets)?,
        );
        set_nested_json_value(
            &mut value,
            &["general", "startup_restore"],
            serde_json::Value::Bool(settings.startup_mode.restores_last_session()),
        );
        set_nested_json_value(
            &mut value,
            &["general", "startup_restore_window_layout"],
            serde_json::Value::Bool(settings.startup_restore_window_layout),
        );
        set_nested_json_value(
            &mut value,
            &["general", "minimize_to_tray"],
            serde_json::Value::Bool(settings.minimize_to_tray),
        );
        set_nested_json_value(
            &mut value,
            &["general", "launch_at_login"],
            serde_json::Value::Bool(settings.launch_at_login),
        );
        set_nested_json_string(
            &mut value,
            &["general", "quake_mode_hotkey"],
            settings.quake_mode_hotkey.trim().to_string(),
        );
        set_nested_json_value(
            &mut value,
            &["general", "confirm_on_close"],
            serde_json::Value::Bool(settings.confirm_on_close),
        );
        set_nested_json_value(
            &mut value,
            &["general", "open_new_connection_after_save"],
            serde_json::Value::Bool(settings.open_new_connection_after_save),
        );
        if let Some(layouts) = json_path(&value, &["general", "action_layouts"]) {
            serde_json::from_value::<nyaterm_core::models::settings::action_layout::ActionLayouts>(
                layouts.clone(),
            )?;
        }
        set_nested_json_value(
            &mut value,
            &["general", "action_layouts"],
            serde_json::to_value(&settings.action_layouts)?,
        );
        set_nested_json_value(&mut value, &["general", "docker_relay"], {
            let mut relay = settings.docker_relay.normalized();
            if !relay.proxy.is_empty() {
                let crypto = CredentialCrypto::new(self.portable_key_path.clone(), None);
                let token = crypto.encrypt_settings_secret(relay.proxy.expose_secret())?;
                relay.proxy = format!("nyaterm-relay-v1:{token}").into();
            }
            serde_json::to_value(relay)?
        });
        // Validate the existing layout before replacing any user preferences.
        if let Some(layout) = json_path(&value, &["general", "connection_type_layout"]) {
            serde_json::from_value::<
                nyaterm_core::models::settings::connection_type_layout::ConnectionTypeLayout,
            >(layout.clone())?;
        }
        set_nested_json_value(
            &mut value,
            &["general", "connection_type_layout"],
            serde_json::to_value(&settings.connection_type_layout)?,
        );
        // Embedded browser live pages. A user-chosen budget must survive the
        // round trip, so it is written here (general settings) instead of being
        // derived at launch time.
        set_nested_json_value(
            &mut value,
            &["browser", "max_live_tabs"],
            serde_json::Value::from(
                nyaterm_core::models::settings::normalize_browser_max_live_tabs(
                    settings.browser_max_live_tabs,
                ),
            ),
        );
        // UI language lives under ui.language (Tauri UiConfig.language).
        // Persist the caller's id verbatim instead of whitelisting a few locales:
        // that whitelist silently rewrote every newly shipped language to `en`,
        // so selecting pt-BR looked correct until the next startup reloaded `en`.
        // Aliases are resolved when the setting is read and applied by the UI.
        let language = settings.language.trim();
        let language = if language.is_empty() { "en" } else { language };
        set_nested_json_string(&mut value, &["ui", "language"], language.to_string());
        self.save_settings_value(&value)?;
        self.load_app_settings_summary()
    }

    pub fn save_diagnostics_settings(
        &self,
        settings: &AppSettingsSummary,
    ) -> Result<AppSettingsSummary, StorageError> {
        let mut value = self.load_settings_value()?;
        let level = match settings.diagnostics_level.as_str() {
            "warn" | "debug" => settings.diagnostics_level.as_str(),
            _ => "info",
        };
        let retention = match settings.diagnostics_retention_days {
            3 | 7 | 14 | 30 => settings.diagnostics_retention_days,
            _ => 7,
        };
        set_nested_json_string(&mut value, &["diagnostics", "level"], level.to_string());
        set_nested_json_value(
            &mut value,
            &["diagnostics", "retention_days"],
            serde_json::Value::from(retention),
        );
        set_nested_json_value(
            &mut value,
            &["diagnostics", "shard_bytes"],
            serde_json::Value::from(nyaterm_core::diagnostics::normalize_log_shard_bytes(
                settings.diagnostics_log_shard_bytes,
            )),
        );
        self.save_settings_value(&value)?;
        self.load_app_settings_summary()
    }

    pub fn load_open_tabs(
        &self,
    ) -> Result<Vec<nyaterm_core::models::RestorableOpenTab>, StorageError> {
        let value = self.load_settings_value()?;
        let Some(raw) = json_path(&value, &["ui", "open_tabs"]) else {
            return Ok(Vec::new());
        };
        if raw.is_null() {
            return Ok(Vec::new());
        }
        match serde_json::from_value::<Vec<nyaterm_core::models::RestorableOpenTab>>(raw.clone()) {
            Ok(tabs) => Ok(tabs),
            Err(_) => Ok(Vec::new()),
        }
    }

    pub fn save_open_tabs(
        &self,
        tabs: &[nyaterm_core::models::RestorableOpenTab],
    ) -> Result<(), StorageError> {
        let mut value = self.load_settings_value()?;
        let encoded = serde_json::to_value(tabs)?;
        set_nested_json_value(&mut value, &["ui", "open_tabs"], encoded);
        self.save_settings_value(&value)?;
        Ok(())
    }

    pub fn load_terminal_window_layout(
        &self,
    ) -> Result<Option<nyaterm_core::models::RestorableTerminalWindowNode>, StorageError> {
        let value = self.load_settings_value()?;
        let Some(raw) = json_path(&value, &["ui", "terminal_window_layout"]) else {
            return Ok(None);
        };
        if raw.is_null() {
            return Ok(None);
        }
        match serde_json::from_value(raw.clone()) {
            Ok(node) => Ok(Some(node)),
            Err(_) => Ok(None),
        }
    }

    pub fn save_terminal_window_layout(
        &self,
        layout: Option<&nyaterm_core::models::RestorableTerminalWindowNode>,
    ) -> Result<(), StorageError> {
        let mut value = self.load_settings_value()?;
        let encoded = match layout {
            Some(node) => serde_json::to_value(node)?,
            None => serde_json::Value::Null,
        };
        set_nested_json_value(&mut value, &["ui", "terminal_window_layout"], encoded);
        self.save_settings_value(&value)?;
        Ok(())
    }

    pub fn load_workspace_pane_layout(
        &self,
    ) -> Result<Option<nyaterm_core::models::RestorableWorkspacePaneNode>, StorageError> {
        let value = self.load_settings_value()?;
        let Some(raw) = json_path(&value, &["ui", "workspace_pane_layout"]) else {
            return Ok(None);
        };
        if raw.is_null() {
            return Ok(None);
        }
        match serde_json::from_value(raw.clone()) {
            Ok(node) => Ok(Some(node)),
            Err(_) => Ok(None),
        }
    }

    pub fn save_workspace_pane_layout(
        &self,
        layout: Option<&nyaterm_core::models::RestorableWorkspacePaneNode>,
    ) -> Result<(), StorageError> {
        let mut value = self.load_settings_value()?;
        let encoded = match layout {
            Some(node) => serde_json::to_value(node)?,
            None => serde_json::Value::Null,
        };
        set_nested_json_value(&mut value, &["ui", "workspace_pane_layout"], encoded);
        self.save_settings_value(&value)?;
        Ok(())
    }

    pub fn load_workspace_restore_manifest(
        &self,
    ) -> Result<WorkspaceRestoreManifest, StorageError> {
        let value = self.load_settings_value()?;
        if let Some(raw) = json_path(&value, &["ui", "workspaces"])
            && !raw.is_null()
        {
            let manifest: WorkspaceRestoreManifest = serde_json::from_value(raw.clone())?;
            manifest
                .validate()
                .map_err(|error| StorageError::InvalidData(error.to_string()))?;
            return Ok(manifest);
        }

        let settings = self.load_app_settings_summary()?;
        let workspace = WorkspaceRestoreState {
            id: WorkspaceId::legacy(),
            revision: 0,
            sessions: WorkspaceSessionState {
                open_tabs: self.load_open_tabs()?,
                terminal_window_layout: self.load_terminal_window_layout()?,
                workspace_pane_layout: self.load_workspace_pane_layout()?,
                extra: Default::default(),
            },
            ui: WorkspaceUiState {
                left_panel_width: settings.ui_left_panel_width,
                right_panel_width: settings.ui_right_panel_width,
                bottom_panel_height: settings.ui_quick_cmd_height,
                transfer_panel_height: settings.ui_transfer_height,
                serial_send_panel_height: settings.ui_serial_send_height,
                bottom_panel_mode: if settings.ui_serial_send_visible {
                    "command_send"
                } else if settings.ui_quick_cmd_visible
                    && !matches!(
                        settings.ui_quick_cmd_view_mode.as_str(),
                        "commandBar" | "sidebar"
                    )
                {
                    "quick_commands"
                } else {
                    "hidden"
                }
                .to_string(),
                quick_commands_visible: Some(settings.ui_quick_cmd_visible),
                active_left_panel: settings.ui_active_left_panel,
                active_right_panel: settings.ui_active_right_panel,
                left_panel_collapsed: settings.ui_left_panel_collapsed,
                right_panel_collapsed: settings.ui_right_panel_collapsed,
                panel_multi_open: settings.ui_panel_multi_open,
                panel_open_mode: settings.ui_panel_open_mode,
                left_open_panels: settings.ui_left_open_panels,
                right_open_panels: settings.ui_right_open_panels,
                panel_stack_sizes: settings.ui_panel_stack_sizes.into_iter().collect(),
                ..WorkspaceUiState::default()
            },
            extra: Default::default(),
        };
        Ok(WorkspaceRestoreManifest::single(workspace))
    }

    pub fn load_workspace_startup_restore(&self) -> Result<WorkspaceStartupRestore, StorageError> {
        let manifest = self.load_workspace_restore_manifest()?;
        let value = self.load_settings_value()?;
        // Presence matters: an intentionally saved empty workspace is still a
        // workspace. Legacy layouts and window-only saves also count as history.
        let saved_restore = [
            "workspaces",
            "open_tabs",
            "terminal_window_layout",
            "workspace_pane_layout",
        ]
        .into_iter()
        .any(|key| json_path(&value, &["ui", key]).is_some_and(|raw| !raw.is_null()));
        let saved_window = self
            .read_json_table::<serde_json::Value>(SETTINGS_TABLE, SETTINGS_MAIN_WINDOW_STATE)?
            .is_some_and(|raw| !raw.is_null())
            || self
                .read_json_table::<serde_json::Value>(
                    SETTINGS_TABLE,
                    SETTINGS_DEVICE_WINDOW_MANIFEST,
                )?
                .is_some_and(|raw| {
                    if raw.is_null() {
                        return false;
                    }
                    // An empty device manifest has no historical windows. Treat
                    // unrecognized data conservatively as saved history.
                    serde_json::from_value::<DeviceWindowManifest>(raw).map_or(true, |manifest| {
                        manifest.validate().is_err()
                            || !manifest.windows.is_empty()
                            || !manifest.window_order.is_empty()
                    })
                });
        Ok(WorkspaceStartupRestore {
            startup_mode: startup_mode_from_document(&value),
            manifest,
            is_default_workspace: !saved_restore && !saved_window,
        })
    }

    /// Update one window's auxiliary layout without replacing its sessions or other windows.
    pub fn save_workspace_ui_state(
        &self,
        workspace_id: WorkspaceId,
        mut ui: WorkspaceUiState,
    ) -> Result<(), StorageError> {
        let mut manifest = self.load_workspace_restore_manifest()?;
        if let Some(profiles) = &ui.layout_profiles
            && profiles.is_supported()
        {
            let panels = profiles.profile(&profiles.effective_mode()).panels.clone();
            panels.apply_to_ui(&mut ui);
        }
        if let Some(workspace) = manifest
            .workspaces
            .iter_mut()
            .find(|entry| entry.id == workspace_id)
        {
            ui.preserve_unknown_from(&workspace.ui);
            workspace.ui = ui;
            workspace.revision = workspace.revision.saturating_add(1);
        } else {
            let mut workspace = WorkspaceRestoreState::empty(workspace_id);
            workspace.ui = ui;
            manifest.workspaces.push(workspace);
        }
        if manifest.most_recent_workspace_id.is_none() {
            manifest.most_recent_workspace_id = Some(workspace_id);
        }
        self.save_workspace_restore_manifest(&manifest)
    }

    pub fn save_workspace_restore_manifest(
        &self,
        manifest: &WorkspaceRestoreManifest,
    ) -> Result<(), StorageError> {
        manifest
            .validate()
            .map_err(|error| StorageError::InvalidData(error.to_string()))?;
        let mut value = self.load_settings_value()?;
        set_nested_json_value(
            &mut value,
            &["ui", "workspaces"],
            serde_json::to_value(manifest)?,
        );

        if let Some(workspace) = manifest.most_recent() {
            set_nested_json_value(
                &mut value,
                &["ui", "open_tabs"],
                serde_json::to_value(&workspace.sessions.open_tabs)?,
            );
            set_nested_json_value(
                &mut value,
                &["ui", "terminal_window_layout"],
                serde_json::to_value(&workspace.sessions.terminal_window_layout)?,
            );
            set_nested_json_value(
                &mut value,
                &["ui", "workspace_pane_layout"],
                serde_json::to_value(&workspace.sessions.workspace_pane_layout)?,
            );
            set_nested_json_value(
                &mut value,
                &["ui", "left_width"],
                serde_json::Value::from(workspace.ui.left_panel_width),
            );
            set_nested_json_value(
                &mut value,
                &["ui", "right_width"],
                serde_json::Value::from(workspace.ui.right_panel_width),
            );
            set_nested_json_value(
                &mut value,
                &["ui", "quick_cmd_height"],
                serde_json::Value::from(workspace.ui.bottom_panel_height),
            );
            set_nested_json_value(
                &mut value,
                &["ui", "transfer_height"],
                serde_json::Value::from(workspace.ui.transfer_panel_height),
            );
            set_nested_json_value(
                &mut value,
                &["ui", "serial_send_height"],
                serde_json::Value::from(workspace.ui.serial_send_panel_height.clamp(120, 520)),
            );
            set_nested_json_value(
                &mut value,
                &["ui", "show_quick_cmd_bar"],
                serde_json::Value::Bool(
                    workspace
                        .ui
                        .quick_commands_visible
                        .unwrap_or_else(|| workspace.ui.bottom_panel_mode == "quick_commands"),
                ),
            );
            set_nested_json_value(
                &mut value,
                &["ui", "show_serial_send_panel"],
                serde_json::Value::Bool(workspace.ui.bottom_panel_mode == "command_send"),
            );
            set_nested_json_value(
                &mut value,
                &["ui", "active_left_panel"],
                serde_json::to_value(&workspace.ui.active_left_panel)?,
            );
            set_nested_json_value(
                &mut value,
                &["ui", "active_right_panel"],
                serde_json::to_value(&workspace.ui.active_right_panel)?,
            );
            set_nested_json_value(
                &mut value,
                &["ui", "left_panel_collapsed"],
                serde_json::Value::Bool(workspace.ui.left_panel_collapsed),
            );
            set_nested_json_value(
                &mut value,
                &["ui", "right_panel_collapsed"],
                serde_json::Value::Bool(workspace.ui.right_panel_collapsed),
            );
            set_nested_json_value(
                &mut value,
                &["ui", "panel_multi_open"],
                serde_json::Value::Bool(workspace.ui.panel_multi_open),
            );
            set_nested_json_string(
                &mut value,
                &["ui", "panel_open_mode"],
                normalize_panel_open_mode(&workspace.ui.panel_open_mode),
            );
            set_nested_json_value(
                &mut value,
                &["ui", "left_open_panels"],
                string_vec_json_value(&workspace.ui.left_open_panels, 32),
            );
            set_nested_json_value(
                &mut value,
                &["ui", "right_open_panels"],
                string_vec_json_value(&workspace.ui.right_open_panels, 32),
            );
            set_nested_json_value(
                &mut value,
                &["ui", "panel_stack_sizes"],
                serde_json::to_value(&workspace.ui.panel_stack_sizes)?,
            );
            if let Some(profiles) = &workspace.ui.layout_profiles
                && profiles.is_supported()
            {
                let activity = &profiles.profile(&profiles.effective_mode()).activity_bar;
                for (key, entries) in [
                    ("left_top", &activity.left_top),
                    ("left_bottom", &activity.left_bottom),
                    ("right_top", &activity.right_top),
                    ("right_bottom", &activity.right_bottom),
                    ("hidden_items", &activity.hidden_items),
                ] {
                    set_nested_json_value(
                        &mut value,
                        &["ui", "activity_bar_layout", key],
                        string_vec_json_value(entries, 32),
                    );
                }
                set_nested_json_value(
                    &mut value,
                    &["ui", "activity_bar_layout", "show_labels"],
                    serde_json::Value::Bool(activity.show_labels),
                );
            }
        }
        self.save_settings_value(&value)
    }

    pub fn save_screen_lock_settings(
        &self,
        settings: &AppSettingsSummary,
    ) -> Result<AppSettingsSummary, StorageError> {
        let mut value = self.load_settings_value()?;
        set_nested_json_value(
            &mut value,
            &["security", "enable_screen_lock"],
            serde_json::Value::Bool(settings.enable_startup_lock || settings.enable_idle_lock),
        );
        set_nested_json_value(
            &mut value,
            &["security", "enable_startup_lock"],
            serde_json::Value::Bool(settings.enable_startup_lock),
        );
        set_nested_json_value(
            &mut value,
            &["security", "enable_idle_lock"],
            serde_json::Value::Bool(settings.enable_idle_lock),
        );
        set_nested_json_value(
            &mut value,
            &["security", "idle_lock_minutes"],
            serde_json::Value::from(settings.idle_lock_minutes),
        );
        self.save_settings_value(&value)?;
        self.load_app_settings_summary()
    }

    pub fn save_keybindings(
        &self,
        keybindings: &HashMap<String, String>,
    ) -> Result<AppSettingsSummary, StorageError> {
        let mut value = self.load_settings_value()?;
        let mut object = serde_json::Map::new();
        for (id, keys) in keybindings {
            // This map is an extensibility/compatibility boundary. Validation
            // belongs to the desktop registry; the store must retain unknown
            // IDs and invalid legacy values verbatim so a newer version can
            // diagnose or recover them.
            object.insert(id.clone(), serde_json::Value::String(keys.clone()));
        }
        set_nested_json_value(
            &mut value,
            &["keybindings"],
            serde_json::Value::Object(object),
        );
        self.save_settings_value(&value)?;
        self.load_app_settings_summary()
    }

    /// Per-connection-kind "default session settings" drafts, keyed by a
    /// stable connection-kind id. Stored as schema-neutral JSON so older
    /// versions ignore the key and newer versions diagnose malformed entries.
    pub fn load_default_session_settings(&self) -> Result<Option<serde_json::Value>, StorageError> {
        let value = self.load_settings_value()?;
        Ok(json_path(&value, &["default_session"])
            .filter(|entry| !entry.as_object().is_some_and(serde_json::Map::is_empty))
            .cloned())
    }

    pub fn save_default_session_settings(
        &self,
        kind: &str,
        settings: &serde_json::Value,
    ) -> Result<(), StorageError> {
        self.save_default_session_settings_batch(&[(kind.to_string(), settings.clone())])
    }

    /// Validate and merge every modified protocol under one write transaction.
    /// A bad entry cannot leave the other protocols partially committed.
    pub fn save_default_session_settings_batch(
        &self,
        settings: &[(String, serde_json::Value)],
    ) -> Result<(), StorageError> {
        if settings.is_empty() {
            return Ok(());
        }
        let txn = self.db.begin_write()?;
        let mut value = {
            let table = txn.open_table(SETTINGS_TABLE)?;
            match table.get(SETTINGS_DEFAULT)? {
                Some(raw) => super::deserialize_json(raw.value())?,
                None => super::default_settings_value(),
            }
        };
        let mut entry = match json_path(&value, &["default_session"]) {
            None => serde_json::Map::new(),
            Some(serde_json::Value::Object(entry)) => entry.clone(),
            Some(_) => {
                return Err(StorageError::InvalidData(
                    "unsupported default session catalog".into(),
                ));
            }
        };
        let mut seen = std::collections::HashSet::new();
        for (kind, settings) in settings {
            if !seen.insert(kind) || !settings.is_object() {
                return Err(StorageError::InvalidData(
                    "invalid or duplicate default session protocol".into(),
                ));
            }
            // The catalog key is the connection-kind id (`local`), not the
            // serde discriminator (`local_terminal`), so the decoded protocol
            // decides ownership instead of the raw `type` string.
            let mut updated: nyaterm_core::SavedConnection =
                serde_json::from_value(settings.clone()).map_err(|_| {
                    StorageError::InvalidData(
                        "invalid or duplicate default session protocol".into(),
                    )
                })?;
            if updated.protocol_id() != kind.as_str() {
                return Err(StorageError::InvalidData(
                    "invalid or duplicate default session protocol".into(),
                ));
            }
            if let Some(previous) = entry.get(kind) {
                let previous: nyaterm_core::SavedConnection =
                    serde_json::from_value(previous.clone())?;
                updated
                    .retain_extensions_from(&previous)
                    .map_err(|message| StorageError::InvalidData(message.into()))?;
            }
            entry.insert(kind.clone(), serde_json::to_value(updated)?);
        }
        set_nested_json_value(
            &mut value,
            &["default_session"],
            serde_json::Value::Object(entry),
        );
        write_json_in_txn(&txn, SETTINGS_TABLE, SETTINGS_DEFAULT, &value)?;
        txn.commit()?;
        Ok(())
    }
}

fn default_activity_left_bottom() -> Vec<String> {
    vec![
        "syncBackupHistory".to_string(),
        "plugins".to_string(),
        "settings".to_string(),
    ]
}

fn default_activity_left_top() -> Vec<String> {
    vec![
        "fileExplorer".to_string(),
        "notes".to_string(),
        "network".to_string(),
        "securityAuth".to_string(),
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

fn json_optional_string(value: &serde_json::Value, path: &[&str]) -> Option<String> {
    json_path(value, path)
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

fn json_string(value: &serde_json::Value, path: &[&str], fallback: &str) -> String {
    json_path(value, path)
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty())
        .unwrap_or(fallback)
        .to_string()
}

fn json_string_map(value: &serde_json::Value, path: &[&str]) -> HashMap<String, String> {
    json_path(value, path)
        .and_then(serde_json::Value::as_object)
        .map(|object| {
            object
                .iter()
                .filter_map(|(key, value)| {
                    value.as_str().map(|value| (key.clone(), value.to_string()))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn json_string_vec_map(
    value: &serde_json::Value,
    path: &[&str],
    limit_per_key: usize,
) -> HashMap<String, Vec<String>> {
    json_path(value, path)
        .and_then(serde_json::Value::as_object)
        .map(|object| {
            object
                .iter()
                .filter_map(|(key, value)| {
                    let values = value
                        .as_array()?
                        .iter()
                        .filter_map(|entry| {
                            entry
                                .as_str()
                                .map(str::trim)
                                .filter(|entry| !entry.is_empty())
                                .map(ToOwned::to_owned)
                        })
                        .fold(Vec::<String>::new(), |mut values, entry| {
                            if !values.iter().any(|existing| existing == &entry) {
                                values.push(entry);
                            }
                            values
                        })
                        .into_iter()
                        .take(limit_per_key)
                        .collect::<Vec<_>>();
                    (!values.is_empty()).then(|| (key.clone(), values))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn json_string_vec_with_default(
    value: &serde_json::Value,
    path: &[&str],
    limit: usize,
    default: fn() -> Vec<String>,
) -> Vec<String> {
    if json_path(value, path).is_some() {
        json_string_vec(value, path, limit)
    } else {
        default()
    }
}

fn json_u16(value: &serde_json::Value, path: &[&str], fallback: u16) -> u16 {
    let Some(value) = json_path(value, path) else {
        return fallback;
    };
    if let Some(number) = value.as_u64() {
        return number.try_into().unwrap_or(fallback);
    }
    if let Some(number) = value.as_f64()
        && number.is_finite()
        && number >= 0.0
        && number <= f64::from(u16::MAX)
    {
        return number.round() as u16;
    }
    fallback
}

fn json_u32(value: &serde_json::Value, path: &[&str], fallback: u32) -> u32 {
    let Some(value) = json_path(value, path) else {
        return fallback;
    };
    if let Some(number) = value.as_u64() {
        return number.try_into().unwrap_or(fallback);
    }
    if let Some(number) = value.as_f64()
        && number.is_finite()
        && number >= 0.0
        && number <= f64::from(u32::MAX)
    {
        return number.round() as u32;
    }
    fallback
}

fn json_u32_map(value: &serde_json::Value, path: &[&str]) -> HashMap<String, u32> {
    let mut map = HashMap::new();
    let Some(object) = json_path(value, path).and_then(|value| value.as_object()) else {
        return map;
    };
    for (key, raw) in object {
        let number = raw
            .as_u64()
            .or_else(|| raw.as_f64().map(|value| value.round() as u64));
        if let Some(number) = number
            && number > 0
        {
            map.insert(key.clone(), number.min(u32::MAX as u64) as u32);
        }
    }
    map
}

fn json_u64(value: &serde_json::Value, path: &[&str], fallback: u64) -> u64 {
    let Some(value) = json_path(value, path) else {
        return fallback;
    };
    if let Some(number) = value.as_u64() {
        return number;
    }
    if let Some(number) = value.as_f64()
        && number.is_finite()
        && number >= 0.0
        && number <= u64::MAX as f64
    {
        return number.round() as u64;
    }
    fallback
}

fn load_action_links_matchers(
    value: &serde_json::Value,
) -> nyaterm_core::ActionLinksMatcherSettings {
    let defaults = nyaterm_core::ActionLinksMatcherSettings::default();
    let Some(obj) = json_path(value, &["terminal", "action_links_matchers"]) else {
        return defaults;
    };
    nyaterm_core::ActionLinksMatcherSettings {
        mac: obj
            .get("mac")
            .and_then(|v| v.as_bool())
            .unwrap_or(defaults.mac),
        ipv4: obj
            .get("ipv4")
            .and_then(|v| v.as_bool())
            .unwrap_or(defaults.ipv4),
        archive: obj
            .get("archive")
            .and_then(|v| v.as_bool())
            .unwrap_or(defaults.archive),
        host_port: obj
            .get("host_port")
            .and_then(|v| v.as_bool())
            .unwrap_or(defaults.host_port),
    }
}

fn load_search_engines(value: &serde_json::Value) -> Vec<SearchEngineConfig> {
    let Some(arr) = json_path(value, &["search", "custom_engines"]).and_then(|v| v.as_array())
    else {
        return default_search_engines();
    };
    let mut engines = Vec::new();
    for item in arr {
        if !item.is_object() {
            continue;
        }
        let name = item
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let url_template = item
            .get("url_template")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let show_in_menu = item
            .get("show_in_menu")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let icon = item
            .get("icon")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        engines.push(SearchEngineConfig {
            name,
            url_template,
            icon,
            show_in_menu,
        });
    }
    engines
}

fn normalize_keep_alive_mode(mode: &str) -> String {
    match mode.trim() {
        "strict" | "disabled" => mode.trim().to_string(),
        _ => "compatible".to_string(),
    }
}

fn normalize_timestamp_format(format: &str) -> String {
    let trimmed = format.trim();
    if trimmed.is_empty() {
        return DEFAULT_TERMINAL_TIMESTAMP_FORMAT.to_string();
    }
    trimmed.chars().take(64).collect()
}

fn normalize_recording_path_template(template: &str) -> String {
    let trimmed = template.trim();
    if trimmed.is_empty() {
        DEFAULT_RECORDING_PATH_TEMPLATE.to_string()
    } else {
        trimmed.to_string()
    }
}

fn load_recording_mode(value: &serde_json::Value) -> RecordingMode {
    match json_string(value, &["recording", "default_mode"], "transcript").as_str() {
        "raw" => RecordingMode::Raw,
        "asciicast" => RecordingMode::Asciicast,
        _ => RecordingMode::Transcript,
    }
}

fn recording_mode_value(mode: RecordingMode) -> &'static str {
    match mode {
        RecordingMode::Transcript => "transcript",
        RecordingMode::Raw => "raw",
        RecordingMode::Asciicast => "asciicast",
    }
}

fn load_existing_file_behavior(value: &serde_json::Value) -> ExistingFileBehavior {
    match json_string(value, &["recording", "existing_file_behavior"], "unique").as_str() {
        "append" => ExistingFileBehavior::Append,
        "overwrite" => ExistingFileBehavior::Overwrite,
        _ => ExistingFileBehavior::Unique,
    }
}

fn existing_file_behavior_value(behavior: ExistingFileBehavior) -> &'static str {
    match behavior {
        ExistingFileBehavior::Unique => "unique",
        ExistingFileBehavior::Append => "append",
        ExistingFileBehavior::Overwrite => "overwrite",
    }
}

fn load_recording_rotation(value: &serde_json::Value) -> RecordingRotationPolicy {
    let Some(raw) = json_path(value, &["recording", "rotation"]) else {
        return RecordingRotationPolicy::Session;
    };
    let rotation_type = raw
        .get("type")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("session");
    match rotation_type {
        "daily" => RecordingRotationPolicy::Daily,
        "size" => RecordingRotationPolicy::Size {
            max_bytes: raw
                .get("max_bytes")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(50 * 1024 * 1024)
                .max(1),
        },
        _ => RecordingRotationPolicy::Session,
    }
}

fn recording_rotation_value(rotation: &RecordingRotationPolicy) -> serde_json::Value {
    match rotation {
        RecordingRotationPolicy::Session => serde_json::json!({ "type": "session" }),
        RecordingRotationPolicy::Daily => serde_json::json!({ "type": "daily" }),
        RecordingRotationPolicy::Size { max_bytes } => serde_json::json!({
            "type": "size",
            "max_bytes": (*max_bytes).max(1),
        }),
    }
}

fn normalize_host_key_policy(policy: &str) -> String {
    match policy {
        "strict" | "accept" | "prompt" => policy.to_string(),
        _ => "prompt".to_string(),
    }
}

fn normalize_interaction_encoding(encoding: &str) -> String {
    nyaterm_core::character_encoding::CharacterEncoding::parse(encoding)
        .map(|encoding| encoding.label().to_string())
        .unwrap_or_else(|_| "UTF-8".to_string())
}

fn normalize_quick_cmd_sort_mode(value: &str) -> String {
    match value.trim() {
        "created" | "name" | "useCount" => value.trim().to_string(),
        _ => "created".to_string(),
    }
}

fn normalize_quick_cmd_view_mode(value: &str) -> String {
    match value.trim() {
        "list" | "compact" | "tile" | "commandBar" | "sidebar" => value.trim().to_string(),
        "command_bar" => "commandBar".to_string(),
        _ => "tile".to_string(),
    }
}

fn normalize_saved_connections_sort_mode(value: &str) -> String {
    match value.trim() {
        "name-asc" | "name-desc" => value.trim().to_string(),
        _ => "default".to_string(),
    }
}

fn normalize_start_workspace_mode(value: &str) -> String {
    match value.trim() {
        "assets" => "assets".to_string(),
        _ => "workbench".to_string(),
    }
}

/// Keeps only the two known asset sort directions; any other or absent value
/// leaves the direction unset (`None`) so it round-trips as JSON null.
fn normalize_asset_sort_direction(value: &Option<String>) -> Option<String> {
    match value.as_deref().map(str::trim) {
        Some("asc") => Some("asc".to_string()),
        Some("desc") => Some("desc".to_string()),
        _ => None,
    }
}

fn normalize_tab_mouse_action(action: &str) -> String {
    match action {
        "none" | "rename_tab" | "copy_tab_name" | "copy_server_ip" | "duplicate_session"
        | "multiplex_ssh" | "reconnect_session" | "disconnect_session" | "close_tab" => {
            action.to_string()
        }
        _ => "none".to_string(),
    }
}

fn normalize_transfer_duplicate_strategy(strategy: &str) -> String {
    match strategy {
        "ask" | "overwrite" | "skip" | "rename" => strategy.to_string(),
        _ => "ask".to_string(),
    }
}

fn normalize_transfer_editor_type(editor_type: &str) -> String {
    match editor_type {
        "external" | "internal" => editor_type.to_string(),
        _ => "external".to_string(),
    }
}

fn normalize_transfer_file_permissions(value: &str) -> String {
    let trimmed = value
        .trim()
        .trim_start_matches("0o")
        .trim_start_matches('0');
    let normalized = if trimmed.is_empty() { "0" } else { trimmed };
    if (3..=4).contains(&normalized.len()) && normalized.chars().all(|ch| matches!(ch, '0'..='7')) {
        normalized.to_string()
    } else {
        "644".to_string()
    }
}

fn search_engines_to_json(engines: &[SearchEngineConfig]) -> serde_json::Value {
    serde_json::Value::Array(
        engines
            .iter()
            .map(|engine| {
                serde_json::json!({
                    "name": engine.name,
                    "url_template": engine.url_template,
                    "icon": engine.icon,
                    "show_in_menu": engine.show_in_menu,
                })
            })
            .collect(),
    )
}

fn set_nested_json_string(value: &mut serde_json::Value, path: &[&str], new_value: String) {
    set_nested_json_value(value, path, serde_json::Value::String(new_value));
}

fn set_nested_json_bool(value: &mut serde_json::Value, path: &[&str], new_value: bool) {
    set_nested_json_value(value, path, serde_json::Value::Bool(new_value));
}

fn remove_nested_json_value(value: &mut serde_json::Value, path: &[&str]) {
    let Some((last, parents)) = path.split_last() else {
        return;
    };
    let mut current = value;
    for key in parents {
        let Some(next) = current
            .as_object_mut()
            .and_then(|object| object.get_mut(*key))
        else {
            return;
        };
        current = next;
    }
    if let Some(object) = current.as_object_mut() {
        object.remove(*last);
    }
}

fn write_header_status_settings(value: &mut serde_json::Value, settings: &AppSettingsSummary) {
    set_nested_json_string(
        value,
        &["ui", "header_status_mode"],
        normalize_header_status_mode(&settings.ui_header_status_mode),
    );
    set_nested_json_bool(
        value,
        &["ui", "header_status_visible"],
        settings.ui_header_status_visible,
    );
}

/// The title bar's centre reading, defaulting to the session it always showed.
fn normalize_header_status_mode(value: &str) -> String {
    match value.trim() {
        "resources" | "host" | "datetime" | "gpu" | "npu" => value.trim().to_string(),
        _ => "session".to_string(),
    }
}

fn string_vec_json_value(values: &[String], limit: usize) -> serde_json::Value {
    serde_json::Value::Array(
        values
            .iter()
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
            .fold(Vec::<String>::new(), |mut values, value| {
                if !values.iter().any(|existing| existing == value) {
                    values.push(value.to_string());
                }
                values
            })
            .into_iter()
            .take(limit)
            .map(serde_json::Value::String)
            .collect(),
    )
}

fn string_vec_map_json_value(
    map: &HashMap<String, Vec<String>>,
    limit_per_key: usize,
) -> serde_json::Value {
    let object = map
        .iter()
        .filter_map(|(key, values)| {
            let key = key.trim();
            if key.is_empty() {
                return None;
            }
            let values = values
                .iter()
                .map(|value| value.trim())
                .filter(|value| !value.is_empty())
                .fold(Vec::<String>::new(), |mut values, value| {
                    if !values.iter().any(|existing| existing == value) {
                        values.push(value.to_string());
                    }
                    values
                })
                .into_iter()
                .take(limit_per_key)
                .map(serde_json::Value::String)
                .collect::<Vec<_>>();
            (!values.is_empty()).then(|| (key.to_string(), serde_json::Value::Array(values)))
        })
        .collect();
    serde_json::Value::Object(object)
}

fn u32_map_json_value(map: &HashMap<String, u32>) -> serde_json::Value {
    let mut object = serde_json::Map::new();
    for (key, value) in map {
        if *value > 0 {
            object.insert(key.clone(), serde_json::json!(*value));
        }
    }
    serde_json::Value::Object(object)
}

fn language_configured(value: &serde_json::Value) -> bool {
    json_path(value, &["ui", "language"])
        .and_then(serde_json::Value::as_str)
        .is_some_and(|language| !language.trim().is_empty())
}

/// Preserve extension fields, including records for newer source kinds, when an
/// older client updates its own presentation settings. Explicit nulls still clear
/// stale raw-path tokens when the corresponding display path changes.
fn merge_file_manager_settings(current: &mut serde_json::Value, update: serde_json::Value) {
    match (current, update) {
        (serde_json::Value::Object(current), serde_json::Value::Object(update)) => {
            for (key, value) in update {
                if key == "directories"
                    && let (
                        Some(serde_json::Value::Array(previous)),
                        serde_json::Value::Array(next),
                    ) = (current.get_mut(&key), &value)
                {
                    let source_key = |value: &serde_json::Value| {
                        let source = value.get("source")?;
                        Some((
                            source.get("kind")?.as_str()?.to_string(),
                            source
                                .get("id")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                        ))
                    };
                    for entry in next {
                        if let Some(previous) = previous.iter_mut().find(|old| {
                            source_key(old).is_some() && source_key(old) == source_key(entry)
                        }) {
                            merge_file_manager_settings(previous, entry.clone());
                        } else {
                            previous.push(entry.clone());
                        }
                    }
                } else {
                    merge_file_manager_settings(
                        current.entry(key).or_insert(serde_json::Value::Null),
                        value,
                    );
                }
            }
        }
        (current, update) => *current = update,
    }
}

#[cfg(test)]
mod file_manager_tests {
    use super::merge_file_manager_settings;
    use nyaterm_core::models::settings::FileManagerUiSettings;
    use serde_json::json;

    #[test]
    fn file_manager_merge_preserves_nested_extensions_and_unknown_sources() {
        let mut stored = json!({
            "future": {"enabled": true},
            "left": {"source": {"kind": "local", "extension": 9}, "path": "/old", "plugin": 7},
            "left_view": {"plugin": 8, "column_widths": {"future": 123}, "directories": [
                {"source": {"kind": "connection", "id": "ssh", "extension": 2}, "path": "/old", "raw_path_token": "old", "future": 3},
                {"source": {"kind": "future_backend", "id": "other"}, "path": "/untouched", "future": 4}
            ]}
        });
        let mut settings = FileManagerUiSettings::from_compat_value(&stored);
        settings.left.path = "/new".into();
        settings.left_view.directories[0].path = "/new".into();
        settings.left_view.directories[0].raw_path_token = None;
        merge_file_manager_settings(&mut stored, serde_json::to_value(settings).unwrap());
        assert_eq!(stored["future"]["enabled"], true);
        assert_eq!(stored["left"]["plugin"], 7);
        assert_eq!(stored["left"]["source"]["extension"], 9);
        assert_eq!(stored["left_view"]["plugin"], 8);
        assert_eq!(stored["left_view"]["column_widths"]["future"], 123);
        let directories = stored["left_view"]["directories"].as_array().unwrap();
        assert_eq!(directories.len(), 2);
        assert_eq!(directories[0]["path"], "/new");
        assert_eq!(directories[0]["future"], 3);
        assert_eq!(directories[0]["source"]["extension"], 2);
        assert!(directories[0]["raw_path_token"].is_null());
        assert_eq!(directories[1]["path"], "/untouched");
    }
}

#[cfg(test)]
mod language_tests {
    use super::language_configured;
    use crate::storage::ConnectionStore;
    use nyaterm_core::test_support::TestTempDir;
    use serde_json::json;

    #[test]
    fn ensure_ui_language_writes_only_when_missing() {
        let dir = TestTempDir::new("nyaterm-ui-language");
        let store = ConnectionStore::open(dir.path()).unwrap();
        store.ensure_ui_language("zh-CN").unwrap();
        assert_eq!(store.load_app_settings_summary().unwrap().language, "zh-CN");
        store.ensure_ui_language("fr").unwrap();
        assert_eq!(store.load_app_settings_summary().unwrap().language, "zh-CN");
    }

    #[test]
    fn bootstrap_language_request_respects_explicit_choice_and_persists_detection() {
        let explicit_dir = TestTempDir::new("nyaterm-ui-language-explicit");
        let explicit = ConnectionStore::open(explicit_dir.path()).unwrap();
        explicit
            .save_settings_value(&json!({"ui": {"language": "en"}}))
            .unwrap();
        let snapshot = crate::runtime::LoadBootstrapWithLanguage("zh-CN".into())
            .load(&explicit)
            .unwrap();
        assert_eq!(snapshot.settings.language, "en");

        let fresh_dir = TestTempDir::new("nyaterm-ui-language-fresh");
        let fresh = ConnectionStore::open(fresh_dir.path()).unwrap();
        let snapshot = crate::runtime::LoadBootstrapWithLanguage("zh-CN".into())
            .load(&fresh)
            .unwrap();
        assert_eq!(snapshot.settings.language, "zh-CN");
        assert_eq!(fresh.load_app_settings_summary().unwrap().language, "zh-CN");
    }

    #[test]
    fn explicit_language_requires_a_non_empty_string() {
        assert!(!language_configured(&json!({})));
        assert!(!language_configured(&json!({"ui": {}})));
        assert!(!language_configured(&json!({"ui": {"language": ""}})));
        assert!(!language_configured(&json!({"ui": {"language": "   "}})));
        assert!(!language_configured(&json!({"ui": {"language": null}})));
        assert!(!language_configured(&json!({"ui": {"language": 1}})));
        assert!(language_configured(&json!({"ui": {"language": "en"}})));
        assert!(language_configured(&json!({"ui": {"language": "zh-CN"}})));
    }

    #[test]
    fn docker_relay_general_settings_round_trip_and_normalize() {
        let dir = TestTempDir::new("nyaterm-docker-relay-settings");
        let store = ConnectionStore::open(dir.path()).unwrap();
        assert_eq!(
            store.load_app_settings_summary().unwrap().docker_relay,
            nyaterm_core::models::settings::DockerRelaySettings::default()
        );
        let mut settings = store.load_app_settings_summary().unwrap();
        settings.docker_relay = nyaterm_core::models::settings::DockerRelaySettings {
            enabled: true,
            proxy: " http://proxy.example:8080 ".into(),
            approved_registries: vec!["registry.internal:5000".into()],
            ..Default::default()
        };
        let saved = store.save_general_settings(&settings).unwrap();
        assert!(
            !store
                .load_settings_value()
                .unwrap()
                .to_string()
                .contains("proxy.example:8080")
        );
        assert_eq!(saved.docker_relay.proxy, "http://proxy.example:8080");
        assert_eq!(
            store.load_app_settings_summary().unwrap().docker_relay,
            settings.docker_relay.normalized()
        );

        store
            .save_settings_value(&json!({
                "general": {
                    "docker_relay": {
                        "strategy": "invalid",
                        "network": "invalid",
                        "cache_limit_mib": 10
                    }
                }
            }))
            .unwrap();
        let normalized = store.load_app_settings_summary().unwrap().docker_relay;
        assert!(!normalized.enabled);
        assert_eq!(normalized.extra["cache_limit_mib"], 10);
    }
}

#[cfg(test)]
mod local_shell_tests {
    use super::ConnectionStore;
    use nyaterm_core::portable_snapshot::{
        preserve_device_local_sync_settings, project_sync_settings,
    };
    use nyaterm_core::test_support::TestTempDir;

    #[test]
    fn icon_colors_default_on_legacy_settings_and_survive_appearance_edits() {
        use nyaterm_core::themes::appearance::AppIconColor;
        let dir = TestTempDir::new("nyaterm-icon-color");
        let store = ConnectionStore::open(dir.path()).unwrap();
        store
            .save_settings_value(&serde_json::json!({"appearance":{"theme":"github-dark"}}))
            .unwrap();
        let mut settings = store.load_app_settings_summary().unwrap();
        assert_eq!(settings.app_icon_color, AppIconColor::Theme);
        for color in AppIconColor::CHOICES
            .into_iter()
            .chain([AppIconColor::Unknown("future".into())])
        {
            settings.app_icon_color = color.clone();
            store.save_appearance_settings(&settings).unwrap();
            assert_eq!(
                store.load_app_settings_summary().unwrap().app_icon_color,
                color
            );
        }
        let malformed = serde_json::json!({"appearance":{"app_icon_color":{"version":2}}});
        store.save_settings_value(&malformed).unwrap();
        assert!(store.save_appearance_settings(&settings).is_err());
        assert_eq!(store.load_settings_value().unwrap(), malformed);
    }

    #[test]
    fn default_local_shell_is_device_local_and_survives_a_native_backup() {
        let source = TestTempDir::new("nyaterm-shell-settings");
        let target = TestTempDir::new("nyaterm-shell-restored");
        let backup = TestTempDir::new("nyaterm-shell-backup");
        let path = backup.path().join("settings.nya");
        {
            let store = ConnectionStore::open(source.path()).unwrap();
            store
                .save_settings_value(&serde_json::json!({"terminal":{"future":42}}))
                .unwrap();
            let mut settings = store.load_app_settings_summary().unwrap();
            assert!(settings.default_local_shell.is_empty());
            assert!(settings.default_local_shell_args.is_empty());
            settings.default_local_shell = r"C:\Program Files\PowerShell\7\pwsh.exe".into();
            settings.default_local_shell_args = "-NoLogo".into();
            store.save_terminal_settings(&settings).unwrap();
            let current = store.load_settings_value().unwrap();
            assert_eq!(current["terminal"]["future"], 42);
            let mut sync = current.clone();
            project_sync_settings(&mut sync);
            for key in ["default_local_shell", "default_local_shell_args"] {
                assert!(sync["terminal"].get(key).is_none());
                sync["terminal"][key] = "remote".into();
            }
            let mut legacy = sync.clone();
            preserve_device_local_sync_settings(&mut legacy, &serde_json::json!({}));
            assert!(legacy["terminal"].get("default_local_shell").is_none());
            assert!(legacy["terminal"].get("default_local_shell_args").is_none());
            preserve_device_local_sync_settings(&mut sync, &current);
            assert_eq!(sync["terminal"], current["terminal"]);
        }
        ConnectionStore::export_config_database(source.path(), None, &path).unwrap();
        ConnectionStore::import_config_database(target.path(), None, &path).unwrap();
        let restored = ConnectionStore::open(target.path()).unwrap();
        let mut settings = restored.load_app_settings_summary().unwrap();
        assert_eq!(
            settings.default_local_shell,
            r"C:\Program Files\PowerShell\7\pwsh.exe"
        );
        assert_eq!(settings.default_local_shell_args, "-NoLogo");
        assert!(!format!("{settings:?}").contains("-NoLogo"));
        settings.default_local_shell.clear();
        settings.default_local_shell_args = Default::default();
        let cleared = restored.save_terminal_settings(&settings).unwrap();
        assert!(cleared.default_local_shell.is_empty());
        assert!(cleared.default_local_shell_args.is_empty());
    }

    #[test]
    fn browser_live_tabs_default_to_eight_and_round_trip_through_general_settings() {
        let dir = TestTempDir::new("nyaterm-browser-tabs");
        let store = ConnectionStore::open(dir.path()).unwrap();
        // A config written before the setting existed must read the shipped
        // default rather than one or an unbounded value.
        store
            .save_settings_value(&serde_json::json!({"general":{"future":1}}))
            .unwrap();
        let mut settings = store.load_app_settings_summary().unwrap();
        assert_eq!(settings.browser_max_live_tabs, 8);

        settings.browser_max_live_tabs = 3;
        let saved = store.save_general_settings(&settings).unwrap();
        assert_eq!(saved.browser_max_live_tabs, 3);
        assert_eq!(
            store.load_settings_value().unwrap()["browser"]["max_live_tabs"],
            serde_json::json!(3)
        );

        // Out-of-range values are normalised at the boundary, not stored.
        settings.browser_max_live_tabs = 99;
        assert_eq!(
            store
                .save_general_settings(&settings)
                .unwrap()
                .browser_max_live_tabs,
            16
        );
        settings.browser_max_live_tabs = 0;
        assert_eq!(
            store
                .save_general_settings(&settings)
                .unwrap()
                .browser_max_live_tabs,
            1
        );
    }
}
