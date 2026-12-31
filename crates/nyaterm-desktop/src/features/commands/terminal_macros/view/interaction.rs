use gpui::Context;
use nyaterm_commands_gpui::macro_editor::{EditorAction, KEYS};
use nyaterm_core::terminal_macro::editor::{StepAction, StepEdit};
use nyaterm_i18n::t;

use crate::features::NyaTermApp;
use crate::features::commands::automation::AutomationKind;

impl NyaTermApp {
    pub(in crate::features) fn commit_macro_step(&mut self, cx: &mut Context<Self>) -> bool {
        self.transition_macro_step(StepAction::Apply, cx)
    }

    fn transition_macro_step(&mut self, action: StepAction, cx: &mut Context<Self>) -> bool {
        let Some(editor) = &mut self.commands.macros.editor else {
            return true;
        };
        let valid = editor.transition(action).is_ok();
        if valid {
            self.commands.macros.status.clear();
            self.forget_text_inputs("macro.step.");
        } else {
            self.commands.macros.status = t!("automation.stepInvalid").into_owned();
        }
        cx.notify();
        valid
    }

    pub(super) fn on_macro_editor_action(&mut self, action: EditorAction, cx: &mut Context<Self>) {
        match action {
            EditorAction::Library => self.show_automation_library(cx),
            EditorAction::Save => {
                if self.commit_macro_step(cx) {
                    self.save_terminal_macro(cx);
                }
            }
            EditorAction::Transition(action) => {
                self.transition_macro_step(action, cx);
            }
            EditorAction::Edit(edit) => {
                if let Some(editor) = &mut self.commands.macros.editor {
                    let extract = matches!(edit, StepEdit::ExtractVariable);
                    editor.edit_step(edit);
                    if extract {
                        self.forget_text_inputs("macro.step.text");
                    }
                    cx.notify();
                }
            }
        }
    }

    pub(in crate::features) fn apply_macro_select(
        &mut self,
        field: &str,
        value: &str,
        cx: &mut Context<Self>,
    ) {
        if field == "kind" {
            self.commands.automation.kind = match value {
                "macros" => AutomationKind::Macros,
                "scripts" => AutomationKind::Scripts,
                "triggers" => AutomationKind::Triggers,
                _ => AutomationKind::All,
            };
        } else if let Some(editor) = &mut self.commands.macros.editor {
            self.commands.macros.status.clear();
            match field {
                "category" => {
                    editor.set_category((value != "uncategorized").then(|| value.to_string()))
                }
                "step.key" => {
                    if let Some(key) = value
                        .parse::<usize>()
                        .ok()
                        .and_then(|index| KEYS.get(index))
                    {
                        editor.edit_step(StepEdit::Key(*key));
                    }
                }
                _ => {}
            }
        }
        cx.notify();
    }

    pub(in crate::features) fn apply_macro_input(
        &mut self,
        field: &str,
        text: String,
        cx: &mut Context<Self>,
    ) {
        if field == "search" {
            self.commands.automation.search = text;
        } else if field == "input" {
            if !self.commands.macros.input_ready {
                *self.commands.macros.input = text;
            }
        } else if let Some(editor) = &mut self.commands.macros.editor {
            self.commands.macros.status.clear();
            match field {
                "name" => editor.set_name(text),
                "description" => editor.set_description(text),
                "shortcut" => editor.set_shortcut(&text),
                "step.number" => editor.edit_step(StepEdit::Number(text)),
                "step.text" => editor.edit_step(StepEdit::Text(text)),
                _ => {}
            }
        }
        cx.notify();
    }
}
