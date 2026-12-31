//! Staged edits to a version-one macro. Raw steps remain opaque until selected.
use super::{MAX_STEPS, MacroError, MacroKey, MacroStep, MacroTextMode, TerminalMacro};
use std::sync::Arc;

pub struct MacroEditor {
    document: Arc<TerminalMacro>,
    baseline: Arc<TerminalMacro>,
    expected: Option<Arc<TerminalMacro>>,
    selected: usize,
    step_draft: Option<MacroStep>,
    number: String,
}

pub enum StepAction {
    Apply,
    Select(usize),
    Add(MacroStep),
    MoveUp(usize),
    MoveDown(usize),
    Delete(usize),
}

pub enum StepEdit {
    Key(MacroKey),
    Text(String),
    Number(String),
    Enter(bool),
    Sensitive(bool),
    TextMode(MacroTextMode),
    ExtractVariable,
}

impl MacroEditor {
    pub fn new(document: TerminalMacro, expected: Option<TerminalMacro>) -> Self {
        let document = Arc::new(document);
        let expected = expected.map(|original| {
            if original == *document {
                document.clone()
            } else {
                Arc::new(original)
            }
        });
        Self {
            baseline: document.clone(),
            document,
            expected,
            selected: 0,
            step_draft: None,
            number: String::new(),
        }
    }

    pub fn document(&self) -> &Arc<TerminalMacro> {
        &self.document
    }

    pub fn expected(&self) -> Option<&Arc<TerminalMacro>> {
        self.expected.as_ref()
    }

    // The document can change during a write. A receipt only advances the
    // saved baseline and the expected value for the next conditional write.
    pub fn saved(&mut self, submitted: Arc<TerminalMacro>) {
        if submitted.id == self.document.id {
            self.expected = Some(submitted.clone());
            self.baseline = submitted;
        }
    }

    pub fn set_name(&mut self, name: String) {
        Arc::make_mut(&mut self.document).name = name;
    }
    pub fn set_description(&mut self, description: String) {
        Arc::make_mut(&mut self.document).description = description;
    }
    pub fn set_shortcut(&mut self, shortcut: &str) {
        let shortcut = shortcut.trim();
        Arc::make_mut(&mut self.document).shortcut =
            (!shortcut.is_empty()).then(|| shortcut.to_owned());
    }
    pub fn set_category(&mut self, category: Option<String>) {
        Arc::make_mut(&mut self.document).category_id = category;
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn step_draft(&self) -> Option<&MacroStep> {
        self.step_draft.as_ref()
    }

    pub fn displayed_step(&self) -> Option<MacroStep> {
        self.step_draft
            .clone()
            .or_else(|| self.document.step_at(self.selected))
    }

    pub fn displayed_number(&self, displayed: Option<&MacroStep>) -> String {
        if self.step_draft.is_some() {
            self.number.clone()
        } else {
            step_number(displayed)
        }
    }

    pub fn transition(&mut self, action: StepAction) -> Result<(), MacroError> {
        // Only deleting the active row may discard an invalid draft.
        if !matches!(action, StepAction::Delete(i) if i == self.selected) {
            self.apply_step()?;
        }
        let len = self.document.steps.len();
        match action {
            StepAction::Select(i) if i < len => self.selected = i,
            StepAction::Add(step) => {
                if len >= MAX_STEPS {
                    return Err(MacroError::Limit);
                }
                Arc::make_mut(&mut self.document).steps.push(step.value());
                self.selected = len;
                self.number = step_number(Some(&step));
                self.step_draft = Some(step);
            }
            StepAction::MoveUp(i) | StepAction::MoveDown(i) if i < len => {
                let target = if matches!(action, StepAction::MoveUp(_)) {
                    i.checked_sub(1)
                } else {
                    Some(i + 1).filter(|&j| j < len)
                };
                if let Some(target) = target {
                    Arc::make_mut(&mut self.document).steps.swap(i, target);
                    self.selected = target;
                }
            }
            StepAction::Delete(i) if i < len => {
                Arc::make_mut(&mut self.document).steps.remove(i);
                self.selected = i.min(len.saturating_sub(2));
                self.step_draft = None;
                self.number.clear();
            }
            _ => {}
        }
        Ok(())
    }

    pub fn edit_step(&mut self, edit: StepEdit) {
        match edit {
            StepEdit::Number(text) => {
                self.begin_step_edit();
                self.number = text;
            }
            StepEdit::Text(text) => {
                if let Some(
                    MacroStep::SendText { text: value, .. }
                    | MacroStep::PasteText { text: value, .. }
                    | MacroStep::WaitText { text: value, .. }
                    | MacroStep::RequestInput { prompt: value, .. },
                ) = self.begin_step_edit()
                {
                    *value = text;
                }
            }
            StepEdit::Key(value) => {
                if let Some(MacroStep::SendKey { key }) = self.begin_step_edit() {
                    *key = value;
                }
            }
            StepEdit::Enter(value) => {
                if let Some(
                    MacroStep::RequestInput { enter, .. } | MacroStep::SendText { enter, .. },
                ) = self.begin_step_edit()
                {
                    *enter = value;
                }
            }
            StepEdit::Sensitive(value) => {
                if let Some(MacroStep::RequestInput { sensitive, .. }) = self.begin_step_edit() {
                    *sensitive = value;
                }
            }
            StepEdit::TextMode(mode) => self.set_text_mode(mode),
            StepEdit::ExtractVariable => self.extract_variable(),
        }
    }
    fn begin_step_edit(&mut self) -> Option<&mut MacroStep> {
        if self.step_draft.is_none() {
            self.step_draft = self.displayed_step();
            self.number = step_number(self.step_draft.as_ref());
        }
        self.step_draft.as_mut()
    }

    pub fn step_draft_is_invalid(&self) -> bool {
        self.validated_step().is_err()
    }

    fn validated_step(&self) -> Result<Option<MacroStep>, MacroError> {
        let Some(mut step) = self.step_draft.clone() else {
            return Ok(None);
        };
        match &mut step {
            MacroStep::WaitCommand { timeout_ms } | MacroStep::WaitText { timeout_ms, .. } => {
                *timeout_ms = self.number.parse().map_err(|_| MacroError::Invalid)?;
            }
            MacroStep::Delay { milliseconds } => {
                *milliseconds = self.number.parse().map_err(|_| MacroError::Invalid)?;
            }
            _ => {}
        }
        step.validate()?;
        step.validate_template()?;
        Ok(Some(step))
    }

    fn apply_step(&mut self) -> Result<(), MacroError> {
        if let Some(step) = self.validated_step()? {
            let target = Arc::make_mut(&mut self.document)
                .steps
                .get_mut(self.selected)
                .ok_or(MacroError::Invalid)?;
            *target = step.value();
            self.step_draft = None;
        }
        Ok(())
    }

    pub fn dirty(&self) -> bool {
        if self.expected.is_none() || self.document != self.baseline {
            return true;
        }
        match self.validated_step() {
            Err(_) => true,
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

#[cfg(test)]
mod tests;
