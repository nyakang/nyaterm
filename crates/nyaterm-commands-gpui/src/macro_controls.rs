use gpui::{
    AnyElement, App, ClickEvent, Div, FontWeight, SharedString, Window, div, prelude::*, px, rgb,
};
use nyaterm_core::terminal_macro::runner::PauseReason;
use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaInputShell, NyaScrollable as _, ThemePalette};
pub struct Recording {
    pub paused: bool,
    pub sensitive_next: bool,
    pub steps: usize,
}
pub struct Running {
    pub pause_reason: Option<PauseReason>,
    pub name: String,
    pub cursor: usize,
    pub total: usize,
}
#[derive(Clone, Copy)]
pub enum MacroAction {
    Pause,
    Sensitive,
    StopRecording,
    Skip,
    Stop,
    ShowRuns,
}
pub type MacroHandler = std::rc::Rc<dyn Fn(MacroAction, &mut App)>;

pub fn controls(
    palette: ThemePalette,
    recording: Option<Recording>,
    running: Option<Running>,
    running_scripts: usize,
    batch_active: bool,
    handler: MacroHandler,
) -> Div {
    let click = |action| {
        let handler = handler.clone();
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| handler(action, cx)
    };
    let mut bar = div()
        .max_w(px(760.))
        .flex()
        .flex_col()
        .gap_1()
        .text_xs()
        .bg(rgb(palette.surface))
        .border_1()
        .border_color(rgb(palette.border))
        .rounded(radius::CARD)
        .shadow_md()
        .p_2();
    if let Some(recording) = recording {
        let paused = recording.paused;
        let sensitive_next = recording.sensitive_next;
        bar = bar.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().size(px(7.)).rounded_full().bg(rgb(palette.danger)))
                .child(format!(
                    "{} · {}",
                    t!("automation.recording"),
                    recording.steps
                ))
                .child(
                    button(
                        "macro-record-pause",
                        if paused {
                            t!("macro.resume")
                        } else {
                            t!("macro.pause")
                        },
                    )
                    .variant(NyaButtonVariant::Ghost)
                    .on_click(click(MacroAction::Pause)),
                )
                .child(
                    button("macro-record-sensitive", t!("macro.sensitiveNext"))
                        .variant(NyaButtonVariant::Ghost)
                        .selected(sensitive_next)
                        .on_click(click(MacroAction::Sensitive)),
                )
                .child(
                    button("macro-record-stop", t!("macro.stop"))
                        .variant(NyaButtonVariant::Danger)
                        .on_click(click(MacroAction::StopRecording)),
                ),
        );
    } else if let Some(run) = running {
        let paused = run.pause_reason.is_some();
        bar = bar.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().max_w(px(250.)).truncate().child(format!(
                    "{} · {}/{}",
                    run.name,
                    run.cursor + 1,
                    run.total
                )))
                .child(
                    button(
                        "macro-run-pause",
                        if paused {
                            t!("macro.resume")
                        } else {
                            t!("macro.pause")
                        },
                    )
                    .variant(NyaButtonVariant::Ghost)
                    .on_click(click(MacroAction::Pause)),
                )
                .child(
                    button("macro-run-skip", t!("macro.skipWait"))
                        .variant(NyaButtonVariant::Ghost)
                        .on_click(click(MacroAction::Skip)),
                )
                .child(
                    button("macro-run-stop", t!("macro.stop"))
                        .variant(NyaButtonVariant::Danger)
                        .on_click(click(MacroAction::Stop)),
                ),
        );
        if paused {
            let label = match run.pause_reason {
                Some(PauseReason::Timeout) => t!("macro.timeout").into_owned(),
                Some(PauseReason::ExitStatus(code)) => {
                    format!("{}: {code}", t!("macro.exitStatus"))
                }
                _ => t!("macro.paused").into_owned(),
            };
            bar = bar.child(div().text_color(rgb(palette.warning)).child(label));
        }
    }
    if running_scripts > 0 || batch_active {
        bar = bar.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(t!("automation.activeScripts", count = running_scripts))
                .child(
                    button("automation-active-runs", t!("script.runs"))
                        .variant(NyaButtonVariant::Ghost)
                        .on_click(click(MacroAction::ShowRuns)),
                ),
        );
    }
    bar
}
pub fn button(id: impl Into<SharedString>, label: impl Into<SharedString>) -> NyaButton {
    NyaButton::new(id, label).height(px(32.))
}

pub fn field_label(palette: ThemePalette, label: impl Into<SharedString>) -> Div {
    div()
        .text_xs()
        .text_color(rgb(palette.text_muted))
        .child(label.into())
}

pub fn footer(palette: ThemePalette) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap_2()
        .px_4()
        .py_3()
        .border_t_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.surface))
}

pub fn variable_prompt(
    palette: ThemePalette,
    name: SharedString,
    status: SharedString,
    parameters: impl Iterator<Item = (String, NyaInputShell)>,
    cancel: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    run: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let mut fields = div()
        .w_full()
        .max_w(px(600.))
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .text_lg()
                .font_weight(FontWeight::SEMIBOLD)
                .child(name),
        )
        .child(
            div()
                .text_sm()
                .text_color(rgb(palette.text_muted))
                .child(t!("automation.variablesHelp")),
        );
    for (name, input) in parameters {
        fields = fields.child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(field_label(palette, name))
                .child(input),
        );
    }
    div()
        .size_full()
        .min_h_0()
        .flex()
        .flex_col()
        .child(
            div()
                .id("macro-variable-fields")
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .child(div().p_6().flex().justify_center().child(fields)),
        )
        .child(
            footer(palette)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .text_color(rgb(palette.warning))
                        .child(status),
                )
                .child(
                    button("macro-variable-cancel", t!("macro.cancel"))
                        .variant(NyaButtonVariant::Ghost)
                        .on_click(cancel),
                )
                .child(
                    button("macro-variable-run", t!("macro.run"))
                        .variant(NyaButtonVariant::Primary)
                        .icon("icons/play.svg")
                        .on_click(run),
                ),
        )
        .into_any_element()
}
