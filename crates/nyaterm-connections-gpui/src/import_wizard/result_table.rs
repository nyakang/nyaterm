//! Step 5's table: the same native gpui-kit table the earlier steps use, over
//! the rows a commit reported. It owns sorting, column widths and virtual
//! scrolling, so a thousand outcomes stay readable.

use std::cmp::Ordering;
use std::collections::HashSet;

use nyaterm_i18n::t;

use super::models::ResultTarget;
use gpui::{
    AnyElement, App, Context, Div, IntoElement, SharedString, Stateful, Window, div,
    prelude::{
        FluentBuilder as _, InteractiveElement as _, ParentElement as _,
        StatefulInteractiveElement as _, Styled as _,
    },
    px, rgb,
};
use nyaterm_ui::table::{
    NyaColumn as Column, NyaColumnSort as ColumnSort, NyaTableDelegate as TableDelegate,
    NyaTableState as TableState,
};

use super::models::{WizardOutcomeKind, WizardResultRow};
use super::{ImportWizardAction, WizardHandler};
use nyaterm_ui::ThemePalette;

use super::result::{outcome_color, outcome_label, reason_text, type_label, type_tone};
use super::rows::{check_box, stripe_fill, toolbar_button, type_badge};

const COL_SELECT: usize = 0;
const COL_NAME: usize = 1;
const COL_KIND: usize = 2;
const COL_STATUS: usize = 3;
const COL_REASON: usize = 4;
const COL_ACTION: usize = 5;
const COLUMNS: usize = 6;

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
        ResultTarget::Connection => 0,
        ResultTarget::Account => 1,
        ResultTarget::SshKey => 2,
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

pub struct ResultTableDelegate {
    handler: WizardHandler,
    palette: ThemePalette,
    rows: Vec<WizardResultRow>,
    /// Ticked written-session record ids, mirrored from the wizard state.
    selected: HashSet<String>,
    sort: Option<(usize, ColumnSort)>,
    /// Width left for the columns, so the reason column can take the slack of a
    /// wide window instead of leaving a blank strip right of the table.
    fill: f32,
}

impl ResultTableDelegate {
    pub fn new(handler: WizardHandler, palette: ThemePalette) -> Self {
        Self {
            handler,
            palette,
            rows: Vec::new(),
            selected: HashSet::new(),
            sort: None,
            fill: 0.,
        }
    }

    pub fn set_fill(&mut self, width: f32) -> bool {
        let changed = (self.fill - width).abs() > 0.5;
        self.fill = width;
        changed
    }

    /// Returns true when the row count changed, which is when the table rebuilds
    /// its layout.
    pub fn set_rows(
        &mut self,
        rows: Vec<WizardResultRow>,
        selected: &HashSet<String>,
        palette: ThemePalette,
    ) -> bool {
        let changed = rows.len() != self.rows.len();
        self.rows = rows;
        self.selected = selected.clone();
        self.palette = palette;
        self.apply_sort();
        changed
    }

    fn all_selected(&self) -> bool {
        let selectable = self
            .rows
            .iter()
            .filter(|row| row.is_selectable())
            .filter_map(|row| row.record_id.as_deref());
        let mut any = false;
        for id in selectable {
            any = true;
            if !self.selected.contains(id) {
                return false;
            }
        }
        any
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
        // Selection, name, kind, status and action, plus the base reason width.
        (self.fill - (40. + 320. + 120. + 110. + 76.) - 420.).clamp(0., 6000.)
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
            COL_SELECT => Column::new("select", "")
                .width(px(40.))
                .min_width(px(40.))
                .max_width(px(40.))
                .fixed_left()
                .resizable(false)
                .movable(false)
                .selectable(false),
            COL_NAME => Column::new("name", t!("savedConnections.importWizardColumnName"))
                .width(px(320.))
                .min_width(px(160.))
                .sort(sort),
            COL_KIND => Column::new("kind", t!("savedConnections.importWizardColumnKind"))
                .width(px(120.))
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
        let palette = self.palette;
        let content: AnyElement = if col_ix == COL_SELECT {
            let all = self.all_selected();
            let selectable = self.rows.iter().any(WizardResultRow::is_selectable);
            let handler = self.handler.clone();
            div()
                .id("import-wizard.result.select-all")
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .child(check_box(palette, all))
                .when(selectable, |this| {
                    this.cursor_pointer().on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        handler(ImportWizardAction::ToggleResultAll(!all), cx);
                    })
                })
                .into_any_element()
        } else {
            div()
                .w_full()
                .child(self.column(col_ix, cx).name)
                .into_any_element()
        };
        div().w_full().child(content)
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
        let handler = self.handler.clone();
        match col_ix {
            COL_SELECT => {
                if !row.is_selectable() {
                    return div().into_any_element();
                }
                let Some(record_id) = row.record_id.clone() else {
                    return div().into_any_element();
                };
                let selected = self.selected.contains(&record_id);
                div()
                    .id(SharedString::from(format!(
                        "import-wizard.result.select.{row_ix}"
                    )))
                    .w_full()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(check_box(palette, selected))
                    .cursor_pointer()
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        handler(
                            ImportWizardAction::ToggleResultRow(record_id.clone(), !selected),
                            cx,
                        );
                    })
                    .into_any_element()
            }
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
                let target: ResultTarget = row.target;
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
                            handler(ImportWizardAction::Locate(target, name.clone()), cx);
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

