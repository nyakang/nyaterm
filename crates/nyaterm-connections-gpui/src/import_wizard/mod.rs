//! Secret-free projections and interaction intents for the five import steps.
pub mod batch;
pub mod chrome;
pub mod credential_table;
pub mod models;
pub mod result;
pub mod result_table;
pub mod rows;
pub mod session_table;
pub mod source;

use gpui::{AnyElement, IntoElement, SharedString, div, prelude::*, px, rgb};
use models::{
    ACTION_SLOTS, CredentialSection, DecisionOrigin, ResultBucket, ResultTarget, WizardFilter,
    WizardOutcomeKind,
};
use nyaterm_core::{CredentialAction, CredentialKind, DuplicateConfidence, ImportAction};
use nyaterm_i18n::t;
use nyaterm_ui::ThemePalette;
use rows::toolbar_button;

pub enum ImportWizardAction {
    ApplySessions(ImportAction),
    ResetSessions,
    ApplyCredentials(CredentialSection, CredentialAction),
    ResetCredentials(CredentialSection),
    Scope(models::BulkScope),
    Undo,
    Redo,
    SessionSelection(bool),
    CredentialSelection(CredentialSection, Vec<usize>, bool),
    Toggle(usize, bool),
    Session(usize, ImportAction),
    Credential(CredentialKind, usize, CredentialAction),
    SkipAutofill(usize, bool),
    Locate(ResultTarget, String),
    Filter(WizardFilter),
    Bucket(ResultBucket),
    Outcome(ResultBucket, WizardOutcomeKind),
    /// Tick or untick one written session on the result page, by record id.
    ToggleResultRow(String, bool),
    /// Tick or clear every selectable row currently shown on the result page.
    ToggleResultAll(bool),
}

pub type WizardHandler = std::rc::Rc<dyn Fn(ImportWizardAction, &mut gpui::App)>;

/// Small badge that records where a row's action came from.
pub fn origin_badge(palette: ThemePalette, origin: DecisionOrigin) -> AnyElement {
    let (label, color) = match origin {
        DecisionOrigin::Default => return div().into_any_element(),
        DecisionOrigin::Bulk => (
            t!("savedConnections.importWizardOriginBulk").to_string(),
            palette.accent,
        ),
        DecisionOrigin::Manual => (
            t!("savedConnections.importWizardOriginManual").to_string(),
            palette.primary,
        ),
    };
    div()
        .flex_none()
        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
        .text_color(rgb(color))
        .child(gpui::SharedString::from(label))
        .into_any_element()
}

/// Five-node step indicator. Steps the import does not need stay dimmed.
pub fn step_bar(
    palette: ThemePalette,
    current: usize,
    accounts_available: bool,
    credentials_available: bool,
) -> AnyElement {
    let labels = [
        (
            t!("savedConnections.importWizardStepSource").to_string(),
            true,
        ),
        (
            t!("savedConnections.importWizardStepSessions").to_string(),
            true,
        ),
        (
            t!("savedConnections.importWizardStepAccounts").to_string(),
            accounts_available,
        ),
        (
            t!("savedConnections.importWizardStepCredentials").to_string(),
            credentials_available,
        ),
        (
            t!("savedConnections.importWizardStepResult").to_string(),
            true,
        ),
    ];
    wizard_steps(palette, current, labels)
}

pub(crate) fn wizard_steps<const N: usize>(
    palette: ThemePalette,
    current: usize,
    labels: [(String, bool); N],
) -> AnyElement {
    let mut bar = div().flex().items_center().gap_2().w_full();
    for (index, (label, available)) in labels.into_iter().enumerate() {
        let active = index == current;
        let done = index < current;
        let color = if active {
            palette.primary
        } else if done {
            palette.success
        } else if available {
            palette.text_muted
        } else {
            palette.text_dimmed
        };
        bar = bar.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_none()
                        .size(px(18.))
                        .rounded_full()
                        .border_1()
                        .border_color(rgb(color))
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(color))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(SharedString::from(format!("{}", index + 1))),
                )
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(color))
                        .child(SharedString::from(label)),
                ),
        );
        if index + 1 < N {
            bar = bar.child(
                div()
                    .flex_1()
                    .h(px(1.))
                    .bg(rgb(palette.border))
                    .min_w(px(16.)),
            );
        }
    }
    bar.into_any_element()
}

/// Confidence label shared by the session and credential tables.
pub fn confidence_label(confidence: DuplicateConfidence) -> SharedString {
    SharedString::from(match confidence {
        DuplicateConfidence::ExactSourceId => {
            t!("savedConnections.importWizardStatusDuplicateId").to_string()
        }
        DuplicateConfidence::ExactFingerprint => {
            t!("savedConnections.importWizardStatusDuplicate").to_string()
        }
        DuplicateConfidence::Suspect => {
            t!("savedConnections.importWizardStatusSuspect").to_string()
        }
    })
}

/// Tone of one decision, shared by the status cells and the count chips so a
/// glance at the toolbar matches a glance at the table.
pub fn action_tone(palette: ThemePalette, action: ImportAction) -> u32 {
    match action {
        ImportAction::Create => palette.success,
        ImportAction::Merge => palette.accent,
        ImportAction::Replace => palette.warning,
        ImportAction::Skip => palette.text_muted,
    }
}

