use crate::features::pages::settings::global_search::item as settings_search_item;
use crate::features::pages::settings::settings_preference_rows;
use crate::features::pages::settings::settings_preference_toggle_row;
use rust_i18n::t;

use gpui::{Context, IntoElement, SharedString, div, prelude::*, px, rgb, svg};
use nyaterm_core::{ExistingFileBehavior, RecordingMode, RecordingRotationPolicy};
use nyaterm_ui::presentation::forms::caption_with_help;
use nyaterm_ui::{NyaSelectOption, NyaTooltip};

use crate::features::pages::settings::panel::SettingsPanel;

use super::super::{
    settings_input_action_control, settings_preference_row, settings_preference_section,
    settings_switch,
};

impl SettingsPanel {
    pub(in crate::features) fn recording_settings_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        // Built before the form, which reads `self` throughout: creating the
        // box needs it mutably.
        let recording_path_input = self
            .existing_text_input_box("settings.recording.path", false)
            .into_any_element();
        let recording_template_input = self
            .existing_text_input_box("settings.recording.path-template", false)
            .into_any_element();
        let _memory_mib =
            (self.settings.summary().recording_memory_limit_bytes / (1024 * 1024)).max(1);
        let rotation_value = match self.settings.summary().recording_rotation {
            RecordingRotationPolicy::Daily => "daily",
            RecordingRotationPolicy::Size { .. } => "size",
            RecordingRotationPolicy::Session => "session",
        };
        let _rotation_size_mib = match self.settings.summary().recording_rotation {
            RecordingRotationPolicy::Size { max_bytes } => (max_bytes / (1024 * 1024)).max(1),
            _ => 50,
        };
        let mode_value = match self.settings.summary().recording_default_mode {
            RecordingMode::Raw => "raw",
            RecordingMode::Transcript => "transcript",
            RecordingMode::Asciicast => "asciicast",
        };
        let existing_value = match self.settings.summary().recording_existing_file_behavior {
            ExistingFileBehavior::Append => "append",
            ExistingFileBehavior::Overwrite => "overwrite",
            ExistingFileBehavior::Unique => "unique",
        };

