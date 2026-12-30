//! Step 5's table: the same native gpui-kit table the earlier steps use, over
//! the rows a commit reported. It owns sorting, column widths and virtual
//! scrolling, so a thousand outcomes stay readable.

use std::cmp::Ordering;

use nyaterm_i18n::t;

use gpui::{
    App, Context, Div, Entity, IntoElement, SharedString, Stateful, Window, div,
    prelude::{InteractiveElement as _, ParentElement as _, Styled as _},
    px, rgb,
};
use gpui_kit::component::table::{Column, ColumnSort, TableDelegate, TableState};
use nyaterm_store::ImportOutcomeTarget;

use crate::features::NyaTermApp;
use crate::features::connections::state::import_wizard::{WizardOutcomeKind, WizardResultRow};
use crate::theme::ThemePalette;

use super::result::{outcome_color, outcome_label, reason_text, type_label, type_tone};
use super::rows::{stripe_fill, toolbar_button, type_badge};

const COL_NAME: usize = 0;
const COL_KIND: usize = 1;
const COL_STATUS: usize = 2;
const COL_REASON: usize = 3;
const COL_ACTION: usize = 4;
const COLUMNS: usize = 5;

/// Rank used when the status column sorts: failures first, then what was
/// ignored, so the rows that need attention float to the top.
fn outcome_rank(outcome: WizardOutcomeKind) -> u8 {
    match outcome {
        WizardOutcomeKind::Failed => 0,
        WizardOutcomeKind::Ignored => 1,
        WizardOutcomeKind::Written => 2,
    }
}

/// Default order of the rows: the same three groups the cards above are, in the
/// same order, so the first rows under a card always describe that card.
fn bucket_rank(row: &WizardResultRow) -> u8 {
    match row.target {
        ImportOutcomeTarget::Connection => 0,
        ImportOutcomeTarget::Account => 1,
        ImportOutcomeTarget::SshKey => 2,
    }
}

fn compare_rows(left: &WizardResultRow, right: &WizardResultRow, col_ix: usize) -> Ordering {
    match col_ix {
        COL_NAME => left.name.to_lowercase().cmp(&right.name.to_lowercase()),
        COL_KIND => type_label(left)
            .cmp(&type_label(right))
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase())),
        COL_STATUS => outcome_rank(left.outcome)
            .cmp(&outcome_rank(right.outcome))
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase())),
        _ => Ordering::Equal,
    }
}

pub(in crate::features) struct ResultTableDelegate {
    app: Entity<NyaTermApp>,
    palette: ThemePalette,
    rows: Vec<WizardResultRow>,
    sort: Option<(usize, ColumnSort)>,
    /// Width left for the columns, so the reason column can take the slack of a
    /// wide window instead of leaving a blank strip right of the table.
    fill: f32,
}

impl ResultTableDelegate {
    pub(in crate::features) fn new(app: Entity<NyaTermApp>, palette: ThemePalette) -> Self {
        Self {
            app,
            palette,
            rows: Vec::new(),
            sort: None,
            fill: 0.,
        }
    }

    pub(in crate::features) fn set_fill(&mut self, width: f32) -> bool {
        let changed = (self.fill - width).abs() > 0.5;
        self.fill = width;
        changed
    }

    /// Returns true when the row count changed, which is when the table rebuilds
    /// its layout.
    pub(in crate::features) fn set_rows(
        &mut self,
        rows: Vec<WizardResultRow>,
        palette: ThemePalette,
    ) -> bool {
        let changed = rows.len() != self.rows.len();
        self.rows = rows;
        self.palette = palette;
        self.apply_sort();
        changed
    }

    fn apply_sort(&mut self) {
        let Some((col_ix, sort)) = self.sort else {
            self.rows.sort_by_key(bucket_rank);
            return;
        };
        if sort == ColumnSort::Default {
            self.rows.sort_by_key(bucket_rank);
            return;
        }
        let ascending = sort == ColumnSort::Ascending;
        self.rows.sort_by(|left, right| {
            let ordering = compare_rows(left, right, col_ix);
            if ascending {
                ordering
            } else {
                ordering.reverse()
            }
        });
    }

