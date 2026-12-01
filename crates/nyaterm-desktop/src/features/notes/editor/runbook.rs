use gpui::{App, AppContext as _, Context, Window};
use nyaterm_core::terminal::script::{
    ScriptEnvironment, ScriptLanguage, normalize_script, plan_script,
};
use nyaterm_notes_gpui::runbook::{Review, RunbookAction, RunbookHandler, RunbookView, Target};
use rust_i18n::t;
use std::{cell::RefCell, collections::HashSet, rc::Rc, sync::Arc};

use super::NoteEditor;
use crate::features::terminal::note_scripts::{NoteInputCheckpoint, NoteTerminalTarget};

#[derive(Default)]
pub(super) struct NoteRunState {
    target: Option<NoteTerminalTarget>,
    pending: Option<PendingRun>,
    feedback: Option<String>,
    last_target: Option<NoteTerminalTarget>,
}
impl NoteRunState {
    pub(super) fn invalidate(&mut self) {
        if self.pending.take().is_some() {
            self.feedback = Some(t!("notes.runContextChanged").to_string());
        }
    }
}
struct PendingRun {
    target: NoteTerminalTarget,
    checkpoint: NoteInputCheckpoint,
    source: String,
    language: ScriptLanguage,
    environment: Option<ScriptEnvironment>,
    generation: u64,
    risk_reason: String,
    _lease: RunLease,
}
struct RunLease {
    key: String,
    reservations: Rc<RefCell<HashSet<String>>>,
}
impl Drop for RunLease {
    fn drop(&mut self) {
        self.reservations.borrow_mut().remove(&self.key);
    }
}
impl Drop for PendingRun {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.source.zeroize();
    }
}
fn target_key(target: &NoteTerminalTarget) -> String {
    format!("{}:{}", target.instance, target.session_id)
}

impl NoteEditor {
    pub(super) fn runbook_view(&self, cx: &App) -> RunbookView {
        let Some(app) = self.app.upgrade() else {
            return RunbookView::default();
        };
        let app = app.read(cx);
        let targets = app.note_terminal_targets();
        let selected = self.run.target.as_ref().map(|selected| {
            targets
                .iter()
                .find(|target| {
                    target.session_id == selected.session_id && target.instance == selected.instance
                })
                .unwrap_or(selected)
        });
        let checkpoint = self
            .run
            .target
            .as_ref()
            .and_then(|target| app.note_input_checkpoint(target).ok());
        RunbookView {
            targets: targets
                .iter()
                .map(|target| {
                    let checkpoint = app.note_input_checkpoint(target).ok();
                    Target {
                        key: target_key(target),
                        label: target.label.clone(),
                        available: checkpoint.is_some(),
                        insert_available: checkpoint.as_ref().is_some_and(|check| check.ready),
                        multiline_insert_available: checkpoint
                            .as_ref()
                            .is_some_and(|check| check.bracketed),
                    }
                })
                .collect(),
            selected_label: selected.map(|target| target.label.clone()),
            selected_details: selected.map(|target| target.details.clone()),
            selected_key: self.run.target.as_ref().map(target_key),
            selected_available: checkpoint.is_some(),
            insert_available: checkpoint.as_ref().is_some_and(|check| check.ready),
            multiline_insert_available: checkpoint.as_ref().is_some_and(|check| check.bracketed),
            selected_error: self
                .run
                .target
                .as_ref()
                .and_then(|target| app.note_input_checkpoint(target).err()),
            pending: self.run.pending.as_ref().map(|pending| Review {
                target: pending.target.label.clone(),
                target_details: pending.target.details.clone(),
                source: pending.source.clone(),
                environment: pending.environment,
                interpreter: pending
                    .environment
                    .and_then(|environment| {
                        plan_script(pending.language, environment, &pending.source).ok()
                    })
                    .map(|plan| plan.interpreter.to_string()),
                reason: format!(
                    "{}\n{}",
                    if pending.checkpoint.ready {
                        t!("notes.runReviewScript")
                    } else {
                        t!("notes.runUnknownState")
                    },
                    pending.risk_reason
                ),
            }),
            feedback: self.run.feedback.clone(),
            feedback_details: self
                .run
                .last_target
                .as_ref()
                .map(|target| target.details.clone()),
            can_visit: self
                .run
                .last_target
                .as_ref()
                .is_some_and(|target| app.note_target_live(target)),
        }
    }

    pub(super) fn runbook_handler(&self, cx: &Context<Self>) -> RunbookHandler {
        let editor = cx.weak_entity();
        let generation = self.edit_generation;
        Arc::new(move |action, window, cx| {
            let _ = editor.update(cx, |editor, cx| {
                if matches!(action, RunbookAction::Run { .. })
                    && editor.edit_generation != generation
                {
                    editor.run.feedback = Some(t!("notes.runContextChanged").to_string());
                    cx.notify();
                    return;
                }
                editor.handle_runbook_action(action, window, cx);
            });
        })
    }

