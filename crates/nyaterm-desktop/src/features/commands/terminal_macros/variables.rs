//! A prompt belongs to one frozen macro and terminal instance.
use crate::features::{local_form::LocalForm, text_inputs::TextInputSetup};
use gpui::{App, Context, Entity, EventEmitter, Render, SharedString, Subscription, Window};
use nyaterm_core::terminal_macro::TerminalMacro;
use nyaterm_ui::{NyaInputShell, NyaInputState, ThemePalette, sizing::UiMetrics};
use std::collections::BTreeMap;

pub(in crate::features) struct PendingMacroRun {
    pub(super) document: TerminalMacro,
    pub(super) session: String,
    pub(super) instance: u64,
    pub(super) prompt: Option<(Entity<MacroVariablesPanel>, Subscription)>,
}

impl PendingMacroRun {
    pub(in crate::features) fn panel(&self) -> Option<&Entity<MacroVariablesPanel>> {
        self.prompt.as_ref().map(|(panel, _)| panel)
    }
}

impl super::MacroFeatureState {
    pub(in crate::features) fn take_pending(&mut self, cx: &mut App) -> Option<PendingMacroRun> {
        let mut pending = self.pending_run.take()?;
        if let Some((panel, subscription)) = pending.prompt.take() {
            drop(subscription);
            panel.update(cx, |panel, cx| {
                panel.controls.discard(cx);
                panel.values.clear();
            });
        }
        Some(pending)
    }
}

pub(in crate::features) struct MacroVariablesPanel {
    name: SharedString,
    controls: LocalForm,
    pub(super) values: BTreeMap<String, String>,
    palette: ThemePalette,
    metrics: UiMetrics,
    status: SharedString,
    language: SharedString,
}

pub(in crate::features) enum VariableAction {
    Cancel,
    Run,
}

impl EventEmitter<VariableAction> for MacroVariablesPanel {}

impl MacroVariablesPanel {
    pub(super) fn new(
        name: String,
        names: Vec<String>,
        palette: ThemePalette,
        metrics: UiMetrics,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut controls = LocalForm::default();
        let mut values = BTreeMap::new();
        // TerminalMacro::variables returns distinct names in sorted order.
        for (index, name) in names.into_iter().enumerate() {
            values.insert(name.clone(), String::new());
            controls.input(
                format!("macro.variable.{index}").into(),
                "",
                TextInputSetup::default(),
                move |panel: &mut Self, text, _| {
                    if let Some(value) = panel.values.get_mut(&name) {
                        text.clone_into(value);
                    }
                },
                cx,
            );
        }
        Self {
            name: name.into(),
            controls,
            values,
            palette,
            metrics,
            status: SharedString::default(),
            language: SharedString::default(),
        }
    }

    pub(in crate::features) fn first_field(&self) -> Option<Entity<NyaInputState>> {
        self.controls.field("macro.variable.0")
    }

    pub(in crate::features) fn sync(
        &mut self,
        palette: ThemePalette,
        metrics: UiMetrics,
        status: &str,
        language: &str,
        cx: &mut Context<Self>,
    ) {
        if self.palette != palette
            || self.metrics != metrics
            || self.status.as_ref() != status
            || self.language.as_ref() != language
        {
            self.palette = palette;
            self.metrics = metrics;
            self.status = status.to_owned().into();
            self.language = language.to_owned().into();
            cx.notify();
        }
    }
}

impl Render for MacroVariablesPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        let fields = self.values.keys().enumerate().map(|(i, name)| {
            let id = format!("macro.variable.{i}");
            let field = self.controls.field(&id).expect("mounted parameter");
            (
                name.clone(),
                NyaInputShell::new(id, &field)
                    .metrics(self.metrics)
                    .height(gpui::px(32.)),
            )
        });
        nyaterm_commands_gpui::macro_controls::variable_prompt(
            self.palette,
            self.name.clone(),
            self.status.clone(),
            fields,
            cx.listener(|_, _, _, cx| cx.emit(VariableAction::Cancel)),
            cx.listener(|_, _, _, cx| cx.emit(VariableAction::Run)),
        )
    }
}
