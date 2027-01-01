use std::rc::Rc;

use gpui::{AnyElement, App, IntoElement, SharedString, Window, div, prelude::*, px, rgb, svg};
use nyaterm_core::{
    AppSettingsSummary, ExistingFileBehavior, RecordingMode, RecordingRotationPolicy,
};
use nyaterm_i18n::t;
use nyaterm_ui::presentation::forms::caption_with_help;
use nyaterm_ui::{NyaButton, NyaSelectOption, NyaTooltip, ThemePalette};

use crate::forms::{
    settings_input_action_control, settings_input_control, settings_preference_row,
    settings_preference_rows, settings_preference_section, settings_preference_toggle_row,
    settings_switch,
};
use crate::models::{SettingsControlHost, SettingsSelect};

pub enum RecordingSectionAction {
    BrowsePath,
    ToggleAutoStart,
    ToggleCompression,
    ToggleSessionMetadata,
    ToggleIncludeInput,
    ToggleIoLabels,
    ToggleTimestamps,
    ToggleBinaryTransferPayloads,
}

pub type RecordingSectionHandler = Rc<dyn Fn(RecordingSectionAction, &mut Window, &mut App)>;

pub fn render_recording_settings_section(
    palette: ThemePalette,
    content_width: f32,
    summary: &AppSettingsSummary,
    example_path: &str,
    host: &mut dyn SettingsControlHost,
    on_action: RecordingSectionHandler,
) -> AnyElement {
    let recording_path_input = host.text_input_box("settings.recording.path", false);
    let recording_template_input = host.text_input_box("settings.recording.path-template", false);
    let rotation_value = match summary.recording_rotation {
        RecordingRotationPolicy::Daily => "daily",
        RecordingRotationPolicy::Size { .. } => "size",
        RecordingRotationPolicy::Session => "session",
    };
    let mode_value = match summary.recording_default_mode {
        RecordingMode::Raw => "raw",
        RecordingMode::Transcript => "transcript",
        RecordingMode::Asciicast => "asciicast",
    };
    let existing_value = match summary.recording_existing_file_behavior {
        ExistingFileBehavior::Append => "append",
        ExistingFileBehavior::Overwrite => "overwrite",
        ExistingFileBehavior::Unique => "unique",
    };

    let mode_select = settings_input_control(host.form_select_control(
        SettingsSelect::RecordingMode,
        vec![
            NyaSelectOption::new("transcript", t!("settings.recordingModeTranscript")),
            NyaSelectOption::new("raw", t!("settings.recordingModeRaw")),
            NyaSelectOption::new("asciicast", t!("recording.asciicast")),
        ],
        mode_value,
        false,
    ));
    let rotation_select = settings_input_control(host.form_select_control(
        SettingsSelect::RecordingRotation,
        vec![
            NyaSelectOption::new("session", t!("settings.recordingRotationSession")),
            NyaSelectOption::new("daily", t!("settings.recordingRotationDaily")),
            NyaSelectOption::new("size", t!("settings.recordingRotationSize")),
        ],
        rotation_value,
        false,
    ));
    let rotation_size_input = matches!(
        summary.recording_rotation,
        RecordingRotationPolicy::Size { .. }
    )
    .then(|| host.number_input_box("settings.number.recording-rotation-size"));
    let existing_select = settings_input_control(host.form_select_control(
        SettingsSelect::RecordingExistingFile,
        vec![
            NyaSelectOption::new("unique", t!("settings.recordingExistingUnique")),
            NyaSelectOption::new("append", t!("settings.recordingExistingAppend")),
            NyaSelectOption::new("overwrite", t!("settings.recordingExistingOverwrite")),
        ],
        existing_value,
        false,
    ));
    let memory_limit_input = host.number_input_box("settings.number.recording-memory-limit");

    let on_browse = on_action.clone();
    let on_compression = on_action.clone();
    let on_auto = on_action.clone();
    let on_meta = on_action.clone();
    let on_input = on_action.clone();
    let on_labels = on_action.clone();
    let on_ts = on_action.clone();
    let on_binary = on_action;

    div()
        .flex()
        .flex_col()
        .gap_6()
        .child(
            host.wrap_search_item(
                "settings.recordingSettings",
                settings_preference_section(
                    palette,
                    Some(t!("settings.recordingSettings")),
                    None,
                    settings_preference_rows(palette)
                        .child(
                            host.wrap_search_item(
                                "settings.recordingDefaultMode",
                                settings_preference_row(
                                    palette,
                                    content_width,
                                    t!("settings.recordingDefaultMode"),
                                    Some(SharedString::from(t!(
                                        "settings.recordingDefaultModeDesc"
                                    ))),
                                    mode_select,
                                )
                                .into_any_element(),
                            ),
                        )
                        .when(
                            summary.recording_default_mode == RecordingMode::Asciicast,
                            |this| {
                                this.child(settings_preference_toggle_row(
                                    palette,
                                    content_width,
                                    t!("recording.compression"),
                                    Some(SharedString::from(t!("recording.castHelp"))),
                                    settings_switch(
                                        palette,
                                        "settings-recording-compression",
                                        summary
                                            .recording_path_template
                                            .trim()
                                            .ends_with(".cast.zst"),
                                        move |_, window, cx| {
                                            on_compression(
                                                RecordingSectionAction::ToggleCompression,
                                                window,
                                                cx,
                                            )
                                        },
                                    ),
                                ))
                            },
                        )
                        .child(
                            host.wrap_search_item(
                                "settings.recordingPath",
                                settings_preference_row(
                                    palette,
                                    content_width,
                                    t!("settings.recordingPath"),
                                    Some(SharedString::from(t!("recording.defaultFolder"))),
                                    settings_input_action_control(
                                        260.,
                                        recording_path_input,
                                        NyaButton::new(
                                            "settings-recording-path-browse",
                                            t!("settings.browse"),
                                        )
                                        .form_control()
                                        .on_click(
                                            move |_, window, cx| {
                                                on_browse(
                                                    RecordingSectionAction::BrowsePath,
                                                    window,
                                                    cx,
                                                )
                                            },
                                        ),
                                    ),
                                )
                                .into_any_element(),
                            ),
                        )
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
                                    .text_color(rgb(palette.text)),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .max_w(px(576.))
                                        .child(recording_template_input),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .text_xs()
                                        .text_color(rgb(palette.text_muted))
                                        .truncate()
                                        .child(
                                            t!("recording.examplePath", path = example_path)
                                                .into_owned(),
                                        ),
                                ),
                        )
                        .child(
                            host.wrap_search_item(
                                "settings.recordingAutoStart",
                                settings_preference_toggle_row(
                                    palette,
                                    content_width,
                                    t!("settings.recordingAutoStart"),
                                    None,
                                    settings_switch(
                                        palette,
                                        "settings-recording-auto",
                                        summary.recording_auto_start,
                                        move |_, window, cx| {
                                            on_auto(
                                                RecordingSectionAction::ToggleAutoStart,
                                                window,
                                                cx,
                                            )
                                        },
                                    ),
                                )
                                .into_any_element(),
                            ),
                        )
                        .child(
                            host.wrap_search_item(
                                "settings.recordingIncludeMetadata",
                                settings_preference_toggle_row(
                                    palette,
                                    content_width,
                                    t!("settings.recordingIncludeMetadata"),
                                    Some(SharedString::from(t!(
                                        "settings.recordingIncludeMetadataDesc"
                                    ))),
                                    settings_switch(
                                        palette,
                                        "settings-recording-metadata",
                                        summary.recording_include_session_metadata,
                                        move |_, window, cx| {
                                            on_meta(
                                                RecordingSectionAction::ToggleSessionMetadata,
                                                window,
                                                cx,
                                            )
                                        },
                                    ),
                                )
                                .into_any_element(),
                            ),
                        )
                        .child(
                            host.wrap_search_item(
                                "settings.recordingIncludeInput",
                                settings_preference_toggle_row(
                                    palette,
                                    content_width,
                                    t!("settings.recordingIncludeInput"),
                                    Some(SharedString::from(t!(
                                        "settings.recordingIncludeInputDesc"
                                    ))),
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
                                            summary.recording_include_input,
                                            move |_, window, cx| {
                                                on_input(
                                                    RecordingSectionAction::ToggleIncludeInput,
                                                    window,
                                                    cx,
                                                )
                                            },
                                        )),
                                )
                                .into_any_element(),
                            ),
                        )
                        .child(
                            host.wrap_search_item(
                                "settings.recordingIncludeIoLabels",
                                settings_preference_toggle_row(
                                    palette,
                                    content_width,
                                    t!("settings.recordingIncludeIoLabels"),
                                    Some(SharedString::from(t!("recording.transcriptOnly"))),
                                    settings_switch(
                                        palette,
                                        "settings-recording-labels",
                                        summary.recording_include_io_labels,
                                        move |_, window, cx| {
                                            on_labels(
                                                RecordingSectionAction::ToggleIoLabels,
                                                window,
                                                cx,
                                            )
                                        },
                                    ),
                                )
                                .into_any_element(),
                            ),
                        )
                        .child(
                            host.wrap_search_item(
                                "settings.recordingIncludeTimestamps",
                                settings_preference_toggle_row(
                                    palette,
                                    content_width,
                                    t!("settings.recordingIncludeTimestamps"),
                                    Some(SharedString::from(t!("recording.transcriptOnly"))),
                                    settings_switch(
                                        palette,
                                        "settings-recording-timestamps",
                                        summary.recording_include_timestamps,
                                        move |_, window, cx| {
                                            on_ts(
                                                RecordingSectionAction::ToggleTimestamps,
                                                window,
                                                cx,
                                            )
                                        },
                                    ),
                                )
                                .into_any_element(),
                            ),
                        )
                        .child(
                            host.wrap_search_item(
                                "settings.recordingRotation",
                                settings_preference_row(
                                    palette,
                                    content_width,
                                    t!("settings.recordingRotation"),
                                    None,
                                    rotation_select,
                                )
                                .into_any_element(),
                            ),
                        )
                        .when_some(rotation_size_input, |this, input| {
                            this.child(
                                host.wrap_search_item(
                                    "settings.recordingRotationSizeLimit",
                                    settings_preference_row(
                                        palette,
                                        content_width,
                                        t!("settings.recordingRotationSizeLimit"),
                                        Some(SharedString::from(t!("recording.sizeHelp"))),
                                        input,
                                    )
                                    .into_any_element(),
                                ),
                            )
                        })
                        .child(
                            host.wrap_search_item(
                                "settings.recordingExistingFileBehavior",
                                settings_preference_row(
                                    palette,
                                    content_width,
                                    t!("settings.recordingExistingFileBehavior"),
                                    Some(SharedString::from(t!("recording.collisionHelp"))),
                                    existing_select,
                                )
                                .into_any_element(),
                            ),
                        )
                        .child(
                            host.wrap_search_item(
                                "settings.recordingIncludeBinaryTransfers",
                                settings_preference_toggle_row(
                                    palette,
                                    content_width,
                                    t!("settings.recordingIncludeBinaryTransfers"),
                                    Some(SharedString::from(t!(
                                        "settings.recordingIncludeBinaryTransfersDesc"
                                    ))),
                                    settings_switch(
                                        palette,
                                        "settings-recording-binary-transfer-payloads",
                                        summary.recording_include_binary_transfer_payloads,
                                        move |_, window, cx| {
                                            on_binary(
                                        RecordingSectionAction::ToggleBinaryTransferPayloads,
                                        window,
                                        cx,
                                    )
                                        },
                                    ),
                                )
                                .into_any_element(),
                            ),
                        )
                        .child(
                            host.wrap_search_item(
                                "settings.recordingMemoryLimit",
                                settings_preference_row(
                                    palette,
                                    content_width,
                                    t!("settings.recordingMemoryLimit"),
                                    Some(SharedString::from(t!(
                                        "settings.recordingMemoryLimitDesc"
                                    ))),
                                    memory_limit_input,
                                )
                                .into_any_element(),
                            ),
                        ),
                )
                .into_any_element(),
            ),
        )
        .into_any_element()
}

