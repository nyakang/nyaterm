use std::collections::{BTreeSet, VecDeque};

use gpui::{Entity, Subscription};
use nyaterm_automation_runtime::syntax::{BindingRequirement, Diagnostic};
use nyaterm_core::terminal_macro::TerminalMacro;
use nyaterm_ui::NyaInputState;

use super::ScriptBindings;
use crate::models::CredentialAutofillTarget;

#[derive(Default)]
pub(in crate::features) struct ScriptUiState {
    pub open: bool,
    pub busy: bool,
    pub status: String,
    pub generation: u64,
    pub editor: Option<ScriptEditor>,
    pub pending: Option<ScriptRunPrompt>,
    pub batch: Option<ScriptBatch>,
    pub selected_run: Option<u64>,
    pub batch_summary: ScriptBatchSummary,
}

pub(in crate::features) struct ScriptEditor {
    pub document: TerminalMacro,
    pub expected: Option<TerminalMacro>,
    /// The entity is the sole owner of editable source; document is a saved snapshot.
    pub source: Entity<NyaInputState>,
    pub diagnostics: Vec<Diagnostic>,
    pub dirty: bool,
    pub _subscription: Subscription,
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
