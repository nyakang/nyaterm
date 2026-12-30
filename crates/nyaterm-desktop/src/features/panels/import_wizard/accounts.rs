//! Step 3: every account of this import and its duplicate decision.
//!
//! Accounts were once merged with the credentials into one table, which forced
//! the user to read two different kinds of decision at the same time. They are
//! separate steps now: this one decides accounts, the next one decides SSH keys
//! and the terminal autofill credentials that follow an account.

use nyaterm_i18n::t;

use gpui::{
    AnyElement, AppContext as _, Context, IntoElement, SharedString, Window, div,
    prelude::{ParentElement as _, Styled as _},
    px, rgb,
};
use nyaterm_ui::table::{NyaDataTable as DataTable, NyaTableState as TableState};
use nyaterm_ui::table::{NyaTableSize as Size, NyaTableSizing as _};

use crate::features::NyaTermApp;
use crate::features::connections::state::import_wizard::{CredentialSection, WizardFilter};
use crate::theme::ThemePalette;

use super::batch;
use super::credential_table::{CredentialTableDelegate, CredentialTableMode, CredentialTableRow};
use super::sessions::empty_state;

impl NyaTermApp {
    pub(super) fn import_wizard_accounts_step(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let search = batch::search_input(self, palette, cx);
        let section = CredentialSection::Accounts;

        let summary = self
            .connection_state
            .import_wizard()
            .map(|wizard| {
                t!(
                    "savedConnections.importWizardAccountsSummary",
                    accounts = wizard.account_count(),
                    duplicates = wizard.duplicate_credentials_in(section)
                )
                .to_string()
            })
            .unwrap_or_default();

        let (bulk, filter, editable, filtered) = match self.connection_state.import_wizard_mut() {
            Some(wizard) => {
                // A filter carried over from another step may not exist here;
                // fall back to "All" rather than opening on an empty table.
                if !wizard.credential_filter_can_match(section, wizard.filter) {
                    wizard.filter = WizardFilter::All;
                }
                (
                    batch::read_for(wizard, section),
                    wizard.filter,
                    wizard.is_editable(),
                    wizard.filter != WizardFilter::All || !wizard.query.trim().is_empty(),
                )
            }
            None => return div().into_any_element(),
        };

        let (rows, filters) = match self.connection_state.import_wizard_mut() {
            Some(wizard) => {
                let filters = super::ALL_FILTERS
                    .into_iter()
                    .filter(|filter| wizard.credential_filter_can_match(section, *filter))
                    .collect::<Vec<_>>();
                let indices = wizard.visible_credential_rows_in(section);
                let all = wizard.credential_rows().to_vec();
                let mut rows = Vec::with_capacity(indices.len());
                for index in indices {
                    let Some(row) = all.get(index).cloned() else {
                        continue;
                    };
                    let selected = wizard.is_credential_selected(row.entry_index);
                    rows.push(CredentialTableRow::Account { row, selected });
                }
                (rows, filters)
            }
            None => return div().into_any_element(),
        };

        let table = if rows.is_empty() {
            let message = if filtered {
                t!("savedConnections.importWizardNoAccountMatches").to_string()
            } else {
                t!("savedConnections.importWizardNoAccounts").to_string()
            };
            empty_state(palette, message)
        } else {
            self.import_account_table_element(rows, editable, window, cx)
        };

        div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .h_full()
            .child(summary_line(palette, summary))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap_2()
                    .child(search)
                    .child(super::filter_row(
                        palette,
                        filter,
                        &filters,
                        super::wizard_handler(cx),
                    )),
            )
            .child(batch::accounts_toolbar(
                bulk,
                palette,
                super::wizard_handler(cx),
            ))
            .child(table)
            .into_any_element()
    }

    /// The account table. Like step 2's it lives on the app, so its scroll
    /// offset and column widths survive while the user works through decisions.
    fn import_account_table_element(
        &mut self,
        rows: Vec<CredentialTableRow>,
        editable: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let state = match self.import_account_table.clone() {
            Some(state) => state,
            None => {
                let app = super::wizard_handler(cx);
                let state = cx.new(|cx| {
                    TableState::new(
                        CredentialTableDelegate::new(app, palette, CredentialTableMode::Accounts),
                        window,
                        cx,
                    )
                    .row_selectable(false)
                    .col_selectable(false)
                });
                self.import_account_table = Some(state.clone());
                state
            }
        };
        // A maximised child window can report its parent's viewport, so the
        // wider of the two is the honest measure of the space the table has.
        let viewport: f32 = window.viewport_size().width.into();
        let bounds: f32 = window.bounds().size.width.into();
        let fill = viewport.max(bounds) - 56.;
        state.update(cx, |state, cx| {
            let fill_changed = state.delegate_mut().set_fill(fill);
            if state.delegate_mut().set_rows(rows, editable, palette) || fill_changed {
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
}

fn summary_line(palette: ThemePalette, summary: String) -> AnyElement {
    div()
        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
        .text_color(rgb(palette.text_muted))
        .child(SharedString::from(summary))
        .into_any_element()
}
