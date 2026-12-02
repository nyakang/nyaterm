use crate::features::pages::settings::global_search::item as settings_search_item;
use crate::features::pages::settings::settings_preference_rows;
use rust_i18n::t;

use gpui::{Context, IntoElement, SharedString, prelude::*};
use nyaterm_ui::NyaSelectOption;

use crate::features::pages::settings::panel::SettingsPanel;

use super::super::{settings_input_action_control, settings_preference_row};

impl SettingsPanel {
    pub(in crate::features::pages::settings) fn transfer_editor_settings_rows(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let editor_type = self.settings.summary().transfer_editor_type.clone();
        let default_editor_input = self
            .existing_text_input_box("settings.transfer.default-editor", false)
            .into_any_element();
        let selected_editor_type = if editor_type == "internal" {
            "internal"
        } else {
            "external"
        };

        settings_preference_rows(palette)
            .child(settings_search_item(
                "settings.editorType",
                settings_preference_row(
                    palette,
                    self.content_width,
                    t!("settings.editorType"),
                    None,
                    self.settings_select_control(
                        "settings.transfer.editor-type",
                        vec![
                            NyaSelectOption::new("external", t!("settings.editorTypeExternal")),
                            NyaSelectOption::new("internal", t!("settings.editorTypeInternal")),
                        ],
                        selected_editor_type,
                        false,
                        cx,
                    ),
                )
                .into_any_element(),
                cx,
            ))
            .when(editor_type == "internal", |this| {
                this.child(settings_search_item(
                    "settings.internalEditorDisplay",
                    settings_preference_row(
                        palette,
                        self.content_width,
                        t!("settings.internalEditorDisplay"),
                        None,
                        self.settings_select_control(
                            "settings.transfer.internal-editor-display",
                            vec![
                                NyaSelectOption::new(
                                    "workspace",
                                    t!("settings.internalEditorWorkspace"),
                                ),
                                NyaSelectOption::new("window", t!("settings.internalEditorWindow")),
                            ],
                            self.settings
                                .summary()
                                .transfer_internal_editor_display
                                .compat_value(),
                            false,
                            cx,
                        ),
                    )
                    .into_any_element(),
                    cx,
                ))
                .child(settings_search_item(
                    "settings.internalEditorFontSize",
                    settings_preference_row(
                        palette,
                        self.content_width,
                        t!("settings.internalEditorFontSize"),
                        None,
                        self.existing_number_input_box(
                            "settings.number.transfer-internal-editor-font-size",
                        ),
                    )
                    .into_any_element(),
                    cx,
                ))
            })
            .when(editor_type == "external", |this| {
                this.child(settings_search_item(
                    "settings.defaultEditor",
                    settings_preference_row(
                        palette,
                        self.content_width,
                        t!("settings.defaultEditor"),
                        Some(SharedString::from(t!("settings.defaultEditorDesc"))),
                        settings_input_action_control(
                            260.,
                            default_editor_input,
                            nyaterm_ui::NyaButton::new(
                                "settings-transfer-editor-browse",
                                t!("settings.browse"),
                            )
                            .form_control()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.prompt_transfer_default_editor_setting(cx);
                            })),
                        ),
                    )
                    .into_any_element(),
                    cx,
                ))
            })
    }
}
