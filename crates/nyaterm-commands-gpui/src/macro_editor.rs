//! Macro editor controls and viewport. The host owns input entities and save authorization.
use crate::macro_controls::{button, field_label, footer};
use gpui::{
    AnyElement, App, ClickEvent, FontWeight, IntoElement, UniformListScrollHandle, Window, div,
    prelude::*, px, rgb, uniform_list,
};
use nyaterm_core::terminal_macro::{
    DEFAULT_TIMEOUT_MS, MAX_STEPS, MacroKey, MacroStep, MacroTextMode, TerminalMacro,
    editor::{StepAction, StepEdit},
};
use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;
use nyaterm_ui::{
    NyaButtonVariant, NyaCheckbox, NyaDropdownMenu, NyaMenuItem, NyaScrollable as _, ThemePalette,
};
use std::{rc::Rc, sync::Arc};

pub enum EditorAction {
    Library,
    Save,
    Transition(StepAction),
    Edit(StepEdit),
}
pub type Handler = Rc<dyn Fn(EditorAction, &mut App)>;

fn click<F: Fn() -> EditorAction + 'static>(
    handler: &Handler,
    make: F,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + use<F> {
    let handler = handler.clone();
    move |_, _, cx| handler(make(), cx)
}

fn toggle(
    handler: &Handler,
    edit: fn(bool) -> StepEdit,
) -> impl Fn(&bool, &mut Window, &mut App) + use<> {
    let handler = handler.clone();
    move |checked, _, cx| handler(EditorAction::Edit(edit(*checked)), cx)
}

#[derive(Clone, Copy)]
enum StepKind {
    SendText,
    SendKey,
    WaitCommand,
    WaitText,
    Delay,
    RequestInput,
    PasteText,
}

impl StepKind {
    fn initial(self) -> MacroStep {
        match self {
            Self::SendText => MacroStep::SendText {
                text_mode: MacroTextMode::Template,
                text: String::new(),
                enter: true,
            },
            Self::SendKey => MacroStep::SendKey {
                key: MacroKey::Enter,
            },
            Self::WaitCommand => MacroStep::WaitCommand {
                timeout_ms: DEFAULT_TIMEOUT_MS,
            },
            Self::WaitText => MacroStep::WaitText {
                text_mode: MacroTextMode::Template,
                text: String::new(),
                timeout_ms: DEFAULT_TIMEOUT_MS,
            },
            Self::Delay => MacroStep::Delay { milliseconds: 1000 },
            Self::PasteText => MacroStep::PasteText {
                text_mode: MacroTextMode::Template,
                text: String::new(),
            },
            Self::RequestInput => MacroStep::RequestInput {
                prompt: t!("macro.input").into_owned(),
                sensitive: true,
                enter: true,
            },
        }
    }
}

pub const KEYS: &[MacroKey] = &[
    MacroKey::Enter,
    MacroKey::Tab,
    MacroKey::Escape,
    MacroKey::Backspace,
    MacroKey::Delete,
    MacroKey::Up,
    MacroKey::Down,
    MacroKey::Left,
    MacroKey::Right,
    MacroKey::Home,
    MacroKey::End,
    MacroKey::ControlC,
    MacroKey::ControlD,
];

pub fn key_label(key: MacroKey) -> &'static str {
    match key {
        MacroKey::ControlC => "Ctrl+C",
        MacroKey::ControlD => "Ctrl+D",
        _ => key.key_name(),
    }
}

fn step_title(step: &MacroStep) -> String {
    t!(match step {
        MacroStep::SendText { .. } => "macro.sendText",
        MacroStep::PasteText { .. } => "macro.pasteText",
        MacroStep::SendKey { .. } => "macro.sendKey",
        MacroStep::WaitCommand { .. } => "macro.waitCommand",
        MacroStep::WaitText { .. } => "macro.waitText",
        MacroStep::Delay { .. } => "macro.delay",
        MacroStep::RequestInput { .. } => "macro.requestInput",
    })
    .into_owned()
}

fn step_summary(step: &MacroStep) -> String {
    match step {
        MacroStep::SendText { text, enter, .. } => format!(
            "{}{}",
            nyaterm_core::truncate_preview(text, 60),
            if *enter { " ↵" } else { "" }
        ),
        MacroStep::PasteText { text, .. } | MacroStep::WaitText { text, .. } => {
            nyaterm_core::truncate_preview(text, 60)
        }
        MacroStep::SendKey { key } => key_label(*key).to_string(),
        MacroStep::WaitCommand { timeout_ms } => format!("{timeout_ms} ms"),
        MacroStep::Delay { milliseconds } => format!("{milliseconds} ms"),
        MacroStep::RequestInput { prompt, .. } => nyaterm_core::truncate_preview(prompt, 60),
    }
}

