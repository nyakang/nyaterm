//! Entity-local form controls. A stable id owns one subscription until the form is dropped.
mod window;
use super::{NyaTermApp, selects::SelectRegistry, text_inputs::TextInputSetup};
use crate::theme::ThemePalette;
use gpui::{App, Context, Entity, Font, SharedString, Subscription};
use nyaterm_ui::{
    NyaInputEvent, NyaInputState, NyaSelectOption, NyaSelectState, sizing::UiMetrics,
};
use std::collections::HashMap;
pub(super) use window::{FormPanel, FormWindow};

pub(super) struct AppearanceChanged;

#[derive(PartialEq)]
pub(super) struct FormAppearance {
    pub(super) palette: ThemePalette,
    pub(super) font: Font,
    pub(super) size: f32,
    language: String,
    pub(super) metrics: UiMetrics,
}

impl FormAppearance {
    pub(super) fn from_app(app: &NyaTermApp) -> Self {
        Self {
            palette: app.theme_palette(),
            font: app.gpui_ui_font().font(),
            size: app.settings.summary().ui_font_size.clamp(12, 24) as f32,
            metrics: app.effective_ui_metrics(),
            language: app.settings.summary().language.clone(),
        }
    }
}

#[derive(Default)]
pub(super) struct LocalForm {
    inputs: HashMap<SharedString, (Entity<NyaInputState>, Subscription)>,
    pub(super) selects: SelectRegistry,
}

impl LocalForm {
    pub(super) fn input<T: 'static>(
        &mut self,
        id: SharedString,
        seed: &str,
        setup: TextInputSetup,
        changed: impl Fn(&mut T, &str, &mut Context<T>) + 'static,
        cx: &mut Context<T>,
    ) -> Entity<NyaInputState> {
        self.input_with_language(id, seed, setup, None, changed, cx)
    }

    pub(super) fn input_with_language<T: 'static>(
        &mut self,
        id: SharedString,
        seed: &str,
        setup: TextInputSetup,
        language: Option<SharedString>,
        changed: impl Fn(&mut T, &str, &mut Context<T>) + 'static,
        cx: &mut Context<T>,
    ) -> Entity<NyaInputState> {
        if let Some((input, _)) = self.inputs.get(&id) {
            input.update(cx, |state, cx| state.set_placeholder(setup.placeholder, cx));
            return input.clone();
        }
        let input = setup.create(seed, language, cx);
        let events = cx.subscribe(&input, move |owner, _, event, cx| {
            if let NyaInputEvent::Changed(value) | NyaInputEvent::Submitted(value) = event {
                changed(owner, value, cx);
            }
        });
        self.inputs.insert(id, (input.clone(), events));
        input
    }

    pub(super) fn field(&self, id: &str) -> Option<Entity<NyaInputState>> {
        self.inputs.get(id).map(|(field, _)| field.clone())
    }

    pub(super) fn select<T: 'static>(
        &mut self,
        id: SharedString,
        options: Vec<NyaSelectOption>,
        selected: Option<String>,
        disabled: bool,
        changed: impl Fn(&mut T, &str, &mut Context<T>) + 'static,
        cx: &mut Context<T>,
    ) -> Entity<NyaSelectState> {
        self.selects.get_or_create(
            id,
            options,
            selected,
            disabled,
            move |owner, _, _, value, cx| {
                if let Some(value) = value {
                    changed(owner, value, cx);
                }
            },
            cx,
        )
    }

    pub(super) fn hide_secrets(&self, cx: &mut App) {
        for (input, _) in self.inputs.values() {
            input.update(cx, |state, cx| state.hide_secret(cx));
        }
    }

    pub(super) fn remove_input(&mut self, id: &str, cx: &mut App) {
        if let Some((input, subscription)) = self.inputs.remove(id) {
            drop(subscription);
            input.update(cx, |input, cx| input.discard_content(cx));
        }
    }

    pub(super) fn discard(&mut self, cx: &mut App) {
        for (_, (field, _)) in self.inputs.drain() {
            field.update(cx, |state, cx| state.discard_content(cx));
        }
        self.selects = SelectRegistry::default();
    }
}
