use std::collections::BTreeSet;
use std::sync::Arc;

use gpui::Context;
use nyaterm_automation_runtime::syntax::{BindingKind, BindingRequirement, Program};
use nyaterm_core::{models::connection::ConnectionType, terminal_macro::TerminalMacro};
use rust_i18n::t;

use super::{
    ScriptBindings, ScriptTarget,
    ui_state::{BindingChoice, BindingValue, ScriptBindingRow, ScriptRunPrompt},
};
use crate::features::{NyaTermApp, commands::automation::AutomationPage};
use crate::models::{
    CredentialAutofillTarget, SessionLaunchConfig, credential_autofill_target_display_name,
};

impl NyaTermApp {
    pub(super) fn prepare_script_bindings(
        &mut self,
        document: TerminalMacro,
        requirements: Vec<BindingRequirement>,
        program: Arc<Program>,
        cx: &mut Context<Self>,
    ) {
        let batch_alias = requirements
            .iter()
            .find(|requirement| {
                requirement.alias == "target" && requirement.kind != BindingKind::Secret
            })
            .or_else(|| {
                requirements
                    .iter()
                    .find(|requirement| requirement.kind != BindingKind::Secret)
            })
            .map(|requirement| requirement.alias.clone());
        let rows = requirements
            .into_iter()
            .map(|requirement| {
                let choices = self.script_binding_choices(requirement.kind);
                ScriptBindingRow {
                    requirement,
                    choices,
                    selected: None,
                    batch_selected: BTreeSet::new(),
                }
            })
            .collect();
        self.commands.scripts.ui.pending = Some(ScriptRunPrompt {
            document,
            rows,
            batch: false,
            batch_alias,
            program: Some(program),
            concurrency: "4".into(),
            target_query: String::new(),
        });
        self.forget_text_inputs("script.concurrency");
        self.forget_text_inputs("script.target_query");
        self.open_automation_page(AutomationPage::ScriptBindings, cx);
    }

    fn script_binding_choices(&self, kind: BindingKind) -> Vec<BindingChoice> {
        match kind {
            BindingKind::Connection => self
                .connection_state
                .connections()
                .iter()
                .filter(|connection| {
                    matches!(
                        connection.config,
                        ConnectionType::Ssh { .. }
                            | ConnectionType::Telnet { .. }
                            | ConnectionType::Serial { .. }
                            | ConnectionType::LocalTerminal { .. }
                    )
                })
                .map(|connection| BindingChoice {
                    label: format!("{} · {}", connection.name, connection.id),
                    value: BindingValue::Target(ScriptTarget::Saved {
                        connection_id: connection.id.clone(),
                    }),
                })
                .collect(),
            BindingKind::Session => self
                .session
                .session_order()
                .iter()
                .filter_map(|id| {
                    let metadata = self.session.metadata(id)?;
                    if !matches!(
                        metadata.launch_config,
                        SessionLaunchConfig::Local(_)
                            | SessionLaunchConfig::Ssh(_)
                            | SessionLaunchConfig::Et(_)
                            | SessionLaunchConfig::Telnet(_)
                            | SessionLaunchConfig::Serial(_)
                            | SessionLaunchConfig::AdbShell(_)
                    ) {
                        return None;
                    }
                    let instance = self.session.input_instance(id)?;
                    Some(BindingChoice {
                        label: self
                            .session
                            .session_info(id)
                            .map(|info| format!("{} · {id}", info.name))
                            .unwrap_or_else(|| id.clone()),
                        value: BindingValue::Target(ScriptTarget::Existing {
                            session_id: id.clone(),
                            instance,
                        }),
                    })
                })
                .collect(),
            BindingKind::Secret => self
                .security
                .credentials()
                .iter()
                .flat_map(|entry| entry.prompt_candidates(self.security.passwords()))
                .filter(|candidate| candidate.enabled && candidate.has_password)
                .map(|candidate| {
                    let target = CredentialAutofillTarget::Vault(candidate);
                    BindingChoice {
                        label: credential_autofill_target_display_name(&target),
                        value: BindingValue::Secret(target),
                    }
                })
                .collect(),
        }
    }

    pub(in crate::features) fn apply_script_select(
        &mut self,
        field: &str,
        value: &str,
        cx: &mut Context<Self>,
    ) {
        if field == "category" {
            let category = (value != "uncategorized").then(|| value.to_owned());
            if let Some(editor) = &mut self.commands.scripts.ui.editor
                && editor.document.category_id != category
            {
                editor.document.category_id = category;
                editor.dirty = true;
            }
        } else if field == "batch_alias" {
            if let Some(prompt) = &mut self.commands.scripts.ui.pending {
                if prompt.rows.iter().any(|row| {
                    row.requirement.alias == value && row.requirement.kind != BindingKind::Secret
                }) {
                    prompt.batch_alias = Some(value.to_owned());
                    for row in &mut prompt.rows {
                        row.batch_selected.clear();
                    }
                }
            }
        } else if let Some(index) = field
            .strip_prefix("binding.")
            .and_then(|s| s.parse::<usize>().ok())
            && let Some(row) = self
                .commands
                .scripts
                .ui
                .pending
                .as_mut()
                .and_then(|p| p.rows.get_mut(index))
        {
            row.selected = value
                .parse::<usize>()
                .ok()
                .filter(|index| *index < row.choices.len());
        }
        cx.notify();
    }

