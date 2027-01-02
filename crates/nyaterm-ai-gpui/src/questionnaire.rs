use nyaterm_ui::visual::radius;
use std::rc::Rc;

use gpui::{App, Entity, FontWeight, IntoElement, SharedString, Window, div, prelude::*, rgb};
use nyaterm_i18n::t;
use nyaterm_ui::questionnaire::{NyaQuestionnaire, NyaQuestionnaireLabels, NyaQuestionnaireState};
use nyaterm_ui::{NyaButton, NyaButtonVariant, ThemePalette};

pub type CancelQuestionnaireHandler = Rc<dyn Fn(&mut Window, &mut App)>;

enum QuestionnaireKind {
    Native,
    Codex { asynchronous: bool },
}

pub fn native_questionnaire_card(
    palette: ThemePalette,
    state: &Entity<NyaQuestionnaireState>,
    on_cancel: CancelQuestionnaireHandler,
) -> impl IntoElement {
    questionnaire_card(palette, state, QuestionnaireKind::Native, on_cancel)
}

pub fn codex_questionnaire_card(
    palette: ThemePalette,
    state: &Entity<NyaQuestionnaireState>,
    asynchronous: bool,
    on_skip: CancelQuestionnaireHandler,
) -> impl IntoElement {
    questionnaire_card(
        palette,
        state,
        QuestionnaireKind::Codex { asynchronous },
        on_skip,
    )
}

fn questionnaire_card(
    palette: ThemePalette,
    state: &Entity<NyaQuestionnaireState>,
    kind: QuestionnaireKind,
    on_cancel: CancelQuestionnaireHandler,
) -> impl IntoElement {
    let (id, heading, submit, cancel): (_, SharedString, SharedString, SharedString) = match kind {
        QuestionnaireKind::Codex { asynchronous } => (
            "ai-codex-questionnaire",
            if asynchronous {
                t!("ai.harness.codexWorking")
            } else {
                t!("ai.harness.codexWaiting")
            }
            .into(),
            t!("ai.harness.sendAnswers").into(),
            t!("ai.harness.skipQuestions").into(),
        ),
        QuestionnaireKind::Native => (
            "ai-native-questionnaire",
            t!("ai.harness.waitingForUser").into(),
            t!("ai.harness.submitAnswers").into(),
            t!("ai.harness.cancelRun").into(),
        ),
    };
    div()
        .id(id)
        .debug_selector(move || id.into())
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_3()
        .p_2()
        .rounded(radius::CONTROL)
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.surface))
        .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
        .child(
            div()
                .text_color(rgb(palette.text_muted))
                .font_weight(FontWeight(600.))
                .child(heading),
        )
        .child(
            NyaQuestionnaire::new(state)
                .labels(NyaQuestionnaireLabels {
                    previous: t!("common.previous").into(),
                    next: t!("common.next").into(),
                    submit,
                    required: t!("ai.harness.answerPlaceholder").into(),
                })
                .child(
                    NyaButton::new("agent-answer-cancel", cancel)
                        .small()
                        .variant(NyaButtonVariant::Ghost)
                        .on_click(move |_, window, cx| on_cancel(window, cx)),
                ),
        )
}