pub struct EditorView {
    pub name: AnyElement,
    pub category: AnyElement,
    pub description: AnyElement,
    pub shortcut: AnyElement,
    pub text: Option<AnyElement>,
    pub number: Option<AnyElement>,
    pub key_select: Option<AnyElement>,
    pub document: Arc<TerminalMacro>,
    pub selected: usize,
    pub step: Option<MacroStep>,
    pub step_invalid: bool,
    pub dirty: bool,
    pub busy: bool,
    pub status: String,
    pub scroll: UniformListScrollHandle,
}

pub fn editor(palette: ThemePalette, view: EditorView, handler: Handler) -> AnyElement {
    let EditorView {
        name,
        category,
        description,
        shortcut,
        text,
        number,
        key_select,
        document,
        selected,
        step,
        step_invalid,
        dirty,
        busy,
        status,
        scroll,
    } = view;
    let count = document.steps.len();
    let add = NyaDropdownMenu::new("macro-add-step")
        .label(t!("automation.addStep"))
        .icon("icons/plus.svg")
        .disabled(count >= MAX_STEPS)
        .items(
            [
                (StepKind::SendText, "macro.sendText"),
                (StepKind::SendKey, "macro.sendKey"),
                (StepKind::WaitCommand, "macro.waitCommand"),
                (StepKind::WaitText, "macro.waitText"),
                (StepKind::Delay, "macro.delay"),
                (StepKind::RequestInput, "macro.requestInput"),
                (StepKind::PasteText, "macro.pasteText"),
            ]
            .into_iter()
            .map(|(kind, label)| {
                NyaMenuItem::action(t!(label)).on_click(click(&handler, move || {
                    EditorAction::Transition(StepAction::Add(kind.initial()))
                }))
            }),
        );

    let rows = step_list(
        palette,
        document,
        selected,
        step.as_ref(),
        scroll,
        handler.clone(),
    );
    let mut detail = div().flex().flex_col().gap_4().p_4();
    if let Some(step) = step {
        detail = detail.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(step_title(&step)),
                )
                .child(
                    button("macro-step-up", "↑")
                        .tooltip(t!("automation.moveUp"))
                        .variant(NyaButtonVariant::Ghost)
                        .width(px(32.))
                        .disabled(selected == 0)
                        .on_click(click(&handler, move || {
                            EditorAction::Transition(StepAction::MoveUp(selected))
                        })),
                )
                .child(
                    button("macro-step-down", "↓")
                        .tooltip(t!("automation.moveDown"))
                        .variant(NyaButtonVariant::Ghost)
                        .width(px(32.))
                        .disabled(selected + 1 >= count)
                        .on_click(click(&handler, move || {
                            EditorAction::Transition(StepAction::MoveDown(selected))
                        })),
                )
                .child(
                    button("macro-step-delete", t!("macro.delete"))
                        .variant(NyaButtonVariant::Ghost)
                        .on_click(click(&handler, move || {
                            EditorAction::Transition(StepAction::Delete(selected))
                        })),
                ),
        );
        if let Some(input) = text {
            let caption = if matches!(step, MacroStep::RequestInput { .. }) {
                t!("automation.prompt")
            } else {
                t!("automation.text")
            };
            detail = detail.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(field_label(palette, caption))
                    .child(input),
            );
        }
        if let Some(number_input) = number {
            detail = detail.child(
                div()
                    .w(px(240.))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(field_label(
                        palette,
                        if matches!(step, MacroStep::Delay { .. }) {
                            t!("automation.delay")
                        } else {
                            t!("automation.timeout")
                        },
                    ))
                    .child(number_input),
            );
        }
        if let Some(select) = key_select {
            detail = detail.child(
                div()
                    .w(px(240.))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(field_label(palette, t!("automation.key")))
                    .child(select),
            );
        }
        if let MacroStep::SendText { enter, .. } | MacroStep::RequestInput { enter, .. } = step {
            detail = detail.child(
                NyaCheckbox::new("macro-step-enter")
                    .label(t!("macro.enter"))
                    .checked(enter)
                    .on_click(toggle(&handler, StepEdit::Enter)),
            );
        }
        if let MacroStep::RequestInput { sensitive, .. } = step {
            detail = detail.child(
                NyaCheckbox::new("macro-step-sensitive")
                    .label(t!("macro.sensitive"))
                    .checked(sensitive)
                    .on_click(toggle(&handler, StepEdit::Sensitive)),
            );
        }
        if let Some(mode) = step.text_mode() {
            detail = detail.child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2()
                    .p_3()
                    .rounded(radius::CONTROL)
                    .bg(rgb(palette.surface))
                    .child(
                        NyaCheckbox::new("macro-step-template")
                            .label(t!("macro.expandVariables"))
                            .checked(mode.is_template())
                            .on_click(toggle(&handler, |enabled| {
                                StepEdit::TextMode(if enabled {
                                    MacroTextMode::Template
                                } else {
                                    MacroTextMode::Literal
                                })
                            })),
                    )
                    .child(div().text_xs().text_color(rgb(palette.text_muted)).child(
                        if mode.is_template() {
                            t!("macro.variableHint")
                        } else {
                            t!("macro.literalHint")
                        },
                    ))
                    .child(
                        button("macro-extract-variable", t!("macro.extractVariable"))
                            .variant(NyaButtonVariant::Ghost)
                            .on_click(click(&handler, || {
                                EditorAction::Edit(StepEdit::ExtractVariable)
                            })),
                    ),
            );
        }
        if step_invalid {
            detail = detail.child(
                div()
                    .text_sm()
                    .text_color(rgb(palette.warning))
                    .child(t!("automation.stepInvalid")),
            );
        }
    } else {
        detail = detail.child(
            div()
                .py_6()
                .text_color(rgb(palette.text_muted))
                .child(t!("automation.selectStep")),
        );
    }
    div()
        .size_full()
        .min_h_0()
        .flex()
        .flex_col()
        .child(
            div()
                .debug_selector(|| "macro-editor-metadata".into())
                .flex_none()
                .flex()
                .flex_col()
                .gap_3()
                .p_4()
                .border_b_1()
                .border_color(rgb(palette.border))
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
                                .child(field_label(palette, t!("macro.name")))
                                .child(name),
                        )
                        .child(
                            div()
                                .w(px(220.))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(field_label(palette, t!("automation.category")))
                                .child(category),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(field_label(palette, t!("macro.description")))
                        .child(description),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(field_label(palette, "Shortcut"))
                        .child(shortcut),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(
                    div()
                        .w(px(260.))
                        .flex_none()
                        .flex()
                        .flex_col()
                        .min_h_0()
                        .bg(rgb(palette.surface))
                        .border_r_1()
                        .border_color(rgb(palette.border))
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap_2()
                                .p_3()
                                .child(
                                    div()
                                        .flex_1()
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(t!("automation.steps")),
                                )
                                .child(add),
                        )
                        .child(
                            div()
                                .debug_selector(|| "macro-step-list".into())
                                .flex_1()
                                .min_h_0()
                                .child(rows),
                        ),
                )
                .child(
                    div()
                        .debug_selector(|| "macro-step-details".into())
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .child(
                            div()
                                .id("macro-step-details")
                                .size_full()
                                .overflow_y_scrollbar()
                                .child(detail),
                        ),
                ),
        )
        .child(
            footer(palette)
                .debug_selector(|| "macro-editor-footer".into())
                .child(
                    button("macro-editor-back", t!("macro.back"))
                        .variant(NyaButtonVariant::Ghost)
                        .on_click(click(&handler, || EditorAction::Library)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(if !status.is_empty() {
                            status
                        } else if dirty {
                            t!("script.unsaved").into_owned()
                        } else {
                            String::new()
                        }),
                )
                .child(
                    button("macro-save", t!("macro.save"))
                        .variant(NyaButtonVariant::Primary)
                        .icon("icons/session/save.svg")
                        .disabled(busy)
                        .loading(busy)
                        .on_click(click(&handler, || EditorAction::Save)),
                ),
        )
        .into_any_element()
}