    pub(in crate::features) fn submit_script_bindings(&mut self, cx: &mut Context<Self>) {
        let Some(prompt) = &self.commands.scripts.ui.pending else {
            return;
        };
        let concurrency = prompt
            .concurrency
            .parse::<usize>()
            .ok()
            .filter(|n| (1..=16).contains(n));
        let batch_alias = prompt.batch_alias.clone();
        let mut bindings = ScriptBindings::default();
        bindings.frozen_program = prompt.program.clone();
        let mut batch = None;
        for row in &prompt.rows {
            if prompt.batch
                && prompt.batch_alias.as_deref() == Some(row.requirement.alias.as_str())
                && row.requirement.kind != BindingKind::Secret
            {
                let selected = row
                    .batch_selected
                    .iter()
                    .filter_map(|index| row.choices.get(*index))
                    .filter_map(|choice| {
                        if let BindingValue::Target(target) = &choice.value {
                            Some(target.clone())
                        } else {
                            None
                        }
                    })
                    .collect::<Vec<_>>();
                if selected.is_empty() {
                    self.script_binding_error(cx);
                    return;
                }
                batch = Some(selected);
                continue;
            }
            let Some(choice) = row.selected.and_then(|index| row.choices.get(index)) else {
                self.script_binding_error(cx);
                return;
            };
            match &choice.value {
                BindingValue::Target(target) => {
                    bindings
                        .targets
                        .insert(row.requirement.alias.clone(), target.clone());
                }
                BindingValue::Secret(secret) => {
                    bindings
                        .secrets
                        .insert(row.requirement.alias.clone(), secret.clone());
                }
            }
        }
        if prompt.batch && (batch.is_none() || batch_alias.is_none() || concurrency.is_none()) {
            self.script_binding_error(cx);
            return;
        }
        let document = prompt.document.clone();
        if let Some(targets) = batch {
            self.commands.scripts.ui.status.clear();
            if self.queue_script_batch(
                document,
                bindings,
                targets,
                batch_alias.expect("validated batch alias"),
                concurrency.unwrap_or(4),
                cx,
            ) {
                self.commands.scripts.ui.pending = None;
                self.close_automation_window(cx);
            }
        } else {
            match self.run_terminal_script(document, bindings, cx) {
                Ok(_) => {
                    self.commands.scripts.ui.status.clear();
                    self.commands.scripts.ui.pending = None;
                    self.close_automation_window(cx);
                }
                Err(error) => self.commands.scripts.ui.status = error,
            }
        }
        cx.notify();
    }

    fn script_binding_error(&mut self, cx: &mut Context<Self>) {
        self.commands.scripts.ui.status = t!("script.bindingsRequired").into_owned();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext, TestAppContext};
    use nyaterm_automation_runtime::syntax::{BindingKind, BindingRequirement};
    use nyaterm_core::terminal_macro::TerminalMacro;
    use std::sync::Arc;

    use crate::features::commands::terminal_scripts::{ScriptTarget, ui_state::BindingValue};
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::{TestAppCleanup, TestConfigDir};

    #[test]
    fn binding_dialog_requires_selection_and_keeps_the_original_session_instance() {
        let dir = TestConfigDir::new("nyaterm-script-binding-snapshot");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "original");
        cx.update_entity(&app, |app, cx| {
            let instance = app.session.input_instance("original").unwrap();
            app.prepare_script_bindings(
                TerminalMacro::new_script("script".into(), "Script".into(), "let s = attach(\"target\");".into()),
                vec![BindingRequirement { alias: "target".into(), kind: BindingKind::Session }],
                Arc::new(nyaterm_automation_runtime::syntax::compile("let s = attach(\"target\");").unwrap()),
                cx,
            );
            let prompt = app.commands.scripts.ui.pending.as_ref().unwrap();
            assert!(prompt.program.is_some());
            assert_eq!(prompt.batch_alias.as_deref(), Some("target"));
            assert!(prompt.rows[0].selected.is_none());
            assert!(matches!(&prompt.rows[0].choices[0].value, BindingValue::Target(ScriptTarget::Existing {session_id,instance: value}) if session_id == "original" && *value == instance));
            app.session.clear_active_session();
            app.submit_script_bindings(cx);
            assert!(app.commands.scripts.runs.is_empty());
            assert!(app.commands.scripts.ui.pending.is_some());
        });
    }
}
