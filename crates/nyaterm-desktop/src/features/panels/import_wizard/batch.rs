//! Shared controls for the two deciding steps: the bulk toolbars, the search
//! field and the small origin badges.

use nyaterm_i18n::t;

use gpui::{
    AnyElement, Context, IntoElement, div,
    prelude::{ParentElement as _, Styled as _},
    px, rgb,
};
use nyaterm_core::{CredentialAction, ExistingCredential, ImportAction};
use nyaterm_ui::NyaInputShell;

use crate::features::NyaTermApp;
use crate::features::connections::state::import_wizard::{
    ACTION_SLOTS, BulkScope, CredentialSection, DecisionOrigin, ImportWizard,
};
use crate::features::text_inputs::TextInputSetup;
use crate::theme::ThemePalette;

use super::rows::toolbar_button;

// Height of every virtualized table line so rows align across steps.
const SEARCH_ID: &str = "import-wizard.search";

/// Values the bulk toolbars need, taken in one mutable pass over the wizard so
/// the renderer never holds a borrow while building elements.
pub(super) struct BulkState {
    pub scope: BulkScope,
    pub all: usize,
    pub filtered: usize,
    pub selected: usize,
    pub undecided: usize,
    pub counts: [usize; ACTION_SLOTS],
    pub can_undo: bool,
    pub can_redo: bool,
    /// False once the import finished: the toolbar turns into a read-only note.
    pub editable: bool,
}

impl BulkState {
    pub(super) fn read(wizard: &mut ImportWizard, credential: bool) -> Self {
        let (all, filtered, undecided, counts) = if credential {
            (
                wizard.credential_entry_count(),
                wizard.visible_credential_rows().len(),
                wizard.credential_undecided_count(),
                wizard.credential_action_counts(),
            )
        } else {
            (
                wizard.session_count(),
                wizard.visible_session_rows().len(),
                wizard.session_undecided_count(),
                wizard.session_action_counts(),
            )
        };
        Self {
            scope: wizard.bulk_scope,
            all,
            filtered,
            selected: if credential {
                wizard.selected_credentials()
            } else {
                wizard.selected_sessions()
            },
            undecided,
            counts,
            can_undo: wizard.can_undo(),
            can_redo: wizard.can_redo(),
            editable: wizard.is_editable(),
        }
    }

    /// Counters of one credential step. Accounts and credentials are separate
    /// steps, so neither may report the other's rows as its own scope. The
    /// credential step also lists the terminal credentials that follow their
    /// accounts, so its scope covers them as well.
    pub(super) fn read_for(wizard: &mut ImportWizard, section: CredentialSection) -> Self {
        let mut all = wizard.credential_entry_count_in(section);
        let mut filtered = wizard.visible_credential_rows_in(section).len();
        let mut selected = wizard.selected_credentials_in(section);
        let undecided = wizard.credential_undecided_count_in(section);
        let mut counts = wizard.credential_action_counts_in(section);
        if section == CredentialSection::Credentials {
            let rows = wizard.autofill_rows().to_vec();
            let visible = rows
                .iter()
                .filter(|row| wizard.autofill_visible(row))
                .count();
            let written = rows.iter().filter(|row| !row.skipped).count();
            all += rows.len();
            filtered += visible;
            selected += written;
            // A written credential a stored record already covers reads as a
            // merge, a written new one as new, the rest as skipped.
            for row in &rows {
                if row.skipped {
                    counts[3] += 1;
                } else if row.duplicate_of.is_some() {
                    counts[1] += 1;
                } else {
                    counts[0] += 1;
                }
            }
        }
        Self {
            scope: wizard.bulk_scope,
            all,
            filtered,
            selected,
            undecided,
            counts,
            can_undo: wizard.can_undo(),
            can_redo: wizard.can_redo(),
            editable: wizard.is_editable(),
        }
    }
}

