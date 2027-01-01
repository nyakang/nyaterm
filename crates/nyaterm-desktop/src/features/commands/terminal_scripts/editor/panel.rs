//! A script editor owns the mounted source and the only automatic compile queue.
use super::super::editor_language;
use crate::blocking_jobs::BlockingJobScheduler;
use crate::features::{
    local_form::{FormAppearance, LocalForm},
    runtime_jobs::await_blocking_job,
    text_inputs::TextInputSetup,
};
use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, Font, IntoElement, Render, Subscription,
    Task, Window, div, prelude::*, px,
};
use nyaterm_automation_runtime::syntax::{self, Diagnostic, DiagnosticSeverity, Program};
use nyaterm_commands_gpui::scripts::{self, ScriptAction};
use nyaterm_core::{QuickCommandCategory, terminal_macro::TerminalMacro};
use nyaterm_i18n::t;
use nyaterm_ui::{
    NyaDocumentEditorEvent, NyaDocumentEditorState, NyaInputShell, NyaSelect, NyaSelectOption,
    document_snapshot::NyaDocumentSnapshot,
};
use std::sync::Arc;

pub(super) enum Request {
    Library,
    Save,
    Run,
    Checked {
        generation: u64,
        document: Box<TerminalMacro>,
        program: Arc<Program>,
    },
}
impl EventEmitter<Request> for ScriptEditorPanel {}

#[derive(PartialEq)]
pub(super) struct Settings {
    pub appearance: FormAppearance,
    pub source_font: Font,
    pub saving: bool,
    pub status: String,
}

pub(in crate::features) struct ScriptEditorPanel {
    pub(super) settings: Settings,
    pub(super) categories: Vec<QuickCommandCategory>,
    pub(super) document: TerminalMacro,
    pub(super) expected: Option<Arc<TerminalMacro>>,
    pub(super) source: ScriptSource,
    pub(super) diagnostics: Vec<Diagnostic>,
    pub(super) dirty: bool,
    pub(super) checks: ScriptEditorChecks,
    generation: u64,
    jobs: BlockingJobScheduler,
    controls: LocalForm,
}

#[derive(Default)]
pub(super) struct ScriptEditorChecks {
    pub revision: u64,
    pub next_request: u64,
    pub pending: Option<ScriptEditorCheck>,
    pub in_flight: Option<u64>,
    pub debounce: Option<Task<()>>,
    pub status: String,
}

pub(super) struct ScriptEditorCheck {
    pub id: u64,
    pub revision: u64,
    pub snapshot: NyaDocumentSnapshot,
    run: Option<(u64, TerminalMacro)>,
    pub ready: bool,
}

impl ScriptEditorChecks {
    fn queue(
        &mut self,
        snapshot: NyaDocumentSnapshot,
        run: Option<(u64, TerminalMacro)>,
        immediate: bool,
    ) -> u64 {
        self.next_request += 1;
        self.pending = Some(ScriptEditorCheck {
            id: self.next_request,
            revision: self.revision,
            snapshot,
            run,
            ready: immediate,
        });
        self.next_request
    }

    fn take_ready(&mut self) -> Option<ScriptEditorCheck> {
        if self.in_flight.is_some() || !self.pending.as_ref().is_some_and(|pending| pending.ready) {
            return None;
        }
        let pending = self.pending.take()?;
        self.in_flight = Some(pending.id);
        Some(pending)
    }
}

pub(super) enum ScriptSource {
    Dormant(String),
    Mounted {
        entity: Entity<NyaDocumentEditorState>,
        _subscription: Subscription,
    },
}

impl ScriptEditorPanel {
    pub(super) fn new(
        document: TerminalMacro,
        expected: Option<TerminalMacro>,
        source: String,
        jobs: BlockingJobScheduler,
        settings: Settings,
        categories: Vec<QuickCommandCategory>,
    ) -> Self {
        Self {
            document,
            expected: expected.map(Arc::new),
            source: ScriptSource::Dormant(source),
            jobs,
            settings,
            categories,
            diagnostics: Vec::new(),
            dirty: false,
            checks: Default::default(),
            generation: 0,
            controls: LocalForm::default(),
        }
    }

