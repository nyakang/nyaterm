use gpui::Context;
use nyaterm_core::terminal_macro::{
    DEFAULT_TIMEOUT_MS, MAX_STEPS, MacroKey, MacroStep, MacroTextMode,
};
use nyaterm_i18n::t;

use crate::features::NyaTermApp;
use crate::features::commands::automation::AutomationKind;
use crate::features::commands::terminal_macros::MacroEditor;

pub(super) const KEYS: &[MacroKey] = &[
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

pub(super) fn key_label(key: MacroKey) -> &'static str {
    match key {
        MacroKey::ControlC => "Ctrl+C",
        MacroKey::ControlD => "Ctrl+D",
        _ => key.key_name(),
    }
}

impl MacroEditor {
    pub(super) fn displayed_step(&self) -> Option<MacroStep> {
        self.step_draft.clone().or_else(|| {
            self.document
                .steps
                .get(self.selected)
                .and_then(|step| serde_json::from_value(step.clone()).ok())
        })
    }

    pub(super) fn displayed_number(&self) -> String {
        if self.step_draft.is_some() {
            self.number.clone()
        } else {
            step_number(self.displayed_step().as_ref())
        }
    }

    fn begin_step_edit(&mut self) -> Option<&mut MacroStep> {
        if self.step_draft.is_none() {
            self.step_draft = self.displayed_step();
            self.number = step_number(self.step_draft.as_ref());
        }
        self.step_draft.as_mut()
    }

    pub(super) fn step_draft_is_invalid(&self) -> bool {
        self.validated_step().is_err()
    }

    fn validated_step(&self) -> Result<Option<MacroStep>, ()> {
        let Some(mut step) = self.step_draft.clone() else {
            return Ok(None);
        };
        match &mut step {
            MacroStep::WaitCommand { timeout_ms } | MacroStep::WaitText { timeout_ms, .. } => {
                *timeout_ms = self.number.parse().map_err(|_| ())?;
            }
            MacroStep::Delay { milliseconds } => {
                *milliseconds = self.number.parse().map_err(|_| ())?;
            }
            _ => {}
        }
        step.validate().map_err(|_| ())?;
        step.validate_template().map_err(|_| ())?;
        Ok(Some(step))
    }

    fn apply_step(&mut self) -> Result<(), ()> {
        if let Some(step) = self.validated_step()? {
            let target = self.document.steps.get_mut(self.selected).ok_or(())?;
            *target = step.value();
            self.step_draft = None;
        }
        Ok(())
    }

    fn dirty(&self) -> bool {
        if self.expected.is_none() || self.document != self.baseline {
            return true;
        }
        match self.validated_step() {
            Err(()) => true,
            Ok(None) => false,
            Ok(Some(step)) => self.document.steps.get(self.selected) != Some(&step.value()),
        }
    }

    fn set_text_mode(&mut self, mode: MacroTextMode) {
        if let Some(step) = self.begin_step_edit() {
            step.set_text_mode(mode);
        }
    }

    fn extract_variable(&mut self) {
        let index = self.selected + 1;
        if let Some(step) = self.begin_step_edit() {
            step.set_text_mode(MacroTextMode::Template);
            match step {
                MacroStep::SendText { text, .. }
                | MacroStep::PasteText { text, .. }
                | MacroStep::WaitText { text, .. } => *text = format!("{{{{value{index}}}}}"),
                _ => {}
            }
        }
    }
}

fn step_number(step: Option<&MacroStep>) -> String {
    match step {
        Some(MacroStep::WaitCommand { timeout_ms } | MacroStep::WaitText { timeout_ms, .. }) => {
            timeout_ms.to_string()
        }
        Some(MacroStep::Delay { milliseconds }) => milliseconds.to_string(),
        _ => String::new(),
    }
}

impl NyaTermApp {
    pub(in crate::features) fn macro_editor_is_dirty(&self) -> bool {
        self.commands
            .macros
            .editor
            .as_ref()
            .is_some_and(MacroEditor::dirty)
    }

    pub(in crate::features) fn commit_macro_step(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(editor) = &mut self.commands.macros.editor else {
            return true;
        };
        if editor.apply_step().is_err() {
            self.commands.macros.status = t!("automation.stepInvalid").into_owned();
            cx.notify();
            return false;
        }
        self.commands.macros.status.clear();
        self.forget_text_inputs("macro.step.");
        cx.notify();
        true
    }

    pub(super) fn select_macro_step(&mut self, index: usize, cx: &mut Context<Self>) {
        if !self.commit_macro_step(cx) {
            return;
        }
        if let Some(editor) = &mut self.commands.macros.editor
            && index < editor.document.steps.len()
        {
            editor.selected = index;
        }
        cx.notify();
    }