    fn handle_runbook_action(
        &mut self,
        action: RunbookAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        match action {
            RunbookAction::Select(key) => {
                self.run.target = app
                    .read(cx)
                    .note_terminal_targets()
                    .into_iter()
                    .find(|target| target_key(target) == key);
                self.run.feedback = None;
            }
            RunbookAction::Cancel => {
                self.run.pending = None;
            }
            RunbookAction::Environment(environment) => {
                if let Some(pending) = &mut self.run.pending {
                    pending.environment = Some(environment);
                }
            }
            RunbookAction::Confirm => self.complete_note_run(cx),
            RunbookAction::Visit => {
                if let Some(target) = &self.run.last_target
                    && app.read(cx).note_target_live(target)
                {
                    let id = target.session_id.clone();
                    let main = app.read(cx).shell.main_window();
                    app.update(cx, |app, cx| app.select_session(id, cx));
                    if let Some(main) = main {
                        cx.defer(move |cx| {
                            let _ = cx.update_window(main.into(), |_, window, cx| {
                                window.activate_window();
                                app.update(cx, |app, cx| {
                                    app.focus_active_workspace_surface(window, cx)
                                });
                            });
                        });
                    } else {
                        window.activate_window();
                    }
                }
            }
            RunbookAction::Run {
                code,
                language,
                target,
                insert,
            } => {
                if self.run.pending.is_some() {
                    return;
                }
                self.run.last_target = None;
                let chosen = match target {
                    Some(key) => app
                        .read(cx)
                        .note_terminal_targets()
                        .into_iter()
                        .find(|target| target_key(target) == key),
                    None => self.run.target.clone(),
                };
                let result = (|| {
                    let target = chosen.ok_or_else(|| t!("notes.runChooseTarget").to_string())?;
                    let source = normalize_script(&code)
                        .map_err(|_| t!("notes.runInvalidScript").to_string())?;
                    let language = ScriptLanguage::parse(&language)
                        .ok_or_else(|| t!("notes.runInvalidScript").to_string())?;
                    let checkpoint = app.read(cx).note_input_checkpoint(&target)?;
                    let reservations = app.read(cx).notes.run_reservations.clone();
                    let key = target_key(&target);
                    if !reservations.borrow_mut().insert(key.clone()) {
                        return Err(t!("notes.runPendingTarget").to_string());
                    }
                    let lease = RunLease { key, reservations };
                    if insert {
                        let result = app.update(cx, |app, cx| {
                            app.send_note_terminal_input(&target, &checkpoint, &source, false, cx)
                        });
                        drop(lease);
                        result?;
                        self.run.feedback =
                            Some(format!("{} {}", t!("notes.runInserted"), target.label));
                        self.run.last_target = Some(target);
                        return Ok(());
                    }
                    let assessment = nyaterm_core::capabilities::assess_command_risk(&source);
                    let direct = checkpoint.ready
                        && checkpoint.environment.is_some()
                        && matches!(
                            language,
                            ScriptLanguage::Sh | ScriptLanguage::Bash | ScriptLanguage::Zsh
                        )
                        && assessment.auto_executable
                        && assessment.level == nyaterm_core::RiskLevel::Low;
                    self.run.pending = Some(PendingRun {
                        target,
                        environment: checkpoint.environment,
                        checkpoint,
                        source,
                        language,
                        generation: self.edit_generation,
                        risk_reason: assessment.reason,
                        _lease: lease,
                    });
                    self.run.feedback = None;
                    if direct {
                        self.complete_note_run(cx);
                    }
                    Ok::<_, String>(())
                })();
                if let Err(error) = result {
                    self.run.feedback = Some(error);
                }
            }
        }
        cx.notify();
    }

    fn complete_note_run(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = self.run.pending.take() else {
            return;
        };
        let result = (|| {
            if pending.generation != self.edit_generation {
                return Err(t!("notes.runContextChanged").to_string());
            }
            let environment = pending
                .environment
                .ok_or_else(|| t!("notes.runChooseShell").to_string())?;
            // Changing the chosen shell is an explicit per-request declaration;
            // the observed checkpoint must still match before any bytes are sent.
            let plan = plan_script(pending.language, environment, &pending.source)
                .map_err(|_| t!("notes.runUnsupportedShell").to_string())?;
            let app = self
                .app
                .upgrade()
                .ok_or_else(|| t!("notes.runTargetUnavailable").to_string())?;
            app.update(cx, |app, cx| {
                app.send_note_terminal_input(
                    &pending.target,
                    &pending.checkpoint,
                    &plan.command,
                    true,
                    cx,
                )
            })
        })();
        self.run.feedback = Some(match result {
            Ok(()) => {
                self.run.last_target = Some(pending.target.clone());
                format!("{} {}", t!("notes.runSent"), pending.target.label)
            }
            Err(error) => error,
        });
        cx.notify();
    }
}
