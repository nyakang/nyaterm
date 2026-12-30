//! Step 5: progress while the single transaction runs, then the written,
//! ignored and failed rows with a reason for each.
//!
//! The three cards are the page's filter: a click narrows the table to that
//! destination, a click on one of its chips narrows it further to one outcome,
//! and clicking the active one again takes the filter off.

use nyaterm_i18n::t;

use gpui::{
    AnyElement, AppContext as _, Context, IntoElement, SharedString, Window, div,
    prelude::{
        FluentBuilder as _, InteractiveElement as _, ParentElement as _,
        StatefulInteractiveElement as _, Styled as _,
    },
    px, rgb,
};
use gpui_kit::component::table::{DataTable, TableState};
use gpui_kit::component::{Sizable as _, Size};
use nyaterm_core::CredentialKind;
use nyaterm_core::session_import::SessionImportNoticeKind;
use nyaterm_store::ImportOutcomeTarget;
use nyaterm_ui::NyaScrollable as _;

use crate::features::NyaTermApp;
use crate::features::connections::state::import_wizard::{
    ACTION_SLOTS, ResultBucket, WizardOutcomeKind, WizardPhase, WizardResultReason, WizardResultRow,
};
use crate::theme::ThemePalette;

use super::result_table::ResultTableDelegate;
use super::rows::{progress_bar, toolbar_button};
use super::sessions::empty_state;

/// Everything step 5 needs, copied so the renderer never holds a borrow.
struct Snapshot {
    phase: WizardPhase,
    ratio: f32,
    done: usize,
    total: usize,
    bucket: Option<ResultBucket>,
    outcome: Option<WizardOutcomeKind>,
    pending: usize,
    feedback: Option<String>,
}