/// Search field; its text is pushed into the wizard before the table renders.
pub(super) fn search_input(
    app: &mut NyaTermApp,
    _palette: ThemePalette,
    cx: &mut Context<NyaTermApp>,
) -> AnyElement {
    if app.existing_text_input(SEARCH_ID).is_none() {
        let setup = TextInputSetup::placeholder(
            t!("savedConnections.importWizardSearchPlaceholder").to_string(),
        );
        // Seed from the wizard: `locate` narrows the table by writing a query
        // before this field exists again, and an empty seed would erase it on
        // the next sync.
        let seed = app
            .connection_state
            .import_wizard()
            .map(|wizard| wizard.query.clone())
            .unwrap_or_default();
        app.text_input(SEARCH_ID, seed.as_str(), setup, cx);
    }
    app.sync_import_wizard_query(cx);
    let Some(field) = app.existing_text_input(SEARCH_ID) else {
        return div().into_any_element();
    };
    let filled = app
        .connection_state
        .import_wizard()
        .is_some_and(|wizard| !wizard.query.trim().is_empty());
    let mut row = div().flex().items_center().gap_2().flex_none().child(
        div()
            .flex_none()
            .w(px(200.))
            .child(NyaInputShell::new(SEARCH_ID, &field).height(px(28.))),
    );
    if filled {
        // A filtered table hides rows; one click has to bring them back.
        row = row.child(
            toolbar_button(
                "import-wizard.search-clear",
                t!("savedConnections.importWizardSearchClear").to_string(),
                false,
            )
            .on_click(cx.listener(|app, _, _, cx| {
                app.import_wizard_clear_query(cx);
            })),
        );
    }
    row.into_any_element()
}

/// Step 2's toolbar: one labelled line for the bulk decisions and one line for
/// the outcome counts. Sorting moved into the table headers and select-all into
/// the header checkbox, so the remaining controls are the ones a first-time
/// user actually needs.
pub(super) fn sessions_toolbar(
    state: BulkState,
    palette: ThemePalette,
    cx: &mut Context<NyaTermApp>,
) -> AnyElement {
    if !state.editable {
        // Nothing here can change the outcome any more, so only the counts that
        // help reading the table survive.
        return div()
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .child(
                div()
                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(t!("savedConnections.importWizardReadOnly")),
            )
            .child(super::distribution_chips(palette, state.counts))
            .into_any_element();
    }

    let mut actions = div().flex().items_center().gap_1();
    for (action, key, slug) in [
        (
            ImportAction::Merge,
            "savedConnections.importWizardActionMerge",
            "merge",
        ),
        (
            ImportAction::Replace,
            "savedConnections.importWizardActionReplace",
            "replace",
        ),
        (
            ImportAction::Skip,
            "savedConnections.importWizardActionSkip",
            "skip",
        ),
    ] {
        actions = actions.child(
            toolbar_button(
                format!("import-wizard.bulk.{slug}"),
                t!(key).to_string(),
                false,
            )
            .on_click(cx.listener(move |app, _, _, cx| {
                app.import_wizard_apply_session_bulk(action, cx);
            })),
        );
    }
    actions = actions.child(
        toolbar_button(
            "import-wizard.bulk.reset",
            t!("savedConnections.importWizardReset").to_string(),
            false,
        )
        .on_click(cx.listener(|app, _, _, cx| {
            app.import_wizard_reset_sessions(cx);
        })),
    );

    toolbar_frame(palette, state, actions, cx)
}

/// Step 3's account toolbar, shaped exactly like step 2's so the deciding steps
/// read the same way. It only ever touches account entries.
pub(super) fn accounts_toolbar(
    state: BulkState,
    palette: ThemePalette,
    cx: &mut Context<NyaTermApp>,
) -> AnyElement {
    credential_actions_toolbar(state, CredentialSection::Accounts, palette, cx)
}

/// Step 4's credential toolbar. It is the step 3 toolbar: the same scope chips,
/// the same merge/replace/skip set and the same reset, because the two steps ask
/// the same question of two halves of the import. Terminal credentials take the
/// merge and skip decisions (a merge keeps the stored record), so only "replace"
/// needs something to replace and is greyed out when this import has no SSH key
/// or account to plan.
pub(super) fn credentials_toolbar(
    state: BulkState,
    section: CredentialSection,
    palette: ThemePalette,
    cx: &mut Context<NyaTermApp>,
) -> AnyElement {
    credential_actions_toolbar(state, section, palette, cx)
}

