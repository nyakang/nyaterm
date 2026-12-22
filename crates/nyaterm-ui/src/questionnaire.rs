//! NyaTerm's questionnaire boundary. The component owns answers and navigation;
//! callers own request identity and the effects of a validated submission.

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle,
    InteractiveElement as _, IntoElement, ParentElement, RenderOnce, SharedString, StyleRefinement,
    Styled as _, Subscription, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_kit::component::questionnaire::{
    Questionnaire, QuestionnaireActions, QuestionnaireAnswer, QuestionnaireChoice,
    QuestionnaireChoiceDefinition, QuestionnaireChoices, QuestionnaireError, QuestionnaireEvent,
    QuestionnaireInputDefinition, QuestionnaireItem, QuestionnaireItemDefinition,
    QuestionnaireNext, QuestionnairePrevious, QuestionnaireProgress, QuestionnaireShortcutMode,
    QuestionnaireState, QuestionnaireSubmit, QuestionnaireTitle,
};
use gpui_kit::component::{ActiveTheme as _, Sizable as _};

use crate::{NyaInputShell, NyaInputState};

#[derive(Clone)]
pub struct NyaQuestionnaireItem {
    pub name: String,
    pub title: String,
    pub options: Vec<NyaQuestionnaireOption>,
    pub required: bool,
    pub allow_text: bool,
}

#[derive(Clone)]
pub struct NyaQuestionnaireOption {
    pub label: String,
    pub description: Option<String>,
}

impl From<String> for NyaQuestionnaireOption {
    fn from(label: String) -> Self {
        Self {
            label,
            description: None,
        }
    }
}

pub enum NyaQuestionnaireEvent {
    Changed,
    Submitted(Vec<(String, String)>),
}

/// Application-owned labels are resolved by the presentation on every render,
/// including locales the upstream component does not ship yet.
pub struct NyaQuestionnaireLabels {
    pub previous: SharedString,
    pub next: SharedString,
    pub submit: SharedString,
    pub required: SharedString,
}

pub struct NyaQuestionnaireState {
    items: Vec<NyaQuestionnaireItem>,
    inputs: Vec<Entity<NyaInputState>>,
    input_label: SharedString,
    component: Option<Entity<QuestionnaireState>>,
    active: bool,
    subscriptions: Vec<Subscription>,
}

impl NyaQuestionnaireState {
    pub fn new(
        items: Vec<NyaQuestionnaireItem>,
        input_label: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> Self {
        let input_label = input_label.into();
        let inputs = items
            .iter()
            .map(|_| cx.new(|cx| NyaInputState::new(cx, "").placeholder(input_label.clone())))
            .collect();
        Self {
            items,
            inputs,
            input_label,
            component: None,
            active: true,
            subscriptions: Vec::new(),
        }
    }

    fn ensure_component(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<QuestionnaireState> {
        if let Some(component) = &self.component {
            return component.clone();
        }
        let definitions = self
            .items
            .iter()
            .zip(&self.inputs)
            .enumerate()
            .map(|(index, (item, input))| {
                // Ordinal keys keep duplicate option labels valid and never
                // send an internal component identifier to the AI provider.
                let definition =
                    QuestionnaireItemDefinition::new(index.to_string(), item.title.clone())
                        .with_required(item.required)
                        .with_choices(item.options.iter().enumerate().map(|(index, option)| {
                            QuestionnaireChoiceDefinition::new(
                                index.to_string(),
                                option.label.clone(),
                            )
                        }));
                if !item.allow_text {
                    return definition;
                }
                let input = input.update(cx, |input, cx| {
                    input.ensure_single_line_component(window, cx)
                });
                definition.with_input(QuestionnaireInputDefinition::new(
                    input,
                    self.input_label.clone(),
                ))
            })
            .collect();
        let component = cx.new(|cx| {
            QuestionnaireState::new(definitions, cx)
                .expect("ordinal questionnaire keys are unique")
                .with_shortcuts(QuestionnaireShortcutMode::Numbers)
        });
        self.subscriptions.push(cx.observe(&component, |_, _, cx| {
            cx.emit(NyaQuestionnaireEvent::Changed);
            cx.notify();
        }));
        self.subscriptions.push(cx.subscribe_in(
            &component,
            window,
            |this, component, event, window, cx| {
                if let QuestionnaireEvent::CurrentItemChanged {
                    current: Some(current),
                    ..
                } = event
                {
                    component.update(cx, |state, cx| {
                        state.focus_invalid_item(current, window, cx);
                    });
                }
                if let QuestionnaireEvent::Submit(submission) = event {
                    if !this.active {
                        return;
                    }
                    let answers = submission
                        .items()
                        .iter()
                        .filter_map(|entry| {
                            let index = entry.name().parse::<usize>().ok()?;
                            let item = this.items.get(index)?;
                            Some((item.name.clone(), answer_text(item, entry.answer())?))
                        })
                        .collect::<Vec<_>>();
                    if !this.items.is_empty()
                        && this.items.iter().all(|item| {
                            !item.required || answers.iter().any(|(name, _)| name == &item.name)
                        })
                    {
                        cx.emit(NyaQuestionnaireEvent::Submitted(answers));
                    }
                }
            },
        ));
        self.component = Some(component.clone());
        component
    }

    pub fn input(&self, index: usize) -> Option<Entity<NyaInputState>> {
        self.inputs.get(index).cloned()
    }

    pub fn current_index(&self, cx: &App) -> Option<usize> {
        self.component.as_ref()?.read(cx).current_ix()
    }

    pub fn answer(&self, name: &str, cx: &App) -> Option<String> {
        let index = self.items.iter().position(|item| item.name == name)?;
        let answer = self
            .component
            .as_ref()?
            .read(cx)
            .answer(&index.to_string())?;
        answer_text(&self.items[index], &answer)
    }

    pub fn focus_handle(&self, cx: &App) -> Option<FocusHandle> {
        Some(self.component.as_ref()?.read(cx).focus_handle().clone())
    }

    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.active = true;
        let component = self.ensure_component(window, cx);
        component.update(cx, |state, cx| {
            if let Some(current) = state.current_item() {
                state.focus_invalid_item(current, window, cx);
            }
        });
    }

    /// A choice confirms after a short visual delay. Leaving the owning request
    /// must cancel that pending action while retaining its answer draft.
    pub fn deactivate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.active = false;
        let Some(component) = self.component.clone() else {
            return;
        };
        let focused = window.focused(cx);
        let current = component.read(cx).current_item().cloned();
        if let Some(current) = current {
            component.update(cx, |state, cx| {
                let _ = state.set_current_item(&current, window, cx);
            });
        }
        if let Some(focused) = focused {
            window.focus(&focused, cx);
        }
    }