impl NyaTermApp {
    pub(super) fn import_wizard_result_step(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let Some(snapshot) = self
            .connection_state
            .import_wizard_mut()
            .map(|wizard| Snapshot {
                phase: wizard.phase.clone(),
                ratio: wizard.progress_ratio(),
                done: wizard.progress.done,
                total: wizard.progress.total,
                bucket: wizard.result_bucket,
                outcome: wizard.result_outcome,
                pending: wizard.pending_decisions(),
                feedback: wizard.report_feedback.clone(),
            })
        else {
            return div().into_any_element();
        };
        let Snapshot {
            phase,
            ratio,
            done,
            total,
            bucket,
            outcome,
            pending,
            feedback,
        } = snapshot;

        if matches!(phase, WizardPhase::Committing) {
            return div()
                .flex()
                .flex_col()
                .gap_3()
                .w_full()
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(t!("savedConnections.importWizardCommitting")),
                )
                .child(progress_bar(palette, ratio))
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(SharedString::from(format!("{done} / {total}"))),
                )
                .into_any_element();
        }

        if let WizardPhase::Failed(message) = &phase {
            return div()
                .flex()
                .flex_col()
                .gap_3()
                .w_full()
                .child(
                    div()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(rgb(palette.danger))
                        .bg(rgb(palette.surface))
                        .p_3()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                .text_color(rgb(palette.danger))
                                .child(t!("savedConnections.importWizardFailedTitle")),
                        )
                        .child(
                            div()
                                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                .text_color(rgb(palette.text_muted))
                                .child(SharedString::from(message.clone())),
                        ),
                )
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(t!("savedConnections.importWizardFailedHint")),
                )
                .into_any_element();
        }

        if !matches!(phase, WizardPhase::Done) {
            // The pre-commit summary can grow with the plan, so it scrolls
            // instead of spilling under the footer on a short window.
            return div()
                .id("import-wizard-review-scroll")
                .w_full()
                .h_full()
                .min_h_0()
                .overflow_y_scrollbar()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .w_full()
                        .when(pending > 0, |this| {
                            // Undecided rows still follow the current rule
                            // profile; say so instead of letting the write
                            // surprise anyone.
                            this.child(
                                div()
                                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                    .text_color(rgb(palette.warning))
                                    .child(t!(
                                        "savedConnections.importWizardReviewPending",
                                        count = pending
                                    )),
                            )
                        })
                        .child(self.import_wizard_decision_summary(palette))
                        // The per-row table only exists once the write has run:
                        // say so instead of leaving an empty page.
                        .child(
                            div()
                                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                .text_color(rgb(palette.text_dimmed))
                                .child(t!("savedConnections.importWizardReviewHint")),
                        ),
                )
                .into_any_element();
        }

        let rows = self
            .connection_state
            .import_wizard_mut()
            .map(|wizard| wizard.result_view_rows())
            .unwrap_or_default();
        let read = self
            .connection_state
            .import_wizard_mut()
            .map(|wizard| wizard.result_display_rows().len())
            .unwrap_or_default();
        let shown = rows.len();
        let stats = self.import_wizard_completion_stats(palette, cx);
        let filtered = bucket.is_some() || outcome.is_some();

        let mut leading = div().flex().items_center().gap_2().child(
            div()
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(palette.text_muted))
                .child(SharedString::from(
                    t!(
                        "savedConnections.importWizardResultShowing",
                        shown = shown,
                        total = read
                    )
                    .to_string(),
                )),
        );
        if filtered {
            // Next to the count it explains, not on a line of its own.
            leading = leading.child(
                toolbar_button(
                    "import-wizard.result-clear",
                    t!("savedConnections.importWizardResultClearFilter").to_string(),
                    false,
                )
                .on_click(cx.listener(|app, _, _, cx| {
                    app.import_wizard_clear_result_filter(cx);
                })),
            );
        }

        let toolbar = div()
            .flex()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap_2()
            .w_full()
            .child(leading.into_any_element())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .children(feedback.map(|message| {
                        // The main window's status bar is behind this one, so
                        // the outcome of copy and export is said here.
                        div()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .text_color(rgb(palette.text_muted))
                            .max_w(px(320.))
                            .truncate()
                            .child(SharedString::from(message))
                    }))
                    .child(
                        toolbar_button(
                            "import-wizard.copy-report",
                            t!("savedConnections.importWizardCopyReport").to_string(),
                            false,
                        )
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.import_wizard_copy_report(cx);
                        })),
                    )
                    .child(
                        toolbar_button(
                            "import-wizard.export-report",
                            t!("savedConnections.importWizardExportReport").to_string(),
                            false,
                        )
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.import_wizard_export_report(cx);
                        })),
                    )
                    .into_any_element(),
            );

        let mut body = div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .h_full()
            .min_h_0()
            .child(
                // Bounded so a long summary scrolls instead of pushing the
                // result rows out of the window. `h_auto` keeps the block as
                // tall as its cards, because the scrollable wrapper would
                // otherwise stretch to the whole body.
                div()
                    .id("import-wizard-stats-scroll")
                    .w_full()
                    .h_auto()
                    .max_h(px(220.))
                    .overflow_y_scrollbar()
                    .child(stats),
            )
            .child(toolbar);

        if shown == 0 {
            body = body.child(empty_state(
                palette,
                t!("savedConnections.importWizardResultNoMatch").to_string(),
            ));
            return body.into_any_element();
        }

        body.child(self.import_result_table_element(rows, window, cx))
            .into_any_element()
    }

    /// The native result table, kept on the app so its scroll offset and column
    /// widths survive while the user clicks through the cards.
    fn import_result_table_element(
        &mut self,
        rows: Vec<WizardResultRow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let state = match self.import_result_table.clone() {
            Some(state) => state,
            None => {
                let app = cx.entity();
                let state = cx.new(|cx| {
                    TableState::new(ResultTableDelegate::new(app, palette), window, cx)
                        .row_selectable(false)
                        .col_selectable(false)
                });
                self.import_result_table = Some(state.clone());
                state
            }
        };
        // A maximised child window can report its parent's viewport, so the
        // wider of the two is the honest measure of the space the table has.
        let viewport: f32 = window.viewport_size().width.into();
        let bounds: f32 = window.bounds().size.width.into();
        let fill = viewport.max(bounds) - 56.;
        state.update(cx, |state, cx| {
            if state.delegate_mut().set_rows(rows, palette) || state.delegate_mut().set_fill(fill) {
                state.refresh(cx);
            } else {
                cx.notify();
            }
        });
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                DataTable::new(&state)
                    .with_size(Size::Size(px(34.)))
                    .header_row_height(px(34.)),
            )
            .into_any_element()
    }

    /// Three cards, one per destination, each reading the same way: what was
    /// read, how much of it already existed, and what happened to it.
    fn import_wizard_decision_summary(&mut self, palette: ThemePalette) -> AnyElement {
        let Some(wizard) = self.connection_state.import_wizard_mut() else {
            return div().into_any_element();
        };
        let (accounts, account_duplicates, account_counts) =
            wizard.credential_kind_summary(CredentialKind::Account);
        let (keys, key_duplicates, key_counts) =
            wizard.credential_kind_summary(CredentialKind::SshKey);
        // Terminal credentials are no plan rows: they carry their own login and
        // are written with the decision taken in their own step.
        let autofill = wizard.autofill_credential_count();
        // Two different questions, answered from two different flags:
        // "already exists" ignores the decision, "what will happen" follows it.
        let autofill_duplicates = wizard
            .autofill_rows()
            .iter()
            .filter(|row| row.duplicate_of.is_some())
            .count();
        let mut autofill_counts = [0usize; 3];
        for row in wizard.autofill_rows() {
            if row.skipped {
                autofill_counts[2] += 1;
            } else if row.duplicate_of.is_some() {
                autofill_counts[1] += 1;
            } else {
                autofill_counts[0] += 1;
            }
        }
        let mut credential_counts = key_counts;
        credential_counts[0] += autofill_counts[0];
        credential_counts[1] += autofill_counts[1];
        credential_counts[3] += autofill_counts[2];

        let cards = vec![
            StatCard {
                title: t!("savedConnections.importWizardStepSessions").into(),
                read: wizard.session_count(),
                duplicates: wizard.duplicate_sessions(),
                chips: action_chips(palette, wizard.session_action_counts()),
                bucket: None,
            },
            StatCard {
                title: t!("savedConnections.importWizardStepAccounts").into(),
                read: accounts,
                duplicates: account_duplicates,
                chips: action_chips(palette, account_counts),
                bucket: None,
            },
            StatCard {
                title: t!("savedConnections.importWizardStepCredentials").into(),
                read: keys + autofill,
                duplicates: key_duplicates + autofill_duplicates,
                chips: action_chips(palette, credential_counts),
                bucket: None,
            },
        ];
        stat_cards_row(palette, cards)
    }

    /// Completion summary of a finished import, built like the pre-commit
    /// tally: same three cards, same read and duplicate counts, with the four
    /// outcome chips in place of the four decisions. Here the cards and the
    /// chips filter the table below them.
    fn import_wizard_completion_stats(
        &mut self,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = self
            .connection_state
            .import_wizard()
            .map(|wizard| (wizard.result_bucket, wizard.result_outcome))
            .unwrap_or((None, None));
        let Some(wizard) = self.connection_state.import_wizard_mut() else {
            return div().into_any_element();
        };
        let (_, account_duplicates, _) = wizard.credential_kind_summary(CredentialKind::Account);
        let (keys, key_duplicates, _) = wizard.credential_kind_summary(CredentialKind::SshKey);
        let autofill = wizard.autofill_credential_count();
        let autofill_duplicates = wizard
            .autofill_rows()
            .iter()
            .filter(|row| row.duplicate_of.is_some())
            .count();
        // Every card counts the same rows its click lists, so a card, its chips
        // and the table below can never disagree.
        let tally = wizard.result_bucket_counts();

        let cards = vec![
            StatCard {
                title: t!("savedConnections.importWizardStepSessions").into(),
                read: tally[0].0 + tally[0].1 + tally[0].2,
                duplicates: wizard.duplicate_sessions(),
                chips: outcome_chips(palette, tally[0]),
                bucket: Some(ResultBucket::Sessions),
            },
            StatCard {
                title: t!("savedConnections.importWizardStepAccounts").into(),
                read: tally[1].0 + tally[1].1 + tally[1].2,
                duplicates: account_duplicates,
                chips: outcome_chips(palette, tally[1]),
                bucket: Some(ResultBucket::Accounts),
            },
            StatCard {
                title: t!("savedConnections.importWizardStepCredentials").into(),
                read: keys + autofill,
                duplicates: key_duplicates + autofill_duplicates,
                chips: outcome_chips(palette, tally[2]),
                bucket: Some(ResultBucket::Credentials),
            },
        ];
        div()
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .child(
                div()
                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(t!("savedConnections.importWizardResultStats")),
            )
            .child(stat_cards_row_interactive(palette, cards, active, cx))
            .into_any_element()
    }
}

