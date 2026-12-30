use gpui::{AppContext, Context, Window};
use nyaterm_automation_runtime::syntax;
use nyaterm_core::terminal_macro::TerminalMacro;
use nyaterm_i18n::t;
use nyaterm_store::{StoreDomain, store_mutation};
use nyaterm_ui::{
    NyaDocumentEditorEvent, NyaDocumentEditorState, document_snapshot::NyaDocumentSnapshot,
};

use super::ui_state::{ScriptEditor, ScriptSource};
use crate::features::{
    NyaTermApp, commands::automation::AutomationPage, runtime_jobs::await_blocking_job,
};

const TEMPLATE: &str = "let s = attach(\"target\");\ndiscard_pending(s);\nsendln(s, \"show version\");\nwait_regex(s, r\"(?m)^[^\\r\\n]+[>#]\\s*$\", 30000);\nlog(\"Completed\");\n";

#[cfg(test)]
mod tests;

impl NyaTermApp {
    pub(in crate::features) fn new_terminal_script(&mut self, cx: &mut Context<Self>) {
        self.edit_terminal_script(
            TerminalMacro::new_script(
                nyaterm_core::uuid(),
                t!("script.untitled").into_owned(),
                TEMPLATE.into(),
            ),
            None,
            cx,
        );
    }

    pub(in crate::features) fn open_terminal_scripts(&mut self, cx: &mut Context<Self>) {
        self.open_automation_page(AutomationPage::Runs, cx);
    }

    pub(in crate::features) fn edit_terminal_script(
        &mut self,
        document: TerminalMacro,
        expected: Option<TerminalMacro>,
        cx: &mut Context<Self>,
    ) {
        self.request_automation_edit(document, expected, cx);
    }

    pub(in crate::features) fn edit_terminal_script_now(
        &mut self,
        document: TerminalMacro,
        expected: Option<TerminalMacro>,
        cx: &mut Context<Self>,
    ) {
        let Ok(script) = document.script_source() else {
            return;
        };
        self.forget_text_inputs("script.");
        self.commands.scripts.ui.generation += 1;
        self.commands.scripts.ui.editor_generation += 1;
        self.commands.scripts.ui.busy = false;
        self.commands.scripts.ui.pending = None;
        self.commands.scripts.ui.editor = Some(ScriptEditor {
            document,
            expected,
            source: ScriptSource::Dormant(script.source),
            diagnostics: Vec::new(),
            dirty: false,
            checks: Default::default(),
        });
        self.commands.scripts.ui.status.clear();
        self.commands.macros.status.clear();
        self.open_automation_page(AutomationPage::ScriptEditor, cx);
    }

