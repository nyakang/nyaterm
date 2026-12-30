use gpui::{AnyElement, Context, FontWeight, IntoElement, div, prelude::*, px, rgb};
use nyaterm_core::terminal_macro::{MAX_STEPS, MAX_WAIT_MS, MacroStep};
use nyaterm_i18n::t;
use nyaterm_ui::{
    NyaButtonVariant, NyaCheckbox, NyaDropdownMenu, NyaMenuItem, NyaNumberInputOptions,
    NyaScrollable as _, NyaSelectOption,
};

use super::interaction::{KEYS, key_label, step_summary, step_title};
use super::{button, field_label, footer};
use crate::features::{NyaTermApp, text_inputs::TextInputSetup};

impl NyaTermApp {
    pub(in crate::features) fn macro_editor_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.theme_palette();
        let Some(editor) = self.commands.macros.editor.as_ref() else {
            return div().into_any_element();
        };
        let document = editor.document.clone();
        let selected = editor.selected;
        let step = editor.displayed_step();
        let number = editor.displayed_number();
        let step_invalid = editor.step_draft_is_invalid();
        let dirty = self.macro_editor_is_dirty();
        let status = self.commands.macros.status.clone();
        let name = self
            .text_input_box(
                "macro.name",
                &document.name,
                TextInputSetup::placeholder(t!("macro.name")),
                cx,
            )
            .height(px(32.));
        let description = self
            .text_input_box(
                "macro.description",
                &document.description,
                TextInputSetup::placeholder(t!("automation.descriptionPlaceholder")),
                cx,
            )
            .height(px(32.));
        let shortcut = self
            .text_input_box(
                "macro.shortcut",
                document.shortcut.as_deref().unwrap_or_default(),
                TextInputSetup::placeholder("Ctrl+Alt+1, Ctrl+Alt+2"),
                cx,
            )
            .height(px(32.));
        let category = self.form_select_control(
            "macro.category",
            std::iter::once(NyaSelectOption::new(
                "uncategorized",
                t!("quickCommands.uncategorized"),
            ))
            .chain(
                self.commands
                    .quick_command_categories()
                    .iter()
                    .map(|category| {
                        NyaSelectOption::new(category.id.clone(), category.name.clone())
                    }),
            )
            .collect(),
            Some(
                document
                    .category_id
                    .as_ref()
                    .filter(|id| {
                        self.commands
                            .quick_command_categories()
                            .iter()
                            .any(|category| &category.id == *id)
                    })
                    .cloned()
                    .unwrap_or_else(|| "uncategorized".to_string()),
            ),
            false,
            cx,
        );
        let add = NyaDropdownMenu::new("macro-add-step")
            .label(t!("automation.addStep"))
            .icon("icons/plus.svg")
            .disabled(document.steps.len() >= MAX_STEPS)
            .items(
                [
                    (0, "macro.sendText"),
                    (1, "macro.sendKey"),
                    (2, "macro.waitCommand"),
                    (3, "macro.waitText"),
                    (4, "macro.delay"),
                    (5, "macro.requestInput"),
                    (6, "macro.pasteText"),
                ]
                .into_iter()
                .map(|(kind, label)| {
                    NyaMenuItem::action(t!(label))
                        .on_click(cx.listener(move |this, _, _, cx| this.add_macro_step(kind, cx)))
                }),
            );
        let mut rows = div().flex().flex_col().gap_1().p_2();
        for (index, raw_step) in document.steps.iter().enumerate() {
            let parsed = if index == selected {
                step.clone()
            } else {
                serde_json::from_value::<MacroStep>(raw_step.clone()).ok()
            };
            let title = parsed
                .as_ref()
                .map(step_title)
                .unwrap_or_else(|| t!("macro.unsupported").into_owned());
            let summary = parsed.as_ref().map(step_summary).unwrap_or_default();
            rows = rows.child(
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
                .on_click(cx.listener(move |this, _, _, cx| this.select_macro_step(index, cx))),
            );
        }
        if document.steps.is_empty() {
            rows = rows.child(
                div()
                    .p_4()
                    .text_sm()
                    .text_color(rgb(palette.text_muted))
                    .child(t!("automation.emptySteps")),
            );
        }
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
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.move_macro_step(selected, true, cx)
                            })),
                    )
                    .child(
                        button("macro-step-down", "↓")
                            .tooltip(t!("automation.moveDown"))
                            .variant(NyaButtonVariant::Ghost)
                            .width(px(32.))
                            .disabled(selected + 1 >= document.steps.len())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.move_macro_step(selected, false, cx)
                            })),
                    )
                    .child(
                        button("macro-step-delete", t!("macro.delete"))
                            .variant(NyaButtonVariant::Ghost)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.delete_macro_step(selected, cx)
                            })),
                    ),
            );
            let text = match &step {
                MacroStep::SendText { text, .. }
                | MacroStep::PasteText { text, .. }
                | MacroStep::WaitText { text, .. } => Some((t!("automation.text"), text.clone())),
                MacroStep::RequestInput { prompt, .. } => {
                    Some((t!("automation.prompt"), prompt.clone()))
                }
                _ => None,
            };
            if let Some((caption, text)) = text {
                let multiline = matches!(
                    step,
                    MacroStep::SendText { .. } | MacroStep::PasteText { .. }
                );
                let input = self
                    .text_input_box(
                        "macro.step.text",
                        &text,
                        TextInputSetup {
                            multi_line: multiline,
                            ..Default::default()
                        },
                        cx,
                    )
                    .height(px(if multiline { 156. } else { 32. }));
                detail = detail.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(field_label(palette, caption))
                        .child(input),
                );
            }
            if matches!(
                step,
                MacroStep::WaitCommand { .. }
                    | MacroStep::WaitText { .. }
                    | MacroStep::Delay { .. }
            ) {
                let number_input = self.number_input_box(
                    "macro.step.number",
                    &number,
                    NyaNumberInputOptions::default()
                        .range(0., MAX_WAIT_MS as f64)
                        .decimal_places(0)
                        .step(100.)
                        .suffix(t!("macro.milliseconds")),
                    cx,
                );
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
            if let MacroStep::SendKey { key } = step {
                let select = self.form_select_control(
                    "macro.step.key",
                    KEYS.iter()
                        .enumerate()
                        .map(|(index, key)| {
                            NyaSelectOption::new(index.to_string(), key_label(*key))
                        })
                        .collect(),
                    KEYS.iter()
                        .position(|candidate| *candidate == key)
                        .map(|index| index.to_string()),
                    false,
                    cx,
                );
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
            if let MacroStep::SendText { enter, .. } | MacroStep::RequestInput { enter, .. } = step
            {
                detail = detail.child(
                    NyaCheckbox::new("macro-step-enter")
                        .label(t!("macro.enter"))
                        .checked(enter)
                        .on_click(cx.listener(|this, checked, _, cx| {
                            this.set_macro_step_flag(false, *checked, cx)
                        })),
                );
            }
            if let MacroStep::RequestInput { sensitive, .. } = step {
                detail = detail.child(
                    NyaCheckbox::new("macro-step-sensitive")
                        .label(t!("macro.sensitive"))
                        .checked(sensitive)
                        .on_click(cx.listener(|this, checked, _, cx| {
                            this.set_macro_step_flag(true, *checked, cx)
                        })),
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
                        .rounded_md()
                        .bg(rgb(palette.surface))
                        .child(
                            NyaCheckbox::new("macro-step-template")
                                .label(t!("macro.expandVariables"))
                                .checked(mode.is_template())
                                .on_click(cx.listener(|this, checked, _, cx| {
                                    this.set_macro_template_mode(*checked, cx)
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
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.extract_macro_variable(cx)),
                                ),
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
                                    .child(
                                        div()
                                            .id("macro-step-list")
                                            .size_full()
                                            .overflow_y_scrollbar()
                                            .child(rows),
                                    ),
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
                            .on_click(
                                cx.listener(|this, _, _, cx| this.show_automation_library(cx)),
                            ),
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
                            .disabled(self.commands.macros.busy)
                            .loading(self.commands.macros.busy)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.commit_macro_step(cx) {
                                    this.save_terminal_macro(cx);
                                }
                            })),
                    ),
            )
            .into_any_element()
    }
}
