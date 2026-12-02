use crate::features::pages::settings::global_search::item as settings_search_item;
use crate::features::pages::settings::settings_preference_rows;
use crate::features::pages::settings::settings_preference_toggle_row;
use rust_i18n::t;

use gpui::{Context, IntoElement, SharedString, div, prelude::*};

use crate::features::pages::settings::panel::SettingsPanel;

use super::super::{
    settings_input_control, settings_preference_row, settings_preference_section, settings_switch,
};

impl SettingsPanel {
    pub(in crate::features::pages::settings) fn transfer_advanced_settings_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let _permissions = self
            .settings
            .summary()
            .transfer_default_file_permissions
            .clone();
        let permissions_input = self
            .existing_text_input_box("settings.transfer.default-permissions", false)
            .into_any_element();

        div().flex().flex_col().gap_6().child(settings_search_item(
            "settings.transferPerformance",
            settings_preference_section(
                palette,
                Some(t!("settings.transferPerformance")),
                None,
                settings_preference_rows(palette)
                    .child(settings_search_item(
                        "settings.downloadConcurrentTasks",
                        settings_preference_row(
                            palette,
                            self.content_width,
                            t!("settings.downloadConcurrentTasks"),
                            None,
                            self.existing_number_input_box(
                                "settings.number.transfer-download-threads",
                            ),
                        )
                        .into_any_element(),
                        cx,
                    ))
                    .child(settings_search_item(
                        "settings.uploadConcurrentTasks",
                        settings_preference_row(
                            palette,
                            self.content_width,
                            t!("settings.uploadConcurrentTasks"),
                            None,
                            self.existing_number_input_box(
                                "settings.number.transfer-upload-threads",
                            ),
                        )
                        .into_any_element(),
                        cx,
                    ))
                    .child(settings_search_item(
                        "settings.maxTransferRetries",
                        settings_preference_row(
                            palette,
                            self.content_width,
                            t!("settings.maxTransferRetries"),
                            None,
                            self.existing_number_input_box("settings.number.transfer-max-retries"),
                        )
                        .into_any_element(),
                        cx,
                    ))
                    .child(settings_search_item(
                        "settings.transferBufferSize",
                        settings_preference_row(
                            palette,
                            self.content_width,
                            t!("settings.transferBufferSize"),
                            Some(SharedString::from(t!("settings.transferBufferSizeDesc"))),
                            self.existing_number_input_box("settings.number.transfer-buffer-size"),
                        )
                        .into_any_element(),
                        cx,
                    ))
                    .child(settings_search_item(
                        "settings.preserveTimestamps",
                        settings_preference_toggle_row(
                            palette,
                            self.content_width,
                            t!("settings.preserveTimestamps"),
                            None,
                            settings_switch(
                                palette,
                                "settings-transfer-preserve-timestamps",
                                self.settings.summary().transfer_preserve_timestamps,
                                cx.listener(|this, _, _, cx| {
                                    this.toggle_transfer_preserve_timestamps(cx);
                                }),
                            ),
                        )
                        .into_any_element(),
                        cx,
                    ))
                    .child(settings_search_item(
                        "settings.resumeBrokenTransfer",
                        settings_preference_toggle_row(
                            palette,
                            self.content_width,
                            t!("settings.resumeBrokenTransfer"),
                            None,
                            settings_switch(
                                palette,
                                "settings-transfer-resume-broken",
                                self.settings.summary().transfer_resume_broken_transfer,
                                cx.listener(|this, _, _, cx| {
                                    this.toggle_transfer_resume_broken(cx);
                                }),
                            ),
                        )
                        .into_any_element(),
                        cx,
                    ))
                    .child(settings_search_item(
                        "settings.defaultFilePermissions",
                        settings_preference_row(
                            palette,
                            self.content_width,
                            t!("settings.defaultFilePermissions"),
                            Some(SharedString::from(t!(
                                "settings.defaultFilePermissionsDesc"
                            ))),
                            settings_input_control(permissions_input),
                        )
                        .into_any_element(),
                        cx,
                    )),
            )
            .into_any_element(),
            cx,
        ))
    }
}