/// One `label count` pill inside a stat card.
#[derive(Clone)]
struct StatChip {
    label: SharedString,
    count: usize,
    tone: u32,
    /// Outcome this chip filters on; `None` in the pre-commit summary, whose
    /// chips only describe the plan.
    outcome: Option<WizardOutcomeKind>,
}

/// One card of the summary row: the title, how much was read, how much of that
/// already exists, and the chips of what happened to it.
struct StatCard {
    title: SharedString,
    read: usize,
    duplicates: usize,
    chips: Vec<StatChip>,
    /// Card that filters the table when clicked; `None` keeps it inert.
    bucket: Option<ResultBucket>,
}

fn action_chips(palette: ThemePalette, counts: [usize; ACTION_SLOTS]) -> Vec<StatChip> {
    vec![
        StatChip {
            label: t!("savedConnections.importWizardActionCreate").into(),
            count: counts[0],
            tone: palette.success,
            outcome: None,
        },
        StatChip {
            label: t!("savedConnections.importWizardActionMerge").into(),
            count: counts[1],
            tone: palette.accent,
            outcome: None,
        },
        StatChip {
            label: t!("savedConnections.importWizardActionReplace").into(),
            count: counts[2],
            tone: palette.warning,
            outcome: None,
        },
        StatChip {
            label: t!("savedConnections.importWizardActionSkip").into(),
            count: counts[3],
            tone: palette.text_muted,
            outcome: None,
        },
    ]
}

