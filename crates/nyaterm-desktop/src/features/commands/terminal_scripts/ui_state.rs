use std::collections::BTreeSet;

use nyaterm_automation_runtime::{
    batch::Summary,
    syntax::{BindingRequirement, Program},
};
use nyaterm_core::terminal_macro::TerminalMacro;

use super::{batch::ScriptBatch, editor::ScriptMount};
use crate::models::CredentialAutofillTarget;

#[derive(Default)]
pub(in crate::features) struct ScriptUiState {
    pub busy: bool,
    pub status: String,
    pub generation: u64,
    pub editor: Option<ScriptMount>,
    pub pending: Option<ScriptRunPrompt>,
    pub batch: Option<ScriptBatch>,
    pub selected_run: Option<u64>,
    pub(super) last_batch: Summary,
}

impl ScriptUiState {
    pub(super) fn batch_summary(&self) -> Summary {
        self.batch
            .as_ref()
            .map_or(self.last_batch, |batch| batch.schedule.summary())
    }

    pub(super) fn cancel_batch(&mut self) {
        if let Some(batch) = self.batch.take() {
            self.last_batch = batch.schedule.cancel();
        }
    }

    pub(in crate::features) fn editor_id<'a>(&'a self, cx: &'a gpui::App) -> Option<&'a str> {
        self.editor.as_ref().map(|mount| mount.panel.read(cx).id())
    }
    pub(in crate::features) fn editor_is_dirty(&self, cx: &gpui::App) -> bool {
        self.editor
            .as_ref()
            .is_some_and(|mount| mount.panel.read(cx).is_dirty())
    }
    pub(in crate::features) fn unmount_editor(&self, cx: &mut gpui::App) {
        if let Some(mount) = &self.editor {
            mount.panel.update(cx, |panel, cx| panel.unmount(cx));
        }
    }
}

#[derive(Clone)]
pub(in crate::features) enum BindingValue {
    Target(super::ScriptTarget),
    Secret(CredentialAutofillTarget),
}

#[derive(Clone)]
pub(in crate::features) struct BindingChoice {
    pub label: String,
    pub value: BindingValue,
}

pub(in crate::features) struct ScriptBindingRow {
    pub requirement: BindingRequirement,
    pub choices: Vec<BindingChoice>,
    pub selected: Option<usize>,
    pub batch_selected: BTreeSet<usize>,
}

pub(in crate::features) struct ScriptRunPrompt {
    pub document: TerminalMacro,
    pub rows: Vec<ScriptBindingRow>,
    pub batch: bool,
    pub batch_alias: Option<String>,
    pub program: Option<std::sync::Arc<Program>>,
    pub concurrency: String,
    pub target_query: String,
}
