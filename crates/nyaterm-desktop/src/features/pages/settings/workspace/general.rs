use crate::features::pages::settings::global_search::item as settings_search_item;
use crate::features::pages::settings::settings_preference_rows;
use crate::features::pages::settings::settings_preference_toggle_row;
use rust_i18n::t;

use gpui::{Context, IntoElement, SharedString, div, prelude::*};
use nyaterm_ui::NyaSelectOption;

use crate::features::pages::settings::panel::SettingsPanel;
use crate::features::pages::settings::settings_button;
use crate::models::HeaderStatusMode;

use super::super::{settings_preference_row, settings_preference_section, settings_switch};

impl SettingsPanel {
    pub(in crate::features) fn general_settings_section(
        &mut self,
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

        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(settings_search_item(
                "settings.basicPreferences",
                settings_preference_section(
                    palette,
                    Some(t!("settings.basicPreferences")),
                    None,
                    settings_preference_rows(palette)
                        .child(settings_search_item(
                            "settings.language",
                            settings_preference_row(
                                palette,
                                self.content_width,
                                t!("settings.language"),
                                None,
                                self.settings_select_control(
                                    "settings.general.language",
                                    crate::i18n::language_options(),
                                    language_value,
                                    false,
                                    cx,
                                ),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .child(settings_search_item(
                            "settings.headerStatus",
                            settings_preference_row(
                                palette,
                                self.content_width,
                                t!("settings.headerStatus"),
                                None,
                                self.settings_select_control(
                                    "settings.general.header-status",
                                    std::iter::once(NyaSelectOption::new(
                                        "hidden",
                                        t!("headerStatus.hidden"),
                                    ))
                                    .chain(HeaderStatusMode::ALL.into_iter().map(|mode| {
                                        NyaSelectOption::new(
                                            mode.persistence_id(),
                                            t!(mode.i18n_key()),
                                        )
                                    }))
                                    .collect(),
                                    header_status_value,
                                    false,
                                    cx,
                                ),
                            )
                            .into_any_element(),
                            cx,
                        )),
                )
                .into_any_element(),
                cx,
            ))
            .child(settings_search_item(
                "settings.windowConnectionBehavior",
                settings_preference_section(
                    palette,
                    Some(t!("settings.windowConnectionBehavior")),
                    None,
                    settings_preference_rows(palette)
                        .child(settings_search_item(
                            "settings.minimizeToTray",
                            settings_preference_toggle_row(
                                palette,
                                self.content_width,
                                t!("settings.minimizeToTray"),
                                Some(SharedString::from(t!("settings.minimizeToTrayDesc"))),
                                settings_switch(
                                    palette,
                                    "general-minimize-to-tray",
                                    self.settings.summary().minimize_to_tray,
                                    cx.listener(|this, _, _, cx| {
                                        this.toggle_minimize_to_tray(cx);
                                    }),
                                ),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .when(crate::platform::launch_at_login_supported(), |this| {
                            this.child(settings_search_item(
                                "settings.launchAtLogin",
                                settings_preference_toggle_row(
                                    palette,
                                    self.content_width,
                                    t!("settings.launchAtLogin"),
                                    Some(SharedString::from(t!("settings.launchAtLoginDesc"))),
                                    settings_switch(
                                        palette,
                                        "general-launch-at-login",
                                        self.settings.summary().launch_at_login,
                                        cx.listener(|this, _, _, cx| {
                                            this.set_launch_at_login(cx);
                                        }),
                                    ),
                                )
                                .into_any_element(),
                                cx,
                            ))
                        })
                        .child(settings_search_item(
                            "settings.confirmOnClose",
                            settings_preference_toggle_row(
                                palette,
                                self.content_width,
                                t!("settings.confirmOnClose"),
                                Some(SharedString::from(t!("settings.confirmOnCloseDesc"))),
                                settings_switch(
                                    palette,
                                    "general-confirm-close",
                                    self.settings.summary().confirm_on_close,
                                    cx.listener(|this, _, _, cx| {
                                        this.toggle_confirm_on_close(cx);
                                    }),
                                ),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .child(settings_search_item(
                            "settings.openNewConnectionAfterSave",
                            settings_preference_toggle_row(
                                palette,
                                self.content_width,
                                t!("settings.openNewConnectionAfterSave"),
                                None,
                                settings_switch(
                                    palette,
                                    "general-open-new-connection-after-save",
                                    self.settings.summary().open_new_connection_after_save,
                                    cx.listener(|this, _, _, cx| {
                                        this.toggle_open_new_connection_after_save(cx);
                                    }),
                                ),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .child(settings_search_item(
                            "settings.connectionTypes",
                            self.connection_types_preference_row(cx),
                            cx,
                        )),
                )
                .into_any_element(),
                cx,
            ))
            .child(self.startup_settings_section(cx))
            .child(self.data_directory_section(cx))
            .child(settings_search_item(
                "settings.diagnostics",
                settings_preference_section(
                    palette,
                    Some(t!("settings.diagnostics")),
                    None,
                    settings_preference_rows(palette)
                        .child(settings_search_item(
                            "settings.logLevel",
                            settings_preference_row(
                                palette,
                                self.content_width,
                                t!("settings.logLevel"),
                                None,
                                self.settings_select_control(
                                    "settings.general.diagnostics-level",
                                    vec![
                                        NyaSelectOption::new("warn", t!("settings.logLevelWarn")),
                                        NyaSelectOption::new("info", t!("settings.logLevelInfo")),
                                        NyaSelectOption::new("debug", t!("settings.logLevelDebug")),
                                    ],
                                    diagnostics_level,
                                    false,
                                    cx,
                                ),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .child(settings_search_item(
                            "settings.logRetention",
                            settings_preference_row(
                                palette,
                                self.content_width,
                                t!("settings.logRetention"),
                                None,
                                self.settings_select_control(
                                    "settings.general.diagnostics-retention",
                                    [3_u32, 7, 14, 30]
                                        .into_iter()
                                        .map(|days| {
                                            NyaSelectOption::new(
                                                days.to_string(),
                                                format!("{days} {days_unit}"),
                                            )
                                        })
                                        .collect(),
                                    retention.to_string(),
                                    false,
                                    cx,
                                ),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .child(settings_search_item(
                            "settings.logShardSize",
                            settings_preference_row(
                                palette,
                                self.content_width,
                                t!("settings.logShardSize"),
                                None,
                                self.settings_select_control(
                                    "settings.general.diagnostics-shard-size",
                                    shard_options,
                                    self.settings
                                        .summary()
                                        .diagnostics_log_shard_bytes
                                        .to_string(),
                                    false,
                                    cx,
                                ),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .justify_end()
                                .gap_2()
                                .child(settings_button(
                                    "general-open-logs",
                                    t!("settings.openLogs"),
                                    cx.listener(|this, _, _, cx| {
                                        this.reveal_log_dir(cx);
                                    }),
                                ))
                                .child(settings_button(
                                    "general-export-diagnostics",
                                    t!("settings.exportDiagnostics"),
                                    cx.listener(|this, _, _, cx| {
                                        this.prompt_diagnostics_export(cx);
                                    }),
                                )),
                        ),
                )
                .into_any_element(),
                cx,
            ))
    }
}