fn outcome_chips(palette: ThemePalette, counts: (usize, usize, usize)) -> Vec<StatChip> {
    vec![
        StatChip {
            label: t!("savedConnections.importWizardResultWritten").into(),
            count: counts.0,
            tone: palette.success,
            outcome: Some(WizardOutcomeKind::Written),
        },
        StatChip {
            label: t!("savedConnections.importWizardResultIgnored").into(),
            count: counts.1,
            tone: palette.warning,
            outcome: Some(WizardOutcomeKind::Ignored),
        },
        StatChip {
            label: t!("savedConnections.importWizardResultFailed").into(),
            count: counts.2,
            tone: palette.danger,
            outcome: Some(WizardOutcomeKind::Failed),
        },
    ]
}

/// A chip as a passive pill: the pre-commit summary has nothing to filter.
fn stat_chip(palette: ThemePalette, chip: StatChip) -> AnyElement {
    let muted = chip.count == 0;
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap_1()
        .px(px(6.))
        .py(px(2.))
        .rounded(px(4.))
        .bg(rgb(palette.surface_elevated))
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(if muted {
                    palette.text_dimmed
                } else {
                    palette.text_muted
                }))
                .child(chip.label),
        )
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(if muted {
                    palette.text_dimmed
                } else {
                    chip.tone
                }))
                .child(SharedString::from(chip.count.to_string())),
        )
        .into_any_element()
}

/// One labelled figure of a card. The label stays dim and small so the numbers
/// line up as a row and read before their captions.
fn stat_metric(palette: ThemePalette, label: SharedString, count: usize, tone: u32) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(palette.text_dimmed))
                .child(label),
        )
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(tone))
                .child(SharedString::from(count.to_string())),
        )
        .into_any_element()
}

