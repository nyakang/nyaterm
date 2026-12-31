//! Position-keyed text inputs survive repeated prompts, including their undo history.
//! Select options, focus requests and the preview belong only to the active prompt.
use crate::features::{local_form::LocalForm, text_inputs::TextInputSetup};
use gpui::{
    Context, Entity, EventEmitter, FocusHandle, IntoElement as _, KeyDownEvent, Render,
    SharedString, Window,
};
use nyaterm_commands_gpui::{
    dialogs::{VariableDialogProps, variable_dialog},
    variables::{
        QuickCommandVariablePromptState, VariableControl, VariableRow, variable_options,
        variable_rows,
    },
};
use nyaterm_ui::{NyaInputState, ThemePalette, sizing::UiMetrics};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct VariableAppearance {
    pub(super) palette: ThemePalette,
    pub(super) surface: gpui::Rgba,
    pub(super) metrics: UiMetrics,
    pub(super) viewport: (f32, f32),
}

#[derive(Clone, Copy)]
pub(super) enum VariableAction {
    Cancel,
    Submit,
}

pub(super) struct VariableRequest {
    pub(super) action: VariableAction,
    pub(super) generation: u64,
}

struct ActivePrompt {
    draft: QuickCommandVariablePromptState,
    rows: Vec<VariableRow>,
    preview: SharedString,
    autofocus: Option<Entity<NyaInputState>>,
}

pub(in crate::features) struct QuickVariablePanel {
    active: Option<ActivePrompt>,
    controls: LocalForm,
    appearance: VariableAppearance,
    focus: FocusHandle,
    return_focus: FocusHandle,
    generation: u64,
}

impl EventEmitter<VariableRequest> for QuickVariablePanel {}

impl QuickVariablePanel {
    pub(super) fn new(
        appearance: VariableAppearance,
        return_focus: FocusHandle,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            active: None,
            controls: LocalForm::default(),
            appearance,
            focus: cx.focus_handle(),
            return_focus,
            generation: 0,
        }
    }

    pub(super) fn open(
        &mut self,
        mut draft: QuickCommandVariablePromptState,
        appearance: VariableAppearance,
        cx: &mut Context<Self>,
    ) {
        self.generation += 1;
        self.appearance = appearance;
        self.controls.selects = Default::default();
        // Adopt retained values before projecting selectors or the preview.
        for index in 0..draft.variables.len() {
            if draft.variables[index].options.is_empty()
                && let Some(field) = self
                    .controls
                    .field(&format!("quick-command.variable.{index}"))
            {
                draft.set_value(index, &field.read(cx).value(cx));
            }
        }
        let mut autofocus = None;
        let mut rows = Vec::with_capacity(draft.variables.len());
        for (index, variable) in draft.variables.iter().enumerate() {
            let id = SharedString::from(format!("quick-command.variable.{index}"));
            let control = if variable.options.is_empty() {
                let input = self.controls.input(
                    id.clone(),
                    &variable.value,
                    TextInputSetup::default(),
                    move |panel: &mut Self, text, cx| {
                        panel.edit(index, text, false, cx);
                    },
                    cx,
                );
                if input.read(cx).value(cx) != variable.value {
                    input.update(cx, |input, cx| {
                        input.set_content_silent(&variable.value, cx)
                    });
                }
                autofocus.get_or_insert_with(|| input.clone());
                VariableControl::Text(input)
            } else {
                let select = self.controls.select(
                    id.clone(),
                    variable_options(variable),
                    Some(variable.value.clone()),
                    false,
                    move |panel: &mut Self, value, cx| {
                        panel.edit(index, value, true, cx);
                    },
                    cx,
                );
                VariableControl::Choice(select)
            };
            rows.push(VariableRow {
                id,
                name: variable.name.clone().into(),
                control,
            });
        }
        self.active = Some(ActivePrompt {
            preview: draft.preview(),
            draft,
            rows,
            autofocus,
        });
        cx.notify();
    }

    pub(super) fn sync_appearance(
        &mut self,
        appearance: VariableAppearance,
        cx: &mut Context<Self>,
    ) {
        if self.appearance != appearance {
            self.appearance = appearance;
            cx.notify();
        }
    }

    pub(in crate::features) fn is_open(&self) -> bool {
        self.active.is_some()
    }

    pub(super) fn generation(&self) -> u64 {
        self.generation
    }

    pub(super) fn take(&mut self) -> Option<QuickCommandVariablePromptState> {
        self.controls.selects = Default::default();
        Some(self.active.take()?.draft)
    }

    fn edit(&mut self, index: usize, value: &str, choice: bool, cx: &mut Context<Self>) {
        let Some(active) = &mut self.active else {
            return;
        };
        let Some(row) = active.rows.get(index) else {
            return;
        };
        // A retained text input at this position can be hidden by a select.
        if choice != matches!(row.control, VariableControl::Choice(_))
            || !active.draft.set_value(index, value)
        {
            return;
        }
        for (other, row) in active.rows.iter().enumerate() {
            if other == index || row.name != active.rows[index].name {
                continue;
            }
            match &row.control {
                VariableControl::Text(field) => {
                    field.update(cx, |field, cx| field.set_content_silent(value, cx))
                }
                VariableControl::Choice(field) => field.update(cx, |field, cx| {
                    field.set_selected_value(Some(value.to_owned()), cx)
                }),
            }
        }
        active.preview = active.draft.preview();
        cx.notify();
    }

    fn request(
        &mut self,
        generation: u64,
        action: VariableAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if generation == self.generation && self.active.is_some() {
            window.focus(&self.return_focus, cx);
            cx.emit(VariableRequest { generation, action });
        }
    }

    #[cfg(test)]
    pub(in crate::features) fn submit_for_test(&self, cx: &mut Context<Self>) {
        cx.emit(VariableRequest {
            generation: self.generation,
            action: VariableAction::Submit,
        });
    }

    #[cfg(test)]
    pub(in crate::features) fn field(&self, id: &str) -> Option<Entity<NyaInputState>> {
        self.active
            .as_ref()?
            .rows
            .iter()
            .find_map(|row| match &row.control {
                VariableControl::Text(input) if row.id.as_ref() == id => Some(input.clone()),
                _ => None,
            })
    }

    #[cfg(test)]
    pub(in crate::features) fn focus(&self) -> &FocusHandle {
        &self.focus
    }

    #[cfg(test)]
    pub(in crate::features) fn contents(&self) -> (&QuickCommandVariablePromptState, &str) {
        let active = self.active.as_ref().unwrap();
        (&active.draft, &active.preview)
    }
}