fn credential_actions_toolbar(
    state: BulkState,
    section: CredentialSection,
    palette: ThemePalette,
    cx: &mut Context<NyaTermApp>,
) -> AnyElement {
    if !state.editable {
        return div()
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .child(
                div()
                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(t!("savedConnections.importWizardReadOnly")),
            )
            .child(super::distribution_chips(palette, state.counts))
            .into_any_element();
    }

    let mut actions = div().flex().items_center().gap_1();
    for (action, key, slug) in [
        (
            CredentialAction::Merge(ExistingCredential::default()),
            "savedConnections.importWizardActionMerge",
            "merge",
        ),
        (
            CredentialAction::Replace(ExistingCredential::default()),
            "savedConnections.importWizardActionReplace",
            "replace",
        ),
        (
            CredentialAction::Skip,
            "savedConnections.importWizardActionSkip",
            "skip",
        ),
    ] {
        let replace = matches!(action, CredentialAction::Replace(_));
        actions = actions.child(
            toolbar_button(
                format!("import-wizard.{}.bulk.{slug}", section_slug(section)),
                t!(key).to_string(),
                false,
            )
            // Nothing planned in this step means nothing to overwrite; the
            // button stays in place so both steps read the same.
            .disabled(replace && state.all == 0)
            .on_click(cx.listener(move |app, _, _, cx| {
                app.import_wizard_apply_credential_bulk_in(Some(section), action.clone(), cx);
            })),
        );
    }
    actions = actions.child(
        toolbar_button(
            format!("import-wizard.{}.bulk.reset", section_slug(section)),
            t!("savedConnections.importWizardReset").to_string(),
            false,
        )
        .on_click(cx.listener(move |app, _, _, cx| {
            app.import_wizard_reset_credentials_in(Some(section), cx);
        })),
    );

    toolbar_frame(palette, state, actions, cx)
}

/// Suffix that keeps the two steps' element ids apart.
pub(super) fn section_slug(section: CredentialSection) -> &'static str {
    match section {
        CredentialSection::Accounts => "accounts",
        CredentialSection::Credentials => "credentials",
    }
}

/// Shared frame of both editable toolbars: scope chips, the caller's action
/// chips and undo/redo on the first line, the outcome counts on the second.
fn toolbar_frame(
    palette: ThemePalette,
    state: BulkState,
    actions: gpui::Div,
    cx: &mut Context<NyaTermApp>,
) -> AnyElement {
    let scope = state.scope;
    let mut scopes = div().flex().items_center().gap_1();
    for (value, label) in [
        (
            BulkScope::All,
            t!("savedConnections.importWizardScopeAll", count = state.all).to_string(),
        ),
        (
            BulkScope::Filtered,
            t!(
                "savedConnections.importWizardScopeFiltered",
                count = state.filtered
            )
            .to_string(),
        ),
        (
            BulkScope::Selected,
            t!(
                "savedConnections.importWizardScopeSelected",
                count = state.selected
            )
            .to_string(),
        ),
        (
            BulkScope::Undecided,
            t!(
                "savedConnections.importWizardScopeUndecided",
                count = state.undecided
            )
            .to_string(),
        ),
    ] {
        scopes = scopes.child(
            toolbar_button(
                format!("import-wizard.scope.{}", scope_slug(value)),
                label,
                scope == value,
            )
            .on_click(cx.listener(move |app, _, _, cx| {
                app.import_wizard_set_bulk_scope(value, cx);
            })),
        );
    }

    let mut history = div().flex().items_center().gap_1();
    for (label, key, enabled, redo) in [
        (
            t!("savedConnections.importWizardUndo").to_string(),
            "undo",
            state.can_undo,
            false,
        ),
        (
            t!("savedConnections.importWizardRedo").to_string(),
            "redo",
            state.can_redo,
            true,
        ),
    ] {
        history = history.child(
            toolbar_button(format!("import-wizard.{key}"), label, false)
                .disabled(!enabled)
                .on_click(cx.listener(move |app, _, _, cx| {
                    if redo {
                        app.import_wizard_redo(cx);
                    } else {
                        app.import_wizard_undo(cx);
                    }
                })),
        );
    }

    let first_line = div()
        .flex()
        .items_center()
        .flex_wrap()
        .gap_2()
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(palette.text_dimmed))
                .child(t!("savedConnections.importWizardBulkCaption")),
        )
        .child(scopes)
        .child(
            div()
                .flex_none()
                .w(px(1.))
                .h(px(14.))
                .bg(rgb(palette.border)),
        )
        .child(actions);

    // Both deciding steps read the same way: one line of controls, one line of
    // counts and the hint about re-deciding a single row.
    div()
        .flex()
        .flex_col()
        .gap_2()
        .w_full()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .flex_wrap()
                .gap_2()
                .child(first_line)
                .child(history),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .flex_wrap()
                .gap_2()
                .child(super::distribution_chips(palette, state.counts))
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_dimmed))
                        .child(t!("savedConnections.importWizardStatusHint")),
                ),
        )
        .into_any_element()
}

pub(super) fn scope_slug(scope: BulkScope) -> &'static str {
    match scope {
        BulkScope::All => "all",
        BulkScope::Filtered => "filtered",
        BulkScope::Selected => "selected",
        BulkScope::Undecided => "undecided",
    }
}

/// Small badge that records where a row's action came from.
pub(super) fn origin_badge(palette: ThemePalette, origin: DecisionOrigin) -> AnyElement {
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
