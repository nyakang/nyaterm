//! Step 2's table: the native gpui-kit data table over the wizard's rows.
//!
//! The table owns sorting, column widths and virtual scrolling, so the toolbar
//! no longer needs sort chips or a hand-rolled row list. Selection and the
//! per-row decision stay here as cell behaviour: the checkbox and the name cell
//! tick the row, a double click on the status cell re-decides it.

use std::cmp::Ordering;

use nyaterm_i18n::t;

use gpui::{
    AnyElement, App, Context, Div, Entity, IntoElement, SharedString, Stateful, Window, div,
    prelude::{
        InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
    },
    px, rgb,
};
use gpui_kit::component::table::{Column, ColumnSort, TableDelegate, TableState};
use nyaterm_core::{DuplicateConfidence, ImportAction};

use crate::features::NyaTermApp;
use crate::features::connections::state::import_wizard::WizardSessionRow;
use crate::theme::ThemePalette;

use super::batch::origin_badge;
use super::rows::{check_box, stripe_fill, type_badge};
use super::{confidence_label, decision_status};

const COL_SELECT: usize = 0;
const COL_NAME: usize = 1;
const COL_KIND: usize = 2;
const COL_GROUP: usize = 3;
const COL_STATUS: usize = 4;
const COLUMNS: usize = 5;

/// One rendered row: the wizard's snapshot plus whether it is ticked.
#[derive(Clone)]
pub(in crate::features) struct SessionTableRow {
    pub(in crate::features) row: WizardSessionRow,
    pub(in crate::features) selected: bool,
}

/// Actions a session row can take. A row without a stored counterpart has
/// nothing to merge into, so only create and skip make sense.
fn session_actions(row: &WizardSessionRow) -> Vec<ImportAction> {
    if row.is_duplicate() {
        vec![
            ImportAction::Merge,
            ImportAction::Skip,
            ImportAction::Replace,
        ]
    } else {
        vec![ImportAction::Create, ImportAction::Skip]
    }
}

/// Decision applied when the status cell is double clicked. The table shows no
/// action wording, so the status cell cycles through the row's legal actions
/// instead of presenting them as buttons.
fn next_session_action(row: &WizardSessionRow) -> ImportAction {
    let actions = session_actions(row);
    let position = actions
        .iter()
        .position(|action| *action == row.action)
        .unwrap_or(0);
    actions[(position + 1) % actions.len()]
}

/// Rank used when the status column sorts: plain rows first, then the weakest
/// match, so the rows that still need a decision float to the top.
fn confidence_rank(row: &WizardSessionRow) -> u8 {
    match row.confidence {
        None => 0,
        Some(DuplicateConfidence::Suspect) => 1,
        Some(DuplicateConfidence::ExactFingerprint) => 2,
        Some(DuplicateConfidence::ExactSourceId) => 3,
    }
}

/// Colour of a protocol badge, so SFTP, Telnet and RDP do not all read as one
/// grey word next to the endpoint.
fn kind_color(kind: &str, palette: ThemePalette) -> u32 {
    match kind.to_ascii_lowercase().as_str() {
        "ssh" => palette.success,
        "sftp" => palette.link,
        "telnet" => palette.warning,
        "rdp" => palette.accent,
        "serial" => palette.primary,
        _ => palette.text_dimmed,
    }
}

fn kind_badge(kind: &str, palette: ThemePalette) -> AnyElement {
    let label: SharedString = kind.to_uppercase().into();
    type_badge(label, kind_color(kind, palette))
}

fn compare_rows(left: &WizardSessionRow, right: &WizardSessionRow, col_ix: usize) -> Ordering {
    match col_ix {
        COL_NAME => left.name.to_lowercase().cmp(&right.name.to_lowercase()),
        COL_KIND => left
            .kind
            .to_lowercase()
            .cmp(&right.kind.to_lowercase())
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase())),
        COL_GROUP => left.group.to_lowercase().cmp(&right.group.to_lowercase()),
        COL_STATUS => confidence_rank(left)
            .cmp(&confidence_rank(right))
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase())),
        _ => Ordering::Equal,
    }
}

