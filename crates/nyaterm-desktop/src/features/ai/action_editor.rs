//! Transient disclosure state; rule contents remain in the settings draft.
use crate::models::AiActionListKind;

#[derive(Clone, Default, PartialEq, Eq)]
pub(in crate::features) struct AiActionEditorState {
    terminal: Option<String>,
    file: Option<String>,
}

impl AiActionEditorState {
    pub(in crate::features) fn expanded(&self, kind: AiActionListKind) -> Option<&str> {
        match kind {
            AiActionListKind::Terminal => self.terminal.as_deref(),
            AiActionListKind::File => self.file.as_deref(),
        }
    }

    fn slot(&mut self, kind: AiActionListKind) -> &mut Option<String> {
        match kind {
            AiActionListKind::Terminal => &mut self.terminal,
            AiActionListKind::File => &mut self.file,
        }
    }

    pub(super) fn expand(&mut self, kind: AiActionListKind, id: String) {
        *self.slot(kind) = Some(id);
    }

    pub(super) fn toggle(&mut self, kind: AiActionListKind, id: &str) {
        let slot = self.slot(kind);
        *slot = if slot.as_deref() == Some(id) {
            None
        } else {
            Some(id.to_owned())
        };
    }

    pub(super) fn remove(&mut self, kind: AiActionListKind, id: &str) {
        if self.expanded(kind) == Some(id) {
            *self.slot(kind) = None;
        }
    }
}
