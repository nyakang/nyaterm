use super::{
    ImportWizardAction, WizardHandler,
    models::{ACTION_SLOTS, BulkScope, CredentialSection},
    rows::toolbar_button,
};
use gpui::{AnyElement, IntoElement, div, prelude::*, px, rgb};
use nyaterm_core::{CredentialAction, ExistingCredential, ImportAction};
use nyaterm_i18n::t;
use nyaterm_ui::ThemePalette;

/// Values the bulk toolbars need, taken in one mutable pass over the wizard so
/// the renderer never holds a borrow while building elements.
pub struct BulkState {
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

/// Step 2's toolbar: one labelled line for the bulk decisions and one line for
/// the outcome counts. Sorting moved into the table headers and select-all into
/// the header checkbox, so the remaining controls are the ones a first-time
/// user actually needs.
pub fn sessions_toolbar(
    state: BulkState,
    palette: ThemePalette,
    handler: WizardHandler,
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
            .on_click({
                let handler = handler.clone();
                move |_, _, cx| handler(ImportWizardAction::ApplySessions(action), cx)
            }),
        );
    }
    actions = actions.child(
        toolbar_button(
            "import-wizard.bulk.reset",
            t!("savedConnections.importWizardReset").to_string(),
            false,
        )
        .on_click({
            let handler = handler.clone();
            move |_, _, cx| handler(ImportWizardAction::ResetSessions, cx)
        }),
    );

    toolbar_frame(palette, state, actions, handler)
}

/// Step 3's account toolbar, shaped exactly like step 2's so the deciding steps
/// read the same way. It only ever touches account entries.
pub fn accounts_toolbar(
    state: BulkState,
    palette: ThemePalette,
    handler: WizardHandler,
) -> AnyElement {
    credential_actions_toolbar(state, CredentialSection::Accounts, palette, handler)
}

/// Step 4's credential toolbar. It is the step 3 toolbar: the same scope chips,
/// the same merge/replace/skip set and the same reset, because the two steps ask
/// the same question of two halves of the import. Terminal credentials take the
/// merge and skip decisions (a merge keeps the stored record), so only "replace"
/// needs something to replace and is greyed out when this import has no SSH key
/// or account to plan.
pub fn credentials_toolbar(
    state: BulkState,
    section: CredentialSection,
    palette: ThemePalette,
    handler: WizardHandler,
) -> AnyElement {
    credential_actions_toolbar(state, section, palette, handler)
}

fn credential_actions_toolbar(
    state: BulkState,
    section: CredentialSection,
    palette: ThemePalette,
    handler: WizardHandler,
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
            .on_click({
                let handler = handler.clone();
                move |_, _, cx| {
                    handler(
                        ImportWizardAction::ApplyCredentials(section, action.clone()),
                        cx,
                    )
                }
            }),
        );
    }
    actions = actions.child(
        toolbar_button(
            format!("import-wizard.{}.bulk.reset", section_slug(section)),
            t!("savedConnections.importWizardReset").to_string(),
            false,
        )
        .on_click({
            let handler = handler.clone();
            move |_, _, cx| handler(ImportWizardAction::ResetCredentials(section), cx)
        }),
    );

    toolbar_frame(palette, state, actions, handler)
}

/// Suffix that keeps the two steps' element ids apart.
pub fn section_slug(section: CredentialSection) -> &'static str {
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
    handler: WizardHandler,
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
            .on_click({
                let handler = handler.clone();
                move |_, _, cx| handler(ImportWizardAction::Scope(value), cx)
            }),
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
                .on_click({
                    let handler = handler.clone();
                    move |_, _, cx| {
                        handler(
                            if redo {
                                ImportWizardAction::Redo
                            } else {
                                ImportWizardAction::Undo
                            },
                            cx,
                        )
                    }
                }),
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

pub fn scope_slug(scope: BulkScope) -> &'static str {
    match scope {
        BulkScope::All => "all",
        BulkScope::Filtered => "filtered",
        BulkScope::Selected => "selected",
        BulkScope::Undecided => "undecided",
    }
}
