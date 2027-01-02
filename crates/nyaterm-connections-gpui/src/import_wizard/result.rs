use super::{
    ImportWizardAction, WizardHandler,
    models::{
        ACTION_SLOTS, ResultBucket, ResultTarget, WizardOutcomeKind, WizardResultReason,
        WizardResultRow,
    },
};
use gpui::{AnyElement, IntoElement, SharedString, Window, div, prelude::*, px, rgb};
use nyaterm_core::session_import::SessionImportNoticeKind;
use nyaterm_i18n::t;
use nyaterm_ui::ThemePalette;
use nyaterm_ui::visual::radius;

/// One `label count` pill inside a stat card.
#[derive(Clone)]
pub struct StatChip {
    label: SharedString,
    count: usize,
    tone: u32,
    /// Outcome this chip filters on; `None` in the pre-commit summary, whose
    /// chips only describe the plan.
    outcome: Option<WizardOutcomeKind>,
}

/// One card of the summary row: the title, how much was read, how much of that
/// already exists, and the chips of what happened to it.
pub struct StatCard {
    pub title: SharedString,
    pub read: usize,
    pub duplicates: usize,
    pub chips: Vec<StatChip>,
    /// Card that filters the table when clicked; `None` keeps it inert.
    pub bucket: Option<ResultBucket>,
}

pub fn action_chips(palette: ThemePalette, counts: [usize; ACTION_SLOTS]) -> Vec<StatChip> {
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

pub fn outcome_chips(palette: ThemePalette, counts: (usize, usize, usize)) -> Vec<StatChip> {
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
        .rounded(radius::SMALL)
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
        .rounded(radius::CONTROL)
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

pub fn stat_cards_row(palette: ThemePalette, cards: Vec<StatCard>) -> AnyElement {
    let mut row = div().flex().flex_wrap().items_start().gap_3().w_full();
    for card in cards {
        row = row.child(stat_card(palette, card));
    }
    row.into_any_element()
}

/// The completion cards: the card click filters by destination, a chip click by
/// destination and outcome, and the active one is drawn as selected.
pub fn stat_cards_row_interactive(
    palette: ThemePalette,
    cards: Vec<StatCard>,
    active: (Option<ResultBucket>, Option<WizardOutcomeKind>),
    handler: WizardHandler,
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
                    {
                        let handler = handler.clone();
                        move |_, _, cx| {
                            cx.stop_propagation();
                            handler(ImportWizardAction::Outcome(bucket, outcome), cx)
                        }
                    },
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
                .on_click({
                    let handler = handler.clone();
                    move |_, _, cx| handler(ImportWizardAction::Bucket(bucket), cx)
                })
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
        .rounded(radius::SMALL)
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
pub fn type_label(row: &WizardResultRow) -> SharedString {
    match (row.target, row.autofill) {
        (ResultTarget::Connection, _) => t!("savedConnections.importWizardStepSessions").into(),
        (ResultTarget::Account, _) => t!("savedConnections.importWizardKindAccount").into(),
        (ResultTarget::SshKey, true) => t!("savedConnections.importWizardKindCredential").into(),
        (ResultTarget::SshKey, false) => t!("savedConnections.importWizardKindSshKey").into(),
    }
}

/// Colour of a row's kind badge, so sessions, accounts and the two credential
/// kinds do not all read as one grey word.
pub fn type_tone(row: &WizardResultRow, palette: ThemePalette) -> u32 {
    match (row.target, row.autofill) {
        (ResultTarget::Connection, _) => palette.link,
        (ResultTarget::Account, _) => palette.primary,
        (ResultTarget::SshKey, true) => palette.accent,
        (ResultTarget::SshKey, false) => palette.success,
    }
}

pub fn outcome_color(palette: ThemePalette, outcome: WizardOutcomeKind) -> u32 {
    match outcome {
        WizardOutcomeKind::Written => palette.success,
        WizardOutcomeKind::Ignored => palette.warning,
        WizardOutcomeKind::Failed => palette.danger,
    }
}

pub fn outcome_label(outcome: WizardOutcomeKind) -> SharedString {
    match outcome {
        WizardOutcomeKind::Written => t!("savedConnections.importWizardResultWritten").into(),
        WizardOutcomeKind::Ignored => t!("savedConnections.importWizardResultIgnored").into(),
        WizardOutcomeKind::Failed => t!("savedConnections.importWizardResultFailed").into(),
    }
}

pub fn reason_text(reason: &WizardResultReason) -> SharedString {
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
            connection_import_notice_reason(*kind)
        )),
        WizardResultReason::Failed(message) => SharedString::from(message.clone()),
    }
}

pub fn connection_import_notice_reason(kind: SessionImportNoticeKind) -> String {
    match kind {
        SessionImportNoticeKind::SkippedUnsupportedType => {
            t!("savedConnections.importNoticeUnsupportedType").to_string()
        }
        SessionImportNoticeKind::SkippedMalformedEntry => {
            t!("savedConnections.importNoticeMalformedEntry").to_string()
        }
        SessionImportNoticeKind::SkippedMissingEndpoint => {
            t!("savedConnections.importNoticeMissingEndpoint").to_string()
        }
        SessionImportNoticeKind::SkippedMissingSerialPort => {
            t!("savedConnections.importNoticeMissingSerialPort").to_string()
        }
        SessionImportNoticeKind::SerialSettingsDefaulted => {
            t!("savedConnections.importNoticeSerialDefaults").to_string()
        }
        SessionImportNoticeKind::VncSettingsDefaulted => {
            t!("savedConnections.importNoticeVncDefaults").to_string()
        }
        SessionImportNoticeKind::MissingOtpReference => {
            t!("savedConnections.importNoticeMissingOtp").to_string()
        }
        SessionImportNoticeKind::MissingProxyReference => {
            t!("savedConnections.importNoticeMissingProxy").to_string()
        }
        SessionImportNoticeKind::MissingProxyGroupReference => {
            t!("savedConnections.importNoticeMissingProxyGroup").to_string()
        }
        SessionImportNoticeKind::MissingCredentialReference => {
            t!("savedConnections.importNoticeMissingCredential").to_string()
        }
    }
}
