use std::{collections::BTreeSet, rc::Rc, sync::Arc};

use nyaterm_automation_runtime::{
    batch::Summary,
    syntax::{BindingKind, BindingRequirement, Program},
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
    pub pending: Option<super::bindings::BindingMount>,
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
pub(super) enum BindingValue {
    Target(super::ScriptTarget),
    Secret(CredentialAutofillTarget),
}

#[derive(Clone)]
pub(super) struct BindingChoice {
    pub label: String,
    pub value: BindingValue,
}

pub(super) struct BindingCatalog {
    pub values: Vec<BindingValue>,
    pub options: Arc<[nyaterm_ui::NyaSelectOption]>,
}

impl FromIterator<BindingChoice> for BindingCatalog {
    fn from_iter<I: IntoIterator<Item = BindingChoice>>(choices: I) -> Self {
        let (values, options): (Vec<_>, Vec<_>) = choices
            .into_iter()
            .enumerate()
            .map(|(index, choice)| {
                (
                    choice.value,
                    nyaterm_ui::NyaSelectOption::new(index.to_string(), choice.label),
                )
            })
            .unzip();
        Self {
            values,
            options: options.into(),
        }
    }
}

pub(super) struct ScriptBindingRow {
    pub requirement: BindingRequirement,
    pub choices: Rc<BindingCatalog>,
    pub selected: Option<usize>,
    pub batch_selected: BTreeSet<usize>,
}

pub(super) struct ScriptRunPrompt {
    pub document: TerminalMacro,
    pub rows: Vec<ScriptBindingRow>,
    pub batch: bool,
    pub batch_alias: Option<String>,
    pub program: Option<Arc<Program>>,
    pub concurrency: String,
    pub target_query: String,
}

impl ScriptRunPrompt {
    pub(super) fn is_batch_row(&self, row: &ScriptBindingRow) -> bool {
        self.batch
            && self.batch_alias.as_deref() == Some(row.requirement.alias.as_str())
            && row.requirement.kind != BindingKind::Secret
    }

    pub(super) fn concurrency_limit(&self) -> Option<usize> {
        self.concurrency
            .parse::<usize>()
            .ok()
            .filter(|n| (1..=nyaterm_automation_runtime::runtime::MAX_WORKERS).contains(n))
    }

    pub(super) fn is_complete(&self) -> bool {
        if self.batch
            && (self.concurrency_limit().is_none()
                || !self.rows.iter().any(|row| self.is_batch_row(row)))
        {
            return false;
        }
        self.rows.iter().all(|row| {
            if self.is_batch_row(row) {
                (1..=nyaterm_automation_runtime::batch::MAX_TARGETS)
                    .contains(&row.batch_selected.len())
                    && row.batch_selected.iter().all(|&index| {
                        matches!(row.choices.values.get(index), Some(BindingValue::Target(_)))
                    })
            } else {
                row.selected
                    .is_some_and(|index| index < row.choices.values.len())
            }
        })
    }
}
#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use nyaterm_automation_runtime::syntax::{BindingKind, BindingRequirement};
    use nyaterm_core::terminal_macro::TerminalMacro;

    use crate::features::commands::terminal_scripts::{
        ScriptTarget,
        ui_state::{BindingChoice, BindingValue, ScriptBindingRow, ScriptRunPrompt},
    };
    use std::rc::Rc;

    #[test]
    fn run_form_requires_a_valid_target_and_batch_concurrency() {
        let mut prompt = ScriptRunPrompt {
            document: TerminalMacro::new_script("script".into(), "Test".into(), "sleep(1);".into()),
            rows: Vec::new(),
            batch: false,
            batch_alias: None,
            program: None,
            concurrency: "4".into(),
            target_query: String::new(),
        };
        assert!(prompt.is_complete());
        prompt.rows.push(ScriptBindingRow {
            requirement: BindingRequirement {
                alias: "target".into(),
                kind: BindingKind::Session,
            },
            choices: Rc::new(
                (0..2)
                    .map(|id| BindingChoice {
                        label: format!("session-{id}"),
                        value: BindingValue::Target(ScriptTarget::Existing {
                            session_id: id.to_string(),
                            instance: 1,
                        }),
                    })
                    .collect(),
            ),
            selected: None,
            batch_selected: BTreeSet::new(),
        });
        assert!(!prompt.is_complete());
        prompt.rows[0].selected = Some(0);
        assert!(prompt.is_complete());
        prompt.rows[0].selected = Some(2);
        assert!(!prompt.is_complete());
        prompt.batch = true;
        prompt.batch_alias = Some("target".into());
        assert!(!prompt.is_complete());
        prompt.rows[0].batch_selected.insert(1);
        assert!(prompt.is_complete());
        // Filtering hides rows without removing the user's chosen target.
        prompt.target_query = "no matching sessions".into();
        assert!(prompt.is_complete());
        for value in ["", "0", "17", "four"] {
            prompt.concurrency = value.into();
            assert!(!prompt.is_complete());
        }
        prompt.concurrency = "16".into();
        assert!(prompt.is_complete());
        prompt.rows[0].batch_selected.insert(2);
        assert!(!prompt.is_complete());
    }
}