fn stat_card_shell(palette: ThemePalette, card: &StatCard, active: bool) -> gpui::Div {
    div()
        .flex_1()
        .min_w(px(260.))
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(px(6.))
        .border_1()
        .border_color(rgb(if active {
            palette.accent
        } else {
            palette.border
        }))
        .bg(rgb(if active {
            palette.surface_elevated
        } else {
            palette.surface
        }))
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(if active { palette.accent } else { palette.text }))
                .child(card.title.clone()),
        )
        .child(
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap_4()
                .child(stat_metric(
                    palette,
                    t!("savedConnections.importWizardStatRead").into(),
                    card.read,
                    palette.text,
                ))
                .child(stat_metric(
                    palette,
                    t!("savedConnections.importWizardStatDuplicatesLabel").into(),
                    card.duplicates,
                    if card.duplicates == 0 {
                        palette.text_dimmed
                    } else {
                        palette.accent
                    },
                )),
        )
}

fn stat_card(palette: ThemePalette, card: StatCard) -> AnyElement {
    let mut chips = div().flex().flex_wrap().items_center().gap_1();
    for chip in card.chips.clone() {
        chips = chips.child(stat_chip(palette, chip));
    }
    stat_card_shell(palette, &card, false)
        .child(chips)
        .into_any_element()
}

fn stat_cards_row(palette: ThemePalette, cards: Vec<StatCard>) -> AnyElement {
    let mut row = div().flex().flex_wrap().items_start().gap_3().w_full();
    for card in cards {
        row = row.child(stat_card(palette, card));
    }
    row.into_any_element()
}

/// The completion cards: the card click filters by destination, a chip click by
/// destination and outcome, and the active one is drawn as selected.
fn stat_cards_row_interactive(
    palette: ThemePalette,
    cards: Vec<StatCard>,
    active: (Option<ResultBucket>, Option<WizardOutcomeKind>),
    cx: &mut Context<NyaTermApp>,
) -> AnyElement {
    let (active_bucket, active_outcome) = active;
    let mut row = div().flex().flex_wrap().items_start().gap_3().w_full();
    for card in cards {
        let bucket = card.bucket;
        let card_active = bucket.is_some() && bucket == active_bucket;
        let mut chips = div().flex().flex_wrap().items_center().gap_1();
        for chip in card.chips.clone() {
            let outcome = chip.outcome;
            chips = chips.child(match (bucket, outcome) {
                (Some(bucket), Some(outcome)) => stat_chip_interactive(
                    palette,
                    chip.clone(),
                    card_active && active_outcome == Some(outcome),
                    SharedString::from(format!(
                        "import-wizard.result-chip.{}.{}",
                        bucket_key(bucket),
                        outcome_key(outcome)
                    )),
                    cx.listener(move |app, _, _, cx| {
                        cx.stop_propagation();
                        app.import_wizard_set_result_outcome(bucket, outcome, cx);
                    }),
                ),
                _ => stat_chip(palette, chip.clone()),
            });
        }
        let shell = stat_card_shell(palette, &card, card_active);
        let shell = match bucket {
            Some(bucket) => shell
                .id(SharedString::from(format!(
                    "import-wizard.result-card.{}",
                    bucket_key(bucket)
                )))
                .cursor_pointer()
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.import_wizard_set_result_bucket(bucket, cx);
                }))
                .child(chips)
                .into_any_element(),
            None => shell.child(chips).into_any_element(),
        };
        row = row.child(shell);
    }
    row.into_any_element()
}

