use crate::models::ConnectionEditorSection;
use rust_i18n::t;

use gpui::{
    Context, IntoElement, SharedString, div,
    prelude::{FluentBuilder, InteractiveElement, ParentElement, Styled},
    px, rgb, rgba,
};
use nyaterm_core::models::connection::RdpDisplayPreset;
use nyaterm_remote_desktop::parse_rdp_drive_letters;
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaCheckbox};

use crate::features::{NyaTermApp, connections::ConnectionEditorToggle};
use crate::models::{
    ConnectionEditorField, ConnectionEditorSelect, ConnectionEditorState, local_drive_letters,
};

use super::super::super::list::{
    ConnectionEditorRenderContext, EditorCalloutTone, connection_editor_select, editor_callout,
    editor_field, editor_row_list, editor_section_group, editor_stepper_field, editor_toggle_row,
    required,
};
use super::ConnectionEditorSectionContext;

fn rdp_toggle(
    palette: crate::theme::ThemePalette,
    id: &'static str,
    label: impl Into<SharedString>,
    description: Option<SharedString>,
    checked: bool,
    flag: ConnectionEditorToggle,
    cx: &mut Context<NyaTermApp>,
) -> impl IntoElement {
    editor_toggle_row(
        palette,
        id,
        label,
        description,
        None,
        checked,
        true,
        cx.listener(move |this, _, _, cx| {
            this.toggle_connection_editor_flag(flag, cx);
        }),
    )
}

/// A button that opens the native directory picker. The selected path is shown
/// in place of a manually editable input, so the stored value is always a
/// directory the user actually chose.
fn rdp_drive_directory_picker(
    palette: crate::theme::ThemePalette,
    editor: &ConnectionEditorState,
    fields: &ConnectionEditorFields,
    id: &'static str,
    label: impl Into<SharedString>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let label: SharedString = label.into();
    let configured = editor.rdp_redirection.custom_drive_path.trim();
    let display = if configured.is_empty() {
        t!("dialog.rdpCustomDriveSelect").to_string()
    } else {
        configured.to_string()
    };

    div()
        .min_w_0()
        .flex_1()
        .flex()
        .flex_col()
        .gap_1()
        .when(!label.is_empty(), |this| {
            this.child(
                div()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(label),
            )
        })
        .child(
            NyaButton::new(id, display)
                .form_control()
                .full_width()
                .label_left()
                .icon("icons/conn/folder.svg")
                .tooltip(t!("dialog.rdpCustomDrivePickPrompt"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.prompt_connection_editor_custom_drive_path(cx);
                })),
        )
        .when_some(
            fields
                .errors
                .get(&ConnectionEditorField::RdpCustomDrivePath),
            |this, error| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.danger))
                        .child(error.clone()),
                )
            },
        )
}

/// Shown only while the Drives switch is on and the built-in/IronRDP backend
/// is selected. Windows offers per-letter picks plus one custom directory;
/// Linux/macOS have no letters, so only the single directory is configured.
fn rdp_drive_picker(
    palette: crate::theme::ThemePalette,
    editor: &ConnectionEditorState,
    fields: &ConnectionEditorFields,
    cx: &mut Context<NyaTermApp>,
) -> Option<gpui::Div> {
    if !editor.rdp_redirection.drives || editor.uses_mstsc_rdp() {
        // mstscax only exposes an all-or-nothing RedirectDrives switch; no
        // single-letter or single-directory property exists, so a picker here
        // would be misleading.
        return None;
    }

    let mut picker = div().pb_2().pl_1().flex().flex_col().gap_2();

    if cfg!(windows) {
        let available = local_drive_letters();
        if !available.is_empty() {
            let selected = parse_rdp_drive_letters(&editor.rdp_redirection.drive_letters);
            picker = picker
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("dialog.rdpDrivePickerHint")),
                )
                .child({
                    let mut letters = div().flex().flex_wrap().gap_2();
                    for letter in available {
                        let id = format!("connection-rdp-drive-{letter}");
                        let checked = selected.contains(&letter);
                        let app = cx.weak_entity();
                        letters = letters.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(NyaCheckbox::new(id).checked(checked).on_click(
                                    move |_, _, cx| {
                                        let _ = app.update(cx, |app, cx| {
                                            app.toggle_connection_editor_flag(
                                                ConnectionEditorToggle::RdpRedirectDriveLetter(
                                                    letter,
                                                ),
                                                cx,
                                            );
                                        });
                                    },
                                ))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(palette.text))
                                        .child(format!("{letter}:")),
                                ),
                        );
                    }
                    letters
                });
        }

        let custom_checked = !editor.rdp_redirection.custom_drive_path.trim().is_empty();
        let app = cx.weak_entity();
        picker = picker.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            NyaCheckbox::new("connection-rdp-custom-drive")
                                .checked(custom_checked)
                                .on_click(move |_, _, cx| {
                                    let _ = app.update(cx, |app, cx| {
                                        if custom_checked {
                                            app.toggle_connection_editor_flag(
                                                ConnectionEditorToggle::RdpCustomDriveToggled,
                                                cx,
                                            );
                                        } else {
                                            app.prompt_connection_editor_custom_drive_path(cx);
                                        }
                                    });
                                }),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(palette.text))
                                .child(t!("dialog.rdpCustomDrive")),
                        ),
                )
                .child(rdp_drive_directory_picker(
                    palette,
                    editor,
                    fields,
                    "connection-editor-rdp-custom-drive-picker",
                    "",
                    cx,
                )),
        );
    } else {
        picker = picker
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(t!("dialog.rdpCustomDriveHint")),
            )
            .child(rdp_drive_directory_picker(
                palette,
                editor,
                fields,
                "connection-editor-rdp-custom-drive-picker",
                t!("dialog.rdpCustomDrive"),
                cx,
            ));
    }

    Some(picker)
}

