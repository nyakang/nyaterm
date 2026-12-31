//! Step 2: the imported session table and its duplicate decisions.

use nyaterm_i18n::t;

use gpui::{
    AnyElement, AppContext as _, Context, IntoElement, SharedString, Window, div,
    prelude::{ParentElement as _, Styled as _},
    px, rgb,
};
use nyaterm_ui::table::{NyaDataTable as DataTable, NyaTableState as TableState};
use nyaterm_ui::table::{NyaTableSize as Size, NyaTableSizing as _};

use super::ImportWizardPanel;
use crate::features::connections::state::import_wizard::WizardFilter;
use crate::theme::ThemePalette;

use super::batch;
use super::session_table::{SessionTableDelegate, SessionTableRow};

impl ImportWizardPanel {
    pub(super) fn import_wizard_sessions_step(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.appearance.palette;
        let search = batch::search_input(self, cx);

        let summary = {
            let wizard = &self.wizard;
            t!(
                "savedConnections.importWizardSessionsSummary",
                total = wizard.session_count(),
                duplicates = wizard.duplicate_sessions(),
                incomplete = wizard.incomplete
            )
            .to_string()
        };

        let (bulk, filter, editable, filtered) = {
            let wizard = &mut self.wizard;
            // A filter carried over from another step may not exist here;
            // fall back to "All" rather than opening on an empty table.
            if !wizard.session_filter_can_match(wizard.filter) {
                wizard.filter = WizardFilter::All;
            }
            (
                batch::read(wizard, false),
                wizard.filter,
                wizard.is_editable(),
                wizard.filter != WizardFilter::All || !wizard.query.trim().is_empty(),
            )
        };
        let (visible, filters) = {
            let wizard = &mut self.wizard;
            let indices = wizard.visible_session_rows();
            let rows = wizard.session_rows().to_vec();
            let filters = super::ALL_FILTERS
                .into_iter()
                .filter(|filter| wizard.session_filter_can_match(*filter))
                .collect::<Vec<_>>();
            let visible = indices
                .into_iter()
                .filter_map(|index| rows.get(index).cloned())
                .collect::<Vec<_>>();
            (visible, filters)
        };
        let rows = {
            let wizard = &self.wizard;
            visible
                .into_iter()
                .map(|row| SessionTableRow {
                    selected: wizard.is_session_selected(row.entry_index),
                    row,
                })
                .collect::<Vec<_>>()
        };

        // An empty table keeps its toolbar: the filter and scope chips are how a
        // user gets back to a non-empty view, so they must not disappear. A
        // filtered view says so, otherwise "no sessions" reads as a failed load.
        let table = if rows.is_empty() {
            let message = if filtered {
                t!("savedConnections.importWizardNoMatches").to_string()
            } else {
                t!("savedConnections.importWizardNoSessions").to_string()
            };
            empty_state(palette, message)
        } else {
            self.import_session_table_element(rows, editable, window, cx)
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
            .child(batch::sessions_toolbar(
                bulk,
                palette,
                super::wizard_handler(cx),
            ))
            .child(table)
            .into_any_element()
    }

    /// The native table. It is kept on the panel so its scroll offset and column
    /// widths survive while the user works through the decisions.
    fn import_session_table_element(
        &mut self,
        rows: Vec<SessionTableRow>,
        editable: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.appearance.palette;
        let state = match self.tables.sessions.clone() {
            Some(state) => state,
            None => {
                let handler = super::wizard_handler(cx);
                // Row and column selection stay off: the cells own their clicks,
                // so ticking a row or re-deciding it cannot also select it.
                let state = cx.new(|cx| {
                    TableState::new(SessionTableDelegate::new(handler, palette), window, cx)
                        .row_selectable(false)
                        .col_selectable(false)
                });
                self.tables.sessions = Some(state.clone());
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
                // The row count or the slack moved, so the table rebuilds its
                // column groups.
                state.refresh(cx);
            } else {
                // Same rows, new decisions or ticks: keep the user's column
                // widths and scroll offset, only repaint.
                cx.notify();
            }
        });
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                // One line per row: the name, endpoint and protocol badge share
                // the name cell, so the stock row height fits.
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

pub(super) fn empty_state(palette: ThemePalette, message: String) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_center()
        .w_full()
        .flex_1()
        .py_6()
        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
        .text_color(rgb(palette.text_muted))
        .child(SharedString::from(message))
        .into_any_element()
}
