use crate::models::ConnectionEditorSection;
use nyaterm_i18n::t;

use gpui::{
    Context, IntoElement, SharedString, div,
    prelude::{FluentBuilder, InteractiveElement, ParentElement, Styled},
    px, rgba,
};

use crate::features::{NyaTermApp, connections::ConnectionEditorToggle};
use crate::models::{ConnectionEditorField, ConnectionEditorSelect};

use super::super::super::list::{
    ConnectionEditorRenderContext, EditorCalloutTone, connection_editor_select, editor_callout,
    editor_field, editor_row_list, editor_section_group, editor_stepper_field, editor_toggle_row,
    required,
};
use super::ConnectionEditorSectionContext;

fn vnc_toggle(
    palette: crate::theme::ThemePalette,
    id: &'static str,
    label: impl Into<SharedString>,
    description: impl Into<SharedString>,
    checked: bool,
    flag: ConnectionEditorToggle,
    cx: &mut Context<NyaTermApp>,
) -> impl IntoElement {
    editor_toggle_row(
        palette,
        id,
        label,
        Some(description.into()),
        None,
        checked,
        true,
        cx.listener(move |this, _, _, cx| {
            this.toggle_connection_editor_flag(flag, cx);
        }),
    )
}

pub(super) fn connection_editor_vnc_section(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let content = match section.editor.section {
        ConnectionEditorSection::Basic => div()
            .flex()
            .flex_col()
            .gap_3()
            .child(vnc_basic(section, cx))
            .child(vnc_authentication(section, cx)),
        ConnectionEditorSection::Network => vnc_network(section, cx),
        ConnectionEditorSection::Display => vnc_display(section, cx),
        ConnectionEditorSection::Security => vnc_security(section, cx),
        ConnectionEditorSection::Session => vnc_session(section, cx),
        _ => div(),
    };
    div()
        .debug_selector(|| "connection-editor-vnc-section".to_string())
        .flex()
        .flex_col()
        .gap_4()
        .child(content)
}

fn vnc_basic(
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

fn vnc_authentication(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let ConnectionEditorSectionContext {
        palette, fields, ..
    } = section;
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(super::authentication::password_authentication(section, cx))
        .child(editor_field(
            palette,
            t!("credentialManager.usernameOptionalLabel"),
            ConnectionEditorField::Username,
            fields,
            cx,
        ))
}

fn vnc_network(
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
                        "connection-editor-vnc-proxy",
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
                        "connection-editor-vnc-jump",
                        t!("dialog.proxyJump"),
                        ConnectionEditorSelect::ProxyJump,
                    )),
            ),
    ))
}

fn vnc_display(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let ConnectionEditorSectionContext {
        palette, fields, ..
    } = section;
    div().flex().flex_col().gap_4().child(editor_section_group(
        palette,
        Some(t!("dialog.editorSections.display").into()),
        None,
        None,
        connection_editor_select(
            ConnectionEditorRenderContext {
                palette,
                fields,
                cx,
            },
            "connection-editor-vnc-scale-mode",
            t!("dialog.vncScaleMode"),
            ConnectionEditorSelect::VncScaleMode,
        ),
    ))
}

fn vnc_security(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let ConnectionEditorSectionContext {
        palette,
        editor,
        fields,
        ..
    } = section;
    div().flex().flex_col().gap_4().child(editor_section_group(
        palette,
        Some(t!("dialog.editorSections.security").into()),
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
                "connection-editor-vnc-security-mode",
                t!("dialog.vncSecurityMode"),
                ConnectionEditorSelect::VncSecurityMode,
            ))
            .when(editor.vnc_security.mode == "none", |this| {
                this.child(editor_callout(
                    palette,
                    EditorCalloutTone::Warning,
                    t!("dialog.vncUnencryptedWarning"),
                ))
            }),
    ))
}

fn vnc_session(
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
        .child(vnc_toggle(
            palette,
            "connection-vnc-clipboard",
            t!("dialog.vncClipboard"),
            t!("dialog.vncClipboardDesc"),
            editor.vnc_clipboard.enabled,
            ConnectionEditorToggle::VncClipboard,
            cx,
        ))
        .child(vnc_toggle(
            palette,
            "connection-vnc-shared",
            t!("dialog.vncSharedSession"),
            t!("dialog.vncSharedSessionDesc"),
            editor.vnc_shared,
            ConnectionEditorToggle::VncShared,
            cx,
        ))
        .child(vnc_toggle(
            palette,
            "connection-vnc-view-only",
            t!("dialog.vncViewOnly"),
            t!("dialog.vncViewOnlyDesc"),
            editor.vnc_view_only,
            ConnectionEditorToggle::VncViewOnly,
            cx,
        ))
        .child(vnc_toggle(
            palette,
            "connection-vnc-reconnect",
            t!("dialog.vncReconnect"),
            t!("dialog.vncReconnectDesc"),
            editor.vnc_reconnect.enabled,
            ConnectionEditorToggle::VncReconnect,
            cx,
        ));
    div().flex().flex_col().gap_4().child(editor_section_group(
        palette,
        Some(t!("dialog.editorSections.session").into()),
        None,
        None,
        div().flex().flex_col().gap_3().child(toggles).child(
            div()
                .pt_2()
                .border_t_1()
                .border_color(rgba(palette.divider_border_rgba()))
                .child(editor_stepper_field(
                    palette,
                    t!("dialog.vncReconnectAttempts"),
                    ConnectionEditorField::VncReconnectAttempts,
                    fields,
                    cx,
                )),
        ),
    ))
}