use super::super::super::list::ConnectionEditorFields;

pub(super) fn connection_editor_rdp_section(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let content = match section.editor.section {
        ConnectionEditorSection::Basic => div()
            .flex()
            .flex_col()
            .gap_3()
            .child(rdp_basic(section, cx))
            .when(!section.editor.uses_mstsc_rdp(), |this| {
                this.child(rdp_authentication(section, cx))
            }),
        ConnectionEditorSection::Security if !section.editor.uses_mstsc_rdp() => {
            rdp_security(section, cx)
        }
        ConnectionEditorSection::Network => rdp_network(section, cx),
        ConnectionEditorSection::Display if !section.editor.uses_mstsc_rdp() => {
            rdp_display(section, cx)
        }
        ConnectionEditorSection::Session => rdp_session(section, cx),
        _ => div(),
    };
    div()
        .debug_selector(|| "connection-editor-rdp-section".to_string())
        .flex()
        .flex_col()
        .gap_4()
        .when(section.editor.uses_mstsc_rdp(), |this| {
            this.child(editor_callout(
                section.palette,
                EditorCalloutTone::Info,
                t!("dialog.rdpMstscDesc"),
            ))
        })
        .child(content)
}

fn rdp_basic(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let ConnectionEditorSectionContext {
        palette,
        fields,
        narrow,
        ..
    } = section;
    div().flex().flex_col().gap_3().child(
        div()
            .flex()
            .when(narrow, |this| this.flex_col())
            .gap_3()
            .child(div().min_w_0().flex_1().child(editor_field(
                palette,
                required(t!("dialog.host")),
                ConnectionEditorField::Host,
                fields,
                cx,
            )))
            .child(
                div()
                    .when(!narrow, |this| this.w(px(150.)).flex_none())
                    .when(narrow, |this| this.w_full())
                    .child(editor_stepper_field(
                        palette,
                        required(t!("dialog.port")),
                        ConnectionEditorField::Port,
                        fields,
                        cx,
                    )),
            ),
    )
}

fn rdp_authentication(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let ConnectionEditorSectionContext {
        palette,
        fields,
        narrow,
        ..
    } = section;
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .flex()
                .when(!narrow, |this| this.flex_wrap())
                .when(narrow, |this| this.flex_col())
                .gap_3()
                .child(div().min_w(px(180.)).flex_1().child(editor_field(
                    palette,
                    required(t!("dialog.username")),
                    ConnectionEditorField::Username,
                    fields,
                    cx,
                )))
                .child(div().min_w(px(160.)).flex_1().child(editor_field(
                    palette,
                    t!("dialog.rdpDomain"),
                    ConnectionEditorField::Domain,
                    fields,
                    cx,
                ))),
        )
        .child(super::authentication::password_authentication(section, cx))
}