    pub(in crate::features) fn id(&self) -> &str {
        &self.document.id
    }
    pub(in crate::features) fn is_dirty(&self) -> bool {
        self.dirty || self.expected.is_none()
    }

    pub(super) fn mount(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ScriptSource::Dormant(source) = &mut self.source else {
            return;
        };
        let source = std::mem::take(source);
        let entity = cx.new(|cx| {
            let mut editor = NyaDocumentEditorState::new_source(window, cx, source, "nyascript");
            editor.set_language_support(
                "nyascript",
                editor_language::script_language_support(),
                cx,
            );
            editor
        });

        let subscription = cx.subscribe(&entity, |panel, source, event, cx| {
            if !matches!(&panel.source, ScriptSource::Mounted {entity,..} if entity==&source) {
                return;
            }
            if let NyaDocumentEditorEvent::Changed(snapshot) = event {
                panel.dirty = true;
                panel.checks.revision += 1;
                panel.diagnostics.clear();
                source.update(cx, |source, cx| source.set_source_diagnostics(&[], cx));
                panel.queue(snapshot.clone(), None, false, cx);
            } else {
                cx.notify();
            }
        });
        let snapshot = entity.read(cx).snapshot(cx);
        self.source = ScriptSource::Mounted {
            entity,
            _subscription: subscription,
        };
        self.queue(snapshot, None, false, cx);
    }

    pub(in crate::features) fn focus(&self, window: &mut Window, cx: &mut App) {
        if let ScriptSource::Mounted { entity, .. } = &self.source {
            entity.update(cx, |editor, cx| editor.focus(window, cx));
        }
    }

    pub(in crate::features) fn unmount(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        if let ScriptSource::Mounted { entity, .. } = &self.source {
            self.source = ScriptSource::Dormant(entity.read(cx).value(cx));
        }
        self.controls.discard(cx);
        self.checks = Default::default();
    }

    #[cfg(test)]
    pub(in crate::features) fn source_entity(&self) -> Option<Entity<NyaDocumentEditorState>> {
        match &self.source {
            ScriptSource::Dormant(_) => None,
            ScriptSource::Mounted { entity, .. } => Some(entity.clone()),
        }
    }
    pub(in crate::features) fn snapshot(&self, cx: &App) -> Option<TerminalMacro> {
        let mut document = self.document.clone();
        let source = match &self.source {
            ScriptSource::Dormant(source) => source.clone(),
            ScriptSource::Mounted { entity, .. } => entity.read(cx).value(cx),
        };
        document.set_script_source(source).ok()?;
        Some(document)
    }

    pub(super) fn check(&mut self, run: Option<(u64, TerminalMacro)>, cx: &mut Context<Self>) {
        let snapshot = match &self.source {
            ScriptSource::Mounted { entity, .. } => entity.read(cx).snapshot(cx),
            ScriptSource::Dormant(source) => NyaDocumentSnapshot::from(source.as_str()),
        };
        self.queue(snapshot, run, true, cx);
    }

