use crate::features::{
    local_form::{FormAppearance, LocalForm},
    text_inputs::TextInputSetup,
};
use gpui::{
    AnyElement, Context, Entity, EventEmitter, IntoElement, Render, SharedString,
    UniformListScrollHandle, Window, div, prelude::*, px,
};
use nyaterm_commands_gpui::trigger_editor::{
    self, Action, ConnectionChoice, Controls, trigger_key_label,
};
use nyaterm_core::{
    QuickCommandCategory,
    terminal_macro::{
        MAX_WAIT_MS,
        trigger::{
            TriggerAction, TriggerKey, TriggerMatchMode, TriggerScope,
            editor::{RuleEdit, TriggerEditor},
        },
    },
};
use nyaterm_i18n::t;
use nyaterm_ui::{
    NyaInputShell, NyaInputState, NyaNumberInputOptions, NyaSelect, NyaSelectOption,
    sizing::UiMetrics,
};
use std::rc::Rc;

pub(in crate::features) struct TriggerEditorPanel {
    pub(super) editor: TriggerEditor,
    pub(super) status: SharedString,
    pub(super) appearance: FormAppearance,
    pub(super) categories: Vec<QuickCommandCategory>,
    pub(super) revision: u64,
    pub(super) choices: Rc<[ConnectionChoice]>,
    pub(super) saving: bool,
    form: LocalForm,
    query: String,
    scroll: UniformListScrollHandle,
}

pub(super) enum Request {
    Save,
    Library,
}
impl EventEmitter<Request> for TriggerEditorPanel {}

impl TriggerEditorPanel {
    pub(super) fn new(
        editor: TriggerEditor,
        appearance: FormAppearance,
        categories: Vec<QuickCommandCategory>,
        revision: u64,
        choices: Rc<[ConnectionChoice]>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut panel = Self {
            editor,
            appearance,
            categories,
            revision,
            choices,
            saving: false,
            status: SharedString::default(),
            form: LocalForm::default(),
            query: String::new(),
            scroll: UniformListScrollHandle::new(),
        };
        panel.mount_name(cx);
        panel
    }