    pub(super) fn add_macro_step(&mut self, kind: u8, cx: &mut Context<Self>) {
        if !self.commit_macro_step(cx) {
            return;
        }
        let step = match kind {
            0 => MacroStep::SendText {
                text_mode: nyaterm_core::terminal_macro::MacroTextMode::Template,
                text: String::new(),
                enter: true,
            },
            1 => MacroStep::SendKey {
                key: MacroKey::Enter,
            },
            2 => MacroStep::WaitCommand {
                timeout_ms: DEFAULT_TIMEOUT_MS,
            },
            3 => MacroStep::WaitText {
                text_mode: nyaterm_core::terminal_macro::MacroTextMode::Template,
                text: String::new(),
                timeout_ms: DEFAULT_TIMEOUT_MS,
            },
            4 => MacroStep::Delay { milliseconds: 1000 },
            6 => MacroStep::PasteText {
                text_mode: nyaterm_core::terminal_macro::MacroTextMode::Template,
                text: String::new(),
            },
            _ => MacroStep::RequestInput {
                prompt: t!("macro.input").into_owned(),
                sensitive: true,
                enter: true,
            },
        };
        if let Some(editor) = &mut self.commands.macros.editor {
            if editor.document.steps.len() >= MAX_STEPS {
                return;
            }
            editor.document.steps.push(step.value());
            editor.selected = editor.document.steps.len() - 1;
            editor.number = step_number(Some(&step));
            editor.step_draft = Some(step);
        }
        cx.notify();
    }

    pub(super) fn move_macro_step(&mut self, index: usize, up: bool, cx: &mut Context<Self>) {
        if !self.commit_macro_step(cx) {
            return;
        }
        if let Some(editor) = &mut self.commands.macros.editor {
            let target = if up {
                index.checked_sub(1)
            } else {
                index.checked_add(1)
            };
            if let Some(target) = target.filter(|target| {
                *target < editor.document.steps.len() && index < editor.document.steps.len()
            }) {
                editor.document.steps.swap(index, target);
                editor.selected = target;
            }
        }
        cx.notify();
    }

    pub(super) fn delete_macro_step(&mut self, index: usize, cx: &mut Context<Self>) {
        // Deleting the selected step deliberately discards its invalid draft;
        // deleting another step must preserve the edit currently in progress.
        let selected = self
            .commands
            .macros
            .editor
            .as_ref()
            .map(|editor| editor.selected);
        if selected != Some(index) && !self.commit_macro_step(cx) {
            return;
        }
        if let Some(editor) = &mut self.commands.macros.editor
            && index < editor.document.steps.len()
        {
            editor.document.steps.remove(index);
            editor.selected = index.min(editor.document.steps.len().saturating_sub(1));
            editor.step_draft = None;
            editor.number.clear();
        }
        self.commands.macros.status.clear();
        self.forget_text_inputs("macro.step.");
        cx.notify();
    }

    pub(super) fn set_macro_step_flag(
        &mut self,
        sensitive_flag: bool,
        value: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = &mut self.commands.macros.editor {
            match editor.begin_step_edit() {
                Some(MacroStep::RequestInput { sensitive, .. }) if sensitive_flag => {
                    *sensitive = value
                }
                Some(MacroStep::RequestInput { enter, .. } | MacroStep::SendText { enter, .. })
                    if !sensitive_flag =>
                {
                    *enter = value
                }
                _ => {}
            }
        }
        cx.notify();
    }

    pub(super) fn extract_macro_variable(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.commands.macros.editor {
            editor.extract_variable();
        }
        self.forget_text_inputs("macro.step.text");
        cx.notify();
    }

    pub(super) fn set_macro_template_mode(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.commands.macros.editor {
            editor.set_text_mode(if enabled {
                MacroTextMode::Template
            } else {
                MacroTextMode::Literal
            });
        }
        cx.notify();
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
                    editor.document.category_id =
                        (value != "uncategorized").then(|| value.to_string())
                }
                "step.key" => {
                    if let Some(key) = value
                        .parse::<usize>()
                        .ok()
                        .and_then(|index| KEYS.get(index))
                        && let Some(MacroStep::SendKey { key: selected }) = editor.begin_step_edit()
                    {
                        *selected = *key;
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
        } else if let Some(index) = field
            .strip_prefix("variable.")
            .and_then(|index| index.parse::<usize>().ok())
        {
            if let Some((_, value)) = self.commands.macros.variables.iter_mut().nth(index) {
                *value = text;
            }
        } else if let Some(editor) = &mut self.commands.macros.editor {
            self.commands.macros.status.clear();
            match field {
                "name" => editor.document.name = text,
                "description" => editor.document.description = text,
                "shortcut" => {
                    editor.document.shortcut =
                        (!text.trim().is_empty()).then(|| text.trim().to_string())
                }
                "step.number" => {
                    editor.begin_step_edit();
                    editor.number = text;
                }
                "step.text" => match editor.begin_step_edit() {
                    Some(
                        MacroStep::SendText { text: value, .. }
                        | MacroStep::PasteText { text: value, .. }
                        | MacroStep::WaitText { text: value, .. },
                    ) => *value = text,
                    Some(MacroStep::RequestInput { prompt, .. }) => *prompt = text,
                    _ => {}
                },
                _ => {}
            }
        }
        cx.notify();
    }
}

pub(super) fn step_title(step: &MacroStep) -> String {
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

pub(super) fn step_summary(step: &MacroStep) -> String {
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

#[cfg(test)]
mod tests;