fn rdp_security(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let ConnectionEditorSectionContext {
        palette,
        editor,
        fields,
        ..
    } = section;
    let toggles = editor_row_list(palette)
        .child(rdp_toggle(
            palette,
            "connection-rdp-use-nla",
            t!("dialog.rdpUseNla"),
            Some(t!("dialog.rdpUseNlaDesc").into()),
            editor.rdp_security.use_nla,
            ConnectionEditorToggle::RdpUseNla,
            cx,
        ))
        .child(rdp_toggle(
            palette,
            "connection-rdp-administrative-session",
            t!("dialog.rdpAdministrativeSession"),
            Some(t!("dialog.rdpAdministrativeSessionDesc").into()),
            editor.rdp_security.administrative_session,
            ConnectionEditorToggle::RdpAdministrativeSession,
            cx,
        ));
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(editor_section_group(
            palette,
            Some(t!("dialog.editorSections.security").into()),
            None,
            None,
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(toggles)
                .when(editor.uses_windows_rdp(), |this| {
                    this.child(editor_callout(
                        palette,
                        EditorCalloutTone::Info,
                        t!("dialog.rdpWindowsAuthentication"),
                    ))
                })
                .when(!editor.uses_windows_rdp(), |this| {
                    this.child(
                        div()
                            .pt_2()
                            .border_t_1()
                            .border_color(rgba(palette.divider_border_rgba()))
                            .child(connection_editor_select(
                                ConnectionEditorRenderContext {
                                    palette,
                                    fields,
                                    cx,
                                },
                                "connection-editor-rdp-certificate-policy",
                                t!("dialog.rdpCertificatePolicy"),
                                ConnectionEditorSelect::RdpCertificatePolicy,
                            )),
                    )
                }),
        ))
}

fn rdp_network(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let ConnectionEditorSectionContext {
        palette,
        fields,
        narrow,
        ..
    } = section;
    div().flex().flex_col().gap_4().child(editor_section_group(
        palette,
        Some(t!("panel.network").into()),
        None,
        None,
        div()
            .flex()
            .when(!narrow, |this| this.flex_wrap())
            .when(narrow, |this| this.flex_col())
            .gap_3()
            .child(div().min_w(px(180.)).flex_1().child(connection_editor_select(
                ConnectionEditorRenderContext {
                    palette,
                    fields,
                    cx,
                },
                "connection-editor-rdp-proxy",
                t!("dialog.proxySelect"),
                ConnectionEditorSelect::Proxy,
            )))
            .child(div().min_w(px(180.)).flex_1().child(connection_editor_select(
                ConnectionEditorRenderContext {
                    palette,
                    fields,
                    cx,
                },
                "connection-editor-rdp-jump",
                t!("dialog.proxyJump"),
                ConnectionEditorSelect::ProxyJump,
            ))),
    ))
}

fn rdp_preset_bar(
    palette: crate::theme::ThemePalette,
    active: RdpDisplayPreset,
    cx: &mut Context<NyaTermApp>,
) -> impl IntoElement {
    let items = [
        (
            "connection-rdp-preset-performance",
            RdpDisplayPreset::Performance,
            t!("dialog.rdpPreset.performance"),
        ),
        (
            "connection-rdp-preset-balanced",
            RdpDisplayPreset::Balanced,
            t!("dialog.rdpPreset.balanced"),
        ),
        (
            "connection-rdp-preset-high-quality",
            RdpDisplayPreset::HighQuality,
            t!("dialog.rdpPreset.highQuality"),
        ),
    ];
    div()
        .debug_selector(|| "connection-editor-rdp-presets".to_string())
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1()
        .children(items.into_iter().map(|(id, preset, label)| {
            let selected = active == preset;
            div()
                .debug_selector(move || id.to_string())
                .child(
                    NyaButton::new(id, label)
                        .height(px(26.))
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .variant(if selected {
                            NyaButtonVariant::Secondary
                        } else {
                            NyaButtonVariant::Ghost
                        })
                        .selected(selected)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.apply_connection_editor_rdp_display_preset(preset, cx);
                        })),
                )
        }))
        .when(active == RdpDisplayPreset::Custom, |this| {
            this.child(
                div()
                    .debug_selector(|| "connection-rdp-preset-custom".to_string())
                    .px_2()
                    .py_0p5()
                    .rounded(px(4.))
                    .bg(rgba((palette.primary << 8) | 0x1a))
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.primary))
                    .child(t!("dialog.rdpPreset.custom")),
            )
        })
}

