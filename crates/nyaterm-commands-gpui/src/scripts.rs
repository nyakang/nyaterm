pub mod targets;

use gpui::{AnyElement, App, ClickEvent, Entity, IntoElement, Window, div, prelude::*, px, rgb};
use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaDocumentEditor, NyaDocumentEditorState, NyaScrollable,
    ThemePalette,
};
use std::rc::Rc;
#[derive(Clone, Copy)]
pub enum ScriptAction {
    Library,
    Check,
    Run,
    Save,
    Cancel,
    Submit,
    Select(u64),
}
pub type Handler = Rc<dyn Fn(ScriptAction, &mut App)>;
fn click(
    handler: &Handler,
    action: ScriptAction,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + use<> {
    let handler = handler.clone();
    move |_, _, cx| handler(action, cx)
}
pub struct Diagnostic {
    pub line: usize,
    pub column: usize,
    pub warning: bool,
    pub message: String,
}
pub struct EditorPresentation {
    pub name_input: AnyElement,
    pub category_select: AnyElement,
    pub description_input: AnyElement,
    pub name_empty: bool,
    pub source: Entity<NyaDocumentEditorState>,
    pub line: usize,
    pub column: usize,
    pub dirty: bool,
    pub saving: bool,
    pub status: String,
    pub diagnostics: Vec<Diagnostic>,
}
pub fn editor(palette: ThemePalette, model: EditorPresentation, handler: Handler) -> AnyElement {
    let EditorPresentation {
        name_input,
        category_select,
        description_input,
        name_empty,
        source,
        line,
        column,
        dirty,
        saving,
        status,
        diagnostics,
    } = model;
    div()
        .size_full()
        .flex()
        .flex_col()
        .min_h_0()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .p_4()
                .flex_shrink_0()
                .child(
                    div()
                        .flex()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(palette.text_muted))
                                        .child(t!("macro.name")),
                                )
                                .child(name_input),
                        )
                        .child(
                            div()
                                .w(px(220.))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(palette.text_muted))
                                        .child(t!("automation.category")),
                                )
                                .child(category_select),
                        ),
                )
                .child(description_input),
        )
        .child(
            div()
                .mx_4()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .flex()
                .flex_col()
                .border_1()
                .border_color(rgb(palette.border))
                .rounded(radius::CONTROL)
                .overflow_hidden()
                .child(
                    div()
                        .h(px(34.))
                        .px_3()
                        .flex()
                        .items_center()
                        .gap_2()
                        .flex_shrink_0()
                        .bg(rgb(palette.surface))
                        .border_b_1()
                        .border_color(rgb(palette.border))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child("NyaScript"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(palette.text_muted))
                                .child(t!("automation.scriptSource")),
                        )
                        .child(div().flex_1())
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(palette.text_muted))
                                .child(format!("{} {line}:{column}", t!("script.line"))),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .child(NyaDocumentEditor::new(&source)),
                ),
        )
        .when(!diagnostics.is_empty(), |view| {
            view.child(
                div()
                    .id("script-diagnostics")
                    .mx_4()
                    .mt_2()
                    .max_h(px(100.))
                    .overflow_y_scrollbar()
                    .child(div().flex().flex_col().gap_1().text_xs().children(
                        diagnostics.into_iter().enumerate().map(|(index, d)| {
                            let source = source.clone();
                            let warning = d.warning;
                            NyaButton::new(
                                format!("script-diagnostic-{index}"),
                                format!(
                                    "{} · {}:{}  {}",
                                    if warning {
                                        t!("script.warning")
                                    } else {
                                        t!("script.error")
                                    },
                                    d.line,
                                    d.column,
                                    d.message
                                ),
                            )
                            .variant(NyaButtonVariant::Ghost)
                            .rich_label(
                                div()
                                    .text_color(rgb(if warning {
                                        palette.warning
                                    } else {
                                        palette.danger
                                    }))
                                    .child(format!("{}:{}  {}", d.line, d.column, d.message)),
                            )
                            .label_left()
                            .full_width()
                            .on_click(move |_, window, cx| {
                                source.update(cx, |source, cx| {
                                    source.reveal_location(d.line, d.column, window, cx)
                                })
                            })
                        }),
                    )),
            )
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .p_4()
                .flex_shrink_0()
                .child(
                    NyaButton::new("script-back", t!("macro.back"))
                        .icon("icons/fe/arrow-left.svg")
                        .variant(NyaButtonVariant::Ghost)
                        .on_click(click(&handler, ScriptAction::Library)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_xs().text_color(rgb(palette.text_muted)).child(
                            if dirty {
                                t!("script.unsaved")
                            } else {
                                t!("automation.saved")
                            },
                        ))
                        .when(!status.is_empty(), |view| {
                            view.child(div().text_xs().truncate().child(status))
                        }),
                )
                .child(
                    NyaButton::new("script-check", t!("script.check"))
                        .icon("icons/check.svg")
                        .variant(NyaButtonVariant::Ghost)
                        .on_click(click(&handler, ScriptAction::Check)),
                )
                .child(
                    NyaButton::new("script-run", t!("macro.run"))
                        .icon("icons/play.svg")
                        .disabled(name_empty)
                        .on_click(click(&handler, ScriptAction::Run)),
                )
                .child(
                    NyaButton::new("script-save", t!("macro.save"))
                        .icon("icons/session/save.svg")
                        .variant(NyaButtonVariant::Primary)
                        .loading(saving)
                        .disabled(saving || name_empty)
                        .on_click(click(&handler, ScriptAction::Save)),
                ),
        )
        .into_any_element()
}

