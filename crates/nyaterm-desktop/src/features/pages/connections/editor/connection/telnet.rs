use crate::models::ConnectionEditorSection;
use nyaterm_i18n::t;

use gpui::{
    Context, IntoElement, SharedString, div,
    prelude::{FluentBuilder, InteractiveElement, ParentElement, Styled},
    px, rgb, rgba,
};

use crate::features::{NyaTermApp, connections::ConnectionEditorToggle};
use crate::models::{ConnectionEditorField, ConnectionEditorSelect};

use super::super::super::list::{
    ConnectionEditorRenderContext, EditorCalloutTone, connection_editor_select, editor_callout,
    editor_field, editor_row_list, editor_section_group, editor_stepper_field, editor_toggle_row,
    required,
};

use super::{ConnectionEditorSectionContext, recording::connection_editor_recording_section};

#[expect(
    clippy::too_many_arguments,
    reason = "Keep the Telnet toggle helper aligned with shared editor row callbacks"
)]
fn telnet_toggle(
    palette: crate::theme::ThemePalette,
    id: &'static str,
    label: impl Into<SharedString>,
    description: impl Into<SharedString>,
    checked: bool,
    enabled: bool,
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
        enabled,
        cx.listener(move |this, _, _, cx| {
            this.toggle_connection_editor_flag(flag, cx);
        }),
    )
}

pub(super) fn connection_editor_telnet_section(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let content = match section.editor.section {
        ConnectionEditorSection::Basic => div()
            .flex()
            .flex_col()
            .gap_3()
            .child(telnet_basic(section, cx))
            .child(telnet_authentication(section, cx)),
        ConnectionEditorSection::Terminal => telnet_terminal(section, cx),
        ConnectionEditorSection::Network => telnet_network(section, cx),
        ConnectionEditorSection::Compatibility => telnet_compatibility(section, cx),
        ConnectionEditorSection::AutoLogin => telnet_auto_login(section, cx),
        _ => div(),
    };
    div()
        .debug_selector(|| "connection-editor-telnet-section".to_string())
        .flex()
        .flex_col()
        .gap_4()
        .child(content)
}

fn telnet_network(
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
        Some(t!("dialog.telnetNetworkRouteDescription").into()),
        None,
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
                                "connection-editor-telnet-proxy",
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
                                "connection-editor-telnet-jump",
                                t!("dialog.proxyJump"),
                                ConnectionEditorSelect::ProxyJump,
                            )),
                    ),
            )
            .child(editor_callout(
                palette,
                EditorCalloutTone::Info,
                t!("dialog.telnetNetworkPlaintextDescription"),
            )),
    ))
}

fn telnet_basic(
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

fn telnet_authentication(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(super::authentication::login_identity(section, cx))
        .child(super::authentication::password_authentication(section, cx))
}

fn telnet_terminal(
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
        .gap_4()
        .child(editor_section_group(
            palette,
            Some(t!("dialog.telnetInputBehavior").into()),
            None,
            None,
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .grid()
                        .grid_cols(if narrow { 1 } else { 2 })
                        .gap_3()
                        .child(connection_editor_select(
                            ConnectionEditorRenderContext {
                                palette,
                                fields,
                                cx,
                            },
                            "connection-editor-telnet-backspace",
                            t!("dialog.backspaceMode"),
                            ConnectionEditorSelect::Backspace,
                        ))
                        .child(connection_editor_select(
                            ConnectionEditorRenderContext {
                                palette,
                                fields,
                                cx,
                            },
                            "connection-editor-telnet-enter-mode",
                            t!("dialog.telnetEnterMode"),
                            ConnectionEditorSelect::TelnetEnterMode,
                        )),
                )
                .child(connection_editor_select(
                    ConnectionEditorRenderContext {
                        palette,
                        fields,
                        cx,
                    },
                    "connection-editor-telnet-encoding",
                    t!("connection.encoding"),
                    ConnectionEditorSelect::Encoding,
                )),
        ))
        .child(connection_editor_recording_section(section, cx))
}