    /// Extra pixels the reason column may grow into, so the table edge meets the
    /// window edge.
    fn fill_slack(&self) -> f32 {
        // name 340 + kind 130 + status 110 + action 76, plus the base reason width.
        (self.fill - 656. - 420.).clamp(0., 6000.)
    }
}

impl TableDelegate for ResultTableDelegate {
    fn columns_count(&self, _: &App) -> usize {
        COLUMNS
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        let sort = match self.sort {
            Some((sorted, sort)) if sorted == col_ix => sort,
            _ => ColumnSort::Default,
        };
        match col_ix {
            COL_NAME => Column::new("name", t!("savedConnections.importWizardColumnName"))
                .width(px(340.))
                .min_width(px(160.))
                .sort(sort),
            COL_KIND => Column::new("kind", t!("savedConnections.importWizardColumnKind"))
                .width(px(130.))
                .min_width(px(90.))
                .sort(sort),
            COL_STATUS => Column::new("status", t!("savedConnections.importWizardColumnStatus"))
                .width(px(110.))
                .min_width(px(80.))
                .sort(sort),
            COL_REASON => Column::new("reason", t!("savedConnections.importWizardColumnReason"))
                .width(px(420. + self.fill_slack()))
                .min_width(px(200.)),
            COL_ACTION => Column::new("action", t!("savedConnections.importWizardColumnAction"))
                .width(px(76.))
                .min_width(px(76.))
                .max_width(px(76.))
                .resizable(false)
                .movable(false)
                .selectable(false),
            _ => Column::new("reason", ""),
        }
    }

    fn perform_sort(
        &mut self,
        col_ix: usize,
        sort: ColumnSort,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        self.sort = Some((col_ix, sort));
        self.apply_sort();
        cx.notify();
    }

    fn render_th(
        &mut self,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div().w_full().child(self.column(col_ix, cx).name)
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let row: Stateful<Div> = div().id(("import-wizard.result.row", row_ix));
        match stripe_fill(row_ix, self.palette) {
            Some(fill) => row.bg(fill),
            None => row,
        }
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some(row) = self.rows.get(row_ix).cloned() else {
            return div().into_any_element();
        };
        let palette = self.palette;
        let app = self.app.clone();
        match col_ix {
            COL_NAME => {
                let detail = row.detail.clone();
                div()
                    .w_full()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .max_w(px(380.))
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text))
                            .truncate()
                            .child(SharedString::from(row.name.clone())),
                    )
                    .children(detail.map(|detail| {
                        div()
                            .min_w_0()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .text_color(rgb(palette.text_dimmed))
                            .truncate()
                            .child(SharedString::from(format!("→ {detail}")))
                    }))
                    .into_any_element()
            }
            COL_KIND => div()
                .w_full()
                .h_full()
                .flex()
                .items_center()
                .child(type_badge(type_label(&row), type_tone(&row, palette)))
                .into_any_element(),
            COL_STATUS => div()
                .w_full()
                .h_full()
                .flex()
                .items_center()
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(outcome_color(palette, row.outcome)))
                        .child(outcome_label(row.outcome)),
                )
                .into_any_element(),
            COL_REASON => div()
                .w_full()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .child(
                    div()
                        .min_w_0()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(match row.outcome {
                            WizardOutcomeKind::Failed => palette.danger,
                            _ => palette.text_muted,
                        }))
                        .truncate()
                        .child(reason_text(&row.reason)),
                )
                .into_any_element(),
            COL_ACTION => {
                let target: ImportOutcomeTarget = row.target;
                let name = row.name.clone();
                div()
                    .w_full()
                    .h_full()
                    .flex()
                    .items_center()
                    .child(
                        toolbar_button(
                            format!("import-wizard.result-locate.{row_ix}"),
                            t!("savedConnections.importWizardLocate").to_string(),
                            false,
                        )
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            app.update(cx, |app, cx| {
                                app.import_wizard_locate(target, name.clone(), cx);
                            });
                        }),
                    )
                    .into_any_element()
            }
            _ => div().into_any_element(),
        }
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div()
            .w_full()
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
            .text_color(rgb(self.palette.text_muted))
            .child(t!("savedConnections.importWizardResultNoMatch"))
    }
}
