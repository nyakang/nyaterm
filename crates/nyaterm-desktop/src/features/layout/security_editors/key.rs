use gpui::{AnyElement, Context, FontWeight, IntoElement, KeyDownEvent, div, prelude::*, px, rgb};
use nyaterm_i18n::t;
use nyaterm_transport::ssh_keys::{SshKeyAlgorithm, SshPrivateKeyFormat};
use nyaterm_ui::visual::radius;
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaCheckbox, NyaDialogFooter, NyaInputKind, NyaScrollable,
    NyaSelectableText, NyaTabItem, NyaTabs,
};

use crate::features::{NyaTermApp, text_inputs::TextInputSetup};
use crate::models::{SecurityKeyEditorState, SecurityKeyGeneratedSummary, SecurityKeySourceMode};
use crate::widgets::small_button;

use super::super::view_helpers::security_editor_field;

impl NyaTermApp {
    pub(in crate::features) fn security_private_key_view(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let (name, value, error) = self
            .security
            .private_key_view()
            .map(|(name, value, error)| {
                (
                    name.to_string(),
                    value.to_string(),
                    error.map(str::to_string),
                )
            })
            .unwrap_or_default();
        let loading = value.is_empty() && error.is_none();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(name),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(t!("settings.privateKey")),
                    )
                    .child(
                        nyaterm_ui::NyaIconButton::new(
                            "security-private-key-copy",
                            "icons/copy.svg",
                        )
                        .tooltip(t!("common.copyToClipboard"))
                        .disabled(loading)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.copy_security_private_key(cx);
                        })),
                    ),
            )
            .child(
                div()
                    .id("security-private-key-content")
                    .min_h(px(288.))
                    .max_h(px(480.))
                    .overflow_y_scrollbar()
                    .p_3()
                    .rounded(radius::CONTROL)
                    .border_1()
                    .border_color(rgb(palette.border))
                    .bg(rgb(palette.input))
                    .font_family(crate::features::shell::gpui_code_font_family())
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .when_else(
                        loading,
                        |this| this.child(t!("common.loading").to_string()),
                        |this| {
                            if let Some(error) = error {
                                this.child(error)
                            } else {
                                this.child(NyaSelectableText::new(
                                    "security-private-key-selectable-content",
                                    value,
                                ))
                            }
                        },
                    ),
            )
    }

    pub(in crate::features) fn security_key_editor_modal_view(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(editor) = self.security.key_editor().cloned() else {
            return div().into_any_element();
        };
        if let Some(summary) = editor.generated.clone() {
            self.security_key_generated_summary_view(editor, summary, cx)
                .into_any_element()
        } else {
            self.security_key_editor_view(editor, cx).into_any_element()
        }
    }

    pub(in crate::features) fn security_key_editor_footer_view(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = self.security.editor_busy();
        if let Some(summary) = self
            .security
            .key_editor()
            .and_then(|editor| editor.generated.as_ref())
        {
            let primary_label = if summary.retry.is_some() {
                t!("runtimePrompt.submit")
            } else {
                t!("securityAuth.done")
            };
            NyaDialogFooter::new(t!("common.close").to_string(), primary_label.to_string())
                .show_cancel(false)
                .leading_action(
                    NyaButton::new("ssh-export-public", t!("securityAuth.exportPublic"))
                        .height(px(34.))
                        .disabled(busy)
                        .on_click(cx.listener(|app, _, window, cx| {
                            app.export_generated_security_key(true, window, cx);
                        })),
                )
                .leading_action(
                    NyaButton::new("ssh-export-private", t!("securityAuth.exportPrivate"))
                        .height(px(34.))
                        .disabled(busy)
                        .on_click(cx.listener(|app, _, window, cx| {
                            app.export_generated_security_key(false, window, cx);
                        })),
                )
                .disabled(busy)
                .action_disabled(busy)
                .loading(busy)
                .into_any_element()
        } else {
            let generating = self
                .security
                .key_editor()
                .is_some_and(SecurityKeyEditorState::is_generating);
            let action_label = if generating {
                t!("securityAuth.generateSave")
            } else {
                t!("common.save")
            };
            NyaDialogFooter::new(t!("common.cancel").to_string(), action_label.to_string())
                .disabled(busy)
                .action_disabled(busy)
                .loading(busy)
                .into_any_element()
        }
    }

    pub(in crate::features) fn security_key_editor_view(
        &mut self,
        editor: SecurityKeyEditorState,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let busy = self.security.editor_busy();
        let is_editing = editor.id.is_some();
        let is_generating = editor.is_generating();

        let source_section = if is_editing {
            let selected = usize::from(editor.source_mode == SecurityKeySourceMode::File);
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("securityAuth.privateKey")),
                )
                .child(
                    div()
                        .w(px(160.))
                        .debug_selector(|| "security-key-material-mode".to_string())
                        .child(
                            NyaTabs::new("security-key-material-mode")
                                .items([
                                    NyaTabItem::new(t!("settings.keyInputContentMode"))
                                        .disabled(busy),
                                    NyaTabItem::new(t!("settings.keyInputFileMode")).disabled(busy),
                                ])
                                .selected_index(selected)
                                .on_select(cx.listener(|this, index, _, cx| {
                                    let mode = if *index == 0 {
                                        SecurityKeySourceMode::Content
                                    } else {
                                        SecurityKeySourceMode::File
                                    };
                                    this.select_security_key_source_mode(mode, cx);
                                })),
                        ),
                )
        } else {
            let selected = match editor.source_mode {
                SecurityKeySourceMode::Content => 0,
                SecurityKeySourceMode::File => 1,
                SecurityKeySourceMode::Generate => 2,
            };
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("securityAuth.keySource")),
                )
                .child(
                    div()
                        .w_full()
                        .debug_selector(|| "security-key-material-mode".to_string())
                        .child(
                            NyaTabs::new("security-key-material-mode")
                                .items([
                                    NyaTabItem::new(t!("securityAuth.sourcePaste")).disabled(busy),
                                    NyaTabItem::new(t!("securityAuth.sourceFile")).disabled(busy),
                                    NyaTabItem::new(t!("securityAuth.sourceGenerate"))
                                        .disabled(busy),
                                ])
                                .selected_index(selected)
                                .on_select(cx.listener(|this, index, _, cx| {
                                    let mode = match *index {
                                        0 => SecurityKeySourceMode::Content,
                                        1 => SecurityKeySourceMode::File,
                                        _ => SecurityKeySourceMode::Generate,
                                    };
                                    this.select_security_key_source_mode(mode, cx);
                                })),
                        ),
                )
        };

        let mut root = div()
            .flex()
            .flex_col()
            .gap_2p5()
            .track_focus(self.security.key_editor_focus())
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.handle_security_key_editor_key_down(event, window, cx);
            }))
            .child(security_editor_field(
                self,
                "key-name",
                t!("securityAuth.nameLabel"),
                editor.name.clone(),
                TextInputSetup::placeholder(t!("settings.keyNamePlaceholder")),
                cx,
            ))
            .child(source_section);

        if is_generating {
            let rsa = editor.algorithm != SshKeyAlgorithm::Ed25519;
            let protected = !editor.generate_passphrase.is_empty();
            let formats = [
                (SshPrivateKeyFormat::OpenSsh, "OpenSSH"),
                (SshPrivateKeyFormat::Pkcs8Pem, "PKCS#8 PEM"),
            ];
            let format_index = formats
                .iter()
                .position(|(format, _)| *format == editor.export_format)
                .unwrap_or(0);

            root = root
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(palette.text_muted))
                                .child(t!("securityAuth.keyAlgorithm")),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div().min_w_0().flex_1().child(
                                        NyaTabs::new("ssh-algorithm")
                                            .items(
                                                ["Ed25519", "RSA"].map(|label| {
                                                    NyaTabItem::new(label).disabled(busy)
                                                }),
                                            )
                                            .selected_index(usize::from(rsa))
                                            .on_select(cx.listener(|app, index, _, cx| {
                                                let algorithm = if *index == 0 {
                                                    SshKeyAlgorithm::Ed25519
                                                } else {
                                                    SshKeyAlgorithm::Rsa3072
                                                };
                                                app.set_security_key_algorithm(algorithm, cx);
                                            })),
                                    ),
                                )
                                .when(rsa, |row| {
                                    row.child(
                                        div().w(px(160.)).child(
                                            NyaTabs::new("ssh-bits")
                                                .items(["3072", "4096"].map(|label| {
                                                    NyaTabItem::new(label).disabled(busy)
                                                }))
                                                .selected_index(usize::from(
                                                    editor.algorithm == SshKeyAlgorithm::Rsa4096,
                                                ))
                                                .on_select(cx.listener(|app, index, _, cx| {
                                                    let algorithm = if *index == 0 {
                                                        SshKeyAlgorithm::Rsa3072
                                                    } else {
                                                        SshKeyAlgorithm::Rsa4096
                                                    };
                                                    app.set_security_key_algorithm(algorithm, cx);
                                                })),
                                        ),
                                    )
                                }),
                        ),
                )
                .child(security_editor_field(
                    self,
                    "key-comment",
                    t!("securityAuth.keyComment"),
                    editor.comment.clone(),
                    TextInputSetup::placeholder(t!("securityAuth.commentPlaceholder")),
                    cx,
                ))
                .child(security_editor_field(
                    self,
                    "key-gen-passphrase",
                    t!("securityAuth.passphraseOptional"),
                    editor.generate_passphrase.expose_secret().to_owned(),
                    TextInputSetup::secret(),
                    cx,
                ))
                .when(protected, |this| {
                    this.child(security_editor_field(
                        self,
                        "key-gen-confirm",
                        t!("securityAuth.confirmKeyPassword"),
                        editor.confirm_passphrase.expose_secret().to_owned(),
                        TextInputSetup::secret(),
                        cx,
                    ))
                    .child(
                        NyaCheckbox::new("ssh-remember")
                            .label(t!("securityAuth.rememberKeyPassword"))
                            .checked(editor.remember_passphrase)
                            .disabled(busy)
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.toggle_security_key_remember_passphrase(cx);
                            })),
                    )
                })
                .child(
                    NyaCheckbox::new("ssh-file")
                        .label(t!("securityAuth.alsoSaveKey"))
                        .checked(editor.save_file)
                        .disabled(busy)
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.toggle_security_key_save_file(cx);
                        })),
                )
                .when(editor.save_file, |this| {
                    this.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .p_2p5()
                            .rounded(radius::CONTROL)
                            .border_1()
                            .border_color(rgb(palette.border))
                            .bg(rgb(palette.surface))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(palette.text_muted))
                                    .child(t!("securityAuth.privateFormat")),
                            )
                            .child(
                                NyaTabs::new("ssh-format")
                                    .items(
                                        formats.iter().map(|(_, label)| {
                                            NyaTabItem::new(*label).disabled(busy)
                                        }),
                                    )
                                    .selected_index(format_index)
                                    .on_select(cx.listener(move |app, index: &usize, _, cx| {
                                        app.set_security_key_export_format(formats[*index].0, cx);
                                    })),
                            )
                            .when(!protected, |card| {
                                card.child(
                                    div()
                                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                        .text_color(rgb(palette.text_muted))
                                        .child(t!("securityAuth.keyFileWarning")),
                                )
                            }),
                    )
                });
        } else {
            let can_collapse_cert = !is_editing || !editor.has_cert_data;
            root = root
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .when(editor.key_content_mode(), |this| {
                            this.child(security_editor_field(
                                self,
                                "key-data",
                                "",
                                editor.key_data.expose_secret().to_owned(),
                                TextInputSetup {
                                    placeholder: t!("settings.keyContentPlaceholder").into(),
                                    masked: false,
                                    kind: NyaInputKind::Text,
                                    multi_line: true,
                                    submit_on_enter: false,
                                    code: false,
                                },
                                cx,
                            ))
                        })
                        .when(!editor.key_content_mode(), |this| {
                            this.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(div().min_w_0().flex_1().child(security_editor_field(
                                        self,
                                        "key-path",
                                        "",
                                        editor.key_file_path.clone(),
                                        TextInputSetup::placeholder(t!(
                                            "settings.keyFilePathPlaceholder"
                                        )),
                                        cx,
                                    )))
                                    .child(
                                        NyaButton::new(
                                            "security-key-browse",
                                            t!("securityAuth.browse"),
                                        )
                                        .form_control()
                                        .disabled(busy)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.pick_security_key_file(false, window, cx);
                                        })),
                                    ),
                            )
                        })
                        .child(
                            div()
                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                .text_color(rgb(palette.text_muted))
                                .child(t!("sshAuth.securityKeyImportHelp")),
                        ),
                )
                .when(!editor.cert_expanded, |this| {
                    this.child(small_button(
                        palette,
                        "security-key-add-cert",
                        t!("settings.addCertificate"),
                        cx.listener(|this, _, _, cx| this.toggle_security_key_certificate(cx)),
                    ))
                })
                .when(editor.cert_expanded, |this| {
                    this.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(palette.text_muted))
                                            .child(t!("securityAuth.certificate")),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div().w(px(160.)).child(
                                                    NyaTabs::new("security-cert-material-mode")
                                                        .items([
                                                            NyaTabItem::new(t!(
                                                                "settings.keyInputContentMode"
                                                            ))
                                                            .disabled(busy),
                                                            NyaTabItem::new(t!(
                                                                "settings.keyInputFileMode"
                                                            ))
                                                            .disabled(busy),
                                                        ])
                                                        .selected_index(usize::from(
                                                            !editor.cert_content_mode,
                                                        ))
                                                        .on_select(cx.listener(
                                                            |this, index, _, cx| {
                                                                this.toggle_security_key_cert_content_mode(
                                                                    *index == 0,
                                                                    cx,
                                                                );
                                                            },
                                                        )),
                                                ),
                                            )
                                            .when(can_collapse_cert, |row| {
                                                row.child(
                                                    NyaButton::new(
                                                        "security-key-remove-cert",
                                                        t!("securityAuth.removeCertificate"),
                                                    )
                                                    .small()
                                                    .variant(NyaButtonVariant::Ghost)
                                                    .disabled(busy)
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.toggle_security_key_certificate(cx);
                                                    })),
                                                )
                                            }),
                                    ),
                            )
                            .when(editor.cert_content_mode, |this| {
                                this.child(security_editor_field(
                                    self,
                                    "key-cert-data",
                                    "",
                                    editor.cert_data.expose_secret().to_owned(),
                                    TextInputSetup {
                                        placeholder: t!("settings.certContentPlaceholder").into(),
                                        masked: false,
                                        kind: NyaInputKind::Text,
                                        multi_line: true,
                                        submit_on_enter: false,
                                        code: false,
                                    },
                                    cx,
                                ))
                            })
                            .when(!editor.cert_content_mode, |this| {
                                this.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(div().min_w_0().flex_1().child(
                                            security_editor_field(
                                                self,
                                                "key-cert-path",
                                                "",
                                                editor.cert_file_path.clone(),
                                                TextInputSetup::placeholder(t!(
                                                    "settings.certFilePathPlaceholder"
                                                )),
                                                cx,
                                            ),
                                        ))
                                        .child(
                                            NyaButton::new(
                                                "security-cert-browse",
                                                t!("securityAuth.browse"),
                                            )
                                            .form_control()
                                            .disabled(busy)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.pick_security_key_file(true, window, cx);
                                            })),
                                        ),
                                )
                            }),
                    )
                })
                .child(security_editor_field(
                    self,
                    "key-passphrase",
                    t!("securityAuth.passphraseOptional"),
                    editor.passphrase.expose_secret().to_owned(),
                    TextInputSetup::secret(),
                    cx,
                ));
        }

        root.when_some(editor.error, |this, error| {
            this.child(div().text_xs().text_color(rgb(palette.danger)).child(error))
        })
    }

    fn security_key_generated_summary_view(
        &mut self,
        editor: SecurityKeyEditorState,
        summary: SecurityKeyGeneratedSummary,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let busy = self.security.editor_busy();
        let algorithm = match editor.algorithm {
            SshKeyAlgorithm::Ed25519 => "Ed25519",
            SshKeyAlgorithm::Rsa3072 => "RSA 3072",
            SshKeyAlgorithm::Rsa4096 => "RSA 4096",
        };
        let formats = [
            (
                SshPrivateKeyFormat::Original,
                t!("securityAuth.originalKey").into_owned(),
            ),
            (SshPrivateKeyFormat::OpenSsh, "OpenSSH".to_string()),
            (SshPrivateKeyFormat::Pkcs8Pem, "PKCS#8 PEM".to_string()),
        ];
        let format_index = formats
            .iter()
            .position(|(format, _)| *format == editor.export_format)
            .unwrap_or(0);
        let public_key = summary.public_key.clone();

        div()
            .id("ssh-key-generated-summary")
            .flex()
            .flex_col()
            .gap_2p5()
            .track_focus(self.security.key_editor_focus())
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.handle_security_key_editor_key_down(event, window, cx);
            }))
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(palette.success))
                    .child(t!("securityAuth.keyGenerated")),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_2p5()
                    .rounded(radius::CONTROL)
                    .border_1()
                    .border_color(rgb(palette.border))
                    .bg(rgb(palette.surface))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight(600.))
                            .text_color(rgb(palette.text))
                            .child(format!("{} · {algorithm}", summary.name)),
                    )
                    .child(
                        div()
                            .font_family(crate::features::shell::gpui_code_font_family())
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(NyaSelectableText::new(
                                "ssh-fingerprint",
                                summary.fingerprint,
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(palette.text_muted))
                                    .child(t!("securityAuth.publicKey")),
                            )
                            .child(
                                NyaButton::new("ssh-copy", t!("securityAuth.copyPublicKey"))
                                    .small()
                                    .icon("icons/copy.svg")
                                    .on_click(cx.listener(move |app, _, window, cx| {
                                        app.copy_text_with_feedback_at(
                                            Some(window.window_handle()),
                                            "copy-public-key",
                                            public_key.clone(),
                                            cx,
                                        );
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .id("ssh-key-preview")
                            .max_h(px(108.))
                            .overflow_y_scrollbar()
                            .rounded(radius::CONTROL)
                            .border_1()
                            .border_color(rgb(palette.border))
                            .p_2p5()
                            .bg(rgb(palette.input))
                            .font_family(crate::features::shell::gpui_code_font_family())
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text))
                            .child(NyaSelectableText::new("ssh-public", summary.public_key)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette.text_muted))
                            .child(t!("securityAuth.privateFormat")),
                    )
                    .child(
                        NyaTabs::new("ssh-format")
                            .items(
                                formats.iter().map(|(_, label)| {
                                    NyaTabItem::new(label.clone()).disabled(busy)
                                }),
                            )
                            .selected_index(format_index)
                            .on_select(cx.listener(move |app, index: &usize, _, cx| {
                                app.set_security_key_export_format(formats[*index].0, cx);
                            })),
                    )
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(t!("securityAuth.keyFileWarning")),
                    ),
            )
            .when(summary.retry.is_some(), |this| {
                this.child(security_editor_field(
                    self,
                    "key-unlock-passphrase",
                    t!("securityAuth.passphrase"),
                    editor.generate_passphrase.expose_secret().to_owned(),
                    TextInputSetup::secret(),
                    cx,
                ))
            })
            .when_some(editor.error, |this, error| {
                this.child(div().text_xs().text_color(rgb(palette.danger)).child(error))
            })
            .when(summary.exported, |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.success))
                        .child(t!("securityAuth.fileSaved")),
                )
            })
    }
}
