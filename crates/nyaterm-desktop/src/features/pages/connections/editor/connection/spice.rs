use gpui::prelude::{FluentBuilder, InteractiveElement, ParentElement, Styled};
use gpui::{Context, Div, IntoElement, SharedString, div, px, rgb, rgba};
use nyaterm_i18n::t;
use nyaterm_ui::NyaInputShell;

use super::super::super::list::{
    ConnectionEditorRenderContext, connection_editor_select, editor_field, editor_row_list,
    editor_section_group, editor_toggle_row,
};
use super::ConnectionEditorSectionContext;
use crate::features::{NyaTermApp, connections::ConnectionEditorToggle};
use crate::models::{ConnectionEditorField, ConnectionEditorSection, ConnectionEditorSelect};

pub(super) fn section(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> Div {
    let palette = section.palette;
    let fields = section.fields;
    let narrow = section.narrow;
    let settings = &section.editor.spice.settings;
    let field = |label: SharedString, key, cx: &Context<NyaTermApp>| {
        editor_field(palette, label, key, fields, cx).into_any_element()
    };
    let mut content = div()
        .debug_selector(|| "connection-editor-spice-section".to_owned())
        .flex()
        .flex_col()
        .gap_4();
    match section.editor.section {
        ConnectionEditorSection::Basic => {
            content = content
                .gap_3()
                .child(field(
                    t!("dialog.host").into(),
                    ConnectionEditorField::Host,
                    cx,
                ))
                .child(
                    div()
                        .grid()
                        .grid_cols(if narrow { 1 } else { 2 })
                        .gap_3()
                        .child(field(
                            t!("spice.tcpPort").into(),
                            ConnectionEditorField::SpiceTcpPort,
                            cx,
                        ))
                        .child(field(
                            t!("spice.tlsPort").into(),
                            ConnectionEditorField::SpiceTlsPort,
                            cx,
                        )),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("spice.portsHint")),
                )
                .child(super::authentication::password_authentication(section, cx))
                .child(field(
                    t!("credentialManager.usernameOptionalLabel").into(),
                    ConnectionEditorField::Username,
                    cx,
                ));
        }
        ConnectionEditorSection::Network => {
            let mut body = div()
                .flex()
                .flex_col()
                .gap_3()
                .child(field(
                    t!("spice.httpProxy").into(),
                    ConnectionEditorField::SpiceProxy,
                    cx,
                ))
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("spice.proxyHint")),
                );
            body = body.child(
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(rgba(palette.divider_border_rgba()))
                    .flex()
                    .when(!narrow, |this| this.flex_wrap())
                    .when(narrow, |this| this.flex_col())
                    .gap_3()
                    .child(
                        div()
                            .min_w(px(180.))
                            .flex_1()
                            .child(connection_editor_select(
                                ConnectionEditorRenderContext {
                                    palette,
                                    fields,
                                    cx,
                                },
                                "spice-proxy-profile",
                                t!("dialog.proxySelect"),
                                ConnectionEditorSelect::Proxy,
                            )),
                    )
                    .child(
                        div()
                            .min_w(px(180.))
                            .flex_1()
                            .child(connection_editor_select(
                                ConnectionEditorRenderContext {
                                    palette,
                                    fields,
                                    cx,
                                },
                                "spice-jump",
                                t!("dialog.proxyJump"),
                                ConnectionEditorSelect::ProxyJump,
                            )),
                    ),
            );
            content = content.child(editor_section_group(
                palette,
                Some(t!("panel.network").into()),
                None,
                None,
                body,
            ));
        }
        ConnectionEditorSection::Security => {
            let mut body = div()
                .flex()
                .flex_col()
                .gap_3()
                .child(spice_toggle(
                    palette,
                    "spice-tls",
                    t!("spice.requireTls").into(),
                    settings.security.require_tls,
                    ConnectionEditorToggle::SpiceRequireTls,
                    cx,
                ))
                .child(
                    div()
                        .pt_2()
                        .border_t_1()
                        .border_color(rgba(palette.divider_border_rgba()))
                        .child(field(
                            t!("spice.certificateSubject").into(),
                            ConnectionEditorField::SpiceCertificateSubject,
                            cx,
                        )),
                );
            if let Some(input) = fields.get(&ConnectionEditorField::SpiceCaPem) {
                let app = cx.weak_entity();
                body = body.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex_none()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(palette.text_muted))
                                .child(t!("spice.caPemLabel")),
                        )
                        .child(
                            NyaInputShell::new("connection-editor-spice-ca-pem", input)
                                .multi_line()
                                .height(px(168.))
                                .tab_navigation()
                                .on_secondary_enter(move |window, cx| {
                                    let _ = app.update(cx, |app, cx| {
                                        app.save_connection_editor(window, cx)
                                    });
                                }),
                        ),
                );
            }
            content = content
                .debug_selector(|| "connection-editor-spice-security".to_owned())
                .child(editor_section_group(
                    palette,
                    Some(t!("dialog.editorSections.security").into()),
                    None,
                    None,
                    body,
                ));
        }
        ConnectionEditorSection::Display => {
            let rows = editor_row_list(palette)
                .child(spice_toggle(
                    palette,
                    "spice-resize",
                    t!("spice.dynamicResolution").into(),
                    settings.dynamic_resolution,
                    ConnectionEditorToggle::SpiceDynamicResolution,
                    cx,
                ))
                .child(spice_toggle(
                    palette,
                    "spice-fit",
                    t!("spice.fitWindow").into(),
                    settings.fit_window,
                    ConnectionEditorToggle::SpiceFitWindow,
                    cx,
                ))
                .child(spice_toggle(
                    palette,
                    "spice-view-only",
                    t!("spice.viewOnly").into(),
                    settings.view_only,
                    ConnectionEditorToggle::SpiceViewOnly,
                    cx,
                ));
            content = content.child(editor_section_group(
                palette,
                Some(t!("dialog.editorSections.display").into()),
                None,
                None,
                rows,
            ));
        }
        ConnectionEditorSection::Session => {
            let mut rows = editor_row_list(palette);
            for (id, label, checked, flag) in [
                (
                    "spice-clipboard-send",
                    t!("spice.clipboardToGuest"),
                    settings.clipboard.can_send(),
                    ConnectionEditorToggle::SpiceClipboardToGuest,
                ),
                (
                    "spice-clipboard-receive",
                    t!("spice.clipboardFromGuest"),
                    settings.clipboard.can_receive(),
                    ConnectionEditorToggle::SpiceClipboardFromGuest,
                ),
                (
                    "spice-playback",
                    t!("spice.audioPlayback"),
                    settings.audio_playback,
                    ConnectionEditorToggle::SpiceAudio,
                ),
                (
                    "spice-files",
                    t!("spice.fileTransfer"),
                    settings.file_transfer,
                    ConnectionEditorToggle::SpiceFileTransfer,
                ),
            ] {
                rows = rows.child(spice_toggle(palette, id, label.into(), checked, flag, cx));
            }
            content = content.child(editor_section_group(
                palette,
                Some(t!("dialog.editorSections.session").into()),
                Some(t!("spice.agentHint").into()),
                None,
                div().flex().flex_col().gap_3().child(rows).child(
                    div()
                        .pt_2()
                        .border_t_1()
                        .border_color(rgba(palette.divider_border_rgba()))
                        .child(field(
                            t!("spice.reconnectAttempts").into(),
                            ConnectionEditorField::SpiceReconnectAttempts,
                            cx,
                        )),
                ),
            ));
        }
        _ => {}
    }
    content
}

fn spice_toggle(
    palette: crate::theme::ThemePalette,
    id: &'static str,
    label: SharedString,
    checked: bool,
    flag: ConnectionEditorToggle,
    cx: &mut Context<NyaTermApp>,
) -> impl IntoElement {
    editor_toggle_row(
        palette,
        id,
        label,
        None,
        None,
        checked,
        true,
        cx.listener(move |this, _, _, cx| {
            this.toggle_connection_editor_flag(flag, cx);
        }),
    )
}
