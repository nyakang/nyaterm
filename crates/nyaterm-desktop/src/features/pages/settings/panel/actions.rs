use crate::features::settings::KeybindingRecordingMode;
use crate::models::AiActionEditorField;
use crate::models::AiActionListKind;
use crate::models::KeywordHighlightEditorField;
use crate::models::KeywordMatchOption;
use crate::shortcuts::ShortcutId;
use gpui::Context;
use gpui::KeyDownEvent;
use gpui::Window;
use rust_i18n::t;

use super::SettingsPanel;

impl SettingsPanel {
    pub(in crate::features) fn settings_draft_dirty(&self) -> bool {
        self.snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.draft_dirty)
    }

    pub(in crate::features) fn cloud_sync_form_enabled(&self) -> bool {
        let master_password = self.settings.master_password();
        master_password.enabled
            && (self.settings.summary().has_master_password || !master_password.draft.is_empty())
    }

    pub(in crate::features) fn terminal_theme_is_dark(&self) -> bool {
        self.settings.terminal_theme_is_dark()
    }

    pub(in crate::features) fn clear_keybinding_search(&mut self, cx: &mut Context<Self>) {
        self.with_app(cx, |app, cx| {
            app.settings.clear_keybinding_search();
            app.reset_text_input("settings.keybindings.search", "", cx);
            cx.notify();
        });
    }

    pub(in crate::features) fn prompt_provider_cloud_sync_push(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| {
            app.prompt_provider_cloud_sync_push(window, cx)
        });
    }

    pub(in crate::features) fn prompt_provider_cloud_sync_pull(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| {
            app.prompt_provider_cloud_sync_pull(window, cx)
        });
    }

    pub(in crate::features) fn prompt_cloud_sync_force_push(
        &mut self,
        provider_action: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| {
            app.prompt_cloud_sync_force_push(provider_action, window, cx);
        });
    }

    pub(in crate::features) fn prompt_cloud_sync_force_pull(
        &mut self,
        provider_action: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| {
            app.prompt_cloud_sync_force_pull(provider_action, window, cx);
        });
    }

    pub(in crate::features) fn prompt_cloud_sync_recover_current(
        &mut self,
        provider_action: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| {
            app.prompt_cloud_sync_recover_current(provider_action, window, cx);
        });
    }

    pub(in crate::features) fn toggle_terminal_action_links_matcher(
        &mut self,
        matcher: &'static str,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| {
            app.toggle_terminal_action_links_matcher(matcher, cx)
        });
    }

    pub(in crate::features) fn toggle_keyword_highlight_builtin(
        &mut self,
        rule_id: String,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| {
            app.toggle_keyword_highlight_builtin(rule_id, cx)
        });
    }

    pub(in crate::features) fn toggle_keyword_highlight_rule(
        &mut self,
        rule_id: String,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| app.toggle_keyword_highlight_rule(rule_id, cx));
    }

    /// Toggle one of the matching options of a rule.
    pub(in crate::features) fn toggle_keyword_highlight_rule_match_option(
        &mut self,
        rule_id: String,
        option: KeywordMatchOption,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, _cx| {
            let _ = app
                .settings
                .toggle_keyword_highlight_rule_match_option(&rule_id, option);
        });
    }

    pub(in crate::features) fn add_keyword_highlight_rule(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| app.add_keyword_highlight_rule(window, cx));
    }

    pub(in crate::features) fn remove_keyword_highlight_rule(
        &mut self,
        rule_id: String,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| app.remove_keyword_highlight_rule(rule_id, cx));
    }

    pub(in crate::features) fn focus_keyword_highlight_field(
        &mut self,
        rule_id: String,
        field: KeywordHighlightEditorField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| {
            app.focus_keyword_highlight_field(rule_id, field, window, cx)
        });
    }

    pub(in crate::features) fn handle_keyword_highlight_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.with_app(cx, |app, cx| {
            app.handle_keyword_highlight_key_down(event, window, cx)
        })
    }

    pub(in crate::features) fn expand_keyword_highlight_rule(
        &mut self,
        rule_id: String,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| app.expand_keyword_highlight_rule(rule_id, cx));
    }

    pub(in crate::features) fn keyword_highlight_text_input_id(
        rule_id: &str,
        field: KeywordHighlightEditorField,
    ) -> String {
        format!("keyword.highlight.{rule_id}.{}", field.input_key())
    }

    pub(in crate::features) fn toggle_ai_model_enabled(
        &mut self,
        model_id: String,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| app.toggle_ai_model_enabled(model_id, cx));
    }

    pub(in crate::features) fn copy_external_mcp_config(
        &mut self,
        client: &str,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| app.copy_external_mcp_config(client, cx));
    }

    pub(in crate::features) fn handle_ai_manual_model_key_down(
        &mut self,
        group_key: &str,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.with_app(cx, |app, cx| {
            app.handle_ai_manual_model_key_down(group_key, event, window, cx)
        })
    }

    pub(in crate::features) fn toggle_ai_action_enabled(
        &mut self,
        kind: AiActionListKind,
        action_id: String,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| {
            app.toggle_ai_action_enabled(kind, action_id, cx)
        });
    }

    pub(in crate::features) fn remove_ai_action(
        &mut self,
        kind: AiActionListKind,
        action_id: String,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| app.remove_ai_action(kind, action_id, cx));
    }

    pub(in crate::features) fn add_ai_action(
        &mut self,
        kind: AiActionListKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| app.add_ai_action(kind, window, cx));
    }

    pub(in crate::features) fn ai_action_text_input_id(
        kind: AiActionListKind,
        action_id: &str,
        field: AiActionEditorField,
    ) -> String {
        format!(
            "ai.settings.action.{}.{action_id}.{}",
            kind.input_key(),
            field.input_key()
        )
    }

    pub(in crate::features) fn handle_keybinding_key_down(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| app.handle_keybinding_key_down(event, cx));
    }

    pub(in crate::features) fn toggle_search_engine_menu(
        &mut self,
        menu: crate::features::settings::SearchEngineMenu,
        index: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        self.with_app(cx, |app, cx| {
            let changed = app.settings.toggle_search_engine_menu(menu, index);
            if changed {
                cx.notify();
            }
            changed
        })
    }

    pub(in crate::features) fn close_search_engine_menus(&mut self, cx: &mut Context<Self>) {
        self.with_app(cx, |app, cx| {
            app.settings.close_search_engine_menus();
            cx.notify();
        });
    }

    pub(in crate::features) fn toggle_search_engine_in_menu(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| app.toggle_search_engine_in_menu(index, cx));
    }

    pub(in crate::features) fn expand_search_engine(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| app.expand_search_engine(index, cx));
    }

    pub(in crate::features) fn test_search_engine(&mut self, index: usize, cx: &mut Context<Self>) {
        self.with_app(cx, |app, cx| app.test_search_engine(index, cx));
    }

    pub(in crate::features) fn remove_search_engine(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| app.remove_search_engine(index, cx));
    }

    pub(in crate::features) fn set_search_engine_icon(
        &mut self,
        index: usize,
        icon: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let icon = icon.map(str::to_string);
        self.with_app(cx, |app, cx| {
            app.set_search_engine_icon(index, icon.as_deref(), cx)
        });
    }

    pub(in crate::features) fn prompt_transfer_default_editor_setting(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| app.prompt_transfer_default_editor_setting(cx));
    }

    pub(in crate::features) fn prompt_transfer_download_path_setting(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| app.prompt_transfer_download_path_setting(cx));
    }

    pub(in crate::features) fn prompt_recording_path_setting(&mut self, cx: &mut Context<Self>) {
        self.with_app(cx, |app, cx| app.prompt_recording_path_setting(cx));
    }

    pub(in crate::features) fn clear_translation_secret(
        &mut self,
        provider: &'static str,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| app.clear_translation_secret(provider, cx));
    }

    pub(in crate::features) fn add_appearance_fallback_font(
        &mut self,
        terminal: bool,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| app.add_appearance_fallback_font(terminal, cx));
    }

    pub(in crate::features) fn remove_appearance_font_stack_entry(
        &mut self,
        terminal: bool,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| {
            app.remove_appearance_font_stack_entry(terminal, index, cx);
        });
    }

    pub(in crate::features) fn set_background_content_opacity(
        &mut self,
        percent: u8,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| {
            app.set_background_content_opacity(percent, cx)
        });
    }

    pub(in crate::features) fn set_window_background_opacity(
        &mut self,
        percent: u8,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| app.set_window_background_opacity(percent, cx));
    }

    pub(in crate::features) fn set_background_image_opacity(
        &mut self,
        percent: u8,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| app.set_background_image_opacity(percent, cx));
    }

    pub(in crate::features) fn keybinding_conflict_label(
        &self,
        pending_keys: &str,
        exclude_id: &str,
    ) -> Option<String> {
        let pending = crate::shortcuts::ShortcutBinding::parse(pending_keys).ok()?;
        let exclude = crate::shortcuts::ShortcutId::parse(exclude_id)?;
        let conflict = crate::shortcuts::conflicting_shortcut(
            &pending,
            exclude,
            &self.settings.summary().keybindings,
        )?;
        let definition = crate::shortcuts::SHORTCUT_REGISTRY
            .iter()
            .find(|item| item.id == conflict)?;
        Some(t!(definition.label_key).into_owned())
    }

    pub(in crate::features) fn start_keybinding_recording(
        &mut self,
        shortcut_id: ShortcutId,
        mode: KeybindingRecordingMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| {
            app.start_keybinding_recording(shortcut_id, mode, window, cx);
        });
    }

    pub(in crate::features) fn reset_keybinding(
        &mut self,
        shortcut_id: String,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| app.reset_keybinding(shortcut_id, cx));
    }
}

