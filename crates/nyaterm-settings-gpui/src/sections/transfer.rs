use std::rc::Rc;

use gpui::{AnyElement, App, IntoElement, SharedString, Window, div, prelude::*};
use nyaterm_core::AppSettingsSummary;
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaSelectOption, ThemePalette};

use crate::forms::{
    settings_input_action_control, settings_input_control, settings_preference_row,
    settings_preference_rows, settings_preference_section, settings_preference_toggle_row,
    settings_switch,
};
use crate::models::SettingsControlHost;

pub enum TransferSectionAction {
    BrowseDownloadPath,
    ToggleAskSaveLocation,
    ToggleFileManagerAutoCollapse,
    ToggleFileExplorerTypingMode,
    BrowseDefaultEditor,
    ToggleExternalEditorAutoUpload,
    TogglePreserveTimestamps,
    ToggleResumeBrokenTransfer,
}

pub type TransferSectionHandler = Rc<dyn Fn(TransferSectionAction, &mut Window, &mut App)>;

pub fn render_transfer_settings_section(
    palette: ThemePalette,
    content_width: f32,
    summary: &AppSettingsSummary,
    selected_duplicate_policy: &str,
    host: &mut dyn SettingsControlHost,
    on_action: TransferSectionHandler,
) -> AnyElement {
    let download_path_input = host.text_input_box("settings.transfer.download-path", false);
    let duplicate_select = settings_input_control(host.form_select_control(
        "settings.transfer.duplicate-strategy",
        vec![
            NyaSelectOption::new("overwrite", t!("settings.strategyOverwrite")),
            NyaSelectOption::new("skip", t!("settings.strategySkip")),
            NyaSelectOption::new("rename", t!("settings.strategyRename")),
            NyaSelectOption::new("ask", t!("settings.strategyAsk")),
        ],
        selected_duplicate_policy,
        false,
    ));
    let editor_rows =
        render_transfer_editor_rows(palette, content_width, summary, host, on_action.clone());
    let advanced_section =
        render_transfer_advanced_section(palette, content_width, summary, host, on_action.clone());

    let on_browse = on_action.clone();
    let on_ask = on_action.clone();
    let on_collapse = on_action.clone();
    let on_typing = on_action.clone();
    let on_upload = on_action;

    div()
        .flex()
        .flex_col()
        .gap_6()
        .child(
            host.wrap_search_item(
                "settings.fileTransferSettings",
                settings_preference_section(
                    palette,
                    Some(t!("settings.fileTransferSettings")),
                    None,
                    settings_preference_rows(palette)
                        .child(
                            host.wrap_search_item(
                                "settings.downloadPath",
                                settings_preference_row(
                                    palette,
                                    content_width,
                                    t!("settings.downloadPath"),
                                    Some(SharedString::from(t!("settings.downloadPathDesc"))),
                                    settings_input_action_control(
                                        260.,
                                        download_path_input,
                                        NyaButton::new(
                                            "transfer-browse-download",
                                            t!("settings.browse"),
                                        )
                                        .form_control()
                                        .on_click(
                                            move |_, window, cx| {
                                                on_browse(
                                                    TransferSectionAction::BrowseDownloadPath,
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
                            host.wrap_search_item(
                                "settings.askSaveLocation",
                                settings_preference_toggle_row(
                                    palette,
                                    content_width,
                                    t!("settings.askSaveLocation"),
                                    None,
                                    settings_switch(
                                        palette,
                                        "transfer-ask-save",
                                        summary.transfer_ask_save_location,
                                        move |_, window, cx| {
                                            on_ask(
                                                TransferSectionAction::ToggleAskSaveLocation,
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
                                "settings.fileManagerAutoCollapse",
                                settings_preference_toggle_row(
                                    palette,
                                    content_width,
                                    t!("settings.fileManagerAutoCollapse"),
                                    Some(SharedString::from(t!(
                                        "settings.fileManagerAutoCollapseDesc"
                                    ))),
                                    settings_switch(
                                        palette,
                                        "file-manager-auto-collapse",
                                        summary.ui_file_manager.auto_collapse_sidebar,
                                        move |_, window, cx| {
                                            on_collapse(
                                        TransferSectionAction::ToggleFileManagerAutoCollapse,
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
                                "settings.fileExplorerTypingMode",
                                settings_preference_toggle_row(
                                    palette,
                                    content_width,
                                    t!("settings.fileExplorerTypingMode"),
                                    Some(SharedString::from(t!(
                                        "settings.fileExplorerTypingModeDesc"
                                    ))),
                                    settings_switch(
                                        palette,
                                        "file-explorer-typing-mode",
                                        summary.ui_file_explorer_typing_mode
                                            == nyaterm_core::FileExplorerTypingMode::Select,
                                        move |_, window, cx| {
                                            on_typing(
                                                TransferSectionAction::ToggleFileExplorerTypingMode,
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
                                "settings.duplicateStrategy",
                                settings_preference_row(
                                    palette,
                                    content_width,
                                    t!("settings.duplicateStrategy"),
                                    None,
                                    duplicate_select,
                                )
                                .into_any_element(),
                            ),
                        )
                        .child(editor_rows)
                        .child(
                            host.wrap_search_item(
                                "settings.externalEditorAutoUpload",
                                settings_preference_toggle_row(
                                    palette,
                                    content_width,
                                    t!("settings.externalEditorAutoUpload"),
                                    Some(SharedString::from(t!(
                                        "settings.externalEditorAutoUploadDesc"
                                    ))),
                                    settings_switch(
                                        palette,
                                        "transfer-external-editor-auto-upload",
                                        summary.transfer_external_editor_auto_upload,
                                        move |_, window, cx| {
                                            on_upload(
                                        TransferSectionAction::ToggleExternalEditorAutoUpload,
                                        window,
                                        cx,
                                    )
                                        },
                                    ),
                                )
                                .into_any_element(),
                            ),
                        ),
                )
                .into_any_element(),
            ),
        )
        .child(advanced_section)
        .into_any_element()
}

fn render_transfer_editor_rows(
    palette: ThemePalette,
    content_width: f32,
    summary: &AppSettingsSummary,
    host: &mut dyn SettingsControlHost,
    on_action: TransferSectionHandler,
) -> AnyElement {
    let editor_type = summary.transfer_editor_type.as_str();
    let default_editor_input = host.text_input_box("settings.transfer.default-editor", false);
    let selected_editor_type = if editor_type == "internal" {
        "internal"
    } else {
        "external"
    };
    let editor_type_select = settings_input_control(host.form_select_control(
        "settings.transfer.editor-type",
        vec![
            NyaSelectOption::new("external", t!("settings.editorTypeExternal")),
            NyaSelectOption::new("internal", t!("settings.editorTypeInternal")),
        ],
        selected_editor_type,
        false,
    ));
    let internal_controls = (editor_type == "internal").then(|| {
        let display = settings_input_control(host.form_select_control(
            "settings.transfer.internal-editor-display",
            vec![
                NyaSelectOption::new("workspace", t!("settings.internalEditorWorkspace")),
                NyaSelectOption::new("window", t!("settings.internalEditorWindow")),
            ],
            summary.transfer_internal_editor_display.compat_value(),
            false,
        ));
        let font_size = host.number_input_box("settings.number.transfer-internal-editor-font-size");
        (display, font_size)
    });

    settings_preference_rows(palette)
        .child(
            host.wrap_search_item(
                "settings.editorType",
                settings_preference_row(
                    palette,
                    content_width,
                    t!("settings.editorType"),
                    None,
                    editor_type_select,
                )
                .into_any_element(),
            ),
        )
        .when_some(internal_controls, |this, (display, font_size)| {
            this.child(
                host.wrap_search_item(
                    "settings.internalEditorDisplay",
                    settings_preference_row(
                        palette,
                        content_width,
                        t!("settings.internalEditorDisplay"),
                        None,
                        display,
                    )
                    .into_any_element(),
                ),
            )
            .child(
                host.wrap_search_item(
                    "settings.internalEditorFontSize",
                    settings_preference_row(
                        palette,
                        content_width,
                        t!("settings.internalEditorFontSize"),
                        None,
                        font_size,
                    )
                    .into_any_element(),
                ),
            )
        })
        .when(editor_type == "external", |this| {
            let on_browse = on_action.clone();
            this.child(
                host.wrap_search_item(
                    "settings.defaultEditor",
                    settings_preference_row(
                        palette,
                        content_width,
                        t!("settings.defaultEditor"),
                        Some(SharedString::from(t!("settings.defaultEditorDesc"))),
                        settings_input_action_control(
                            260.,
                            default_editor_input,
                            NyaButton::new(
                                "settings-transfer-editor-browse",
                                t!("settings.browse"),
                            )
                            .form_control()
                            .on_click(move |_, window, cx| {
                                on_browse(TransferSectionAction::BrowseDefaultEditor, window, cx)
                            }),
                        ),
                    )
                    .into_any_element(),
                ),
            )
        })
        .into_any_element()
}

fn render_transfer_advanced_section(
    palette: ThemePalette,
    content_width: f32,
    summary: &AppSettingsSummary,
    host: &mut dyn SettingsControlHost,
    on_action: TransferSectionHandler,
) -> AnyElement {
    let permissions_input = host.text_input_box("settings.transfer.default-permissions", false);
    let download_threads = host.number_input_box("settings.number.transfer-download-threads");
    let upload_threads = host.number_input_box("settings.number.transfer-upload-threads");
    let max_retries = host.number_input_box("settings.number.transfer-max-retries");
    let buffer_size = host.number_input_box("settings.number.transfer-buffer-size");
    let on_preserve = on_action.clone();
    let on_resume = on_action;

    div()
        .flex()
        .flex_col()
        .gap_6()
        .child(
            host.wrap_search_item(
                "settings.transferPerformance",
                settings_preference_section(
                    palette,
                    Some(t!("settings.transferPerformance")),
                    None,
                    settings_preference_rows(palette)
                        .child(
                            host.wrap_search_item(
                                "settings.downloadConcurrentTasks",
                                settings_preference_row(
                                    palette,
                                    content_width,
                                    t!("settings.downloadConcurrentTasks"),
                                    None,
                                    download_threads,
                                )
                                .into_any_element(),
                            ),
                        )
                        .child(
                            host.wrap_search_item(
                                "settings.uploadConcurrentTasks",
                                settings_preference_row(
                                    palette,
                                    content_width,
                                    t!("settings.uploadConcurrentTasks"),
                                    None,
                                    upload_threads,
                                )
                                .into_any_element(),
                            ),
                        )
                        .child(
                            host.wrap_search_item(
                                "settings.maxTransferRetries",
                                settings_preference_row(
                                    palette,
                                    content_width,
                                    t!("settings.maxTransferRetries"),
                                    None,
                                    max_retries,
                                )
                                .into_any_element(),
                            ),
                        )
                        .child(
                            host.wrap_search_item(
                                "settings.transferBufferSize",
                                settings_preference_row(
                                    palette,
                                    content_width,
                                    t!("settings.transferBufferSize"),
                                    Some(SharedString::from(t!("settings.transferBufferSizeDesc"))),
                                    buffer_size,
                                )
                                .into_any_element(),
                            ),
                        )
                        .child(
                            host.wrap_search_item(
                                "settings.preserveTimestamps",
                                settings_preference_toggle_row(
                                    palette,
                                    content_width,
                                    t!("settings.preserveTimestamps"),
                                    None,
                                    settings_switch(
                                        palette,
                                        "settings-transfer-preserve-timestamps",
                                        summary.transfer_preserve_timestamps,
                                        move |_, window, cx| {
                                            on_preserve(
                                                TransferSectionAction::TogglePreserveTimestamps,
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
                                "settings.resumeBrokenTransfer",
                                settings_preference_toggle_row(
                                    palette,
                                    content_width,
                                    t!("settings.resumeBrokenTransfer"),
                                    None,
                                    settings_switch(
                                        palette,
                                        "settings-transfer-resume-broken",
                                        summary.transfer_resume_broken_transfer,
                                        move |_, window, cx| {
                                            on_resume(
                                                TransferSectionAction::ToggleResumeBrokenTransfer,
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
                                "settings.defaultFilePermissions",
                                settings_preference_row(
                                    palette,
                                    content_width,
                                    t!("settings.defaultFilePermissions"),
                                    Some(SharedString::from(t!(
                                        "settings.defaultFilePermissionsDesc"
                                    ))),
                                    settings_input_control(permissions_input),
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
