use std::collections::BTreeSet;

use gpui::Context;
use nyaterm_core::terminal_macro::TerminalMacro;
use nyaterm_i18n::t;

use super::{
    ScriptBindings, ScriptTarget,
    ui_state::{ScriptBatch, ScriptBatchSummary},
};
use crate::features::NyaTermApp;

impl NyaTermApp {
    pub(super) fn queue_script_batch(
        &mut self,
        document: TerminalMacro,
        mut bindings: ScriptBindings,
        targets: Vec<ScriptTarget>,
        batch_alias: String,
        concurrency: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.commands.scripts.ui.batch.is_some() || targets.len() > 256 {
            self.commands.scripts.ui.status = t!("script.batchBusy").into_owned();
            return false;
        }
        let connections = match self
            .snapshot_script_connections(bindings.targets.values().chain(targets.iter()))
        {
            Ok(connections) => connections,
            Err(error) => {
                self.commands.scripts.ui.status = error;
                return false;
            }
        };
        // Every queued root uses the same run-click snapshot, including roots
        // launched after an earlier target completes.
        bindings.frozen_connections = Some(connections);
        let Ok(source) = document.script_source() else {
            self.commands.scripts.ui.status = t!("script.invalidDocument").into_owned();
            return false;
        };
        bindings.frozen_source = Some(source.source.into());
        self.commands.scripts.ui.batch_summary = ScriptBatchSummary {
            total: targets.len(),
            ..Default::default()
        };
        let queued = targets
            .into_iter()
            .map(|target| {
                let mut bindings = bindings.clone();
                bindings.targets.insert(batch_alias.clone(), target);
                (document.clone(), bindings)
            })
            .collect();
        self.commands.scripts.ui.batch = Some(ScriptBatch {
            queued,
            active: BTreeSet::new(),
            concurrency: concurrency.clamp(1, 16),
        });
        self.pump_script_batch(cx);
        true
    }

    pub(in crate::features) fn pump_script_batch(&mut self, cx: &mut Context<Self>) {
        let Some(mut batch) = self.commands.scripts.ui.batch.take() else {
            return;
        };
        if self.security.screen_locked() {
            self.commands.scripts.ui.batch_summary.cancelled +=
                batch.queued.len() + batch.active.len();
            return;
        }
        let completed: Vec<_> = batch
            .active
            .iter()
            .filter_map(|id| {
                self.commands
                    .scripts
                    .runs
                    .iter()
                    .find(|run| run.id == *id && run.finished)
                    .map(|run| (*id, run.status.clone()))
            })
            .collect();
        for (id, status) in completed {
            batch.active.remove(&id);
            match status.as_str() {
                "succeeded" => self.commands.scripts.ui.batch_summary.succeeded += 1,
                "cancelled" => self.commands.scripts.ui.batch_summary.cancelled += 1,
                _ => self.commands.scripts.ui.batch_summary.failed += 1,
            }
        }
        while batch.active.len() < batch.concurrency {
            if self
                .commands
                .scripts
                .runs
                .iter()
                .filter(|run| !run.finished)
                .count()
                >= 16
            {
                break;
            }
            let Some((document, bindings)) = batch.queued.pop_front() else {
                break;
            };
            match self.run_terminal_script(document, bindings, cx) {
                Ok(id) => {
                    batch.active.insert(id);
                }
                Err(error) => {
                    self.commands.scripts.ui.batch_summary.failed += 1;
                    self.commands.scripts.ui.status = error;
                }
            }
        }
        if !batch.queued.is_empty() || !batch.active.is_empty() {
            self.commands.scripts.ui.batch = Some(batch);
        }
        cx.notify();
    }

    pub(in crate::features) fn cancel_script_batch(&mut self) {
        if let Some(batch) = self.commands.scripts.ui.batch.take() {
            self.commands.scripts.ui.batch_summary.cancelled +=
                batch.queued.len() + batch.active.len();
        }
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
            assert_eq!(batch.active.len(), 1);
            assert_eq!(batch.queued.len(), 2);
            assert_eq!(batch.queued[0].0.script_source().unwrap().source, "sleep(60000);");
            assert!(matches!(batch.queued[0].1.targets.get("console"), Some(ScriptTarget::Existing {session_id,..}) if session_id == "b"));
            app.stop_all_terminal_scripts(cx);
            assert!(app.commands.scripts.ui.batch.is_none());
            assert!(app.commands.scripts.runs.iter().all(|run| run.finished));
            assert_eq!(app.commands.scripts.ui.batch_summary.cancelled, 3);
            app.pump_script_batch(cx);
            assert_eq!(app.commands.scripts.runs.len(), 1);
        });
    }
}
