use nyaterm_i18n::t;

use gpui::{Context, IntoElement, div, prelude::*};
use nyaterm_ui::NyaSelectOption;

use crate::features::pages::settings::panel::SettingsPanel;
use crate::features::pages::settings::settings_button;
use crate::models::HeaderStatusMode;

use super::super::settings_preference_row;

impl SettingsPanel {
    pub(in crate::features) fn general_settings_section(
        &mut self,
        recording_quake: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        // Tauri GeneralTab: language, nested startup layout, tray, confirm, diagnostics.
        let language_value = crate::i18n::normalize_locale(&self.settings.summary().language);
        let diagnostics_level = self.settings.summary().diagnostics_level.clone();
        let retention = self.settings.summary().diagnostics_retention_days;
        let days_unit = t!("common.days");
        let mebibyte = 1024_u64 * 1024;
        // Preset budgets plus the persisted value, so an off-preset size written
        // by an older or hand-edited config still renders and stays selectable.
        let mut shard_mebibytes = vec![5_u64, 10, 20, 50, 100];
        let stored_mebibytes =
            (self.settings.summary().diagnostics_log_shard_bytes / mebibyte).max(1);
        if !shard_mebibytes.contains(&stored_mebibytes) {
            shard_mebibytes.push(stored_mebibytes);
            shard_mebibytes.sort_unstable();
        }
        let shard_options: Vec<NyaSelectOption> = shard_mebibytes
            .into_iter()
            // The historical variable name denotes MiB; option values remain bytes.
            .map(|megabytes| {
                NyaSelectOption::new(
                    (megabytes * mebibyte).to_string(),
                    format!("{megabytes} MiB"),
                )
            })
            .collect();
        let header_status_mode =
            HeaderStatusMode::from_setting(&self.settings.summary().ui_header_status_mode);
        let header_status_visible = self.settings.summary().ui_header_status_visible;
        let header_status_value = if header_status_visible {
            header_status_mode.persistence_id()
        } else {
            "hidden"
        };
        use nyaterm_settings_gpui::sections::workspace_general::{
            GeneralAction, GeneralSlots, render,
        };
        let summary = self.settings.summary.clone();
        let width = self.content_width;
        let slots = GeneralSlots {
            language: self
                .settings_select_control(
                    "settings.general.language",
                    crate::i18n::language_options(),
                    language_value,
                    false,
                    cx,
                )
                .into_any_element(),
            header: self
                .settings_select_control(
                    "settings.general.header-status",
                    std::iter::once(NyaSelectOption::new("hidden", t!("headerStatus.hidden")))
                        .chain(HeaderStatusMode::ALL.into_iter().map(|mode| {
                            NyaSelectOption::new(mode.persistence_id(), t!(mode.i18n_key()))
                        }))
                        .collect(),
                    header_status_value,
                    false,
                    cx,
                )
                .into_any_element(),
            level: self
                .settings_select_control(
                    "settings.general.diagnostics-level",
                    vec![
                        NyaSelectOption::new("warn", t!("settings.logLevelWarn")),
                        NyaSelectOption::new("info", t!("settings.logLevelInfo")),
                        NyaSelectOption::new("debug", t!("settings.logLevelDebug")),
                    ],
                    diagnostics_level,
                    false,
                    cx,
                )
                .into_any_element(),
            retention: self
                .settings_select_control(
                    "settings.general.diagnostics-retention",
                    [3_u32, 7, 14, 30]
                        .into_iter()
                        .map(|days| {
                            NyaSelectOption::new(days.to_string(), format!("{days} {days_unit}"))
                        })
                        .collect(),
                    retention.to_string(),
                    false,
                    cx,
                )
                .into_any_element(),
            budget: self
                .settings_select_control(
                    "settings.general.diagnostics-shard-size",
                    shard_options,
                    self.settings
                        .summary()
                        .diagnostics_log_shard_bytes
                        .to_string(),
                    false,
                    cx,
                )
                .into_any_element(),
            quake: self.quake_mode_row(recording_quake, cx).into_any_element(),
            connection_types: self.connection_types_preference_row(cx).into_any_element(),
            startup: self.startup_settings_section(cx).into_any_element(),
            data_directory: self.data_directory_section(cx).into_any_element(),
            launch_supported: crate::platform::launch_at_login_supported(),
        };
        let weak = cx.weak_entity();
        let handler = std::rc::Rc::new(move |action, cx: &mut gpui::App| {
            let _ = weak.update(cx, |this, cx| match action {
                GeneralAction::ToggleMinimizeToTray => {
                    this.toggle_minimize_to_tray(cx);
                }
                GeneralAction::SetLaunchAtLogin => {
                    this.set_launch_at_login(cx);
                }
                GeneralAction::ToggleConfirmOnClose => {
                    this.toggle_confirm_on_close(cx);
                }
                GeneralAction::ToggleOpenNewConnectionAfterSave => {
                    this.toggle_open_new_connection_after_save(cx);
                }
                GeneralAction::RevealLogDir => {
                    this.reveal_log_dir(cx);
                }
                GeneralAction::PromptDiagnosticsExport => {
                    this.prompt_diagnostics_export(cx);
                }
            });
        });
        let mut host = crate::features::pages::settings::panel::DesktopSettingsHost::new(self, cx);
        render(palette, width, &summary, slots, &mut host, handler)
    }
}

impl SettingsPanel {
    fn quake_mode_row(&self, recording: bool, cx: &mut Context<Self>) -> gpui::AnyElement {
        use crate::app_shell::DesktopControllerGlobal;
        use crate::platform::global_shortcut;
        use crate::shortcuts::format_hotkey_for_display;
        use gpui::Focusable as _;

        let value = &self.settings.summary().quake_mode_hotkey;
        let supported = global_shortcut::supported();
        let status = if supported {
            match cx
                .try_global::<DesktopControllerGlobal>()
                .map(|controller| controller.0.read(cx).quake_shortcut_status())
            {
                Some(Ok(Some(keys))) => t!(
                    "settings.quakeRegistered",
                    keys = format_hotkey_for_display(keys)
                ),
                Some(Err(error)) => t!(error.message_key()),
                _ => t!("settings.keybindingsDisabled"),
            }
        } else {
            t!("settings.quakeUnsupported")
        };
        let label = if recording {
            t!("settings.quakeRecord").to_string()
        } else if value.is_empty() {
            t!("common.edit").to_string()
        } else {
            format_hotkey_for_display(value)
        };
        let controls = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .track_focus(&self.quake_focus)
            .child(
                settings_button(
                    "quake-mode-record",
                    label,
                    cx.listener(move |panel, _, window, cx| {
                        if recording {
                            window.focus(&panel.focus_handle(cx), cx);
                        } else {
                            window.focus(&panel.quake_focus, cx);
                        }
                        cx.notify();
                    }),
                )
                .disabled(!supported),
            )
            .when(!value.is_empty(), |row| {
                row.child(settings_button(
                    "quake-mode-clear",
                    t!("settings.quakeClear"),
                    cx.listener(|panel, _, window, cx| {
                        window.focus(&panel.focus_handle(cx), cx);
                        panel.with_app(cx, |app, cx| {
                            app.settings.stage_quake_hotkey(String::new());
                            app.save_general_settings(cx);
                        });
                    }),
                ))
            });
        settings_preference_row(
            self.theme_palette(),
            self.content_width,
            t!("settings.quakeMode"),
            Some(format!("{} · {status}", t!("settings.quakeModeDesc")).into()),
            controls,
        )
        .into_any_element()
    }
}