pub(in crate::features) struct SessionTableDelegate {
    app: Entity<NyaTermApp>,
    palette: ThemePalette,
    rows: Vec<SessionTableRow>,
    editable: bool,
    sort: Option<(usize, ColumnSort)>,
    /// Width left for the columns, so the name column can take the slack of a
    /// maximised window instead of leaving a blank strip right of the table.
    fill: f32,
}

impl SessionTableDelegate {
    pub(in crate::features) fn new(app: Entity<NyaTermApp>, palette: ThemePalette) -> Self {
        Self {
            app,
            palette,
            rows: Vec::new(),
            editable: false,
            sort: None,
            fill: 0.,
        }
    }

    /// Tell the delegate how wide the table may be. Returns true when the slack
    /// changed, which is when the column widths have to be rebuilt.
    pub(in crate::features) fn set_fill(&mut self, width: f32) -> bool {
        let changed = (self.fill - width).abs() > 0.5;
        self.fill = width;
        changed
    }

    /// Replace the snapshot and re-apply the column sort. Returns true when the
    /// row count changed, which is when the table rebuilds its layout.
    pub(in crate::features) fn set_rows(
        &mut self,
        rows: Vec<SessionTableRow>,
        editable: bool,
        palette: ThemePalette,
    ) -> bool {
        let changed = rows.len() != self.rows.len();
        self.rows = rows;
        self.editable = editable;
        self.palette = palette;
        self.apply_sort();
        changed
    }

    fn apply_sort(&mut self) {
        let Some((col_ix, sort)) = self.sort else {
            return;
        };
        if sort == ColumnSort::Default {
            return;
        }
        let ascending = sort == ColumnSort::Ascending;
        self.rows.sort_by(|left, right| {
            let ordering = compare_rows(&left.row, &right.row, col_ix);
            if ascending {
                ordering
            } else {
                ordering.reverse()
            }
        });
    }

    fn all_selected(&self) -> bool {
        !self.rows.is_empty() && self.rows.iter().all(|row| row.selected)
    }

    /// Extra pixels the status column may grow into: whatever the other columns
    /// leave over, so the table edge meets the window edge. The status is last
    /// and its text is left aligned, so the slack reads as a normal trailing
    /// margin instead of a gap in the middle of the row.
    fn fill_slack(&self) -> f32 {
        // select 40 + name 400 + kind 90 + group 200, plus the base status width.
        (self.fill - 730. - 440.).clamp(0., 4000.)
    }
}

