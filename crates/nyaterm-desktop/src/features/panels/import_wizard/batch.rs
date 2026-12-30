//! Shared controls for the two deciding steps: the bulk toolbars, the search
//! field and the small origin badges.

use nyaterm_i18n::t;

use gpui::{
    AnyElement, Context, IntoElement, div,
    prelude::{ParentElement as _, Styled as _},
    px,
};
use nyaterm_ui::NyaInputShell;

use crate::features::NyaTermApp;
use crate::features::connections::state::import_wizard::{CredentialSection, ImportWizard};
use crate::features::text_inputs::TextInputSetup;
use crate::theme::ThemePalette;

use super::rows::toolbar_button;

// Height of every virtualized table line so rows align across steps.
const SEARCH_ID: &str = "import-wizard.search";

use nyaterm_connections_gpui::import_wizard::batch::BulkState;
pub(super) use nyaterm_connections_gpui::import_wizard::batch::{
    accounts_toolbar, credentials_toolbar, sessions_toolbar,
};
pub(super) fn read(wizard: &mut ImportWizard, credential: bool) -> BulkState {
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
    BulkState {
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
pub(super) fn read_for(wizard: &mut ImportWizard, section: CredentialSection) -> BulkState {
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
    BulkState {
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
