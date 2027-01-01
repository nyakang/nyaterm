mod panel;
use crate::features::local_form::FormAppearance;
use panel::{Request, ScriptBindingsPanel};
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    sync::Arc,
};

use gpui::{AppContext as _, Context, Entity, Subscription, UniformListScrollHandle};
use nyaterm_automation_runtime::syntax::{BindingKind, Program};
use nyaterm_core::{models::connection::ConnectionType, terminal_macro::TerminalMacro};
use nyaterm_i18n::t;

use super::{
    ScriptBindings, ScriptTarget,
    ui_state::{BindingCatalog, BindingChoice, BindingValue, ScriptBindingRow, ScriptRunPrompt},
};
use crate::features::{NyaTermApp, commands::automation::AutomationPage};
use crate::models::{
    CredentialAutofillTarget, SessionLaunchConfig, credential_autofill_target_display_name,
};

pub(in crate::features) struct BindingMount {
    pub(in crate::features) panel: Entity<ScriptBindingsPanel>,
    _events: Subscription,
}

impl NyaTermApp {
    pub(super) fn prepare_script_bindings(
        &mut self,
        document: TerminalMacro,
        program: Arc<Program>,
        cx: &mut Context<Self>,
    ) {
        let requirements = program.bindings();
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
        let mut catalogs = BTreeMap::new();
        let rows = requirements
            .iter()
            .cloned()
            .map(|requirement| {
                let choices = catalogs
                    .entry(requirement.kind)
                    .or_insert_with(|| Rc::new(self.script_binding_choices(requirement.kind)))
                    .clone();
                ScriptBindingRow {
                    requirement,
                    choices,
                    selected: None,
                    batch_selected: BTreeSet::new(),
                }
            })
            .collect();
        let prompt = ScriptRunPrompt {
            document,
            rows,
            batch: false,
            batch_alias,
            program: Some(program),
            concurrency: "4".into(),
            target_query: String::new(),
        };
        let panel = cx.new(|_| ScriptBindingsPanel {
            prompt,
            appearance: FormAppearance::from_app(self),
            status: self.commands.scripts.ui.status.clone(),
            controls: Default::default(),
            scroll: UniformListScrollHandle::new(),
        });
        let events = cx.subscribe(&panel, |app, origin, request, cx| {
            if app.security.screen_locked()
                || app.commands.automation.page != AutomationPage::ScriptBindings
                || !app.commands.automation.window.is_open()
                || app
                    .commands
                    .scripts
                    .ui
                    .pending
                    .as_ref()
                    .is_none_or(|mount| mount.panel != origin)
            {
                return;
            }
            match request {
                Request::Cancel => app.cancel_automation_prompt(cx),
                Request::Submit => app.submit_script_bindings(cx),
            }
        });
        self.commands.scripts.ui.pending = Some(BindingMount {
            panel,
            _events: events,
        });
        self.open_automation_page(AutomationPage::ScriptBindings, cx);
    }