fn rdp_display(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let ConnectionEditorSectionContext {
        palette,
        editor,
        fields,
        ..
    } = section;
    let active_preset = RdpDisplayPreset::from_settings(&editor.rdp_display);
    let display_and_rendering = editor_section_group(
        palette,
        Some(t!("dialog.rdpDisplayRendering").into()),
        None,
        None,
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(connection_editor_select(
                ConnectionEditorRenderContext {
                    palette,
                    fields,
                    cx,
                },
                "connection-editor-rdp-display-mode",
                t!("dialog.rdpDisplayMode"),
                ConnectionEditorSelect::RdpDisplayMode,
            ))
            .when(editor.rdp_display.mode == "fixed", |this| {
                this.child(
                    div()
                        .flex()
                        .gap_3()
                        .child(div().min_w_0().flex_1().child(editor_stepper_field(
                            palette,
                            t!("dialog.rdpWidth"),
                            ConnectionEditorField::RdpDisplayWidth,
                            fields,
                            cx,
                        )))
                        .child(div().min_w_0().flex_1().child(editor_stepper_field(
                            palette,
                            t!("dialog.rdpHeight"),
                            ConnectionEditorField::RdpDisplayHeight,
                            fields,
                            cx,
                        ))),
                )
            })
            .when(!editor.uses_mstsc_rdp(), |this| {
                this.child(
                    div()
                        .pt_1()
                        .border_t_1()
                        .border_color(rgba(palette.divider_border_rgba()))
                        .child(rdp_toggle(
                            palette,
                            "connection-rdp-graphics-pipeline",
                            t!("dialog.rdpGraphicsPipeline"),
                            Some(t!("dialog.rdpGraphicsPipelineDesc").into()),
                            editor.rdp_display.graphics_pipeline,
                            ConnectionEditorToggle::RdpGraphicsPipeline,
                            cx,
                        )),
                )
            }),
    );

    // Every visual effect toggle uses positive polarity ("on = effect enabled").
    // The four legacy `disable_*` fields invert their display state here while
    // preserving their persisted representation and toggle actions untouched.
    let visual_rows = editor_row_list(palette)
        .child(rdp_toggle(
            palette,
            "connection-rdp-display-wallpaper",
            t!("dialog.rdpWallpaper"),
            None,
            editor.rdp_display.display_wallpaper,
            ConnectionEditorToggle::RdpDisplayWallpaper,
            cx,
        ))
        .child(rdp_toggle(
            palette,
            "connection-rdp-display-themes",
            t!("dialog.rdpThemes"),
            None,
            editor.rdp_display.display_themes,
            ConnectionEditorToggle::RdpDisplayThemes,
            cx,
        ))
        .child(rdp_toggle(
            palette,
            "connection-rdp-font-smoothing",
            t!("dialog.rdpFontSmoothing"),
            None,
            editor.rdp_display.enable_font_smoothing,
            ConnectionEditorToggle::RdpFontSmoothing,
            cx,
        ))
        .child(rdp_toggle(
            palette,
            "connection-rdp-desktop-composition",
            t!("dialog.rdpDesktopComposition"),
            Some(t!("dialog.rdpDesktopCompositionDesc").into()),
            editor.rdp_display.enable_desktop_composition,
            ConnectionEditorToggle::RdpDesktopComposition,
            cx,
        ))
        .child(
            div()
                .debug_selector(|| "connection-rdp-full-window-drag-row".to_string())
                .child(rdp_toggle(
                    palette,
                    "connection-rdp-disable-full-window-drag",
                    t!("dialog.rdpFullWindowDrag"),
                    Some(t!("dialog.rdpFullWindowDragDesc").into()),
                    !editor.rdp_display.disable_full_window_drag,
                    ConnectionEditorToggle::RdpFullWindowDrag,
                    cx,
                )),
        )
        .child(rdp_toggle(
            palette,
            "connection-rdp-disable-menu-animations",
            t!("dialog.rdpMenuAnimations"),
            None,
            !editor.rdp_display.disable_menu_animations,
            ConnectionEditorToggle::RdpMenuAnimations,
            cx,
        ))
        .child(rdp_toggle(
            palette,
            "connection-rdp-disable-cursor-shadow",
            t!("dialog.rdpCursorShadow"),
            None,
            !editor.rdp_display.disable_cursor_shadow,
            ConnectionEditorToggle::RdpCursorShadow,
            cx,
        ))
        .child(rdp_toggle(
            palette,
            "connection-rdp-disable-cursor-blinking",
            t!("dialog.rdpCursorBlinking"),
            None,
            !editor.rdp_display.disable_cursor_blinking,
            ConnectionEditorToggle::RdpCursorBlinking,
            cx,
        ));

    let visual_effects = editor_section_group(
        palette,
        Some(t!("dialog.rdpVisualEffects").into()),
        Some(t!("dialog.rdpVisualEffectsDesc").into()),
        Some(rdp_preset_bar(palette, active_preset, cx).into_any_element()),
        visual_rows,
    );

    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(display_and_rendering)
        .child(visual_effects)
}

