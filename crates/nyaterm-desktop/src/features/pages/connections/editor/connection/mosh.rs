use super::super::super::list::{
    ConnectionEditorRenderContext, connection_editor_select, editor_field, editor_section_group,
    editor_toggle_row,
};
use super::ConnectionEditorSectionContext;
use crate::features::{NyaTermApp, connections::ConnectionEditorToggle};
use crate::models::{ConnectionEditorField, ConnectionEditorSelect};
use gpui::{
    Context, IntoElement, div,
    prelude::{ParentElement, Styled},
    rgb, rgba,
};
use nyaterm_core::mosh::MoshPrediction;
use nyaterm_ui::{NyaTabItem, NyaTabs};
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
            t!("mosh.serverPath"),
            ConnectionEditorField::MoshServerPath,
            section.fields,
            cx,
        ))
        .child(editor_field(
            palette,
            t!("mosh.udpHost"),
            ConnectionEditorField::MoshUdpHost,
            section.fields,
            cx,
        ))
        .child(
            div()
                .grid()
                .grid_cols(if section.narrow { 1 } else { 2 })
                .gap_3()
                .child(editor_field(
                    palette,
                    t!("mosh.portStart"),
                    ConnectionEditorField::MoshPortStart,
                    section.fields,
                    cx,
                ))
                .child(editor_field(
                    palette,
                    t!("mosh.portEnd"),
                    ConnectionEditorField::MoshPortEnd,
                    section.fields,
                    cx,
                )),
        )
        .child(
            div()
                .text_xs()
                .text_color(rgb(palette.text_muted))
                .child(t!("mosh.routing")),
        )
        .child(
            div()
                .pt_2()
                .border_t_1()
                .border_color(rgba(palette.divider_border_rgba()))
                .flex()
                .flex_col()
                .gap_1p5()
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("mosh.prediction")),
                )
                .child(
                    NyaTabs::new("mosh-prediction")
                        .items([
                            NyaTabItem::new(t!("mosh.adaptive")),
                            NyaTabItem::new(t!("mosh.always")),
                            NyaTabItem::new(t!("mosh.never")),
                        ])
                        .selected_index(match section.editor.mosh.prediction {
                            MoshPrediction::Adaptive => 0,
                            MoshPrediction::Always => 1,
                            MoshPrediction::Never => 2,
                        })
                        .on_select(cx.listener(|app, index, _, cx| {
                            app.connection_state.set_mosh_prediction(match *index {
                                1 => MoshPrediction::Always,
                                2 => MoshPrediction::Never,
                                _ => MoshPrediction::Adaptive,
                            });
                            cx.notify();
                        }))
                        .into_any_element(),
                ),
        );
    editor_section_group(palette, Some("Mosh".into()), None, None, body)
}

pub(super) fn terminal(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let palette = section.palette;
    let terminal_group = editor_section_group(
        palette,
        Some(t!("dialog.encodingSettings").into()),
        Some(t!("mosh.terminal").into()),
        None,
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(connection_editor_select(
                ConnectionEditorRenderContext {
                    palette,
                    fields: section.fields,
                    cx,
                },
                "mosh-backspace",
                t!("dialog.backspaceMode"),
                ConnectionEditorSelect::Backspace,
            ))
            .child(
                div()
                    .pt_1()
                    .border_t_1()
                    .border_color(rgba(palette.divider_border_rgba()))
                    .child(editor_toggle_row(
                        palette,
                        "mosh-dynamic-title",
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
