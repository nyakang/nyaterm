use crate::features::{NyaTermApp, text_inputs::TextInputSetup};
use gpui::{AnyElement, Context, IntoElement, div, px};
use nyaterm_commands_gpui::macro_editor::{self, EditorView, KEYS, key_label};
use nyaterm_core::terminal_macro::{MAX_WAIT_MS, MacroStep};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaNumberInputOptions, NyaSelectOption};
use std::rc::Rc;

impl NyaTermApp {
    pub(in crate::features) fn macro_editor_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.theme_palette();
        let Some(editor) = self.commands.macros.editor.as_ref() else {
            return div().into_any_element();
        };
        let document = editor.document().clone();
        let selected = editor.selected();
        let step = editor.displayed_step();
        let number = editor.displayed_number(step.as_ref());
        let step_invalid = editor.step_draft_is_invalid();
        let dirty = editor.dirty();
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
        let text = match &step {
            Some(
                MacroStep::SendText { text, .. }
                | MacroStep::PasteText { text, .. }
                | MacroStep::WaitText { text, .. }
                | MacroStep::RequestInput { prompt: text, .. },
            ) => {
                let multiline = matches!(
                    step,
                    Some(MacroStep::SendText { .. } | MacroStep::PasteText { .. })
                );
                Some(
                    self.text_input_box(
                        "macro.step.text",
                        text,
                        TextInputSetup {
                            multi_line: multiline,
                            ..Default::default()
                        },
                        cx,
                    )
                    .height(px(if multiline { 156. } else { 32. }))
                    .into_any_element(),
                )
            }
            _ => None,
        };
        let number = matches!(
            step,
            Some(
                MacroStep::WaitCommand { .. }
                    | MacroStep::WaitText { .. }
                    | MacroStep::Delay { .. }
            )
        )
        .then(|| {
            self.number_input_box(
                "macro.step.number",
                &number,
                NyaNumberInputOptions::default()
                    .range(0., MAX_WAIT_MS as f64)
                    .decimal_places(0)
                    .step(100.)
                    .suffix(t!("macro.milliseconds")),
                cx,
            )
            .into_any_element()
        });
        let key_select = if let Some(MacroStep::SendKey { key }) = step {
            let select = self.form_select_control(
                "macro.step.key",
                KEYS.iter()
                    .enumerate()
                    .map(|(index, key)| NyaSelectOption::new(index.to_string(), key_label(*key)))
                    .collect(),
                KEYS.iter()
                    .position(|candidate| *candidate == key)
                    .map(|index| index.to_string()),
                false,
                cx,
            );

            Some(select.into_any_element())
        } else {
            None
        };
        let app = cx.weak_entity();
        let id = document.id.clone();
        macro_editor::editor(
            palette,
            EditorView {
                name: name.into_any_element(),
                description: description.into_any_element(),
                category: category.into_any_element(),
                shortcut: shortcut.into_any_element(),
                text,
                number,
                key_select,
                document,
                selected,
                step,
                step_invalid,
                dirty,
                status,
                busy: self.commands.macros.busy,
                scroll: self.commands.macros.step_scroll.clone(),
            },
            Rc::new(move |action, cx| {
                let _ = app.update(cx, |app, cx| {
                    if app
                        .commands
                        .macros
                        .editor
                        .as_ref()
                        .is_some_and(|e| e.document().id == id && e.selected() == selected)
                    {
                        app.on_macro_editor_action(action, cx);
                    }
                });
            }),
        )
    }
}
