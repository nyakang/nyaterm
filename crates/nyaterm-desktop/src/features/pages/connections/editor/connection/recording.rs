use nyaterm_i18n::t;

use gpui::{
    Context, div,
    prelude::{FluentBuilder, ParentElement, Styled},
    rgba,
};

use crate::features::{NyaTermApp, connections::ConnectionEditorToggle};
use crate::models::ConnectionEditorSelect;

use super::super::super::list::{
    ConnectionEditorRenderContext, connection_editor_select, editor_row_list, editor_section_group,
    editor_toggle_row,
};
use super::ConnectionEditorSectionContext;

pub(super) fn connection_editor_recording_section(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let ConnectionEditorSectionContext {
        palette,
        editor,
        fields,
        ..
    } = section;
    let use_global = editor.recording.is_none();
    let auto_start = editor
        .recording
        .as_ref()
        .and_then(|settings| settings.auto_start)
        .unwrap_or(false);

    let mut rows = editor_row_list(palette).child(editor_toggle_row(
        palette,
        "connection-recording-use-global",
        t!("dialog.recordingUseGlobal"),
        None,
        None,
        use_global,
        true,
        cx.listener(|this, _, _, cx| {
            this.toggle_connection_editor_flag(ConnectionEditorToggle::RecordingUseGlobal, cx);
        }),
    ));
    if !use_global {
        rows = rows.child(editor_toggle_row(
            palette,
            "connection-recording-auto-start",
            t!("dialog.recordingAutoStart"),
            Some(t!("dialog.recordingAutoStartDesc").into()),
            None,
            auto_start,
            true,
            cx.listener(|this, _, _, cx| {
                this.toggle_connection_editor_flag(ConnectionEditorToggle::RecordingAutoStart, cx);
            }),
        ));
    }

    editor_section_group(
        palette,
        Some(t!("dialog.connectionRecording").into()),
        Some(t!("dialog.connectionRecordingDesc").into()),
        None,
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(rows)
            .when(!use_global, |this| {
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
                            "connection-editor-recording-mode",
                            t!("dialog.recordingMode"),
                            ConnectionEditorSelect::RecordingMode,
                        )),
                )
            }),
    )
}