    pub fn set_input_value(
        &mut self,
        name: &str,
        value: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.items.iter().position(|item| item.name == name) else {
            return;
        };
        self.ensure_component(window, cx).update(cx, |state, cx| {
            let _ = state.set_input_value(&index.to_string(), value, window, cx);
        });
    }

    pub fn choose(
        &mut self,
        name: &str,
        choice: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.items.iter().position(|item| item.name == name) else {
            return;
        };
        self.ensure_component(window, cx).update(cx, |state, cx| {
            let _ = state.choose(&index.to_string(), &choice.to_string(), window, cx);
        });
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.ensure_component(window, cx)
            .update(cx, |state, cx| state.submit(window, cx))
    }
}

impl EventEmitter<NyaQuestionnaireEvent> for NyaQuestionnaireState {}

fn answer_text(item: &NyaQuestionnaireItem, answer: &QuestionnaireAnswer) -> Option<String> {
    if let Some(freeform) = answer.freeform() {
        return Some(freeform.trim().to_owned());
    }
    let index = answer.choices().first()?.parse::<usize>().ok()?;
    Some(item.options.get(index)?.label.clone())
}

#[derive(IntoElement)]
pub struct NyaQuestionnaire {
    state: Entity<NyaQuestionnaireState>,
    labels: Option<NyaQuestionnaireLabels>,
    footer: Vec<AnyElement>,
}

impl NyaQuestionnaire {
    pub fn new(state: &Entity<NyaQuestionnaireState>) -> Self {
        Self {
            state: state.clone(),
            labels: None,
            footer: Vec::new(),
        }
    }

    pub fn labels(mut self, labels: NyaQuestionnaireLabels) -> Self {
        self.labels = Some(labels);
        self
    }
}

impl ParentElement for NyaQuestionnaire {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.footer.extend(elements);
    }
}