    fn script_binding_choices(&self, kind: BindingKind) -> BindingCatalog {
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

    fn submit_script_bindings(&mut self, cx: &mut Context<Self>) {
        let Some(mount) = &self.commands.scripts.ui.pending else {
            return;
        };
        let prompt = &mount.panel.read(cx).prompt;
        if !prompt.is_complete() {
            self.script_binding_error(cx);
            return;
        }
        let concurrency = prompt.concurrency_limit();
        let batch_alias = prompt.batch_alias.clone();
        let mut bindings = ScriptBindings {
            frozen_program: prompt.program.clone(),
            ..Default::default()
        };
        let mut batch = None;
        for row in &prompt.rows {
            if prompt.is_batch_row(row) {
                let selected = row
                    .batch_selected
                    .iter()
                    .filter_map(|index| row.choices.values.get(*index))
                    .filter_map(|choice| {
                        if let BindingValue::Target(target) = choice {
                            Some(target.clone())
                        } else {
                            None
                        }
                    })
                    .collect::<Vec<_>>();
                batch = Some(selected);
                continue;
            }
            let Some(choice) = row.selected.and_then(|index| row.choices.values.get(index)) else {
                self.script_binding_error(cx);
                return;
            };
            match choice {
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
        let document = prompt.document.clone();
        if let Some(targets) = batch {
            self.commands.scripts.ui.status.clear();
            if self.queue_script_batch(
                document,
                bindings,
                targets,
                batch_alias.expect("validated batch alias"),
                concurrency.expect("validated concurrency"),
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
                Arc::new(nyaterm_automation_runtime::syntax::compile("let s = attach(\"target\");").unwrap()),
                cx,
            );
            let prompt = &app.commands.scripts.ui.pending.as_ref().unwrap().panel.read(cx).prompt;
            assert!(prompt.program.is_some());
            assert_eq!(prompt.batch_alias.as_deref(), Some("target"));
            assert!(prompt.rows[0].selected.is_none());
            assert!(matches!(&prompt.rows[0].choices.values[0], BindingValue::Target(ScriptTarget::Existing {session_id,instance: value}) if session_id == "original" && *value == instance));
            app.session.clear_active_session();
            app.submit_script_bindings(cx);
            assert!(app.commands.scripts.runs.is_empty());
            assert!(app.commands.scripts.ui.pending.is_some());
        });
    }

    #[gpui::test]
    fn parameters_reuse_candidates_and_typing_stays_in_the_panel(cx: &mut TestAppContext) {
        use gpui::{TestBackgroundExecutorExt as _, VisualTestContext};
        use std::rc::Rc;
        cx.executor().allow_parking();
        let _cleanup = TestAppCleanup::new(cx);
        let dir = TestConfigDir::new("nyaterm-script-binding-local");
        let app = app_with_visible_local_session(cx, dir.path(), "original");
        let source = r#"let first = attach("target"); let second = attach("other");"#;
        let install = |cx: &mut TestAppContext| {
            app.update(cx, |app, cx| {
                app.sync_component_theme(cx);
                app.prepare_script_bindings(
                    TerminalMacro::new_script("script".into(), "Script".into(), source.into()),
                    Arc::new(nyaterm_automation_runtime::syntax::compile(source).unwrap()),
                    cx,
                );
                app.commands
                    .scripts
                    .ui
                    .pending
                    .as_ref()
                    .unwrap()
                    .panel
                    .clone()
            })
        };
        let panel = install(cx);
        panel.update(cx, |panel, _| {
            let rows = &panel.prompt.rows;
            assert_eq!(rows.len(), 2);
            assert!(Rc::ptr_eq(&rows[0].choices, &rows[1].choices));
            panel.prompt.batch = true;
        });
        let handle = cx.add_window({
            let panel = panel.clone();
            move |window, cx| nyaterm_ui::nya_root(panel, window, cx)
        });
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.run_until_parked();
        let (field, observation) = visual.update(|window, cx| {
            let _ = window.draw(cx);
            let field = panel
                .read(cx)
                .controls
                .field("script.target_query")
                .unwrap();
            window.focus(&field.read(cx).focus_handle(), cx);
            (
                field,
                cx.observe(&app, |_, _| panic!("parameter edit notified the workspace")),
            )
        });
        visual.simulate_input("original");
        visual.run_until_parked();
        panel.read_with(cx, |panel, _| {
            assert_eq!(panel.prompt.target_query, "original");
            assert_eq!(panel.controls.field("script.target_query").unwrap(), field);
        });
        drop(observation);
        let replacement = install(cx);
        panel.update(cx, |_, cx| cx.emit(super::Request::Cancel));
        cx.run_until_parked();
        app.read_with(cx, |app, _| {
            assert_eq!(
                app.commands.scripts.ui.pending.as_ref().unwrap().panel,
                replacement
            );
            assert!(app.existing_text_input("script.target_query").is_none());
            assert!(app.commands.scripts.runs.is_empty());
        });
    }
}