macro_rules! forward_app_action {
    ($($name:ident),+ $(,)?) => {
        impl SettingsPanel {
            $(
                pub(in crate::features) fn $name(&mut self, cx: &mut Context<Self>) {
                    self.with_app(cx, |app, cx| app.$name(cx));
                }
            )+
        }
    };
}

#[cfg(target_os = "macos")]
forward_app_action!(toggle_font_smoothing);

forward_app_action!(
    add_search_engine,
    cancel_github_gist_auth,
    cancel_keybinding_recording,
    clear_background_image,
    confirm_keybinding_recording,
    copy_github_gist_user_code,
    refresh_ai_agents,
    open_github_gist_verification_url,
    prompt_background_image,
    prompt_diagnostics_export,
    prompt_keyword_highlight_import,
    reset_all_keybindings,
    reset_remote_monitoring,
    reveal_log_dir,
    run_provider_cloud_sync_test,
    start_github_gist_auth,
    toggle_ai_allow_save_command,
    toggle_ai_enabled,
    toggle_ai_mcp_enabled,
    toggle_ai_mcp_system_notification,
    toggle_ai_record_history,
    toggle_ai_redaction,
    toggle_alt_as_meta,
    toggle_cloud_sync_auto_check,
    toggle_cloud_sync_auto_pull_remote_changes,
    toggle_cloud_sync_auto_push,
    toggle_cloud_sync_enabled,
    toggle_command_suggestions,
    toggle_confirm_on_close,
    toggle_credential_autofill,
    toggle_cursor_blink,
    toggle_bold_default_foreground,
    toggle_interaction_alternate_scroll,
    toggle_disable_alternate_screen,
    toggle_interaction_copy_on_select,
    toggle_interaction_free_type,
    toggle_mouse_events_require_alt,
    toggle_keyword_highlights,
    toggle_line_role_highlights,
    toggle_minimize_to_tray,
    toggle_multi_line_paste_dialog,
    toggle_osc52_clipboard_write,
    toggle_open_new_connection_after_save,
    toggle_paste_image_as_path,
    toggle_recording_auto_start,
    toggle_recording_binary_transfer_payloads,
    toggle_recording_io_labels,
    toggle_recording_input,
    toggle_recording_session_metadata,
    toggle_recording_timestamps,
    toggle_s3_virtual_host_style,
    toggle_startup_lock_enabled,
    toggle_idle_lock_enabled,
    toggle_settings_master_password,
    toggle_remote_stats_show_users,
    toggle_startup_restore_window_layout,
    toggle_terminal_action_links,
    toggle_terminal_action_links_insert_commands,
    toggle_terminal_reconnect_restore_cwd,
    toggle_terminal_duplicate_inherit_cwd,
    toggle_terminal_serial_reconnect_send_enter,
    toggle_terminal_bell,
    toggle_terminal_tab_bell,
    toggle_terminal_tab_activity,
    toggle_terminal_taskbar_flash,
    toggle_terminal_zebra_stripes,
    toggle_x11_clipboard,
    toggle_terminal_zebra_stripes_by_row,
    toggle_terminal_zoom_enabled,
    toggle_file_manager_auto_collapse,
    toggle_transfer_ask_save_location,
    toggle_transfer_external_editor_auto_upload,
    toggle_transfer_preserve_timestamps,
    toggle_transfer_resume_broken,
);
