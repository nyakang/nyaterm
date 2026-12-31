use gpui::{AnyElement, Window, div, prelude::*, px, rgb};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaButtonVariant, ThemePalette};
use std::rc::Rc;

pub enum Footer {
    Committing,
    Parsing,
    Source {
        can_parse: bool,
        can_resume: bool,
        missing: Option<String>,
    },
    Done {
        written: usize,
        ignored: usize,
        failed: usize,
    },
    Failed,
    Review,
    ReadOnly,
    Decisions {
        has_next: bool,
        pending: usize,
    },
}

#[derive(Clone, Copy)]
pub enum Navigation {
    CancelParse,
    Close,
    Resume,
    Parse,
    Retry,
    Back,
    Submit,
    ShowResult,
    Next,
}

pub fn surface(stepper: AnyElement, body: AnyElement, footer: AnyElement) -> AnyElement {
    wizard_surface("import-wizard", stepper, body, footer)
}

pub(crate) fn wizard_surface(
    id: &'static str,
    stepper: AnyElement,
    body: AnyElement,
    footer: AnyElement,
) -> AnyElement {
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .flex()
        .flex_col()
        .size_full()
        .min_h_0()
        .gap_3()
        .px(px(20.))
        .pt(px(16.))
        .pb(px(16.))
        .child(stepper)
        .child(
            div()
                .id(format!("{id}-body"))
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .w_full()
                .child(body),
        )
        .child(footer)
        .into_any_element()
}

pub fn footer(
    state: Footer,
    palette: ThemePalette,
    dispatch: impl Fn(Navigation, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let dispatch = Rc::new(dispatch);
    let click = |action| {
        let dispatch = dispatch.clone();
        move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut gpui::App| {
            dispatch(action, window, cx)
        }
    };
    let mut left = div().flex().items_center().gap_2();
    let mut right = div().flex().items_center().gap_2();
    match state {
        Footer::Committing => {
            left = left.child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(t!("savedConnections.importWizardCommitting")),
            );
            right = right.child(
                NyaButton::new(
                    "import-wizard.close-committing",
                    t!("savedConnections.importWizardClose").to_string(),
                )
                .variant(NyaButtonVariant::Secondary)
                .disabled(true),
            );
        }
        Footer::Parsing => {
            left = left.child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(t!("savedConnections.importWizardParsing")),
            );
            right = right.child(
                NyaButton::new(
                    "import-wizard.cancel-parse",
                    t!("savedConnections.importWizardCancelParsing").to_string(),
                )
                .variant(NyaButtonVariant::Secondary)
                .on_click(click(Navigation::CancelParse)),
            );
        }
        Footer::Source {
            can_parse,
            can_resume,
            missing,
        } => {
            if let Some(missing) = missing {
                left = left.child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(missing),
                );
            }
            right = right.child(
                NyaButton::new("import-wizard.cancel", t!("common.cancel").to_string())
                    .variant(NyaButtonVariant::Secondary)
                    .on_click(click(Navigation::Close)),
            );
            if can_resume {
                // Re-reading throws every decision away, so going back to the
                // tables is offered as its own action.
                right = right.child(
                    NyaButton::new(
                        "import-wizard.resume",
                        t!("savedConnections.importWizardResume").to_string(),
                    )
                    .variant(NyaButtonVariant::Secondary)
                    .on_click(click(Navigation::Resume)),
                );
            }
            right = right.child(
                NyaButton::new(
                    "import-wizard.parse",
                    if can_resume {
                        t!("savedConnections.importWizardReparse").to_string()
                    } else {
                        t!("savedConnections.importWizardNext").to_string()
                    },
                )
                .variant(NyaButtonVariant::Primary)
                .disabled(!can_parse)
                .on_click(click(Navigation::Parse)),
            );
        }
        Footer::Done {
            written,
            ignored,
            failed,
        } => {
            left = left.child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(t!(
                        "savedConnections.importWizardResultSummary",
                        written = written,
                        ignored = ignored,
                        failed = failed
                    )),
            );
            // The import is over: the table below already holds the result,
            // so the footer only offers to leave.
            right = right.child(
                NyaButton::new(
                    "import-wizard.close-done",
                    t!("savedConnections.importWizardClose").to_string(),
                )
                .variant(NyaButtonVariant::Primary)
                .on_click(click(Navigation::Close)),
            );
        }
        Footer::Failed => {
            left = left.child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.danger))
                    .child(t!("savedConnections.importWizardFailedHint")),
            );
            right = right
                .child(
                    NyaButton::new(
                        "import-wizard.retry",
                        t!("savedConnections.importWizardRetry").to_string(),
                    )
                    .variant(NyaButtonVariant::Primary)
                    .on_click(click(Navigation::Retry)),
                )
                .child(
                    NyaButton::new(
                        "import-wizard.review",
                        t!("savedConnections.importWizardReview").to_string(),
                    )
                    .variant(NyaButtonVariant::Secondary)
                    .on_click(click(Navigation::Back)),
                );
        }
        Footer::Review => {
            // The last click before the write must stay reversible.
            left = left.child(
                NyaButton::new(
                    "import-wizard.back-review",
                    t!("savedConnections.importWizardBack").to_string(),
                )
                .variant(NyaButtonVariant::Secondary)
                .on_click(click(Navigation::Back)),
            );
            right = right.child(
                NyaButton::new(
                    "import-wizard.start",
                    t!("savedConnections.importWizardStart").to_string(),
                )
                .variant(NyaButtonVariant::Primary)
                .on_click(click(Navigation::Submit)),
            );
        }
        Footer::ReadOnly => {
            // The read-only note already sits above the table; the footer
            // only offers the way back.
            right = right
                .child(
                    NyaButton::new(
                        "import-wizard.back-to-result",
                        t!("savedConnections.importWizardBackToResult").to_string(),
                    )
                    .variant(NyaButtonVariant::Secondary)
                    .on_click(click(Navigation::ShowResult)),
                )
                .child(
                    NyaButton::new(
                        "import-wizard.close-readonly",
                        t!("savedConnections.importWizardClose").to_string(),
                    )
                    .variant(NyaButtonVariant::Primary)
                    .on_click(click(Navigation::Close)),
                );
        }
        Footer::Decisions { has_next, pending } => {
            left = left.child(
                NyaButton::new(
                    "import-wizard.back",
                    t!("savedConnections.importWizardBack").to_string(),
                )
                .variant(NyaButtonVariant::Secondary)
                .on_click(click(Navigation::Back)),
            );
            right = right.child(
                NyaButton::new(
                    "import-wizard.next",
                    if has_next {
                        t!("savedConnections.importWizardNext").to_string()
                    } else {
                        t!("savedConnections.importWizardReview").to_string()
                    },
                )
                .variant(NyaButtonVariant::Primary)
                .on_click(click(Navigation::Next)),
            );
            if pending > 0 {
                left = left.child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.warning))
                        .child(t!(
                            "savedConnections.importWizardPendingNotice",
                            count = pending
                        )),
                );
            }
            right = right.child(
                NyaButton::new("import-wizard.cancel", t!("common.cancel").to_string())
                    .variant(NyaButtonVariant::Secondary)
                    .on_click(click(Navigation::Close)),
            );
        }
    }
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .border_t_1()
        .border_color(rgb(palette.border))
        .pt_3()
        .child(left)
        .child(right)
        .into_any_element()
}