        div().flex().flex_col().gap_6().child(settings_search_item(
            "settings.recordingSettings",
            settings_preference_section(
                palette,
                Some(t!("settings.recordingSettings")),
                None,
                settings_preference_rows(palette)
                    .child(settings_search_item(
                        "settings.recordingDefaultMode",
                        settings_preference_row(
                            palette,
                            self.content_width,
                            t!("settings.recordingDefaultMode"),
                            Some(SharedString::from(t!("recording.castHelp"))),
                            self.settings_select_control(
                                "settings.recording.default-mode",
                                vec![
                                    NyaSelectOption::new(
                                        "transcript",
                                        t!("settings.recordingModeTranscript"),
                                    ),
                                    NyaSelectOption::new("raw", t!("settings.recordingModeRaw")),
                                    NyaSelectOption::new("asciicast", t!("recording.asciicast")),
                                ],
                                mode_value,
                                false,
                                cx,
                            ),
                        )
                        .into_any_element(),
                        cx,
                    ))
                    .child(settings_search_item(
                        "settings.recordingPath",
                        settings_preference_row(
                            palette,
                            self.content_width,
                            t!("settings.recordingPath"),
                            Some(SharedString::from(t!("settings.recordingPathDesc"))),
                            settings_input_action_control(
                                260.,
                                recording_path_input,
                                nyaterm_ui::NyaButton::new(
                                    "settings-recording-path-browse",
                                    t!("settings.browse"),
                                )
                                .form_control()
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.prompt_recording_path_setting(cx);
                                    },
                                )),
                            ),
                        )
                        .into_any_element(),
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                caption_with_help(
                                    palette,
                                    "settings-recording-template-help",
                                    t!("settings.recordingPathTemplate"),
                                    t!("settings.recordingPathTemplateDesc"),
                                )
                                .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                                .text_color(gpui::rgb(palette.text)),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .max_w(px(576.))
                                    .child(recording_template_input),
                            ),
                    )
                    .child(settings_search_item(
                        "settings.recordingAutoStart",
                        settings_preference_toggle_row(
                            palette,
                            self.content_width,
                            t!("settings.recordingAutoStart"),
                            None,
                            settings_switch(
                                palette,
                                "settings-recording-auto",
                                self.settings.summary().recording_auto_start,
                                cx.listener(|this, _, _, cx| {
                                    this.toggle_recording_auto_start(cx);
                                }),
                            ),
                        )
                        .into_any_element(),
                        cx,
                    ))
                    .child(settings_search_item(
                        "settings.recordingIncludeMetadata",
                        settings_preference_toggle_row(
                            palette,
                            self.content_width,
                            t!("settings.recordingIncludeMetadata"),
                            Some(SharedString::from(t!(
                                "settings.recordingIncludeMetadataDesc"
                            ))),
                            settings_switch(
                                palette,
                                "settings-recording-metadata",
                                self.settings.summary().recording_include_session_metadata,
                                cx.listener(|this, _, _, cx| {
                                    this.toggle_recording_session_metadata(cx);
                                }),
                            ),
                        )
                        .into_any_element(),
                        cx,
                    ))
                    .child(settings_search_item(
                        "settings.recordingIncludeInput",
                        settings_preference_toggle_row(
                            palette,
                            self.content_width,
                            t!("settings.recordingIncludeInput"),
                            Some(SharedString::from(t!("settings.recordingIncludeInputDesc"))),
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .id("settings-recording-input-help")
                                        .child(
                                            svg()
                                                .size(px(13.))
                                                .path("icons/menu/info.svg")
                                                .text_color(rgb(palette.text_dimmed)),
                                        )
                                        .tooltip(|window, cx| {
                                            NyaTooltip::new(t!(
                                                "settings.recordingIncludeInputHelp"
                                            ))
                                            .build(window, cx)
                                        }),
                                )
                                .child(settings_switch(
                                    palette,
                                    "settings-recording-input",
                                    self.settings.summary().recording_include_input,
                                    cx.listener(|this, _, _, cx| {
                                        this.toggle_recording_input(cx);
                                    }),
                                )),
                        )
                        .into_any_element(),
                        cx,
                    ))
                    .child(settings_search_item(
                        "settings.recordingIncludeIoLabels",
                        settings_preference_toggle_row(
                            palette,
                            self.content_width,
                            t!("settings.recordingIncludeIoLabels"),
                            None,
                            settings_switch(
                                palette,
                                "settings-recording-labels",
                                self.settings.summary().recording_include_io_labels,
                                cx.listener(|this, _, _, cx| {
                                    this.toggle_recording_io_labels(cx);
                                }),
                            ),
                        )
                        .into_any_element(),
                        cx,
                    ))
                    .child(settings_search_item(
                        "settings.recordingIncludeTimestamps",
                        settings_preference_toggle_row(
                            palette,
                            self.content_width,
                            t!("settings.recordingIncludeTimestamps"),
                            None,
                            settings_switch(
                                palette,
                                "settings-recording-timestamps",
                                self.settings.summary().recording_include_timestamps,
                                cx.listener(|this, _, _, cx| {
                                    this.toggle_recording_timestamps(cx);
                                }),
                            ),
                        )
                        .into_any_element(),
                        cx,
                    ))
                    .child(settings_search_item(
                        "settings.recordingRotation",
                        settings_preference_row(
                            palette,
                            self.content_width,
                            t!("settings.recordingRotation"),
                            None,
                            self.settings_select_control(
                                "settings.recording.rotation",
                                vec![
                                    NyaSelectOption::new(
                                        "session",
                                        t!("settings.recordingRotationSession"),
                                    ),
                                    NyaSelectOption::new(
                                        "daily",
                                        t!("settings.recordingRotationDaily"),
                                    ),
                                    NyaSelectOption::new(
                                        "size",
                                        t!("settings.recordingRotationSize"),
                                    ),
                                ],
                                rotation_value,
                                false,
                                cx,
                            ),
                        )
                        .into_any_element(),
                        cx,
                    ))
                    .when(
                        matches!(
                            self.settings.summary().recording_rotation,
                            RecordingRotationPolicy::Size { .. }
                        ),
                        |this| {
                            this.child(settings_search_item(
                                "settings.recordingRotationSizeLimit",
                                settings_preference_row(
                                    palette,
                                    self.content_width,
                                    t!("settings.recordingRotationSizeLimit"),
                                    None,
                                    self.existing_number_input_box(
                                        "settings.number.recording-rotation-size",
                                    ),
                                )
                                .into_any_element(),
                                cx,
                            ))
                        },
                    )
                    .child(settings_search_item(
                        "settings.recordingExistingFileBehavior",
                        settings_preference_row(
                            palette,
                            self.content_width,
                            t!("settings.recordingExistingFileBehavior"),
                            None,
                            self.settings_select_control(
                                "settings.recording.existing-file",
                                vec![
                                    NyaSelectOption::new(
                                        "unique",
                                        t!("settings.recordingExistingUnique"),
                                    ),
                                    NyaSelectOption::new(
                                        "append",
                                        t!("settings.recordingExistingAppend"),
                                    ),
                                    NyaSelectOption::new(
                                        "overwrite",
                                        t!("settings.recordingExistingOverwrite"),
                                    ),
                                ],
                                existing_value,
                                false,
                                cx,
                            ),
                        )
                        .into_any_element(),
                        cx,
                    ))
                    .child(settings_search_item(
                        "settings.recordingIncludeBinaryTransfers",
                        settings_preference_toggle_row(
                            palette,
                            self.content_width,
                            t!("settings.recordingIncludeBinaryTransfers"),
                            Some(SharedString::from(t!(
                                "settings.recordingIncludeBinaryTransfersDesc"
                            ))),
                            settings_switch(
                                palette,
                                "settings-recording-binary-transfer-payloads",
                                self.settings
                                    .summary()
                                    .recording_include_binary_transfer_payloads,
                                cx.listener(|this, _, _, cx| {
                                    this.toggle_recording_binary_transfer_payloads(cx);
                                }),
                            ),
                        )
                        .into_any_element(),
                        cx,
                    ))
                    .child(settings_search_item(
                        "settings.recordingMemoryLimit",
                        settings_preference_row(
                            palette,
                            self.content_width,
                            t!("settings.recordingMemoryLimit"),
                            Some(SharedString::from(t!("settings.recordingMemoryLimitDesc"))),
                            self.existing_number_input_box(
                                "settings.number.recording-memory-limit",
                            ),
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