fn step_list(
    palette: ThemePalette,
    document: Arc<TerminalMacro>,
    selected: usize,
    step: Option<&MacroStep>,
    scroll: UniformListScrollHandle,
    handler: Handler,
) -> AnyElement {
    if document.steps.is_empty() {
        return div()
            .p_4()
            .text_sm()
            .text_color(rgb(palette.text_muted))
            .child(t!("automation.emptySteps"))
            .into_any_element();
    }
    let preview = |step: Option<&MacroStep>| {
        (
            step.map(step_title)
                .unwrap_or_else(|| t!("macro.unsupported").into_owned()),
            step.map(step_summary).unwrap_or_default(),
        )
    };
    let selected_preview = preview(step);
    let rows = uniform_list(
        "macro-step-list",
        document.steps.len(),
        move |range, _, _| {
            range
                .map(|index| {
                    #[cfg(test)]
                    tests::BUILT.with(|ids| ids.borrow_mut().push(index));
                    let (title, summary) = if index == selected {
                        selected_preview.clone()
                    } else {
                        preview(document.step_at(index).as_ref())
                    };
                    div().h(px(64.)).w_full().px_2().child(
                        button(
                            format!("macro-step-{index}"),
                            format!("{}. {title}", index + 1),
                        )
                        .variant(NyaButtonVariant::Ghost)
                        .selected(index == selected)
                        .full_width()
                        .label_left()
                        .height(px(60.))
                        .rich_label(
                            div()
                                .debug_selector(move || format!("macro-step-{index}"))
                                .w_full()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .w(px(22.))
                                        .flex_none()
                                        .text_xs()
                                        .text_color(rgb(palette.text_dimmed))
                                        .child((index + 1).to_string()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(div().truncate().text_sm().child(title))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_xs()
                                                .text_color(rgb(palette.text_muted))
                                                .child(summary),
                                        ),
                                ),
                        )
                        .on_click(click(&handler, move || {
                            EditorAction::Transition(StepAction::Select(index))
                        })),
                    )
                })
                .collect::<Vec<_>>()
        },
    )
    .size_full()
    .track_scroll(&scroll);
    div()
        .size_full()
        .relative()
        .py_2()
        .child(rows)
        .vertical_scrollbar(&scroll)
        .into_any_element()
}

