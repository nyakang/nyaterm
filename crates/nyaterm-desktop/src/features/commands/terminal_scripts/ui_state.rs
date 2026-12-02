use std::collections::{BTreeSet, VecDeque};

use gpui::{Entity, Subscription};
use nyaterm_automation_runtime::syntax::{BindingRequirement, Diagnostic};
use nyaterm_core::terminal_macro::TerminalMacro;
use nyaterm_ui::NyaDocumentEditorState;

use super::ScriptBindings;
use crate::models::CredentialAutofillTarget;

#[derive(Default)]
pub(in crate::features) struct ScriptUiState {
    pub busy: bool,
    pub status: String,
    pub generation: u64,
    pub editor: Option<ScriptEditor>,
    pub pending: Option<ScriptRunPrompt>,
    pub batch: Option<ScriptBatch>,
    pub selected_run: Option<u64>,
    pub batch_summary: ScriptBatchSummary,
}

impl ScriptUiState {
    pub(super) fn invalidate_check(&mut self) {
        self.generation += 1;
        self.busy = false;
        self.status.clear();
        if let Some(editor) = &mut self.editor {
            editor.diagnostics.clear();
        }
    }
}

pub(in crate::features) struct ScriptEditor {
    pub document: TerminalMacro,
    pub expected: Option<TerminalMacro>,
    /// A mounted editor is tied to its native window. Only one variant owns the
    /// editable source; the document is metadata and a persistence snapshot.
    pub source: ScriptSource,
    pub diagnostics: Vec<Diagnostic>,
    pub dirty: bool,
}

pub(in crate::features) enum ScriptSource {
    Dormant(String),
    Mounted {
        entity: Entity<NyaDocumentEditorState>,
        _subscription: Subscription,
    },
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
    pub concurrency: String,
    pub target_query: String,
}

pub(in crate::features) struct ScriptBatch {
    pub queued: VecDeque<(TerminalMacro, ScriptBindings)>,
    pub active: BTreeSet<u64>,
    pub concurrency: usize,
}

#[derive(Default)]
pub(in crate::features) struct ScriptBatchSummary {
    pub total: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub cancelled: usize,
}