impl RenderOnce for NyaQuestionnaire {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let component = self.state.update(cx, |state, cx| {
            state.active = true;
            state.ensure_component(window, cx)
        });
        let state = self.state.read(cx);
        let current = component.read(cx).current_ix();
        let navigation = component.read(cx).navigation_state();
        let mut questionnaire = Questionnaire::new(&component).small().min_w_0();
        if state.items.len() > 1 {
            let progress = component.read(cx).progress();
            questionnaire =
                questionnaire.child(QuestionnaireProgress::new(&component).child(format!(
                    "{} / {}",
                    progress.current(),
                    progress.total()
                )));
        }
        if let Some(index) = current {
            let name = index.to_string();
            let item = &state.items[index];
            let content_style = StyleRefinement::default().min_w_0();
            let choices = QuestionnaireChoices::new(&component, name.clone()).children(
                item.options.iter().enumerate().map(|(choice, option)| {
                    div()
                        .w_full()
                        .min_w_0()
                        .debug_selector(move || {
                            format!("nya-questionnaire-choice-{index}-{choice}")
                        })
                        .child(
                            QuestionnaireChoice::new(&component, name.clone(), choice.to_string())
                                .content_style(content_style.clone())
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .whitespace_normal()
                                        .text_color(cx.theme().foreground)
                                        .child(option.label.clone())
                                        .when_some(
                                            option.description.clone(),
                                            |row, description| {
                                                row.child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(cx.theme().muted_foreground)
                                                        .child(description),
                                                )
                                            },
                                        ),
                                ),
                        )
                }),
            );
            questionnaire = questionnaire.child(
                QuestionnaireItem::new(&component, name.clone())
                    .child(QuestionnaireTitle::new(&component, name.clone()).whitespace_normal())
                    .when(!item.options.is_empty(), |item| item.child(choices))
                    .when(item.allow_text, |item| {
                        item.child(
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(state.input_label.clone()),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .h(px(32.))
                                        .debug_selector(move || {
                                            format!("nya-questionnaire-input-{index}")
                                        })
                                        .child(
                                            NyaInputShell::new(
                                                format!("nya-questionnaire-input-{index}"),
                                                &state.inputs[index],
                                            )
                                            .accessibility_label(state.input_label.clone()),
                                        ),
                                ),
                        )
                    })
                    .child(
                        QuestionnaireError::new(&component, name)
                            .when_some(self.labels.as_ref(), |error, labels| {
                                error.child(labels.required.clone())
                            }),
                    ),
            );
        }
        let mut actions = QuestionnaireActions::new(&component)
            .flex_wrap()
            .children(self.footer);
        if navigation.is_previous_visible() {
            actions = actions.child(
                div()
                    .debug_selector(|| "nya-questionnaire-previous".into())
                    .child(
                        QuestionnairePrevious::new(&component)
                            .when_some(self.labels.as_ref(), |button, labels| {
                                button.child(labels.previous.clone())
                            }),
                    ),
            );
        }
        if navigation.is_next_visible() {
            actions = actions.child(
                div()
                    .ml_auto()
                    .debug_selector(|| "nya-questionnaire-next".into())
                    .child(
                        QuestionnaireNext::new(&component)
                            .when_some(self.labels.as_ref(), |button, labels| {
                                button.child(labels.next.clone())
                            }),
                    ),
            );
        }
        if navigation.is_submit_visible() {
            actions = actions.child(
                div()
                    .ml_auto()
                    .debug_selector(|| "nya-questionnaire-submit".into())
                    .child(
                        QuestionnaireSubmit::new(&component)
                            .when_some(self.labels.as_ref(), |button, labels| {
                                button.child(labels.submit.clone())
                            }),
                    ),
            );
        }
        div()
            .w_full()
            .min_w_0()
            .debug_selector(|| "nya-questionnaire".into())
            .child(questionnaire.child(actions))
    }
}

#[cfg(test)]
mod tests {
    use gpui::{
        AppContext as _, Context, Entity, IntoElement, Render, Subscription, TestAppContext, Window,
    };

    use crate::questionnaire::{
        NyaQuestionnaire, NyaQuestionnaireEvent, NyaQuestionnaireItem, NyaQuestionnaireState,
    };

    struct QuestionnaireFixture {
        state: Entity<NyaQuestionnaireState>,
        submissions: Vec<Vec<(String, String)>>,
        _subscription: Subscription,
    }

    impl Render for QuestionnaireFixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            NyaQuestionnaire::new(&self.state)
        }
    }

    #[gpui::test]
    fn submission_maps_duplicate_labels_and_excludes_preserved_freeform_drafts(
        cx: &mut TestAppContext,
    ) {
        cx.update(crate::init_components);
        let (fixture, ref mut cx) = cx.add_window_view(|_, cx| {
            let state = cx.new(|cx| {
                NyaQuestionnaireState::new(
                    vec![
                        NyaQuestionnaireItem {
                            name: "scope".into(),
                            title: "Which scope?".into(),
                            options: vec![
                                "Same label".to_string().into(),
                                "Same label".to_string().into(),
                            ],
                            required: true,
                            allow_text: true,
                        },
                        NyaQuestionnaireItem {
                            name: "detail".into(),
                            title: "Which detail?".into(),
                            options: vec![],
                            required: true,
                            allow_text: true,
                        },
                    ],
                    "Another answer",
                    cx,
                )
            });
            let subscription =
                cx.subscribe(&state, |this: &mut QuestionnaireFixture, _, event, _| {
                    if let NyaQuestionnaireEvent::Submitted(answers) = event {
                        this.submissions.push(answers.clone());
                    }
                });
            QuestionnaireFixture {
                state,
                submissions: Vec::new(),
                _subscription: subscription,
            }
        });
        let state = fixture.read_with(cx, |fixture, _| fixture.state.clone());
        cx.update(|window, cx| {
            state.update(cx, |state, cx| {
                assert!(!state.submit(window, cx));
                state.set_input_value("scope", "keep my draft", window, cx);
                let component = state.ensure_component(window, cx);
                component.update(cx, |component, cx| {
                    component.activate_choice("0", "1", cx).unwrap();
                });
                assert_eq!(state.answer("scope", cx).as_deref(), Some("Same label"));
                assert_eq!(
                    state.input(0).unwrap().read(cx).value(cx).as_str(),
                    "keep my draft"
                );
                assert!(!state.submit(window, cx));
                state.set_input_value("detail", "  detail text  ", window, cx);
                assert!(state.submit(window, cx));
            });
        });
        cx.run_until_parked();
        fixture.read_with(cx, |fixture, _| {
            assert_eq!(
                fixture.submissions,
                vec![vec![
                    ("scope".into(), "Same label".into()),
                    ("detail".into(), "detail text".into()),
                ]]
            );
        });
    }
}