/// Choosing size again must retain the latest value from the live draft.
pub fn rotation_from_choice(
    value: &str,
    current: &RecordingRotationPolicy,
) -> RecordingRotationPolicy {
    match value {
        "daily" => RecordingRotationPolicy::Daily,
        "size" => match current {
            RecordingRotationPolicy::Size { .. } => current.clone(),
            _ => RecordingRotationPolicy::Size {
                max_bytes: 50 * 1024 * 1024,
            },
        },
        _ => RecordingRotationPolicy::Session,
    }
}

#[cfg(test)]
mod tests {
    use super::rotation_from_choice;
    use nyaterm_core::RecordingRotationPolicy::{Daily, Session, Size};

    #[test]
    fn recording_rotation_uses_the_current_limit_before_the_initial_default() {
        let custom = Size {
            max_bytes: 73 * 1024 * 1024,
        };
        assert_eq!(rotation_from_choice("size", &custom), custom);
        assert_eq!(
            rotation_from_choice("size", &Daily),
            Size {
                max_bytes: 50 * 1024 * 1024
            }
        );
        assert_eq!(rotation_from_choice("daily", &custom), Daily);
        assert_eq!(rotation_from_choice("session", &custom), Session);
        assert_eq!(rotation_from_choice("unknown", &custom), Session);
    }
}
