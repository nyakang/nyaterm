//! Step 4: the credentials of this import - SSH keys, which are planned like
//! accounts, plus the terminal autofill credentials that follow an account.
//!
//! Accounts were split off into step 3, so this table only ever lists the
//! records that land in the credential list. A credential is linked to an
//! account only when it carries that account's exact login; otherwise it is
//! written standalone with the login filled in, which is what the status column
//! reports.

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
    pub(super) fn import_wizard_credentials_step(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let search = batch::search_input(self, palette, cx);
        let section = CredentialSection::Credentials;

        let summary = self
            .connection_state
            .import_wizard()
            .map(|wizard| {
                let keys = wizard.ssh_key_count();
                let credentials = wizard.autofill_credential_count();
                t!(
                    "savedConnections.importWizardCredentialRowsSummary",
                    keys = keys,
                    credentials = credentials
                )
                .to_string()
            })
            .unwrap_or_default();

        let (bulk, filter, editable, filtered) = match self.connection_state.import_wizard_mut() {
            Some(wizard) => {
                // A filter carried over from the previous step may not exist
                // here at all; fall back to "All" so this table never opens on a
                // filter it cannot satisfy.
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

        // Planned keys first, then the autofill credentials, both answering the
        // same filter: the credential step has no table of its own to fall back
        // on, so a filter that hides one kind must hide the other too.
        let (rows, filters) = match self.connection_state.import_wizard_mut() {
            Some(wizard) => {
                let indices = wizard.visible_credential_rows_in(section);
                let planned = wizard.credential_rows().to_vec();
                let mut rows = Vec::with_capacity(indices.len());
                for index in indices {
                    let Some(row) = planned.get(index).cloned() else {
                        continue;
                    };
                    let selected = wizard.is_credential_selected(row.entry_index);
                    rows.push(CredentialTableRow::Account { row, selected });
                }
                let following: Vec<_> = wizard
                    .autofill_rows()
                    .to_vec()
                    .into_iter()
                    .filter(|row| wizard.autofill_visible(row))
                    .collect();
                for row in following {
                    rows.push(CredentialTableRow::Autofill(row));
                }
                // The filter row is the same in both credential steps; what
                // differs is which toggles can match a row here.
                let filters: Vec<WizardFilter> = super::ALL_FILTERS
                    .into_iter()
                    .filter(|filter| wizard.credential_filter_can_match(section, *filter))
                    .collect();
                (rows, filters)
            }
            None => return div().into_any_element(),
        };

        let table = if rows.is_empty() {
            let message = if filtered {
                t!("savedConnections.importWizardNoCredentialMatches").to_string()
            } else {
                t!("savedConnections.importWizardNoCredentials").to_string()
            };
            empty_state(palette, message)
        } else {
            self.import_credential_table_element(rows, editable, window, cx)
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
            .child(batch::credentials_toolbar(
                bulk,
                section,
                palette,
                super::wizard_handler(cx),
            ))
            .child(table)
            .into_any_element()
    }

    /// The credential table. Like step 2's it is kept on the app, so its scroll
    /// offset and column widths survive while the user works through decisions.
    fn import_credential_table_element(
        &mut self,
        rows: Vec<CredentialTableRow>,
        editable: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let state = match self.import_credential_table.clone() {
            Some(state) => state,
            None => {
                let app = super::wizard_handler(cx);
                let state = cx.new(|cx| {
                    TableState::new(
                        CredentialTableDelegate::new(
                            app,
                            palette,
                            CredentialTableMode::Credentials,
                        ),
                        window,
                        cx,
                    )
                    .row_selectable(false)
                    .col_selectable(false)
                });
                self.import_credential_table = Some(state.clone());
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
                // One line per row: name, type badge, username, password and the
                // prompt patterns all fit the stock row height.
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
