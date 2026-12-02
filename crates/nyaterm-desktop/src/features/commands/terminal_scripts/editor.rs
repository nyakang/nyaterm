use gpui::{AppContext, Context, Window};
use nyaterm_automation_runtime::syntax;
use nyaterm_core::terminal_macro::TerminalMacro;
use nyaterm_store::{StoreDomain, store_mutation};
use nyaterm_ui::{NyaInputEvent, NyaInputState};
use rust_i18n::t;

use super::ui_state::ScriptEditor;
use crate::features::{NyaTermApp, runtime_jobs::await_blocking_job};

const TEMPLATE: &str = "let s = attach(\"target\");\ndiscard_pending(s);\nsendln(s, \"show version\");\nwait_regex(s, r\"(?m)^[^\\r\\n]+[>#]\\s*$\", 30000);\nlog(\"Completed\");\n";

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
        self.commands.scripts.ui.open = true;
        self.commands.macros.open = false;
        cx.notify();
    }

    pub(in crate::features) fn edit_terminal_script(
        &mut self,
        document: TerminalMacro,
        expected: Option<TerminalMacro>,
        cx: &mut Context<Self>,
    ) {
        let Ok(script) = document.script_source() else {
            return;
        };
        self.forget_text_inputs("script.");
        let source = cx.new(|cx| NyaInputState::new(cx, script.source).code(Some(14)));
        let subscription = cx.subscribe(&source, |this, _, event, cx| {
            if let NyaInputEvent::Changed(_) = event {
                this.commands.scripts.ui.generation += 1;
                this.commands.scripts.ui.busy = false;
                if let Some(editor) = &mut this.commands.scripts.ui.editor {
                    editor.dirty = true;
                    editor.diagnostics.clear();
                }
                cx.notify();
            }
        });
        self.commands.scripts.ui.generation += 1;
        self.commands.scripts.ui.busy = false;
        self.commands.scripts.ui.pending = None;
        self.commands.scripts.ui.editor = Some(ScriptEditor {
            document,
            expected,
            source,
            diagnostics: Vec::new(),
            dirty: false,
            _subscription: subscription,
        });
        self.commands.scripts.ui.status.clear();
        self.open_terminal_scripts(cx);
    }

    pub(in crate::features) fn script_editor_snapshot(
        &self,
        cx: &Context<Self>,
    ) -> Option<TerminalMacro> {
        let editor = self.commands.scripts.ui.editor.as_ref()?;
        let mut document = editor.document.clone();
        document
            .set_script_source(editor.source.read(cx).value(cx))
            .ok()?;
        Some(document)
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
                        this.commands.scripts.ui.status = t!("macro.saved").into_owned();
                    }
                    Err(_) => this.commands.scripts.ui.status = t!("macro.saveFailed").into_owned(),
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
        self.check_script_document(document, run, cx);
    }

    pub(in crate::features) fn request_script_run(
        &mut self,
        document: TerminalMacro,
        cx: &mut Context<Self>,
    ) {
        self.open_terminal_scripts(cx);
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
        self.commands.scripts.ui.generation += 1;
        let generation = self.commands.scripts.ui.generation;
        self.commands.scripts.ui.busy = true;
        self.commands.scripts.ui.status = t!("script.checking").into_owned();
        let job = self.blocking_jobs.submit_task("script-compile", move |_| {
            syntax::compile(&script.source).map(|program| program.bindings().to_vec())
        });
        cx.spawn(async move |this, cx| {
            let result = await_blocking_job(job).await;
            let _ = this.update(cx, |this, cx| {
                if this.commands.scripts.ui.generation != generation {
                    return;
                }
                this.commands.scripts.ui.busy = false;
                match result {
                    Ok(Ok(bindings)) => {
                        this.commands.scripts.ui.status = t!("script.valid").into_owned();
                        if let Some(editor) = &mut this.commands.scripts.ui.editor {
                            editor.diagnostics.clear();
                        }
                        if run {
                            this.prepare_script_bindings(document, bindings, cx);
                        }
                    }
                    Ok(Err(diagnostics)) => {
                        this.commands.scripts.ui.status = diagnostics
                            .iter()
                            .map(|d| format!("{}:{} {}", d.line, d.column, d.message))
                            .collect::<Vec<_>>()
                            .join("\n");
                        if let Some(editor) = &mut this.commands.scripts.ui.editor {
                            editor.diagnostics = diagnostics;
                        }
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
                if let Some(editor) = &mut self.commands.scripts.ui.editor {
                    editor.document.name = text;
                    editor.dirty = true;
                }
            }
            "description" => {
                if let Some(editor) = &mut self.commands.scripts.ui.editor {
                    editor.document.description = text;
                    editor.dirty = true;
                }
            }
            "concurrency" => {
                if let Some(prompt) = &mut self.commands.scripts.ui.pending {
                    prompt.concurrency = text;
                }
            }
            _ => {}
        }
        cx.notify();
    }

    pub(in crate::features) fn close_script_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commands.scripts.ui.open = false;
        self.commands.scripts.ui.pending = None;
        self.commands.scripts.ui.generation += 1;
        self.commands.scripts.ui.busy = false;
        // Keep the editor entity alive so dismissing the overlay never loses a draft.
        self.focus_terminal_input(window, cx);
        cx.notify();
    }
}
