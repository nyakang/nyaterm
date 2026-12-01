use super::super::super::list::editor_field;
use super::ConnectionEditorSectionContext;
use crate::features::NyaTermApp;
use crate::models::ConnectionEditorField;
use gpui::{
    Context, div,
    prelude::{ParentElement, Styled},
};
use rust_i18n::t;

pub(super) fn settings(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let mut panel = div().flex().flex_col().gap_3();
    for (key, field) in [
        ("et.serverPath", ConnectionEditorField::EtServerPath),
        ("et.tcpHost", ConnectionEditorField::EtTcpHost),
        ("et.tcpPort", ConnectionEditorField::EtTcpPort),
    ] {
        panel = panel.child(editor_field(
            section.palette,
            t!(key),
            field,
            section.fields,
            cx,
        ));
    }
    panel.child(div().text_xs().child(t!("et.routing")))
}

pub(super) fn terminal(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    use super::super::super::list::{
        ConnectionEditorRenderContext, connection_editor_select, editor_switch_row,
    };
    use crate::features::connections::ConnectionEditorToggle;
    use crate::models::ConnectionEditorSelect;
    let mut panel = div()
        .flex()
        .flex_col()
        .gap_3()
        .child(t!("et.terminal"))
        .child(connection_editor_select(
            ConnectionEditorRenderContext {
                palette: section.palette,
                fields: section.fields,
                cx,
            },
            "et-encoding",
            t!("connection.encoding"),
            ConnectionEditorSelect::Encoding,
        ))
        .child(connection_editor_select(
            ConnectionEditorRenderContext {
                palette: section.palette,
                fields: section.fields,
                cx,
            },
            "et-backspace",
            t!("dialog.backspaceMode"),
            ConnectionEditorSelect::Backspace,
        ))
        .child(editor_switch_row(
            section.palette,
            "et-dynamic-title",
            t!("dialog.dynamicTabTitle"),
            section.editor.dynamic_tab_title,
            cx.listener(|app, _, _, cx| {
                app.toggle_connection_editor_flag(ConnectionEditorToggle::DynamicTabTitle, cx)
            }),
        ))
        .child(super::recording::connection_editor_recording_section(
            section, cx,
        ));
    if section.editor.defaults_mode {
        panel = panel.child(settings(section, cx));
    }
    panel
}
