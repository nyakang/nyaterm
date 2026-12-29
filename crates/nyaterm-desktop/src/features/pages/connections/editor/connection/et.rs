use super::super::super::list::{
    ConnectionEditorRenderContext, connection_editor_select, editor_field, editor_section_group,
    editor_toggle_row,
};
use super::ConnectionEditorSectionContext;
use crate::features::{NyaTermApp, connections::ConnectionEditorToggle};
use crate::models::{ConnectionEditorField, ConnectionEditorSelect};
use gpui::{
    Context, div,
    prelude::{FluentBuilder, ParentElement, Styled},
    px, rgb, rgba,
};
use rust_i18n::t;

pub(super) fn settings(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let palette = section.palette;
    let body = div()
        .flex()
        .flex_col()
        .gap_3()
        .child(editor_field(
            palette,
            t!("et.serverPath"),
            ConnectionEditorField::EtServerPath,
            section.fields,
            cx,
        ))
        .child(
            div()
                .flex()
                .when(section.narrow, |this| this.flex_col())
                .gap_3()
                .child(div().min_w_0().flex_1().child(editor_field(
                    palette,
                    t!("et.tcpHost"),
                    ConnectionEditorField::EtTcpHost,
                    section.fields,
                    cx,
                )))
                .child(
                    div()
                        .when(!section.narrow, |this| this.w(px(150.)).flex_none())
                        .when(section.narrow, |this| this.w_full())
                        .child(editor_field(
                            palette,
                            t!("et.tcpPort"),
                            ConnectionEditorField::EtTcpPort,
                            section.fields,
                            cx,
                        )),
                ),
        )
        .child(
            div()
                .text_xs()
                .text_color(rgb(palette.text_muted))
                .child(t!("et.routing")),
        );
    editor_section_group(palette, Some("ET".into()), None, None, body)
}

pub(super) fn terminal(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let palette = section.palette;
    let terminal_group = editor_section_group(
        palette,
        Some(t!("dialog.encodingSettings").into()),
        Some(t!("et.terminal").into()),
        None,
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .grid()
                    .grid_cols(if section.narrow { 1 } else { 2 })
                    .gap_3()
                    .child(connection_editor_select(
                        ConnectionEditorRenderContext {
                            palette,
                            fields: section.fields,
                            cx,
                        },
                        "et-encoding",
                        t!("connection.encoding"),
                        ConnectionEditorSelect::Encoding,
                    ))
                    .child(connection_editor_select(
                        ConnectionEditorRenderContext {
                            palette,
                            fields: section.fields,
                            cx,
                        },
                        "et-backspace",
                        t!("dialog.backspaceMode"),
                        ConnectionEditorSelect::Backspace,
                    )),
            )
            .child(
                div()
                    .pt_1()
                    .border_t_1()
                    .border_color(rgba(palette.divider_border_rgba()))
                    .child(editor_toggle_row(
                        palette,
                        "et-dynamic-title",
                        t!("dialog.dynamicTabTitle"),
                        Some(t!("dialog.dynamicTabTitleDesc").into()),
                        None,
                        section.editor.dynamic_tab_title,
                        true,
                        cx.listener(|app, _, _, cx| {
                            app.toggle_connection_editor_flag(
                                ConnectionEditorToggle::DynamicTabTitle,
                                cx,
                            )
                        }),
                    )),
            ),
    );
    let mut panel = div()
        .flex()
        .flex_col()
        .gap_4()
        .child(terminal_group)
        .child(super::recording::connection_editor_recording_section(
            section, cx,
        ));
    if section.editor.defaults_mode {
        panel = panel.child(settings(section, cx));
    }
    panel
}