impl Render for QuickVariablePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        let Some(active) = &mut self.active else {
            return gpui::div().into_any_element();
        };
        let generation = self.generation;
        if let Some(field) = active.autofocus.take() {
            let owner = cx.weak_entity();
            window.defer(cx, move |window, cx| {
                if let Some(owner) = owner.upgrade()
                    && owner.read(cx).generation == generation
                    && owner.read(cx).is_open()
                {
                    field.update(cx, |input, cx| input.focus_with_cursor_at_end(window, cx));
                }
            });
        }
        let VariableAppearance {
            palette,
            surface,
            metrics,
            viewport,
        } = self.appearance;
        variable_dialog(
            VariableDialogProps {
                palette,
                focus: self.focus.clone(),
                viewport,
                surface,
                execute: active.draft.execute,
                rows: variable_rows(&active.rows, palette, metrics),
                preview: active.preview.clone(),
            },
            cx.listener(move |panel, event: &KeyDownEvent, window, cx| {
                let modifiers = event.keystroke.modifiers;
                if modifiers.platform || modifiers.control || modifiers.alt || modifiers.function {
                    return;
                }
                let action = match event.keystroke.key.as_str() {
                    "escape" => VariableAction::Cancel,
                    "enter" => VariableAction::Submit,
                    _ => return,
                };
                panel.request(generation, action, window, cx);
                cx.stop_propagation();
            }),
            cx.listener(|panel, _, window, cx| window.focus(&panel.focus, cx)),
            cx.listener(move |panel, _, window, cx| {
                panel.request(generation, VariableAction::Cancel, window, cx)
            }),
            cx.listener(move |panel, _, window, cx| {
                panel.request(generation, VariableAction::Submit, window, cx)
            }),
        )
        .into_any_element()
    }
}
