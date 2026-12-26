use nyaterm_core::AppSettingsSummary;

/// Compare a draft against the live settings while ignoring shell state.
///
/// `AppSettingsSummary` doubles as the durable home of layout and session state:
/// `persist_ui_layout` writes panel visibility/collapse/stack state, dock sizes,
/// the active panels, list sorting and expansion, the activity-bar arrangement
/// and the launch surface into it whenever a panel is opened or closed, a divider
/// is dragged, a group is expanded or a list is sorted. A settings draft clones
/// the whole struct, so a direct comparison reports those navigation writes as
/// unsaved setting edits even though the settings page was never touched.
///
/// The fields neutralised below are restored at launch but cannot be edited from
/// the settings page, so they have no place in the draft's dirty state. Every
/// value a settings tab can edit, including the header-status and file-manager
/// preferences that share the same struct, stays in the comparison.
pub(super) fn settings_draft_matches(
    snapshot: &AppSettingsSummary,
    live: &AppSettingsSummary,
) -> bool {
    shell_state_neutral_settings(snapshot.clone(), live) == *live
}

fn shell_state_neutral_settings(
    mut settings: AppSettingsSummary,
    live: &AppSettingsSummary,
) -> AppSettingsSummary {
    // Normalize just the draft to the current layout; rebuilding defaults and
    // cloning both complete settings would add allocations to every dirty check.
    copy_settings_shell_state(&mut settings, live);
    settings
}

/// Dirty tracking and Cancel preserve Explorer navigation/preferences edited outside
/// Settings. Apply still checks those shared preferences for concurrent edits.
pub(super) fn copy_settings_shell_state(
    settings: &mut AppSettingsSummary,
    live: &AppSettingsSummary,
) {
    copy_workspace_state(settings, live);
    settings
        .ui_file_explorer_show_hidden_files
        .clone_from(&live.ui_file_explorer_show_hidden_files);
    settings
        .ui_file_explorer_view_mode
        .clone_from(&live.ui_file_explorer_view_mode);
    settings
        .ui_file_explorer_typing_mode
        .clone_from(&live.ui_file_explorer_typing_mode);
    settings
        .ui_file_explorer_auto_sync_cwd_connection_ids
        .clone_from(&live.ui_file_explorer_auto_sync_cwd_connection_ids);
    settings
        .ui_file_explorer_favorite_dirs_by_connection_id
        .clone_from(&live.ui_file_explorer_favorite_dirs_by_connection_id);
}