pub fn bindings(
    palette: ThemePalette,
    form: AnyElement,
    status: String,
    valid: bool,
    handler: Handler,
) -> AnyElement {
    div()
        .size_full()
        .flex()
        .flex_col()
        .min_h_0()
        .child(
            div()
                .id("script-bindings-content")
                .flex_1()
                .min_h_0()
                .p_5()
                .overflow_y_scrollbar()
                .child(form),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .p_4()
                .border_t_1()
                .border_color(rgb(palette.border))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(status),
                )
                .child(
                    NyaButton::new("script-bind-cancel", t!("macro.cancel"))
                        .variant(NyaButtonVariant::Ghost)
                        .on_click(click(&handler, ScriptAction::Cancel)),
                )
                .child(
                    NyaButton::new("script-bind-run", t!("macro.run"))
                        .icon("icons/play.svg")
                        .variant(NyaButtonVariant::Primary)
                        .disabled(!valid)
                        .on_click(click(&handler, ScriptAction::Submit)),
                ),
        )
        .into_any_element()
}

pub struct RunRow {
    pub id: u64,
    pub document_name: String,
    pub target_label: String,
    pub step: usize,
    pub status: String,
}
pub fn run_list(
    palette: ThemePalette,
    runs: impl Iterator<Item = RunRow>,
    selected: Option<u64>,
    handler: Handler,
) -> AnyElement {
    let mut rows = div().flex().flex_col().gap_1().p_2();
    for run in runs {
        let id = run.id;
        let active = selected == Some(id);
        let color = script_status_color(&run.status, palette);
        let label = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(run.document_name.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(color))
                            .child(script_status_label(&run.status)),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .truncate()
                    .child(run.target_label.clone()),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(palette.text_dimmed))
                    .child(format!("{} {}", t!("script.line"), run.step)),
            );
        rows = rows.child(
            NyaButton::new(format!("script-run-{id}"), run.document_name.clone())
                .rich_label(label)
                .full_width()
                .height(px(88.))
                .label_left()
                .variant(NyaButtonVariant::Ghost)
                .selected(active)
                .on_click(click(&handler, ScriptAction::Select(id))),
        );
    }
    div()
        .id("script-runs-list")
        .w(px(320.))
        .h_full()
        .flex_shrink_0()
        .border_r_1()
        .border_color(rgb(palette.border))
        .overflow_y_scrollbar()
        .child(rows)
        .into_any_element()
}
fn script_status_color(status: &str, palette: nyaterm_ui::ThemePalette) -> u32 {
    match status {
        "succeeded" => palette.success,
        "failed" | "compile_failed" => palette.danger,
        "paused" | "waiting" => palette.warning,
        "running" | "compiling" => palette.primary,
        _ => palette.text_muted,
    }
}

pub fn script_status_label(status: &str) -> String {
    match status {
        "compiling" => t!("script.checking").into_owned(),
        "running" => t!("script.running").into_owned(),
        "waiting" => t!("script.waiting").into_owned(),
        "paused" => t!("macro.paused").into_owned(),
        "succeeded" => t!("script.succeeded").into_owned(),
        "failed" | "compile_failed" => t!("script.failed").into_owned(),
        "cancelled" => t!("script.cancelled").into_owned(),
        _ => status.to_owned(),
    }
}