    pub(in crate::features) fn mount_name(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Entity<NyaInputState> {
        self.form.input(
            "trigger.name".into(),
            &self.editor.name,
            TextInputSetup::placeholder(t!("trigger.name")),
            |panel: &mut Self, value, cx| {
                if panel.editor.name != value {
                    value.clone_into(&mut panel.editor.name);
                    panel.changed(cx);
                }
            },
            cx,
        )
    }

    pub(in crate::features) fn discard_controls(&mut self, cx: &mut Context<Self>) {
        self.form.discard(cx);
        self.scroll = UniformListScrollHandle::new();
    }

    pub(in crate::features) fn id(&self) -> &str {
        self.editor.id()
    }

    pub(in crate::features) fn dirty(&self) -> bool {
        self.editor.dirty()
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.status = SharedString::default();
        cx.notify();
    }

    fn edit(&mut self, edit: RuleEdit, cx: &mut Context<Self>) {
        let old_kind = std::mem::discriminant(&self.editor.rule().action);
        self.editor.edit(edit);
        if old_kind != std::mem::discriminant(&self.editor.rule().action) {
            self.form.remove_input("trigger.action.text", cx);
            self.form.selects.forget_prefix("trigger.action.");
        }
        self.changed(cx);
    }
}

fn select(
    form: &mut LocalForm,
    metrics: UiMetrics,
    id: &'static str,
    options: Vec<NyaSelectOption>,
    value: Option<String>,
    changed: impl Fn(&mut TriggerEditorPanel, &str, &mut Context<TriggerEditorPanel>) + 'static,
    cx: &mut Context<TriggerEditorPanel>,
) -> AnyElement {
    let field = form.select(id.into(), options, value, false, changed, cx);
    div()
        .id(id)
        .w_full()
        .h(px(metrics.form_control_height()))
        .child(NyaSelect::new(&field))
        .into_any_element()
}

impl Render for TriggerEditorPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let metrics = self.appearance.metrics;
        let palette = self.appearance.palette;
        let name = NyaInputShell::new("trigger.name", &self.mount_name(cx))
            .metrics(metrics)
            .height(px(32.))
            .into_any_element();
        let form = &mut self.form;
        let input = |id: &'static str, field: Entity<NyaInputState>, height: f32| {
            NyaInputShell::new(id, &field)
                .metrics(metrics)
                .height(px(height))
                .into_any_element()
        };
        let description = input(
            "trigger.description",
            form.input(
                "trigger.description".into(),
                &self.editor.description,
                TextInputSetup::placeholder(t!("automation.descriptionPlaceholder")),
                |panel: &mut Self, value, cx| {
                    if panel.editor.description != value {
                        value.clone_into(&mut panel.editor.description);
                        panel.changed(cx);
                    }
                },
                cx,
            ),
            32.,
        );
        let categories = std::iter::once(NyaSelectOption::new(
            "uncategorized",
            t!("quickCommands.uncategorized"),
        ))
        .chain(
            self.categories
                .iter()
                .map(|c| NyaSelectOption::new(c.id.clone(), c.name.clone())),
        )
        .collect();
        let category_id = self
            .editor
            .category_id
            .as_ref()
            .filter(|id| self.categories.iter().any(|c| &c.id == *id))
            .cloned()
            .unwrap_or_else(|| "uncategorized".into());
        let category = select(
            form,
            metrics,
            "trigger.category",
            categories,
            Some(category_id),
            |panel, value, cx| {
                panel.editor.category_id = (value != "uncategorized").then(|| value.to_owned());
                panel.changed(cx);
            },
            cx,
        );
        let rule = self.editor.rule();
        let match_mode = select(
            form,
            metrics,
            "trigger.match_mode",
            vec![
                NyaSelectOption::new("text", t!("trigger.matchModeText")),
                NyaSelectOption::new("regex", t!("trigger.matchModeRegex")),
            ],
            Some(
                match rule.match_mode {
                    TriggerMatchMode::Text => "text",
                    TriggerMatchMode::Regex => "regex",
                }
                .into(),
            ),
            |panel, value, cx| {
                panel.edit(
                    RuleEdit::MatchMode(if value == "regex" {
                        TriggerMatchMode::Regex
                    } else {
                        TriggerMatchMode::Text
                    }),
                    cx,
                );
            },
            cx,
        );
        let pattern = input(
            "trigger.pattern",
            form.input(
                "trigger.pattern".into(),
                &rule.pattern,
                TextInputSetup::placeholder(t!("trigger.patternPlaceholder")),
                |panel: &mut Self, value, cx| {
                    if panel.editor.rule().pattern != value {
                        panel.edit(RuleEdit::Pattern(value.into()), cx);
                    }
                },
                cx,
            ),
            32.,
        );
        let action_kind = select(
            form,
            metrics,
            "trigger.action_kind",
            vec![
                NyaSelectOption::new("send_text", t!("macro.sendText")),
                NyaSelectOption::new("send_key", t!("macro.sendKey")),
            ],
            Some(
                match rule.action {
                    TriggerAction::SendText { .. } => "send_text",
                    TriggerAction::SendKey { .. } => "send_key",
                }
                .into(),
            ),
            |panel, value, cx| {
                panel.edit(
                    if value == "send_key" {
                        RuleEdit::SendKey
                    } else {
                        RuleEdit::SendText
                    },
                    cx,
                );
            },
            cx,
        );
        let action_field = match &rule.action {
            TriggerAction::SendText { text, .. } => input(
                "trigger.action.text",
                form.input(
                    "trigger.action.text".into(),
                    text,
                    TextInputSetup::placeholder(t!("trigger.sendTextPlaceholder")),
                    |panel: &mut Self, value, cx| {
                        panel.edit(RuleEdit::Text(value.into()), cx);
                    },
                    cx,
                ),
                32.,
            ),
            TriggerAction::SendKey { key } => select(
                form,
                metrics,
                "trigger.action.key",
                TriggerKey::ALL
                    .iter()
                    .map(|entry| NyaSelectOption::new(entry.id(), trigger_key_label(*entry)))
                    .collect(),
                Some(key.id().into()),
                |panel, value, cx| {
                    if let Some(key) = TriggerKey::from_id(value) {
                        panel.edit(RuleEdit::Key(key), cx);
                    }
                },
                cx,
            ),
        };
        let scope_select = select(
            form,
            metrics,
            "trigger.scope",
            vec![
                NyaSelectOption::new("global", t!("trigger.scopeGlobal")),
                NyaSelectOption::new("connections", t!("trigger.scopeConnections")),
            ],
            Some(
                match rule.scope {
                    TriggerScope::Global => "global",
                    TriggerScope::Connections { .. } => "connections",
                }
                .into(),
            ),
            |panel, value, cx| {
                panel.edit(
                    if value == "connections" {
                        RuleEdit::Connections
                    } else {
                        RuleEdit::Global
                    },
                    cx,
                );
            },
            cx,
        );
        let panel = cx.weak_entity();
        let handler: trigger_editor::Handler = Rc::new(move |action, cx| {
            let _ = panel.update(cx, |panel, cx| match action {
                Action::Save => cx.emit(Request::Save),
                Action::Library => cx.emit(Request::Library),
                Action::Edit(edit) => panel.edit(edit, cx),
            });
        });
        let scope_picker = if matches!(rule.scope, TriggerScope::Connections { .. }) {
            let search = input(
                "trigger.connection_query",
                form.input(
                    "trigger.connection_query".into(),
                    &self.query,
                    TextInputSetup::placeholder(t!("trigger.searchConnections")),
                    |panel: &mut Self, value, cx| {
                        if panel.query != value {
                            value.clone_into(&mut panel.query);
                            panel.scroll = UniformListScrollHandle::new();
                            cx.notify();
                        }
                    },
                    cx,
                ),
                30.,
            );
            trigger_editor::scope_picker(
                palette,
                self.choices.clone(),
                &rule.scope,
                &self.query,
                search,
                self.scroll.clone(),
                handler.clone(),
            )
        } else {
            None
        };
        let cooldown = form.number(
            "trigger.cooldown".into(),
            self.editor.cooldown(),
            NyaNumberInputOptions::default()
                .range(0., MAX_WAIT_MS as f64)
                .decimal_places(0)
                .step(100.),
            |panel: &mut Self, value, cx| {
                if panel.editor.cooldown() != value {
                    panel.edit(RuleEdit::Cooldown(value.into()), cx);
                }
            },
            cx,
        );
        let cooldown = nyaterm_ui::presentation::number_input_box_from_state_with_metrics(
            "trigger.cooldown".into(),
            palette,
            cooldown,
            metrics,
        )
        .into_any_element();
        trigger_editor::editor(
            palette,
            &self.editor,
            Controls {
                name,
                description,
                category,
                match_mode,
                pattern,
                action_kind,
                action_field,
                scope_select,
                scope_picker,
                cooldown,
            },
            self.saving,
            self.status.clone(),
            handler,
        )
    }
}
