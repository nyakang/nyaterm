use std::{collections::BTreeMap, sync::Arc};

use gpui::Context;
use nyaterm_automation_runtime::batch::Batch;
use nyaterm_core::{SavedConnection, terminal_macro::TerminalMacro};
use nyaterm_i18n::t;

use super::{ScriptBindings, ScriptTarget};
use crate::features::NyaTermApp;

// A waiting target holds only its identity. Every run uses the same
// source, program and connection snapshot captured on submission.
pub(in crate::features) struct ScriptBatch {
    pub(super) schedule: Batch<ScriptTarget>,
    name: String,
    source: Arc<str>,
    bindings: ScriptBindings,
    alias: String,
    pub(super) connections: Arc<BTreeMap<String, SavedConnection>>,
}

impl NyaTermApp {
    pub(super) fn queue_script_batch(
        &mut self,
        document: TerminalMacro,
        bindings: ScriptBindings,
        targets: Vec<ScriptTarget>,
        batch_alias: String,
        concurrency: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(schedule) =
            Batch::new(targets, concurrency).filter(|_| self.commands.scripts.ui.batch.is_none())
        else {
            self.commands.scripts.ui.status = t!("script.batchBusy").into_owned();
            return false;
        };
        let connections = match self
            .snapshot_script_connections(bindings.targets.values().chain(schedule.queued()))
        {
            Ok(connections) => connections,
            Err(error) => {
                self.commands.scripts.ui.status = error;
                return false;
            }
        };
        let Ok(source) = document.script_source() else {
            self.commands.scripts.ui.status = t!("script.invalidDocument").into_owned();
            return false;
        };
        self.commands.scripts.ui.batch = Some(ScriptBatch {
            schedule,
            name: document.name,
            source: source.source.into(),
            bindings,
            alias: batch_alias,
            connections,
        });
        self.pump_script_batch(cx);
        true
    }

    pub(super) fn pump_script_batch(&mut self, cx: &mut Context<Self>) {
        if self.security.screen_locked() {
            self.commands.scripts.ui.cancel_batch();
            return;
        }
        let Some(mut batch) = self.commands.scripts.ui.batch.take() else {
            return;
        };
        batch
            .schedule
            .admit(self.commands.scripts.active.len(), |target| {
                let mut bindings = batch.bindings.clone();
                bindings.targets.insert(batch.alias.clone(), target);
                match self.start_script_run(
                    batch.name.clone(),
                    batch.source.clone(),
                    bindings,
                    batch.connections.clone(),
                    cx,
                ) {
                    Ok(id) => Some(id),
                    Err(error) => {
                        self.commands.scripts.ui.status = error;
                        None
                    }
                }
            });
        if batch.schedule.is_finished() {
            self.commands.scripts.ui.last_batch = batch.schedule.summary();
        } else {
            self.commands.scripts.ui.batch = Some(batch);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext, TestAppContext};
    use nyaterm_core::terminal_macro::TerminalMacro;

    use crate::features::commands::terminal_scripts::{ScriptBindings, ScriptTarget};
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::{TestAppCleanup, TestConfigDir};

    #[test]
    fn batch_freezes_source_and_targets_and_stop_all_discards_pending_runs() {
        let dir = TestConfigDir::new("nyaterm-script-batch-snapshot");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "original");
        cx.update_entity(&app, |app, cx| {
            let mut document = TerminalMacro::new_script("script".into(), "Batch".into(), "sleep(60000);".into());
            let targets = ["a", "b", "c"].into_iter().map(|id| ScriptTarget::Existing {
                session_id: id.into(), instance: 1,
            }).collect();
            app.queue_script_batch(
                document.clone(),
                ScriptBindings::default(),
                targets,
                "console".into(),
                1,
                cx,
            );
            document.set_script_source("fail(\"changed\");".into()).unwrap();
            app.session.clear_active_session();
            let batch = app.commands.scripts.ui.batch.as_ref().unwrap();
            assert_eq!(app.commands.scripts.active.len(), 1);
            assert_eq!(batch.schedule.queued().len(), 2);
            assert_eq!(batch.source.as_ref(), "sleep(60000);");
            assert_eq!(batch.alias, "console");
            assert!(matches!(&batch.schedule.queued()[0], ScriptTarget::Existing { session_id, .. } if session_id == "b"));
            app.stop_all_terminal_scripts(cx);
            assert!(app.commands.scripts.ui.batch.is_none());
            assert!(app.commands.scripts.runs.iter().all(|run| run.finished));
            assert_eq!(app.commands.scripts.ui.batch_summary().cancelled, 3);
            app.pump_script_batch(cx);
            assert_eq!(app.commands.scripts.runs.len(), 1);
        });
    }

    #[test]
    fn full_batch_shares_source_and_materializes_only_admitted_bindings() {
        use std::sync::Arc;
        let dir = TestConfigDir::new("nyaterm-script-batch-full");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "original");
        cx.update_entity(&app, |app, cx| {
            let source = format!("sleep(60000);{}", " ".repeat(65536));
            let program = Arc::new(nyaterm_automation_runtime::syntax::compile(&source).unwrap());
            let document = TerminalMacro::new_script("script".into(), "Batch".into(), source);
            let targets = (0..256)
                .map(|i| ScriptTarget::Existing {
                    session_id: i.to_string(),
                    instance: 1,
                })
                .collect();
            let bindings = ScriptBindings {
                frozen_program: Some(program.clone()),
                ..Default::default()
            };
            assert!(app.queue_script_batch(document, bindings, targets, "console".into(), 2, cx));
            let scripts = &app.commands.scripts;
            let batch = scripts.ui.batch.as_ref().unwrap();
            assert_eq!(batch.schedule.queued().len(), 254);
            assert_eq!(scripts.active.len(), 2);
            assert!(batch.bindings.targets.is_empty());
            for view in &scripts.runs {
                assert!(Arc::ptr_eq(&batch.source, &view.source));
                assert!(Arc::ptr_eq(
                    &program,
                    scripts.active[&view.id]
                        .bindings
                        .frozen_program
                        .as_ref()
                        .unwrap()
                ));
            }
            app.stop_terminal_script(1, cx);
            let third = &app.commands.scripts.active[&3].bindings.targets["console"];
            assert!(
                matches!(third, ScriptTarget::Existing { session_id, .. } if session_id == "2")
            );
            app.stop_all_terminal_scripts(cx);
            assert_eq!(app.commands.scripts.ui.batch_summary().cancelled, 256);
        });
    }
}