fn rdp_session(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let ConnectionEditorSectionContext {
        palette,
        editor,
        fields,
        ..
    } = section;
    let engine_and_reconnect = editor_section_group(
        palette,
        Some(t!("dialog.rdpEngineAndReconnect").into()),
        None,
        None,
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(connection_editor_select(
                ConnectionEditorRenderContext {
                    palette,
                    fields,
                    cx,
                },
                "connection-editor-rdp-backend",
                t!("dialog.rdpBackend"),
                ConnectionEditorSelect::RdpBackend,
            ))
            .when(!editor.uses_mstsc_rdp(), |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("dialog.rdpBackendDesc")),
                )
            })
            // Only macOS puts the Command key where the guest expects Control, so
            // the switch is offered there alone.
            .when(cfg!(target_os = "macos"), |this| {
                this.child(
                    div()
                        .pt_1()
                        .border_t_1()
                        .border_color(rgba(palette.divider_border_rgba()))
                        .child(rdp_toggle(
                            palette,
                            "connection-rdp-swap-control-command",
                            t!("dialog.rdpSwapControlCommand"),
                            Some(t!("dialog.rdpSwapControlCommandDesc").into()),
                            editor.rdp_swap_control_command,
                            ConnectionEditorToggle::RdpSwapControlCommand,
                            cx,
                        )),
                )
            })
            .when(!editor.uses_mstsc_rdp(), |this| {
                this.child(
                    div()
                        .pt_1()
                        .border_t_1()
                        .border_color(rgba(palette.divider_border_rgba()))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(rdp_toggle(
                            palette,
                            "connection-rdp-auto-reconnect",
                            t!("dialog.rdpAutoReconnect"),
                            Some(t!("dialog.rdpAutoReconnectDesc").into()),
                            editor.rdp_reconnect.enabled,
                            ConnectionEditorToggle::RdpReconnect,
                            cx,
                        ))
                        .child(editor_stepper_field(
                            palette,
                            t!("dialog.rdpReconnectAttempts"),
                            ConnectionEditorField::RdpReconnectAttempts,
                            fields,
                            cx,
                        )),
                )
            }),
    );

    let drive_row = div()
        .flex()
        .flex_col()
        .child(rdp_toggle(
            palette,
            "connection-rdp-redirect-drives",
            t!("dialog.rdpRedirectDrives"),
            editor
                .uses_mstsc_rdp()
                .then(|| t!("dialog.rdpDrivesAllActiveX").into()),
            editor.rdp_redirection.drives,
            ConnectionEditorToggle::RdpRedirectDrives,
            cx,
        ))
        .when_some(
            rdp_drive_picker(palette, editor, fields, cx),
            |this, picker| this.child(picker),
        );

    let resource_rows = editor_row_list(palette)
        .child(rdp_toggle(
            palette,
            "connection-rdp-redirect-clipboard",
            t!("dialog.rdpRedirectClipboard"),
            None,
            editor.rdp_redirection.clipboard,
            ConnectionEditorToggle::RdpRedirectClipboard,
            cx,
        ))
        .child(drive_row)
        .child(rdp_toggle(
            palette,
            "connection-rdp-redirect-printers",
            t!("dialog.rdpRedirectPrinters"),
            None,
            editor.rdp_redirection.printers,
            ConnectionEditorToggle::RdpRedirectPrinters,
            cx,
        ))
        .child(rdp_toggle(
            palette,
            "connection-rdp-redirect-ports",
            t!("dialog.rdpRedirectPorts"),
            None,
            editor.rdp_redirection.ports,
            ConnectionEditorToggle::RdpRedirectPorts,
            cx,
        ))
        .child(rdp_toggle(
            palette,
            "connection-rdp-redirect-smartcards",
            t!("dialog.rdpRedirectSmartcards"),
            None,
            editor.rdp_redirection.smartcards,
            ConnectionEditorToggle::RdpRedirectSmartcards,
            cx,
        ))
        .child(rdp_toggle(
            palette,
            "connection-rdp-redirect-microphone",
            t!("dialog.rdpRedirectMicrophone"),
            None,
            editor.rdp_redirection.microphone,
            ConnectionEditorToggle::RdpRedirectMicrophone,
            cx,
        ));

    let local_resources = editor_section_group(
        palette,
        Some(t!("dialog.rdpLocalResources").into()),
        None,
        None,
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(resource_rows)
            .child(
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(rgba(palette.divider_border_rgba()))
                    .child(connection_editor_select(
                        ConnectionEditorRenderContext {
                            palette,
                            fields,
                            cx,
                        },
                        "connection-editor-rdp-audio",
                        t!("dialog.rdpAudio"),
                        ConnectionEditorSelect::RdpAudio,
                    )),
            ),
    );

    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(engine_and_reconnect)
        .child(local_resources)
}