    pub(in crate::features) fn mount_script_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = &mut self.commands.scripts.ui.editor else {
            return;
        };
        let ScriptSource::Dormant(source) = &mut editor.source else {
            return;
        };
        let source = std::mem::take(source);
        let entity = cx.new(|cx| {
            let mut editor = NyaDocumentEditorState::new_source(window, cx, source, "nyascript");
            editor.set_language_support(
                "nyascript",
                super::editor_language::script_language_support(),
                cx,
            );
            editor
        });
        let subscription = cx.subscribe(&entity, |this, source, event, cx| {
            let current_source = this.commands.scripts.ui.editor.as_ref().is_some_and(|editor| {
                matches!(&editor.source, ScriptSource::Mounted { entity, .. } if entity == &source)
            });
            if !current_source {
                return;
            }
            if let NyaDocumentEditorEvent::Changed(snapshot) = event {
                if let Some(editor) = &mut this.commands.scripts.ui.editor {
                    editor.dirty = true;
                    editor.checks.revision += 1;
                    editor.diagnostics.clear();
                }
                source.update(cx, |source, cx| source.set_source_diagnostics(&[], cx));
                this.queue_script_editor_check(snapshot.clone(), None, false, cx);
            }
            cx.notify();
        });
        entity.update(cx, |editor, cx| editor.focus(window, cx));
        self.commands
            .scripts
            .ui
            .editor
            .as_mut()
            .expect("script editor")
            .source = ScriptSource::Mounted {
            entity: entity.clone(),
            _subscription: subscription,
        };
        let snapshot = entity.read(cx).snapshot(cx);
        self.queue_script_editor_check(snapshot, None, false, cx);
    }

    pub(in crate::features) fn unmount_script_editor(&mut self, cx: &mut Context<Self>) {
        self.commands.scripts.ui.editor_generation += 1;
        let Some(editor) = &mut self.commands.scripts.ui.editor else {
            return;
        };
        if let ScriptSource::Mounted { entity, .. } = &editor.source {
            editor.source = ScriptSource::Dormant(entity.read(cx).value(cx));
        }
        editor.checks = Default::default();
    }

    pub(in crate::features) fn focus_script_editor(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(ScriptSource::Mounted { entity, .. }) = self
            .commands
            .scripts
            .ui
            .editor
            .as_ref()
            .map(|editor| &editor.source)
        {
            entity
                .clone()
                .update(cx, |editor, cx| editor.focus(window, cx));
        }
    }

    pub(in crate::features) fn script_editor_snapshot(
        &self,
        cx: &Context<Self>,
    ) -> Option<TerminalMacro> {
        let editor = self.commands.scripts.ui.editor.as_ref()?;
        let mut document = editor.document.clone();
        let source = match &editor.source {
            ScriptSource::Dormant(source) => source.clone(),
            ScriptSource::Mounted { entity, .. } => entity.read(cx).value(cx),
        };
        document.set_script_source(source).ok()?;
        Some(document)
    }

    pub(in crate::features) fn script_editor_is_dirty(&self, _cx: &Context<Self>) -> bool {
        self.commands
            .scripts
            .ui
            .editor
            .as_ref()
            .is_some_and(|editor| editor.dirty || editor.expected.is_none())
    }

    #[cfg(test)]
    pub(in crate::features) fn script_editor_entity_for_test(
        &self,
    ) -> Option<gpui::Entity<NyaDocumentEditorState>> {
        match &self.commands.scripts.ui.editor.as_ref()?.source {
            ScriptSource::Mounted { entity, .. } => Some(entity.clone()),
            ScriptSource::Dormant(_) => None,
        }
    }

    pub(in crate::features) fn save_terminal_script(&mut self, cx: &mut Context<Self>) {
        if self.commands.macros.busy {
            return;
        }
        let Some(document) = self.script_editor_snapshot(cx) else {
            self.commands.scripts.ui.status = t!("script.invalidDocument").into_owned();
            cx.notify();
            return;
        };
        let expected = self
            .commands
            .scripts
            .ui
            .editor
            .as_ref()
            .and_then(|e| e.expected.clone());
        let submitted = document.clone();
        self.commands.macros.busy = true;
        self.activate_terminal_macro_sync(cx);
        self.submit_store_request(
            0,
            store_mutation(StoreDomain::Commands, move |store| {
                store.upsert_terminal_macro(document, expected.as_ref())
            }),
            move |this, event, cx| {
                this.commands.macros.busy = false;
                match event.outcome {
                    Ok(catalog) => {
                        this.commands.macros.catalog = catalog;
                        let unchanged =
                            this.script_editor_snapshot(cx).as_ref() == Some(&submitted);
                        if let Some(editor) = &mut this.commands.scripts.ui.editor
                            && editor.document.id == submitted.id
                        {
                            editor.expected = Some(submitted.clone());
                            if unchanged {
                                editor.dirty = false;
                            }
                        }
                        this.commands.scripts.ui.status = t!("automation.saved").into_owned();
                        this.automation_save_completed(&submitted, cx);
                    }
                    Err(_) => {
                        this.commands.scripts.ui.status = t!("macro.saveFailed").into_owned();
                        this.automation_save_failed();
                    }
                }
                cx.notify();
            },
            cx,
        );
    }

    pub(in crate::features) fn check_script_editor(&mut self, run: bool, cx: &mut Context<Self>) {
        let Some(document) = self.script_editor_snapshot(cx) else {
            return;
        };
        let snapshot = match self
            .commands
            .scripts
            .ui
            .editor
            .as_ref()
            .map(|editor| &editor.source)
        {
            Some(ScriptSource::Mounted { entity, .. }) => entity.read(cx).snapshot(cx),
            Some(ScriptSource::Dormant(source)) => NyaDocumentSnapshot::from(source.as_str()),
            None => return,
        };
        self.queue_script_editor_check(snapshot, run.then_some(document), true, cx);
    }

    fn queue_script_editor_check(
        &mut self,
        snapshot: NyaDocumentSnapshot,
        run: Option<TerminalMacro>,
        immediate: bool,
        cx: &mut Context<Self>,
    ) {
        let generation = self.commands.scripts.ui.editor_generation;
        let run_request = if run.is_some() {
            self.commands.scripts.ui.generation += 1;
            self.commands.scripts.ui.busy = false;
            Some(self.commands.scripts.ui.generation)
        } else {
            None
        };
        let Some(editor) = &mut self.commands.scripts.ui.editor else {
            return;
        };
        editor.checks.debounce.take();
        let id = editor.checks.queue(snapshot, run, immediate);
        editor
            .checks
            .pending
            .as_mut()
            .expect("queued check")
            .run_request = run_request;
        editor.checks.status = t!("script.checking").into_owned();
        if immediate {
            self.pump_script_editor_check(cx);
        } else {
            let task = cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(500))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if this.commands.scripts.ui.editor_generation != generation {
                        return;
                    }
                    let Some(pending) = this
                        .commands
                        .scripts
                        .ui
                        .editor
                        .as_mut()
                        .and_then(|editor| editor.checks.pending.as_mut())
                    else {
                        return;
                    };
                    if pending.id != id {
                        return;
                    }
                    pending.ready = true;
                    this.pump_script_editor_check(cx);
                });
            });
            self.commands
                .scripts
                .ui
                .editor
                .as_mut()
                .expect("script editor")
                .checks
                .debounce = Some(task);
        }
        cx.notify();
    }

    fn pump_script_editor_check(&mut self, cx: &mut Context<Self>) {
        let generation = self.commands.scripts.ui.editor_generation;
        let Some(check) = self
            .commands
            .scripts
            .ui
            .editor
            .as_mut()
            .and_then(|editor| editor.checks.take_ready())
        else {
            return;
        };
        let snapshot = check.snapshot;
        let job = self
            .blocking_jobs
            .submit_task("script-editor-compile", move |_| {
                syntax::compile(snapshot.as_str())
            });
        cx.spawn(async move |this, cx| {
            let result = await_blocking_job(job).await;
            let _ = this.update(cx, |this, cx| {
                if this.commands.scripts.ui.editor_generation != generation {
                    return;
                }
                let Some(editor) = &mut this.commands.scripts.ui.editor else {
                    return;
                };
                if editor.checks.in_flight != Some(check.id) {
                    return;
                }
                editor.checks.in_flight = None;
                let current = editor.checks.revision == check.revision
                    && editor.checks.next_request == check.id;
                let mut checked_program = None;
                if current {
                    match result {
                        Ok(Ok(program)) => {
                            editor.checks.status = if program.warnings().is_empty() {
                                t!("script.valid")
                            } else {
                                t!("script.validWithWarnings")
                            }
                            .into_owned();
                            editor.diagnostics = program.warnings().to_vec();
                            checked_program = Some(program);
                        }
                        Ok(Err(diagnostics)) => {
                            editor.checks.status = t!("script.checkFailed").into_owned();
                            editor.diagnostics = diagnostics;
                        }
                        Err(_) => editor.checks.status = t!("macro.failed").into_owned(),
                    }
                    if let ScriptSource::Mounted { entity, .. } = &editor.source {
                        let diagnostics =
                            super::editor_language::source_diagnostics(&editor.diagnostics);
                        entity.update(cx, |editor, cx| {
                            editor.set_source_diagnostics(&diagnostics, cx)
                        });
                    }
                }
                let run_current = check.run_request == Some(this.commands.scripts.ui.generation);
                if let (true, Some(document), Some(program)) =
                    (current && run_current, check.run, checked_program)
                {
                    this.prepare_script_bindings(
                        document,
                        program.bindings().to_vec(),
                        std::sync::Arc::new(program),
                        cx,
                    );
                }
                this.pump_script_editor_check(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::features) fn request_script_run(
        &mut self,
        document: TerminalMacro,
        cx: &mut Context<Self>,
    ) {
        self.open_automation_window(cx);
        self.check_script_document(document, true, cx);
    }

    fn check_script_document(
        &mut self,
        document: TerminalMacro,
        run: bool,
        cx: &mut Context<Self>,
    ) {
        let Ok(script) = document.script_source() else {
            return;
        };
        self.commands.macros.status.clear();
        self.commands.scripts.ui.generation += 1;
        let generation = self.commands.scripts.ui.generation;
        self.commands.scripts.ui.busy = true;
        self.commands.scripts.ui.status = t!("script.checking").into_owned();
        let job = self
            .blocking_jobs
            .submit_task("script-compile", move |_| syntax::compile(&script.source));
        cx.spawn(async move |this, cx| {
            let result = await_blocking_job(job).await;
            let _ = this.update(cx, |this, cx| {
                if this.commands.scripts.ui.generation != generation {
                    return;
                }
                this.commands.scripts.ui.busy = false;
                match result {
                    Ok(Ok(program)) => {
                        this.commands.scripts.ui.status = if program.warnings().is_empty() {
                            t!("script.valid").into_owned()
                        } else {
                            program
                                .warnings()
                                .iter()
                                .map(|d| format!("{}:{} {}", d.line, d.column, d.message))
                                .collect::<Vec<_>>()
                                .join("\n")
                        };
                        if run {
                            this.prepare_script_bindings(
                                document,
                                program.bindings().to_vec(),
                                std::sync::Arc::new(program),
                                cx,
                            );
                        }
                    }
                    Ok(Err(diagnostics)) => {
                        this.commands.scripts.ui.status = diagnostics
                            .iter()
                            .map(|d| format!("{}:{} {}", d.line, d.column, d.message))
                            .collect::<Vec<_>>()
                            .join("\n");
                    }
                    Err(_) => this.commands.scripts.ui.status = t!("macro.failed").into_owned(),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(in crate::features) fn apply_script_input(
        &mut self,
        field: &str,
        text: String,
        cx: &mut Context<Self>,
    ) {
        match field {
            "name" => {
                if let Some(editor) = &mut self.commands.scripts.ui.editor
                    && editor.document.name != text
                {
                    editor.document.name = text;
                    editor.dirty = true;
                }
            }
            "description" => {
                if let Some(editor) = &mut self.commands.scripts.ui.editor
                    && editor.document.description != text
                {
                    editor.document.description = text;
                    editor.dirty = true;
                }
            }
            "concurrency" => {
                if let Some(prompt) = &mut self.commands.scripts.ui.pending {
                    prompt.concurrency = text;
                }
            }
            "target_query" => {
                if let Some(prompt) = &mut self.commands.scripts.ui.pending {
                    prompt.target_query = text;
                }
            }
            _ => {}
        }
        cx.notify();
    }
}