#[cfg(test)]
mod tests {
    use super::{COL_STATUS, ResultTableDelegate};
    use crate::import_wizard::models::{
        ResultBucket, ResultTarget, WizardOutcomeKind, WizardResultReason, WizardResultRow,
    };
    use nyaterm_ui::table::NyaColumnSort;
    use std::collections::HashSet;
    use std::rc::Rc;

    #[test]
    fn replacing_rows_preserves_sort_and_autofill_destination_without_dispatching_actions() {
        let palette = nyaterm_ui::theme_palette("github-dark");
        let mut table = ResultTableDelegate::new(
            Rc::new(|_, _| panic!("snapshot update must not dispatch")),
            palette,
        );
        let row = |target, outcome, autofill| WizardResultRow {
            target,
            outcome,
            autofill,
            name: String::new(),
            detail: None,
            reason: WizardResultReason::None,
            record_id: None,
        };
        let rows = vec![
            row(ResultTarget::SshKey, WizardOutcomeKind::Failed, true),
            row(ResultTarget::Connection, WizardOutcomeKind::Written, false),
            row(ResultTarget::Account, WizardOutcomeKind::Ignored, false),
        ];
        assert!(table.set_rows(rows.clone(), &HashSet::new(), palette));
        assert_eq!(
            table
                .rows
                .iter()
                .map(WizardResultRow::bucket)
                .collect::<Vec<_>>(),
            [
                ResultBucket::Sessions,
                ResultBucket::Accounts,
                ResultBucket::Credentials
            ]
        );
        table.sort = Some((COL_STATUS, NyaColumnSort::Ascending));
        assert!(!table.set_rows(rows, &HashSet::new(), palette));
        assert_eq!(table.rows[0].outcome, WizardOutcomeKind::Failed);
        assert_eq!(table.rows[0].bucket(), ResultBucket::Credentials);
        assert!(table.rows[0].autofill);
    }

    #[test]
    fn select_all_status_ignores_credentials_and_requires_a_visible_written_connection() {
        let palette = nyaterm_ui::theme_palette("github-dark");
        let mut table = ResultTableDelegate::new(Rc::new(|_, _| {}), palette);
        let row = |target, outcome, id: &str| WizardResultRow {
            target,
            outcome,
            name: String::new(),
            detail: None,
            reason: WizardResultReason::None,
            autofill: false,
            record_id: Some(id.into()),
        };
        let session = row(
            ResultTarget::Connection,
            WizardOutcomeKind::Written,
            "session",
        );
        let account = row(ResultTarget::Account, WizardOutcomeKind::Written, "account");
        let selected = HashSet::from(["session".into(), "hidden".into()]);
        table.set_rows(vec![session.clone(), account.clone()], &selected, palette);
        assert!(table.all_selected());
        table.set_rows(vec![session], &HashSet::new(), palette);
        assert!(!table.all_selected());
        table.set_rows(vec![account], &selected, palette);
        assert!(!table.all_selected());
        table.set_rows(
            vec![row(
                ResultTarget::Connection,
                WizardOutcomeKind::Failed,
                "failed",
            )],
            &selected,
            palette,
        );
        assert!(!table.all_selected());
        table.set_rows(Vec::new(), &selected, palette);
        assert!(!table.all_selected());
    }
}