    pub(super) fn queue(
        &mut self,
        snapshot: NyaDocumentSnapshot,
        run: Option<(u64, TerminalMacro)>,
        immediate: bool,
        cx: &mut Context<Self>,
    ) {
        let generation = self.generation;
        self.checks.debounce.take();
        let id = self.checks.queue(snapshot, run, immediate);
        self.checks.status = t!("script.checking").into_owned();
        if immediate {
            self.pump(cx);
        } else {
            self.checks.debounce = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(500))
                    .await;
                let _ = this.update(cx, |panel, cx| {
                    if panel.generation == generation
                        && let Some(pending) = panel.checks.pending.as_mut()
                        && pending.id == id
                    {
                        pending.ready = true;
                        panel.pump(cx);
                    }
                });
            }));
        }
        cx.notify();
    }

    fn pump(&mut self, cx: &mut Context<Self>) {
        let generation = self.generation;
        let Some(check) = self.checks.take_ready() else {
            return;
        };
        let snapshot = check.snapshot;
        let job = self.jobs.submit_task("script-editor-compile", move |_| {
            syntax::compile(snapshot.as_str())
        });
        cx.spawn(async move |this, cx| {
            let result = await_blocking_job(job).await;
            let _ = this.update(cx, |editor, cx| {
                if editor.generation != generation || editor.checks.in_flight != Some(check.id) {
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
                        let diagnostics = editor_language::source_diagnostics(&editor.diagnostics);
                        entity.update(cx, |editor, cx| {
                            editor.set_source_diagnostics(&diagnostics, cx)
                        });
                    }
                }

                if current
                    && let (Some((generation, document)), Some(program)) =
                        (check.run, checked_program)
                {
                    cx.emit(Request::Checked {
                        generation,
                        document: Box::new(document),
                        program: Arc::new(program),
                    });
                }
                editor.pump(cx);
                if current {
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

impl Render for ScriptEditorPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ScriptSource::Mounted { entity: source, .. } = &self.source else {
            return div().into_any_element();
        };
        let metrics = self.settings.appearance.metrics;
        let (line, column) = source.read(cx).cursor_position(cx);
        let name = self.controls.input(
            "script.name".into(),
            &self.document.name,
            TextInputSetup::placeholder(t!("macro.name")),
            |panel: &mut Self, text, cx| {
                if panel.document.name != text {
                    text.clone_into(&mut panel.document.name);
                    panel.dirty = true;
                    cx.notify();
                }
            },
            cx,
        );
        let description = self.controls.input(
            "script.description".into(),
            &self.document.description,
            TextInputSetup::placeholder(t!("script.description")),
            |panel: &mut Self, text, cx| {
                if panel.document.description != text {
                    text.clone_into(&mut panel.document.description);
                    panel.dirty = true;
                    cx.notify();
                }
            },
            cx,
        );
        let category = self
            .document
            .category_id
            .as_ref()
            .filter(|id| self.categories.iter().any(|c| &c.id == *id))
            .cloned()
            .unwrap_or_else(|| "uncategorized".into());
        let options = std::iter::once(NyaSelectOption::new(
            "uncategorized",
            t!("quickCommands.uncategorized"),
        ))
        .chain(
            self.categories
                .iter()
                .map(|c| NyaSelectOption::new(c.id.clone(), c.name.clone())),
        )
        .collect();
        let select = self.controls.select(
            "script.category".into(),
            options,
            Some(category),
            false,
            |panel: &mut Self, value, cx| {
                let category = (value != "uncategorized").then(|| value.to_owned());
                if panel.document.category_id != category {
                    panel.document.category_id = category;
                    panel.dirty = true;
                    cx.notify();
                }
            },
            cx,
        );
        let status = [self.checks.status.as_str(), self.settings.status.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let panel = cx.weak_entity();
        scripts::editor(
            self.settings.appearance.palette,
            scripts::EditorPresentation {
                name_input: NyaInputShell::new("script.name", &name)
                    .metrics(metrics)
                    .into_any_element(),
                description_input: NyaInputShell::new("script.description", &description)
                    .metrics(metrics)
                    .into_any_element(),
                category_select: div()
                    .id("script.category")
                    .w_full()
                    .h(px(metrics.form_control_height()))
                    .child(NyaSelect::new(&select))
                    .into_any_element(),
                name_empty: self.document.name.trim().is_empty(),
                source: source.clone(),
                line,
                column,
                dirty: self.is_dirty(),
                saving: self.settings.saving,
                status,
                diagnostics: self
                    .diagnostics
                    .iter()
                    .map(|d| scripts::Diagnostic {
                        line: d.line,
                        column: d.column,
                        message: d.message.clone(),
                        warning: d.severity == DiagnosticSeverity::Warning,
                    })
                    .collect(),
            },
            std::rc::Rc::new(move |action, cx| {
                let _ = panel.update(cx, |panel, cx| match action {
                    ScriptAction::Library => cx.emit(Request::Library),
                    ScriptAction::Check => panel.check(None, cx),
                    ScriptAction::Run => cx.emit(Request::Run),
                    ScriptAction::Save => cx.emit(Request::Save),
                    _ => {}
                });
            }),
        )
    }
}
