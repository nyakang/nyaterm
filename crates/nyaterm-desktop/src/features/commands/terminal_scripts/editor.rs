mod panel;

use crate::features::{
    NyaTermApp, commands::automation::AutomationPage, local_form::FormAppearance,
    runtime_jobs::await_blocking_job,
};
use gpui::{AppContext as _, Context, Entity, Subscription, Window};
use nyaterm_automation_runtime::syntax;
use nyaterm_core::terminal_macro::TerminalMacro;
use nyaterm_i18n::t;
use nyaterm_store::{StoreDomain, store_mutation};
use panel::{Request, ScriptEditorPanel, ScriptSource, Settings};
use std::sync::Arc;

pub(in crate::features) struct ScriptMount {
    pub(in crate::features) panel: Entity<ScriptEditorPanel>,
    _events: Subscription,
}

fn settings(app: &NyaTermApp) -> Settings {
    Settings {
        appearance: FormAppearance::from_app(app),
        source_font: app.gpui_configured_terminal_font().font(),
        saving: app.commands.macros.busy,
        status: app.commands.scripts.ui.status.clone(),
    }
}

impl ScriptMount {
    pub(in crate::features) fn sync(
        &self,
        app: &NyaTermApp,
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        let settings = settings(app);
        let categories = app.commands.quick_command_categories();
        let panel = self.panel.read(cx);
        if panel.settings == settings
            && panel.categories == categories
            && matches!(panel.source, ScriptSource::Mounted { .. })
        {
            return;
        }
        self.panel.update(cx, |panel, cx| {
            panel.mount(window, cx);
            if let ScriptSource::Mounted { entity, .. } = &panel.source {
                entity.update(cx, |source, cx| {
                    source.set_font(settings.source_font.clone(), cx);
                    source.set_font_size(settings.appearance.size, cx);
                });
            }
            panel.settings = settings;
            if panel.categories != categories {
                panel.categories = categories.to_vec();
            }
            cx.notify();
        });
    }
}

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

        self.commands.scripts.ui.busy = false;
        self.commands.scripts.ui.pending = None;
        self.commands.scripts.ui.status.clear();
        self.commands.macros.status.clear();
        let panel = cx.new(|_| {
            ScriptEditorPanel::new(
                document,
                expected,
                script.source,
                self.blocking_jobs.clone(),
                settings(self),
                self.commands.quick_command_categories().to_vec(),
            )
        });
        let events = cx.subscribe(&panel, |app, origin, event, cx| {
            if app.security.screen_locked()
                || app
                    .commands
                    .scripts
                    .ui
                    .editor
                    .as_ref()
                    .is_none_or(|mount| mount.panel != origin)
            {
                return;
            }
            match event {
                Request::Checked {
                    generation,
                    document,
                    program,
                } => {
                    if *generation == app.commands.scripts.ui.generation {
                        app.prepare_script_bindings(
                            (**document).clone(),
                            program.bindings().to_vec(),
                            program.clone(),
                            cx,
                        );
                        cx.notify();
                    }
                }
                _ if app.commands.automation.page != AutomationPage::ScriptEditor
                    || !app.commands.automation.window.is_open() => {}

                Request::Library => app.show_automation_library(cx),
                Request::Save => app.save_terminal_script(cx),
                Request::Run => app.check_and_run_script(cx),
            }
        });
        self.commands.scripts.ui.editor = Some(ScriptMount {
            panel,
            _events: events,
        });
        self.open_automation_page(AutomationPage::ScriptEditor, cx);
    }

    pub(in crate::features) fn save_terminal_script(&mut self, cx: &mut Context<Self>) {
        if self.commands.macros.busy || self.security.screen_locked() {
            return;
        }
        let Some(mount) = &self.commands.scripts.ui.editor else {
            return;
        };
        let panel = mount.panel.read(cx);
        let Some(document) = panel.snapshot(cx) else {
            self.commands.scripts.ui.status = t!("script.invalidDocument").into_owned();
            cx.notify();
            return;
        };
        let origin = mount.panel.entity_id();
        let expected = panel.expected.clone();
        let submitted = Arc::new(document);
        let document = submitted.clone();
        self.commands.macros.busy = true;
        self.activate_terminal_macro_sync(cx);
        self.submit_store_request(
            0,
            store_mutation(StoreDomain::Commands, move |store| {
                store.upsert_terminal_macro((*document).clone(), expected.as_deref())
            }),
            move |this, event, cx| {
                this.commands.macros.busy = false;
                let panel = this
                    .commands
                    .scripts
                    .ui
                    .editor
                    .as_ref()
                    .filter(|mount| mount.panel.entity_id() == origin)
                    .map(|mount| mount.panel.clone());
                match event.outcome {
                    Ok(catalog) => {
                        this.commands.macros.catalog = catalog;
                        if let Some(panel) = panel {
                            panel.update(cx, |panel, cx| {
                                if panel.snapshot(cx).as_ref() == Some(submitted.as_ref()) {
                                    panel.dirty = false;
                                }
                                panel.expected = Some(submitted.clone());
                                cx.notify();
                            });
                            this.commands.scripts.ui.status = t!("automation.saved").into_owned();
                            this.automation_save_completed(&submitted, cx);
                        } else {
                            this.automation_save_failed();
                        }
                    }
                    Err(_) => {
                        if panel.is_some() {
                            this.commands.scripts.ui.status = t!("macro.saveFailed").into_owned();
                        }
                        this.automation_save_failed();
                    }
                }
                cx.notify();
            },
            cx,
        );
    }

    fn check_and_run_script(&mut self, cx: &mut Context<Self>) {
        let ui = &mut self.commands.scripts.ui;
        let Some(mount) = &ui.editor else { return };
        let Some(document) = mount.panel.read(cx).snapshot(cx) else {
            return;
        };
        ui.generation += 1;
        ui.busy = false;
        mount.panel.update(cx, |panel, cx| {
            panel.check(Some((ui.generation, document)), cx)
        });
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
