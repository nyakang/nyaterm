use gpui::Context;

use crate::features::NyaTermApp;

use super::general_interaction::SettingsSaveKind;

impl NyaTermApp {
    pub(in crate::features) fn sync_local_shell_inputs(&self, cx: &mut Context<Self>) {
        let settings = self.settings.summary();
        for (id, value) in [
            (
                "settings.terminal.local-shell",
                settings.default_local_shell.as_str(),
            ),
            (
                "settings.terminal.local-shell-args",
                settings.default_local_shell_args.expose_secret(),
            ),
        ] {
            if let Some(input) = self.existing_text_input(id) {
                input.update(cx, |state, cx| state.set_content_silent(value, cx));
            }
        }
    }

    pub(in crate::features) fn select_default_local_shell(
        &mut self,
        program: &str,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.has_settings_draft() {
            return;
        }
        self.settings.set_default_local_shell(program.to_owned());
        self.sync_local_shell_inputs(cx);
        self.save_terminal_settings(cx);
    }

    pub(in crate::features) fn prompt_default_local_shell(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(nyaterm_i18n::t!("settings.localShellPath").into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await
                && let Some(path) = paths.first().and_then(|path| path.to_str())
            {
                let _ = this.update(cx, |app, cx| app.select_default_local_shell(path, cx));
            }
        })
        .detach();
    }

    pub(in crate::features) fn set_x11_mode(
        &mut self,
        mode: nyaterm_core::x11::X11Mode,
        cx: &mut Context<Self>,
    ) {
        self.settings.set_x11_mode(mode);
        self.save_terminal_settings(cx);
        cx.notify();
    }
    pub(in crate::features) fn toggle_x11_clipboard(&mut self, cx: &mut Context<Self>) {
        self.settings.toggle_x11_clipboard();
        self.save_terminal_settings(cx);
        if let Some(controller) = self
            .desktop_controller
            .as_ref()
            .and_then(|controller| controller.upgrade())
        {
            let service = controller.read(cx).x11_service();
            if service.manager.is_running() {
                self.notify_operation_at(
                    self.shell.main_window().map(Into::into),
                    "x11-clipboard-next-start",
                    nyaterm_ui::notification::NyaNotificationKind::Warning,
                    nyaterm_i18n::t!("x11.clipboardNextStart").to_string(),
                    cx,
                );
            }
        }
        cx.notify();
    }
    /// Apply an edit from the X11 display box.
    pub(in crate::features) fn apply_terminal_x11_display(
        &mut self,
        text: String,
        cx: &mut Context<Self>,
    ) {
        self.settings.set_terminal_x11_display(text);
        cx.notify();
    }

    pub(in crate::features) fn toggle_terminal_bell(&mut self, cx: &mut Context<Self>) {
        self.settings.toggle_terminal_bell();
        self.save_terminal_settings(cx);
        cx.notify();
    }

    pub(in crate::features) fn toggle_terminal_tab_bell(&mut self, cx: &mut Context<Self>) {
        self.settings.toggle_terminal_tab_bell();
        self.save_terminal_settings(cx);
        cx.notify();
    }

    pub(in crate::features) fn toggle_terminal_tab_activity(&mut self, cx: &mut Context<Self>) {
        self.settings.toggle_terminal_tab_activity();
        self.save_terminal_settings(cx);
        cx.notify();
    }

    pub(in crate::features) fn toggle_terminal_taskbar_flash(&mut self, cx: &mut Context<Self>) {
        self.settings.toggle_terminal_taskbar_flash();
        self.save_terminal_settings(cx);
        cx.notify();
    }

    pub(in crate::features) fn toggle_terminal_zebra_stripes(&mut self, cx: &mut Context<Self>) {
        self.settings.toggle_terminal_zebra_stripes();
        self.save_terminal_settings(cx);
        self.refresh_terminal_zebra_stripes(cx);
    }

    pub(in crate::features) fn toggle_terminal_zebra_stripes_by_row(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.settings.toggle_terminal_zebra_stripes_by_row();
        self.save_terminal_settings(cx);
        self.refresh_terminal_zebra_stripes(cx);
    }

    fn refresh_terminal_zebra_stripes(&mut self, cx: &mut Context<Self>) {
        let session_ids = self
            .visible_terminal_session_ids()
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>();
        for session_id in session_ids {
            self.notify_terminal_surface_only(Some(session_id.as_str()), cx);
        }
    }

    pub(in crate::features) fn set_terminal_scrollback_lines(
        &mut self,
        value: u32,
        cx: &mut Context<Self>,
    ) {
        self.settings.set_terminal_scrollback_lines(value);
        if !self.settings.has_settings_draft() {
            self.enforce_terminal_scrollback_limit();
        }
        self.save_terminal_settings(cx);
    }

    pub(in crate::features) fn set_terminal_keep_alive_interval(
        &mut self,
        value: u32,
        cx: &mut Context<Self>,
    ) {
        self.settings.set_terminal_keep_alive_interval(value);
        self.save_terminal_settings(cx);
    }

    pub(in crate::features) fn set_terminal_keep_alive_mode(
        &mut self,
        mode: &'static str,
        cx: &mut Context<Self>,
    ) {
        self.settings.set_terminal_keep_alive_mode(mode);
        self.save_terminal_settings(cx);
    }

    pub(in crate::features) fn apply_terminal_timestamp_format(
        &mut self,
        text: String,
        cx: &mut Context<Self>,
    ) {
        self.settings.set_terminal_timestamp_format(text);
        self.save_terminal_settings(cx);
    }

    pub(in crate::features) fn toggle_terminal_workspace_padding(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.settings.toggle_terminal_workspace_padding();
        self.save_terminal_settings(cx);
    }

    pub(in crate::features) fn toggle_terminal_command_blocks(&mut self, cx: &mut Context<Self>) {
        let enabled = !self.settings.summary().terminal_show_command_blocks;
        self.settings.set_terminal_command_blocks(enabled);
        self.apply_terminal_command_blocks_setting(cx);
        self.save_terminal_settings(cx);
    }

    pub(in crate::features) fn toggle_terminal_line_numbers(&mut self, cx: &mut Context<Self>) {
        self.settings.toggle_terminal_line_numbers();
        self.save_terminal_settings(cx);
    }

    pub(in crate::features) fn set_terminal_wrap_mode(
        &mut self,
        mode: nyaterm_core::models::settings::TerminalWrapMode,
        cx: &mut Context<Self>,
    ) {
        if self.settings.summary().terminal_wrap_mode == mode {
            return;
        }
        self.settings.set_terminal_wrap_mode(mode);
        self.sync_terminal_wrap_mode(cx);
        self.save_terminal_settings(cx);
    }

    pub(in crate::features) fn toggle_terminal_wrap_markers(&mut self, cx: &mut Context<Self>) {
        self.settings.toggle_terminal_wrap_markers();
        self.save_terminal_settings(cx);
        let session_ids = self
            .visible_terminal_session_ids()
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>();
        for session_id in session_ids {
            self.notify_terminal_surface_only(Some(&session_id), cx);
        }
    }

    pub(in crate::features) fn toggle_terminal_timestamps(&mut self, cx: &mut Context<Self>) {
        self.settings.toggle_terminal_timestamps();
        self.save_terminal_settings(cx);
    }

    pub(in crate::features) fn toggle_terminal_reconnect_restore_cwd(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.settings.toggle_terminal_reconnect_restore_cwd();
        self.save_terminal_settings(cx);
    }

    pub(in crate::features) fn toggle_terminal_duplicate_inherit_cwd(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.settings.toggle_terminal_duplicate_inherit_cwd();
        if !self.settings.summary().terminal_duplicate_inherit_cwd {
            self.terminal.cancel_all_directory_inheritance();
            self.session.cancel_pending_directory_inheritance();
        }
        self.save_terminal_settings(cx);
    }

    pub(in crate::features) fn toggle_terminal_serial_reconnect_send_enter(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.settings.toggle_terminal_serial_reconnect_send_enter();
        if !self.settings.summary().terminal_serial_reconnect_send_enter {
            self.terminal.cancel_all_serial_reconnect_enters();
        }
        self.save_terminal_settings(cx);
    }

    pub(in crate::features) fn toggle_remote_stats_show_users(&mut self, cx: &mut Context<Self>) {
        self.settings.toggle_remote_stats_show_users();
        self.remote_stats_users_setting_changed(cx);
        self.save_terminal_settings(cx);
    }

    pub(in crate::features) fn toggle_multi_line_paste_dialog(&mut self, cx: &mut Context<Self>) {
        self.settings.toggle_multi_line_paste_dialog();
        self.save_terminal_settings(cx);
    }

    pub(in crate::features) fn toggle_paste_image_as_path(&mut self, cx: &mut Context<Self>) {
        self.settings.toggle_paste_image_as_path();
        self.save_terminal_settings(cx);
    }

    pub(in crate::features) fn set_remote_stats_interval(
        &mut self,
        value: u32,
        cx: &mut Context<Self>,
    ) {
        self.settings.set_remote_stats_interval(value);
        self.save_terminal_settings(cx);
    }

    pub(in crate::features) fn set_gpu_monitor_interval(
        &mut self,
        value: u32,
        cx: &mut Context<Self>,
    ) {
        self.settings.set_gpu_monitor_interval(value);
        self.save_terminal_settings(cx);
    }

    pub(in crate::features) fn set_ascend_npu_monitor_interval(
        &mut self,
        value: u32,
        cx: &mut Context<Self>,
    ) {
        self.settings.set_ascend_npu_monitor_interval(value);
        self.save_terminal_settings(cx);
    }

    pub(in crate::features) fn set_process_manager_interval(
        &mut self,
        value: u32,
        cx: &mut Context<Self>,
    ) {
        self.settings.set_process_manager_interval(value);
        self.save_terminal_settings(cx);
    }

    pub(in crate::features) fn set_docker_manager_interval(
        &mut self,
        value: u32,
        cx: &mut Context<Self>,
    ) {
        self.settings.set_docker_manager_interval(value);
        self.save_terminal_settings(cx);
    }

    pub(in crate::features) fn reset_remote_monitoring(&mut self, cx: &mut Context<Self>) {
        let users_changed = self.settings.reset_remote_monitoring();
        if users_changed {
            self.remote_stats_users_setting_changed(cx);
        }
        self.sync_remote_monitoring_inputs(cx);
        self.save_terminal_settings(cx);
    }

    pub(in crate::features) fn sync_remote_monitoring_inputs(&mut self, cx: &mut Context<Self>) {
        let settings = self.settings.summary();
        let inputs = self.number_input_fields_snapshot();
        for (id, value) in [
            (
                "settings.number.remote-stats-interval",
                settings.ui_remote_stats_interval,
            ),
            (
                "settings.number.gpu-monitor-interval",
                settings.ui_gpu_monitor_interval,
            ),
            (
                "settings.number.ascend-npu-monitor-interval",
                settings.ui_ascend_npu_monitor_interval,
            ),
            (
                "settings.number.process-manager-interval",
                settings.ui_process_manager_interval,
            ),
            (
                "settings.number.docker-manager-interval",
                settings.ui_docker_manager_interval,
            ),
        ] {
            if let Some(input) = inputs.get(id) {
                input.update(cx, |input, cx| {
                    input.set_content_silent(&value.to_string(), cx)
                });
            }
        }
    }

    pub(in crate::features) fn save_terminal_settings(&mut self, cx: &mut Context<Self>) {
        if self.defer_settings_domain_persistence(
            crate::features::settings::SettingsPersistenceDomain::Terminal,
            cx,
        ) {
            return;
        }
        self.enforce_terminal_scrollback_limit();
        self.queue_settings_save(SettingsSaveKind::Terminal, cx);
    }
}