fn telnet_compatibility(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let ConnectionEditorSectionContext {
        palette,
        editor,
        fields,
        ..
    } = section;
    let transport_group = editor_section_group(
        palette,
        Some(t!("dialog.sectionTransferMode").into()),
        None,
        None,
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(telnet_toggle(
                palette,
                "connection-telnet-raw-tcp",
                t!("dialog.telnetRawTcpCli"),
                t!("dialog.telnetRawTcpCliDesc"),
                editor.raw_tcp_cli,
                true,
                ConnectionEditorToggle::RawTcp,
                cx,
            ))
            .child(
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(rgba(palette.divider_border_rgba()))
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .opacity(if editor.raw_tcp_cli { 0.55 } else { 1.0 })
                    .child(editor_stepper_field(
                        palette,
                        t!("dialog.telnetKeepAliveInterval"),
                        ConnectionEditorField::TelnetKeepAliveInterval,
                        fields,
                        cx,
                    ))
                    .child(
                        nyaterm_ui::presentation::forms::caption_with_help(
                            palette,
                            "connection-telnet-keepalive-help",
                            t!("dialog.telnetKeepAliveIntervalHint"),
                            t!("dialog.telnetKeepAliveIntervalDesc"),
                        )
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_muted)),
                    ),
            ),
    );

    let negotiation_rows = editor_row_list(palette)
        .child(telnet_toggle(
            palette,
            "connection-telnet-local-echo",
            t!("dialog.telnetLocalEcho"),
            t!("dialog.telnetLocalEchoDesc"),
            editor.local_echo,
            true,
            ConnectionEditorToggle::LocalEcho,
            cx,
        ))
        .child(telnet_toggle(
            palette,
            "connection-telnet-local-line-edit",
            t!("dialog.telnetLocalLineEdit"),
            t!("dialog.telnetLocalLineEditDesc"),
            editor.local_line_edit,
            true,
            ConnectionEditorToggle::LocalLineEdit,
            cx,
        ))
        .child(telnet_toggle(
            palette,
            "connection-telnet-force-character",
            t!("dialog.telnetForceCharAtATime"),
            t!("dialog.telnetForceCharAtATimeDesc"),
            editor.force_character_at_a_time,
            true,
            ConnectionEditorToggle::ForceCharacterAtATime,
            cx,
        ))
        .child(telnet_toggle(
            palette,
            "connection-telnet-send-naws",
            t!("dialog.telnetSendNaws"),
            t!("dialog.telnetSendNawsDesc"),
            editor.send_naws,
            !editor.raw_tcp_cli,
            ConnectionEditorToggle::SendNaws,
            cx,
        ))
        .child(telnet_toggle(
            palette,
            "connection-telnet-send-sga",
            t!("dialog.telnetSendSga"),
            t!("dialog.telnetSendSgaDesc"),
            editor.send_sga,
            !editor.raw_tcp_cli,
            ConnectionEditorToggle::SendSga,
            cx,
        ));

    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(transport_group)
        .child(editor_section_group(
            palette,
            Some(t!("dialog.sectionBehaviorCompatibility").into()),
            None,
            None,
            negotiation_rows,
        ))
}

fn telnet_auto_login(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let ConnectionEditorSectionContext {
        palette,
        editor,
        fields,
        narrow,
        ..
    } = section;
    let toggles = editor_row_list(palette)
        .child(telnet_toggle(
            palette,
            "connection-telnet-auto-login-enabled",
            t!("dialog.enabled"),
            t!("dialog.telnetAutoLoginDesc"),
            editor.telnet_auto_login_enabled,
            true,
            ConnectionEditorToggle::TelnetAutoLoginEnabled,
            cx,
        ))
        .child(telnet_toggle(
            palette,
            "connection-telnet-auto-login-wake",
            t!("dialog.telnetAutoLoginWakeEnter"),
            t!("dialog.telnetAutoLoginWakeEnterDesc"),
            editor.telnet_auto_login_send_wake_enter,
            editor.telnet_auto_login_enabled,
            ConnectionEditorToggle::TelnetAutoLoginSendWakeEnter,
            cx,
        ));
    let trigger_group = editor_section_group(
        palette,
        Some(t!("dialog.telnetAutoLogin").into()),
        None,
        None,
        div().flex().flex_col().gap_3().child(toggles).child(
            div()
                .pt_2()
                .border_t_1()
                .border_color(rgba(palette.divider_border_rgba()))
                .grid()
                .grid_cols(if narrow { 1 } else { 2 })
                .gap_3()
                .child(editor_stepper_field(
                    palette,
                    t!("dialog.telnetAutoLoginTimeout"),
                    ConnectionEditorField::TelnetAutoLoginTimeout,
                    fields,
                    cx,
                ))
                .child(editor_stepper_field(
                    palette,
                    t!("dialog.telnetAutoLoginMaxRetries"),
                    ConnectionEditorField::TelnetAutoLoginMaxRetries,
                    fields,
                    cx,
                )),
        ),
    );
    let prompts_group = editor_section_group(
        palette,
        Some(t!("dialog.telnetAutoLoginPrompts").into()),
        None,
        None,
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(editor_field(
                palette,
                t!("dialog.telnetAutoLoginUsernamePrompt"),
                ConnectionEditorField::TelnetAutoLoginUsernamePrompt,
                fields,
                cx,
            ))
            .child(editor_field(
                palette,
                t!("dialog.telnetAutoLoginPasswordPrompt"),
                ConnectionEditorField::TelnetAutoLoginPasswordPrompt,
                fields,
                cx,
            ))
            .child(editor_field(
                palette,
                t!("dialog.telnetAutoLoginSuccessPrompt"),
                ConnectionEditorField::TelnetAutoLoginSuccessPrompt,
                fields,
                cx,
            ))
            .child(editor_field(
                palette,
                t!("dialog.telnetAutoLoginFailurePrompt"),
                ConnectionEditorField::TelnetAutoLoginFailurePrompt,
                fields,
                cx,
            )),
    );
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(trigger_group)
        .child(prompts_group)
}