/// Workspace-owned fields: neither shared configuration conflicts nor Settings
/// rollback may claim them. Header status and File Explorer preferences are excluded.
pub(in crate::features::settings) fn copy_workspace_state(
    settings: &mut AppSettingsSummary,
    live: &AppSettingsSummary,
) {
    settings
        .ui_quick_cmd_view_mode
        .clone_from(&live.ui_quick_cmd_view_mode);
    settings
        .ui_quick_cmd_sort_mode
        .clone_from(&live.ui_quick_cmd_sort_mode);
    settings
        .ui_quick_cmd_selected_category
        .clone_from(&live.ui_quick_cmd_selected_category);
    settings
        .ui_quick_cmd_sidebar_expanded_category_ids
        .clone_from(&live.ui_quick_cmd_sidebar_expanded_category_ids);
    settings
        .ui_saved_connections_sort_mode
        .clone_from(&live.ui_saved_connections_sort_mode);
    settings
        .ui_saved_connections_expanded_group_ids
        .clone_from(&live.ui_saved_connections_expanded_group_ids);
    settings
        .ui_start_workspace_mode
        .clone_from(&live.ui_start_workspace_mode);
    settings
        .ui_asset_sort_key
        .clone_from(&live.ui_asset_sort_key);
    settings
        .ui_asset_sort_direction
        .clone_from(&live.ui_asset_sort_direction);
    settings
        .ui_file_manager
        .open
        .clone_from(&live.ui_file_manager.open);
    settings
        .ui_file_manager
        .left
        .clone_from(&live.ui_file_manager.left);
    settings
        .ui_file_manager
        .right
        .clone_from(&live.ui_file_manager.right);
    settings
        .ui_file_manager
        .split_percent
        .clone_from(&live.ui_file_manager.split_percent);
    settings
        .ui_file_manager
        .active_pane
        .clone_from(&live.ui_file_manager.active_pane);
    settings
        .ui_file_manager
        .queue_expanded
        .clone_from(&live.ui_file_manager.queue_expanded);
    settings
        .ui_file_manager
        .queue_height
        .clone_from(&live.ui_file_manager.queue_height);
    settings
        .ui_file_manager
        .left_view
        .clone_from(&live.ui_file_manager.left_view);
    settings
        .ui_file_manager
        .right_view
        .clone_from(&live.ui_file_manager.right_view);
    settings
        .ui_left_panel_width
        .clone_from(&live.ui_left_panel_width);
    settings
        .ui_right_panel_width
        .clone_from(&live.ui_right_panel_width);
    settings
        .ui_transfer_height
        .clone_from(&live.ui_transfer_height);
    settings
        .ui_quick_cmd_height
        .clone_from(&live.ui_quick_cmd_height);
    settings
        .ui_quick_cmd_visible
        .clone_from(&live.ui_quick_cmd_visible);
    settings
        .ui_serial_send_height
        .clone_from(&live.ui_serial_send_height);
    settings
        .ui_serial_send_clear_after_send
        .clone_from(&live.ui_serial_send_clear_after_send);
    settings
        .ui_serial_send_visible
        .clone_from(&live.ui_serial_send_visible);
    settings
        .ui_active_left_panel
        .clone_from(&live.ui_active_left_panel);
    settings
        .ui_active_right_panel
        .clone_from(&live.ui_active_right_panel);
    settings
        .ui_left_panel_collapsed
        .clone_from(&live.ui_left_panel_collapsed);
    settings
        .ui_right_panel_collapsed
        .clone_from(&live.ui_right_panel_collapsed);
    settings
        .ui_activity_bar_left_top
        .clone_from(&live.ui_activity_bar_left_top);
    settings
        .ui_activity_bar_left_bottom
        .clone_from(&live.ui_activity_bar_left_bottom);
    settings
        .ui_activity_bar_right_top
        .clone_from(&live.ui_activity_bar_right_top);
    settings
        .ui_activity_bar_right_bottom
        .clone_from(&live.ui_activity_bar_right_bottom);
    settings
        .ui_activity_bar_show_labels
        .clone_from(&live.ui_activity_bar_show_labels);
    settings
        .ui_activity_bar_hidden_items
        .clone_from(&live.ui_activity_bar_hidden_items);
    settings
        .ui_panel_multi_open
        .clone_from(&live.ui_panel_multi_open);
    settings
        .ui_panel_open_mode
        .clone_from(&live.ui_panel_open_mode);
    settings
        .ui_left_open_panels
        .clone_from(&live.ui_left_open_panels);
    settings
        .ui_right_open_panels
        .clone_from(&live.ui_right_open_panels);
    settings
        .ui_panel_stack_sizes
        .clone_from(&live.ui_panel_stack_sizes);
}

/// Apply has a stricter comparison than Dirty/Cancel: Explorer preferences are
/// shared configuration even though their controls live outside the settings page.
pub(super) fn settings_apply_matches(
    base: &AppSettingsSummary,
    persisted: &AppSettingsSummary,
) -> bool {
    let mut comparable = base.clone();
    copy_workspace_state(&mut comparable, persisted);
    comparable == *persisted
}

/// QuickCommands and FileExplorer saves include navigation fields. Only forward
/// actual edits since the draft opened; an unchanged, stale window projection
/// must not overwrite another window's durable state. UiLayout itself is saved
/// independently by the layout debounce; Apply only writes header preferences.
pub(super) fn merge_workspace_draft(
    draft: &mut AppSettingsSummary,
    base: &AppSettingsSummary,
    persisted: &AppSettingsSummary,
) {
    macro_rules! preserve_unedited {
        ($($field:ident $(.$nested:ident)?),+ $(,)?) => {
            $(if draft.$field $(.$nested)? == base.$field $(.$nested)? {
                draft.$field $(.$nested)?.clone_from(&persisted.$field $(.$nested)?);
            })+
        };
    }
    preserve_unedited!(
        ui_quick_cmd_view_mode,
        ui_quick_cmd_sort_mode,
        ui_quick_cmd_selected_category,
        ui_quick_cmd_sidebar_expanded_category_ids,
        ui_file_manager.open,
        ui_file_manager.left,
        ui_file_manager.right,
        ui_file_manager.split_percent,
        ui_file_manager.active_pane,
        ui_file_manager.queue_expanded,
        ui_file_manager.queue_height,
        ui_file_manager.left_view,
        ui_file_manager.right_view,
    );
}
