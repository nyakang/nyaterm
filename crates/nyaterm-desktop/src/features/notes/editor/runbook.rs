use gpui::{App, AppContext as _, Context, Window};
use nyaterm_core::terminal::script::{
    ScriptDispatch, ScriptEnvironment, ScriptLanguage, normalize_script, plan_script,
};
use nyaterm_i18n::t;
use nyaterm_notes_gpui::runbook::{Review, RunbookAction, RunbookHandler, RunbookView, Target};
use std::{
    collections::HashMap,
    ops::Range,
    sync::{Arc, Mutex},
};

type CommandCache = HashMap<(ScriptLanguage, String), Option<Vec<Range<usize>>>>;

use super::NoteEditor;
use crate::features::terminal::note_scripts::NoteTerminalTarget;

#[derive(Default)]
pub(super) struct NoteRunState {
    command_cache: Arc<Mutex<CommandCache>>,
    target: Option<NoteTerminalTarget>,
    pending: Option<PendingRun>,
    feedback: Option<String>,
    last_target: Option<NoteTerminalTarget>,
}
impl NoteRunState {
    pub(super) fn needs_terminal_context(&self) -> bool {
        self.target.is_some() || self.pending.is_some() || self.last_target.is_some()
    }

    fn clear_target(&mut self) {
        self.target = None;
        self.pending = None;
        self.feedback = None;
        self.last_target = None;
    }

    fn command_groups(&self) -> nyaterm_notes_gpui::runbook::CommandGrouping {
        let cache = self.command_cache.clone();
        Arc::new(move |language, source| {
            if source.len() > nyaterm_core::terminal::script::MAX_SCRIPT_BYTES {
                return None;
            }
            let key = (language, source.to_string());
            let mut cache = cache.lock().ok()?;
            cache
                .entry(key)
                .or_insert_with(|| {
                    nyaterm_core::terminal::script::commands::command_ranges(language, source)
                })
                .clone()
        })
    }

    pub(super) fn invalidate(&mut self) {
        self.command_cache = Arc::default();
        if self.pending.take().is_some() {
            self.feedback = Some(t!("notes.runContextChanged").to_string());
        }
    }
}
struct PendingRun {
    target: NoteTerminalTarget,
    source: String,
    language: ScriptLanguage,
    environment: Option<ScriptEnvironment>,
    generation: u64,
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
        if !self.has_executable_code && !self.run.needs_terminal_context() {
            return RunbookView {
                feedback: self.run.feedback.clone(),
                ..Default::default()
            };
        }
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
        let input = self
            .run
            .target
            .as_ref()
            .and_then(|target| app.note_terminal_input(target).ok());
        RunbookView {
            command_groups: Some(self.run.command_groups()),
            targets: targets
                .iter()
                .map(|target| {
                    let input = app.note_terminal_input(target).ok();
                    Target {
                        key: target_key(target),
                        label: target.label.clone(),
                        details: target.details.clone(),
                        environment: input.as_ref().and_then(|input| input.environment),
                        available: input.is_some(),
                        insert_available: input.is_some(),
                        multiline_insert_available: input
                            .as_ref()
                            .is_some_and(|check| check.bracketed),
                    }
                })
                .collect(),
            selected_label: selected.map(|target| target.label.clone()),
            selected_details: selected.map(|target| target.details.clone()),
            selected_key: self.run.target.as_ref().map(target_key),
            selected_available: input.is_some(),
            insert_available: input.is_some(),
            multiline_insert_available: input.as_ref().is_some_and(|check| check.bracketed),
            selected_error: self
                .run
                .target
                .as_ref()
                .and_then(|target| app.note_terminal_input(target).err()),
            selected_environment: input.as_ref().and_then(|input| input.environment),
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
                reason: t!("notes.runReviewScript").to_string(),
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
                editor.sync_target_observation(cx);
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
                if self.run.pending.is_some() {
                    return;
                }
                self.run.target = app
                    .read(cx)
                    .note_terminal_targets()
                    .into_iter()
                    .find(|target| target_key(target) == key);
                self.run.feedback = None;
            }
            RunbookAction::ClearTarget => {
                self.run.clear_target();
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
                    let input = app.read(cx).note_terminal_input(&target)?;
                    if insert {
                        let result = app.update(cx, |app, cx| {
                            app.send_note_terminal_input(&target, &source, false, cx)
                        });
                        result?;
                        self.run.feedback =
                            Some(format!("{} {}", t!("notes.runInserted"), target.label));
                        self.run.last_target = Some(target);
                        return Ok(());
                    }
                    let direct = input.environment.is_some()
                        && matches!(
                            language,
                            ScriptLanguage::Sh | ScriptLanguage::Bash | ScriptLanguage::Zsh
                        );
                    self.run.pending = Some(PendingRun {
                        target,
                        environment: input.environment,
                        source,
                        language,
                        generation: self.edit_generation,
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
            let plan = plan_script(pending.language, environment, &pending.source)
                .map_err(|_| t!("notes.runUnsupportedShell").to_string())?;
            let app = self
                .app
                .upgrade()
                .ok_or_else(|| t!("notes.runTargetUnavailable").to_string())?;
            app.update(cx, |app, cx| match plan.dispatch {
                ScriptDispatch::Interpreter => {
                    app.send_note_terminal_input(&pending.target, &plan.command, true, cx)
                }
                ScriptDispatch::LineByLine => {
                    app.send_note_terminal_lines(&pending.target, &plan.command, cx)
                }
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

#[cfg(test)]
mod tests {
    use super::{NoteRunState, PendingRun};
    use crate::features::terminal::note_scripts::NoteTerminalTarget;
    use nyaterm_core::terminal::script::{ScriptEnvironment, ScriptLanguage};

    #[test]
    fn clearing_target_cancels_review_and_drops_feedback_for_the_old_session() {
        let target = NoteTerminalTarget {
            session_id: "target".into(),
            instance: 7,
            label: "Server".into(),
            details: "Server localhost".into(),
        };
        let mut run = NoteRunState {
            target: Some(target.clone()),
            pending: Some(PendingRun {
                target: target.clone(),
                source: "pwd".into(),
                language: ScriptLanguage::Bash,
                environment: Some(ScriptEnvironment::Posix),
                generation: 1,
            }),
            feedback: Some("Sent".into()),
            last_target: Some(target),
            ..Default::default()
        };
        run.clear_target();
        assert!(run.target.is_none());
        assert!(run.pending.is_none());
        assert!(run.feedback.is_none());
        assert!(run.last_target.is_none());
    }
}