/// A chip that filters the table: selected chips carry the tone colour as a
/// border so the active filter is obvious at a glance.
fn stat_chip_interactive(
    palette: ThemePalette,
    chip: StatChip,
    active: bool,
    id: SharedString,
    listener: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let muted = chip.count == 0;
    div()
        .id(id)
        .flex_none()
        .flex()
        .items_center()
        .gap_1()
        .px(px(6.))
        .py(px(2.))
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(if active {
            chip.tone
        } else {
            palette.surface_elevated
        }))
        .bg(rgb(if active {
            palette.surface
        } else {
            palette.surface_elevated
        }))
        .cursor_pointer()
        .on_click(listener)
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(if muted {
                    palette.text_dimmed
                } else {
                    palette.text_muted
                }))
                .child(chip.label),
        )
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(if muted {
                    palette.text_dimmed
                } else {
                    chip.tone
                }))
                .child(SharedString::from(chip.count.to_string())),
        )
        .into_any_element()
}

fn bucket_key(bucket: ResultBucket) -> &'static str {
    match bucket {
        ResultBucket::Sessions => "sessions",
        ResultBucket::Accounts => "accounts",
        ResultBucket::Credentials => "credentials",
    }
}

fn outcome_key(outcome: WizardOutcomeKind) -> &'static str {
    match outcome {
        WizardOutcomeKind::Written => "written",
        WizardOutcomeKind::Ignored => "ignored",
        WizardOutcomeKind::Failed => "failed",
    }
}

/// Kind of a result row: a plan connection, an account, an SSH key or a terminal
/// autofill credential.
pub(super) fn type_label(row: &WizardResultRow) -> SharedString {
    match (row.target, row.autofill) {
        (ImportOutcomeTarget::Connection, _) => {
            t!("savedConnections.importWizardStepSessions").into()
        }
        (ImportOutcomeTarget::Account, _) => t!("savedConnections.importWizardKindAccount").into(),
        (ImportOutcomeTarget::SshKey, true) => {
            t!("savedConnections.importWizardKindCredential").into()
        }
        (ImportOutcomeTarget::SshKey, false) => {
            t!("savedConnections.importWizardKindSshKey").into()
        }
    }
}

/// Colour of a row's kind badge, so sessions, accounts and the two credential
/// kinds do not all read as one grey word.
pub(super) fn type_tone(row: &WizardResultRow, palette: ThemePalette) -> u32 {
    match (row.target, row.autofill) {
        (ImportOutcomeTarget::Connection, _) => palette.link,
        (ImportOutcomeTarget::Account, _) => palette.primary,
        (ImportOutcomeTarget::SshKey, true) => palette.accent,
        (ImportOutcomeTarget::SshKey, false) => palette.success,
    }
}

pub(super) fn outcome_color(palette: ThemePalette, outcome: WizardOutcomeKind) -> u32 {
    match outcome {
        WizardOutcomeKind::Written => palette.success,
        WizardOutcomeKind::Ignored => palette.warning,
        WizardOutcomeKind::Failed => palette.danger,
    }
}

pub(super) fn outcome_label(outcome: WizardOutcomeKind) -> SharedString {
    match outcome {
        WizardOutcomeKind::Written => t!("savedConnections.importWizardResultWritten").into(),
        WizardOutcomeKind::Ignored => t!("savedConnections.importWizardResultIgnored").into(),
        WizardOutcomeKind::Failed => t!("savedConnections.importWizardResultFailed").into(),
    }
}

pub(super) fn reason_text(reason: &WizardResultReason) -> SharedString {
    match reason {
        WizardResultReason::None => SharedString::from(""),
        WizardResultReason::UserSkipped => t!("savedConnections.importWizardReasonSkipped").into(),
        WizardResultReason::DuplicateUnconfirmed => {
            t!("savedConnections.importWizardReasonUnconfirmed").into()
        }
        WizardResultReason::ReusedExisting => {
            t!("savedConnections.importWizardReasonReused").into()
        }
        WizardResultReason::ParsingNotice(kind) => SharedString::from(format!(
            "{}: {}",
            t!("savedConnections.importWizardReasonParsed"),
            notice_reason(*kind)
        )),
        WizardResultReason::Failed(message) => SharedString::from(message.clone()),
    }
}

/// Wording of a parser notice, shared with the import report banner.
fn notice_reason(kind: SessionImportNoticeKind) -> String {
    crate::features::connections::connection_import_notice_reason(kind)
}