/// Outcome counts as coloured chips. A count of zero stays dimmed so the eye
/// lands on the decisions that actually happen.
pub fn distribution_chips(palette: ThemePalette, counts: [usize; ACTION_SLOTS]) -> AnyElement {
    let mut row = div().flex().items_center().flex_wrap().gap_3();
    for (action, key, count) in [
        (
            ImportAction::Create,
            "savedConnections.importWizardActionCreate",
            counts[0],
        ),
        (
            ImportAction::Merge,
            "savedConnections.importWizardActionMerge",
            counts[1],
        ),
        (
            ImportAction::Replace,
            "savedConnections.importWizardActionReplace",
            counts[2],
        ),
        (
            ImportAction::Skip,
            "savedConnections.importWizardActionSkip",
            counts[3],
        ),
    ] {
        let tone = if count == 0 {
            palette.text_dimmed
        } else {
            action_tone(palette, action)
        };
        row = row.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(div().flex_none().size(px(6.)).rounded_full().bg(rgb(tone)))
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(tone))
                        .child(SharedString::from(format!("{} {count}", t!(key)))),
                ),
        );
    }
    row.into_any_element()
}

/// Status cell of a deciding row. It reports the evidence the decision rests on,
/// never the action wording: a duplicate reads as "重复 → 名称" and a plain new
/// row reads as "新建". The decision is carried by the tone of the text and a
/// small dot, so a 1000-row table stays scannable while the bulk bar keeps the
/// per-action counts.
pub fn decision_status(
    palette: ThemePalette,
    action: ImportAction,
    undecided: bool,
    evidence: Option<SharedString>,
) -> AnyElement {
    let fallback = match action {
        ImportAction::Create => t!("savedConnections.importWizardStatusNew"),
        ImportAction::Merge => t!("savedConnections.importWizardActionMerge"),
        ImportAction::Replace => t!("savedConnections.importWizardActionReplace"),
        ImportAction::Skip => t!("savedConnections.importWizardActionSkip"),
    };
    let tone = action_tone(palette, action);
    let color = if undecided { palette.warning } else { tone };
    let mut text: SharedString = evidence.unwrap_or_else(|| fallback.to_string().into());
    if undecided {
        text = SharedString::from(format!(
            "{} · {}",
            text,
            t!("savedConnections.importWizardNeedsDecision")
        ));
    }
    // The dot is the only decision marker; plain creations stay quiet.
    let dot = (!matches!(action, ImportAction::Create) || undecided)
        .then(|| div().flex_none().size(px(5.)).rounded_full().bg(rgb(color)));
    let mut cell = div()
        .min_w_0()
        .flex()
        .items_center()
        .gap_2()
        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
        .text_color(rgb(color));
    if let Some(dot) = dot {
        cell = cell.child(dot);
    }
    cell.child(div().min_w_0().truncate().child(text))
        .into_any_element()
}

/// Every filter, in display order: the steps that always have all five kinds of
/// row pass this array.
pub const ALL_FILTERS: [WizardFilter; 5] = [
    WizardFilter::All,
    WizardFilter::Duplicate,
    WizardFilter::Suspect,
    WizardFilter::New,
    WizardFilter::Undecided,
];

/// Filter toggle shared by the deciding steps. `available` lists the filters
/// that can match a row of the current step, in display order.
pub fn filter_row(
    palette: ThemePalette,
    filter: WizardFilter,
    available: &[WizardFilter],
    handler: WizardHandler,
) -> AnyElement {
    let mut row = div()
        .flex()
        .items_center()
        .gap_2()
        // Caption so the filter toggles are not mistaken for the bulk scope
        // buttons that sit on the same line.
        .child(
            div()
                .flex_none()
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(palette.text_dimmed))
                .child(t!("savedConnections.importWizardFilterCaption").to_string()),
        );
    for (value, key) in [
        (WizardFilter::All, "savedConnections.importWizardFilterAll"),
        (
            WizardFilter::Duplicate,
            "savedConnections.importWizardFilterDuplicate",
        ),
        (
            WizardFilter::Suspect,
            "savedConnections.importWizardFilterSuspect",
        ),
        (WizardFilter::New, "savedConnections.importWizardFilterNew"),
        (
            WizardFilter::Undecided,
            "savedConnections.importWizardFilterUndecided",
        ),
    ] {
        // Every step shows the same five toggles, so they sit in the same place
        // everywhere. One that cannot match a row of the current data is shown
        // greyed out: a click can never empty the table.
        row = row.child(
            toolbar_button(
                format!("import-wizard.filter.{}", filter_slug(value)),
                t!(key).to_string(),
                filter == value,
            )
            .disabled(!available.contains(&value))
            .on_click({
                let handler = handler.clone();
                move |_, _, cx| handler(ImportWizardAction::Filter(value), cx)
            }),
        );
    }

    row.into_any_element()
}

pub fn filter_slug(filter: WizardFilter) -> &'static str {
    match filter {
        WizardFilter::All => "all",
        WizardFilter::Duplicate => "duplicate",
        WizardFilter::Suspect => "suspect",
        WizardFilter::New => "new",
        WizardFilter::Undecided => "undecided",
    }
}