#[cfg(test)]
mod tests {

    use super::step_list;
    use gpui::{
        Context, IntoElement, Render, ScrollStrategy, TestAppContext, UniformListScrollHandle,
        Window, div, prelude::*, px,
    };
    use nyaterm_core::terminal_macro::{MAX_STEPS, MacroStep, TerminalMacro};
    use std::sync::Arc;
    use std::{cell::RefCell, rc::Rc};

    thread_local! {
        pub(super) static BUILT: RefCell<Vec<usize>> = const {RefCell::new(Vec::new())};
    }

    struct Host {
        document: Arc<TerminalMacro>,
        scroll: UniformListScrollHandle,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(420.))
                .h(px(240.))
                .flex()
                .flex_col()
                .child(step_list(
                    nyaterm_ui::theme_palette("github-dark"),
                    self.document.clone(),
                    0,
                    self.document.step_at(0).as_ref(),
                    self.scroll.clone(),
                    Rc::new(|_, _| {}),
                ))
        }
    }

    #[test]
    fn macro_editor_only_builds_rows_in_the_viewport_and_measurement_sample() {
        let mut cx = TestAppContext::single();
        cx.update(|cx| {
            nyaterm_ui::init_components(cx);
            nyaterm_ui::apply_component_theme(
                nyaterm_ui::theme_palette("github-dark"),
                gpui::font("Inter"),
                px(14.),
                cx,
            );
        });
        let (host, ref mut cx) = cx.add_window_view(|_, _| {
            let mut document = TerminalMacro::new("test".into(), "test".into());
            document.steps = vec![MacroStep::Delay { milliseconds: 1 }.value(); MAX_STEPS];
            Host {
                document: Arc::new(document),
                scroll: UniformListScrollHandle::new(),
            }
        });
        for i in [0, MAX_STEPS / 2, MAX_STEPS - 1] {
            let id = host.update(cx, |host, cx| {
                host.scroll.scroll_to_item(i, ScrollStrategy::Top);
                cx.notify();
                i
            });
            BUILT.with(|ids| ids.borrow_mut().clear());
            cx.update(|window, cx| window.draw(cx).clear(cx));
            BUILT.with(|ids| {
                let ids = ids.borrow();
                assert!(ids.contains(&id));
                assert!(ids.len() < 16, "built {} of {MAX_STEPS} rows", ids.len());
            });
        }
    }
}