impl TableDelegate for SessionTableDelegate {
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
                .width(px(400.))
                .min_width(px(200.))
                .sort(sort),
            COL_KIND => Column::new("kind", t!("savedConnections.importWizardColumnKind"))
                .width(px(90.))
                .min_width(px(70.))
                .sort(sort),
            COL_GROUP => Column::new("group", t!("savedConnections.importWizardColumnGroup"))
                .width(px(200.))
                .min_width(px(120.))
                .sort(sort),
            COL_STATUS => Column::new("status", t!("savedConnections.importWizardColumnStatus"))
                .width(px(440. + self.fill_slack()))
                .min_width(px(260.))
                .sort(sort),
            _ => Column::new("status", ""),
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
            // The header checkbox replaces the select-all / clear pair: it acts
            // on the rows the table currently shows.
            let all = self.all_selected();
            let app = self.app.clone();
            div()
                .id("import-wizard.sessions.select-all")
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .child(check_box(palette, all))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    app.update(cx, |app, cx| {
                        if all {
                            app.import_wizard_clear_selection(false, cx);
                        } else {
                            app.import_wizard_select_all(false, cx);
                        }
                    });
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
        let row: Stateful<Div> = div().id(("import-wizard.sessions.row", row_ix));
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
        let Some(entry) = self.rows.get(row_ix).cloned() else {
            return div().into_any_element();
        };
        let palette = self.palette;
        let editable = self.editable;
        let app = self.app.clone();
        let row = entry.row;
        match col_ix {
            COL_SELECT => {
                let entry_index = row.entry_index;
                let mut cell = div()
                    .id(SharedString::from(format!(
                        "import-wizard.sessions.select.{entry_index}"
                    )))
                    .w_full()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(check_box(palette, entry.selected));
                if editable {
                    cell = cell.cursor_pointer().on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        app.update(cx, |app, cx| {
                            app.import_wizard_toggle_select(entry_index, false, cx);
                        });
                    });
                }
                cell.into_any_element()
            }
            COL_NAME => {
                let entry_index = row.entry_index;
                // One line: the name leads and the endpoint is secondary. The
                // protocol moved to its own column, so the name is not pushed
                // around by a badge of varying width.
                let mut cell = div()
                    .id(SharedString::from(format!(
                        "import-wizard.sessions.name.{entry_index}"
                    )))
                    .w_full()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        // The name may not swallow the slack of a wide column:
                        // it is capped, so the endpoint stays right next to it
                        // instead of drifting to the far edge.
                        div()
                            .flex_none()
                            .max_w(px(420.))
                            .min_w_0()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text))
                            .truncate()
                            .child(SharedString::from(row.name.clone())),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .text_color(rgb(palette.text_dimmed))
                            .truncate()
                            .child(SharedString::from(row.endpoint.clone())),
                    );
                if editable {
                    cell = cell.cursor_pointer().on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        app.update(cx, |app, cx| {
                            app.import_wizard_toggle_select(entry_index, false, cx);
                        });
                    });
                }
                cell.into_any_element()
            }
            COL_KIND => div()
                .w_full()
                .h_full()
                .flex()
                .items_center()
                .child(kind_badge(&row.kind, palette))
                .into_any_element(),
            COL_GROUP => div()
                .w_full()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .child(
                    div()
                        .min_w_0()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_muted))
                        .truncate()
                        .child(SharedString::from(if row.group.trim().is_empty() {
                            t!("savedConnections.importWizardUngrouped").to_string()
                        } else {
                            row.group.clone()
                        })),
                )
                .into_any_element(),
            COL_STATUS => {
                let entry_index = row.entry_index;
                let evidence = row.confidence.map(|confidence| {
                    let mut text = confidence_label(confidence).to_string();
                    if let Some(name) = row.existing_name.as_deref() {
                        text.push_str(" → ");
                        text.push_str(name);
                    }
                    if row.differing > 0 {
                        text.push_str(" · ");
                        text.push_str(&t!(
                            "savedConnections.importWizardDiffering",
                            count = row.differing
                        ));
                    }
                    SharedString::from(text)
                });
                let next_action = next_session_action(&row);
                // The status cell sits in its own column, so re-deciding a row
                // can never tick its checkbox by accident. The origin badge
                // rides along here: it only appears once a bulk or manual
                // decision touched the row, so it never needs its own column.
                let mut cell = div()
                    .id(SharedString::from(format!(
                        "import-wizard.sessions.status.{entry_index}"
                    )))
                    .w_full()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().min_w_0().flex().items_center().child(decision_status(
                        palette,
                        row.action,
                        row.is_undecided(),
                        evidence,
                    )))
                    .child(origin_badge(palette, row.origin));
                if editable {
                    cell = cell.cursor_pointer().on_click(move |event, _, cx| {
                        // Only a double click re-decides this one row; a single
                        // click on the status text does nothing at all.
                        if event.click_count() < 2 {
                            return;
                        }
                        cx.stop_propagation();
                        app.update(cx, |app, cx| {
                            app.import_wizard_set_session_action(entry_index, next_action, cx);
                        });
                    });
                }
                cell.into_any_element()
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
            .child(t!("savedConnections.importWizardNoSessions"))
    }
}
