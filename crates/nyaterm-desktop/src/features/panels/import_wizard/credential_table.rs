//! Step 3's table: every account, SSH key and terminal autofill credential of
//! this import in one native gpui-kit data table.
//!
//! The type column is what tells the three apart, because they land in three
//! different places: accounts and keys carry the duplicate decision, autofill
//! credentials only say whether they are written and what they follow. Every
//! type carries its own badge colour, so an account never reads as a credential
//! even though they share a name. One table keeps the whole step scannable
//! without hiding the credentials behind a fold.
//!
//! Like step 2, the table owns sorting, column widths and virtual scrolling.
//! Selection and the per-row decision stay cell behaviour: the checkbox ticks an
//! account row (and writes or skips a credential), a double click on the status
//! cell re-decides a row.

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
use nyaterm_core::{CredentialAction, CredentialConfidence, CredentialKind};

use crate::features::NyaTermApp;
use crate::features::connections::state::import_wizard::{
    CredentialSection, WizardAutofillRow, WizardCredentialRow, action_of_credential,
    credential_actions,
};
use crate::theme::ThemePalette;

use super::batch::origin_badge;
use super::decision_status;
use super::rows::{check_box, secret_mask, stripe_fill, type_badge};

/// One column of either credential table. The two steps share the delegate but
/// not the column set: the account step has no type and no prompt column, the
/// credential step has both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::features) enum CredentialColumn {
    Select,
    Name,
    /// How the record is written: an account, an SSH key, or a terminal
    /// credential that is either standalone or linked to an account.
    Kind,
    Username,
    Password,
    /// Only the credential table has prompt patterns: an account carries its
    /// login in the record itself, a credential needs the regexes to find the
    /// prompt.
    Prompts,
    Status,
}

/// Which of the two credential tables a delegate renders.
///
/// The account step and the credential step share one implementation, but they
/// are two separate tables: the account table has no prompt column and never
/// lists a credential, and the credential table never lists an account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::features) enum CredentialTableMode {
    Accounts,
    Credentials,
}

impl CredentialTableMode {
    pub(in crate::features) fn section(self) -> CredentialSection {
        match self {
            Self::Accounts => CredentialSection::Accounts,
            Self::Credentials => CredentialSection::Credentials,
        }
    }

    /// Column set in display order. Every index the delegate sees is an index
    /// into this slice, so a step without a type column cannot shift the cells
    /// of the steps that have one.
    fn layout(self) -> &'static [CredentialColumn] {
        const ACCOUNTS: &[CredentialColumn] = &[
            CredentialColumn::Select,
            CredentialColumn::Name,
            CredentialColumn::Username,
            CredentialColumn::Password,
            CredentialColumn::Status,
        ];
        const CREDENTIALS: &[CredentialColumn] = &[
            CredentialColumn::Select,
            CredentialColumn::Name,
            CredentialColumn::Kind,
            CredentialColumn::Username,
            CredentialColumn::Password,
            CredentialColumn::Prompts,
            CredentialColumn::Status,
        ];
        match self {
            Self::Accounts => ACCOUNTS,
            Self::Credentials => CREDENTIALS,
        }
    }

    fn columns(self) -> usize {
        self.layout().len()
    }

    fn column_at(self, col_ix: usize) -> Option<CredentialColumn> {
        self.layout().get(col_ix).copied()
    }
}

/// One rendered row: an account or key with its decision, or an autofill
/// credential. Only account rows can be ticked, because only they take part in
/// the bulk decisions.
#[derive(Clone)]
pub(in crate::features) enum CredentialTableRow {
    Account {
        row: WizardCredentialRow,
        selected: bool,
    },
    Autofill(WizardAutofillRow),
}

impl CredentialTableRow {
    fn name(&self) -> &str {
        match self {
            Self::Account { row, .. } => &row.name,
            Self::Autofill(row) => &row.name,
        }
    }

    /// Login the row writes, blank when it has none (SSH keys).
    fn username(&self) -> &str {
        match self {
            Self::Account { row, .. } => row.username.as_deref().unwrap_or(""),
            Self::Autofill(row) => row.username.as_deref().unwrap_or(""),
        }
    }

    /// Sort rank of the kind column, so a sort groups the rows that behave
    /// alike instead of shuffling them by label text.
    fn kind_rank(&self) -> u8 {
        match self {
            Self::Account { row, .. } => match row.kind {
                CredentialKind::Account => 0,
                CredentialKind::SshKey => 1,
            },
            Self::Autofill(_) => 2,
        }
    }

    /// Sort rank of the status column: the rows that still need a look come
    /// first, the ones that just follow their account last.
    fn status_rank(&self) -> u8 {
        match self {
            Self::Account { row, .. } => match row.confidence {
                None => 2,
                Some(CredentialConfidence::SameNameOnly) => 0,
                Some(CredentialConfidence::Exact) => 1,
            },
            Self::Autofill(row) => match (row.skipped, row.standalone) {
                (true, _) => 0,
                (false, true) => 1,
                (false, false) => 3,
            },
        }
    }
}

pub(in crate::features) fn kind_label(kind: CredentialKind) -> SharedString {
    match kind {
        CredentialKind::Account => t!("savedConnections.importWizardKindAccount").into(),
        CredentialKind::SshKey => t!("savedConnections.importWizardKindSshKey").into(),
    }
}

/// Type colour: one per destination, so an account and a key never look like
/// the same kind of row.
fn kind_tone(kind: CredentialKind, palette: ThemePalette) -> u32 {
    match kind {
        CredentialKind::Account => palette.primary,
        CredentialKind::SshKey => palette.warning,
    }
}

fn kind_badge(kind: CredentialKind, palette: ThemePalette) -> AnyElement {
    type_badge(kind_label(kind), kind_tone(kind, palette))
}

/// Blank cell for a row that has no value in this column.
fn empty_cell(palette: ThemePalette) -> AnyElement {
    div()
        .w_full()
        .h_full()
        .flex()
        .items_center()
        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
        .text_color(rgb(palette.text_dimmed))
        .child(SharedString::from("—"))
        .into_any_element()
}

fn text_cell(palette: ThemePalette, text: String) -> AnyElement {
    if text.trim().is_empty() {
        return empty_cell(palette);
    }
    div()
        .w_full()
        .min_w_0()
        .h_full()
        .flex()
        .items_center()
        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
        .text_color(rgb(palette.text_muted))
        .truncate()
        .child(SharedString::from(text))
        .into_any_element()
}

fn password_cell(palette: ThemePalette, has_password: bool) -> AnyElement {
    if !has_password {
        return empty_cell(palette);
    }
    div()
        .w_full()
        .h_full()
        .flex()
        .items_center()
        .child(secret_mask(palette))
        .into_any_element()
}

/// Decision applied when the status cell is double clicked. The table shows no
/// action wording, so the cell cycles through the row's legal actions instead
/// of presenting them as buttons.
fn next_credential_action(row: &WizardCredentialRow) -> CredentialAction {
    let actions = credential_actions(row);
    let current = actions
        .iter()
        .position(|action| action_of_credential(action) == action_of_credential(&row.action))
        .unwrap_or(0);
    actions[(current + 1) % actions.len()].clone()
}

/// What the commit will do with one credential, and the tone that says so. The
/// standalone-or-linked question lives in the type column, so this cell only
/// answers whether the record is written and how it relates to a stored one.
fn autofill_fate(palette: ThemePalette, row: &WizardAutofillRow) -> (SharedString, u32) {
    let duplicate = row.duplicate_of.as_deref();
    if row.skipped {
        // A skipped row still says why it is skipped: the duplicate it leaves
        // alone is the whole reason the default is "skip".
        let text = match duplicate {
            Some(name) => t!(
                "savedConnections.importWizardStatusSkippedDuplicate",
                name = name
            )
            .to_string(),
            None => t!("savedConnections.importWizardStatusSkipped").to_string(),
        };
        return (SharedString::from(text), palette.text_muted);
    }
    // A stored credential with the same name and username stays as it is, so the
    // row reports the duplicate instead of promising a new record.
    if let Some(name) = duplicate {
        return (
            SharedString::from(format!(
                "{} → {name}",
                t!("savedConnections.importWizardStatusDuplicate")
            )),
            palette.accent,
        );
    }
    (
        t!("savedConnections.importWizardStatusNew").into(),
        palette.success,
    )
}

fn compare_rows(
    left: &CredentialTableRow,
    right: &CredentialTableRow,
    column: CredentialColumn,
) -> Ordering {
    match column {
        CredentialColumn::Status => left
            .status_rank()
            .cmp(&right.status_rank())
            .then_with(|| left.name().to_lowercase().cmp(&right.name().to_lowercase())),
        CredentialColumn::Name => left.name().to_lowercase().cmp(&right.name().to_lowercase()),
        CredentialColumn::Kind => left
            .kind_rank()
            .cmp(&right.kind_rank())
            .then_with(|| left.name().to_lowercase().cmp(&right.name().to_lowercase())),
        CredentialColumn::Username => left
            .username()
            .to_lowercase()
            .cmp(&right.username().to_lowercase()),
        _ => Ordering::Equal,
    }
}

pub(in crate::features) struct CredentialTableDelegate {
    app: Entity<NyaTermApp>,
    palette: ThemePalette,
    mode: CredentialTableMode,
    rows: Vec<CredentialTableRow>,
    editable: bool,
    sort: Option<(usize, ColumnSort)>,
    /// Width left for the columns, so the name column can take the slack of a
    /// maximised window instead of leaving a blank strip right of the table.
    fill: f32,
}

impl CredentialTableDelegate {
    pub(in crate::features) fn new(
        app: Entity<NyaTermApp>,
        palette: ThemePalette,
        mode: CredentialTableMode,
    ) -> Self {
        Self {
            app,
            palette,
            mode,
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

    /// Extra pixels the status column may grow into: whatever the other columns
    /// leave over, so the table edge meets the window edge. The status is last
    /// and its text is left aligned, so the slack reads as a normal trailing
    /// margin instead of a gap in the middle of the row.
    fn fill_slack(&self) -> f32 {
        let rest = match self.mode {
            // select 40 + name 300 + username 170 + password 110
            CredentialTableMode::Accounts => 620.,
            // … plus the type column, 130, and the prompts column, 260
            CredentialTableMode::Credentials => 1010.,
        };
        (self.fill - rest - 250.).clamp(0., 4000.)
    }

    /// Replace the snapshot and re-apply the column sort. Returns true when the
    /// row count changed, which is when the table rebuilds its layout.
    pub(in crate::features) fn set_rows(
        &mut self,
        rows: Vec<CredentialTableRow>,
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
        let Some(column) = self.mode.column_at(col_ix) else {
            return;
        };
        let ascending = sort == ColumnSort::Ascending;
        self.rows.sort_by(|left, right| {
            let ordering = compare_rows(left, right, column);
            if ascending {
                ordering
            } else {
                ordering.reverse()
            }
        });
    }

    /// True when every row the table shows is ticked: an account or key row is
    /// ticked when it is selected, a terminal credential when it is not skipped.
    /// The header checkbox in the credential step sits above both kinds, so it
    /// has to answer for both - counting only accounts made it permanently
    /// unticked there.
    fn all_selected(&self) -> bool {
        if self.rows.is_empty() {
            return false;
        }
        self.rows.iter().all(|row| match row {
            CredentialTableRow::Account { selected, .. } => *selected,
            CredentialTableRow::Autofill(row) => !row.skipped,
        })
    }

    /// The autofill credentials the table is showing right now, so the header
    /// checkbox reaches exactly the rows the user can see.
    fn visible_autofill_indices(&self) -> Vec<usize> {
        self.rows
            .iter()
            .filter_map(|row| match row {
                CredentialTableRow::Autofill(row) => Some(row.index),
                CredentialTableRow::Account { .. } => None,
            })
            .collect()
    }
}

impl TableDelegate for CredentialTableDelegate {
    fn columns_count(&self, _: &App) -> usize {
        self.mode.columns()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        let sort = match self.sort {
            Some((sorted, sort)) if sorted == col_ix => sort,
            _ => ColumnSort::Default,
        };
        match self.mode.column_at(col_ix) {
            Some(CredentialColumn::Prompts) => {
                Column::new("prompts", t!("savedConnections.importWizardColumnPrompts"))
                    .width(px(260.))
                    .min_width(px(160.))
            }
            Some(CredentialColumn::Status) => {
                Column::new("status", t!("savedConnections.importWizardColumnStatus"))
                    .width(px(250. + self.fill_slack()))
                    .min_width(px(180.))
                    .sort(sort)
            }
            Some(CredentialColumn::Select) => Column::new("select", "")
                .width(px(40.))
                .min_width(px(40.))
                .max_width(px(40.))
                .fixed_left()
                .resizable(false)
                .movable(false)
                .selectable(false),
            Some(CredentialColumn::Name) => {
                Column::new("name", t!("savedConnections.importWizardColumnName"))
                    .width(px(300.))
                    .min_width(px(180.))
                    .sort(sort)
            }
            Some(CredentialColumn::Kind) => {
                Column::new("kind", t!("savedConnections.importWizardColumnKind"))
                    .width(px(130.))
                    .min_width(px(100.))
                    .sort(sort)
            }
            Some(CredentialColumn::Username) => Column::new(
                "username",
                t!("savedConnections.importWizardColumnUsername"),
            )
            .width(px(170.))
            .min_width(px(110.))
            .sort(sort),
            Some(CredentialColumn::Password) => Column::new(
                "password",
                t!("savedConnections.importWizardColumnPassword"),
            )
            .width(px(110.))
            .min_width(px(80.)),
            None => Column::new("status", ""),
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
        let content: AnyElement = if col_ix == 0 {
            // The header checkbox replaces the select-all / clear pair: it acts
            // on the rows of this step's table only.
            let all = self.all_selected();
            let app = self.app.clone();
            let section = self.mode.section();
            // The key rows are ticked through the selection set, the terminal
            // credentials through their skipped flag, so one click has to drive
            // both to keep "tick everything" honest in this mixed table.
            let autofill = self.visible_autofill_indices();
            let table = match self.mode {
                CredentialTableMode::Accounts => "accounts",
                CredentialTableMode::Credentials => "credentials",
            };
            div()
                .id(SharedString::from(format!(
                    "import-wizard.{table}.select-all"
                )))
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .child(check_box(palette, all))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    let autofill = autofill.clone();
                    app.update(cx, move |app, cx| {
                        if all {
                            app.import_wizard_clear_selection_in(section, cx);
                        } else {
                            app.import_wizard_select_all_in(section, cx);
                        }
                        // Unticking the header means "write none of them".
                        app.import_wizard_set_autofill_skipped_all(autofill, all, cx);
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
        let row: Stateful<Div> = div().id(("import-wizard.credentials.row", row_ix));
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
        let Some(column) = self.mode.column_at(col_ix) else {
            return div().into_any_element();
        };
        match entry {
            CredentialTableRow::Account { row, selected } => {
                self.render_account_cell(row, selected, column, palette, editable, app)
            }
            CredentialTableRow::Autofill(row) => {
                self.render_autofill_cell(row, column, palette, editable, app)
            }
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
            .child(t!("savedConnections.importWizardNoAccounts"))
    }
}

impl CredentialTableDelegate {
    /// Cells of an account or SSH key row: the decision surface.
    fn render_account_cell(
        &self,
        row: WizardCredentialRow,
        selected: bool,
        column: CredentialColumn,
        palette: ThemePalette,
        editable: bool,
        app: Entity<NyaTermApp>,
    ) -> AnyElement {
        match column {
            CredentialColumn::Select => {
                let entry_index = row.entry_index;
                let mut cell = div()
                    .id(SharedString::from(format!(
                        "import-wizard.credentials.select.{entry_index}"
                    )))
                    .w_full()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(check_box(palette, selected));
                if editable {
                    cell = cell.cursor_pointer().on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        app.update(cx, |app, cx| {
                            app.import_wizard_toggle_select(entry_index, true, cx);
                        });
                    });
                }
                cell.into_any_element()
            }
            CredentialColumn::Name => {
                let entry_index = row.entry_index;
                let mut cell = div()
                    .id(SharedString::from(format!(
                        "import-wizard.credentials.name.{entry_index}"
                    )))
                    .w_full()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text))
                            .truncate()
                            .child(SharedString::from(row.name.clone())),
                    );
                if editable {
                    cell = cell.cursor_pointer().on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        app.update(cx, |app, cx| {
                            app.import_wizard_toggle_select(entry_index, true, cx);
                        });
                    });
                }
                cell.into_any_element()
            }
            CredentialColumn::Kind => div()
                .w_full()
                .h_full()
                .flex()
                .items_center()
                .child(kind_badge(row.kind, palette))
                .into_any_element(),
            CredentialColumn::Username => {
                text_cell(palette, row.username.clone().unwrap_or_default())
            }
            CredentialColumn::Password => password_cell(palette, row.has_password),
            CredentialColumn::Status => {
                let evidence = row.confidence.map(|confidence| {
                    let mut text = match confidence {
                        CredentialConfidence::Exact => {
                            t!("savedConnections.importWizardStatusDuplicate").to_string()
                        }
                        CredentialConfidence::SameNameOnly => {
                            t!("savedConnections.importWizardStatusSuspect").to_string()
                        }
                    };
                    if let Some(name) = row.existing_name.as_deref() {
                        text.push_str(" → ");
                        text.push_str(name);
                    }
                    SharedString::from(text)
                });
                let next_action = next_credential_action(&row);
                let (kind, index) = (row.kind, row.index);
                // The status cell sits in its own column, so re-deciding a row
                // can never tick its checkbox by accident.
                let mut cell = div()
                    .id(SharedString::from(format!(
                        "import-wizard.credentials.status.{}",
                        row.entry_index
                    )))
                    .w_full()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().min_w_0().flex().items_center().child(decision_status(
                        palette,
                        action_of_credential(&row.action),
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
                        let action = next_action.clone();
                        app.update(cx, |app, cx| {
                            app.import_wizard_set_credential_action(kind, index, action, cx);
                        });
                    });
                }
                cell.into_any_element()
            }
            _ => div().into_any_element(),
        }
    }

    /// Cells of a terminal autofill credential row: no decision, only whether
    /// it is written and what it follows.
    fn render_autofill_cell(
        &self,
        row: WizardAutofillRow,
        column: CredentialColumn,
        palette: ThemePalette,
        editable: bool,
        app: Entity<NyaTermApp>,
    ) -> AnyElement {
        match column {
            CredentialColumn::Select => {
                // The action column is gone, so the checkbox is how a single
                // credential is kept or dropped: ticked means it is written.
                let index = row.index;
                let mut cell = div()
                    .id(SharedString::from(format!(
                        "import-wizard.autofill.toggle.{index}"
                    )))
                    .w_full()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(check_box(palette, !row.skipped));
                if editable {
                    let skipped = row.skipped;
                    cell = cell.cursor_pointer().on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        app.update(cx, |app, cx| {
                            app.import_wizard_set_autofill_skipped(index, !skipped, cx);
                        });
                    });
                }
                cell.into_any_element()
            }
            CredentialColumn::Name => {
                // Single line: the credential's own name. The account it follows
                // is named in the type column instead, so a long account name
                // cannot push the credential's own name out of view.
                div()
                    .w_full()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text))
                            .truncate()
                            .child(SharedString::from(row.name.clone())),
                    )
                    .into_any_element()
            }
            CredentialColumn::Kind => {
                // Standalone or linked to an account: the one thing that decides
                // where the credential is written and what it pulls the login
                // from.
                let (label, tone) = if row.standalone {
                    (
                        t!("savedConnections.importWizardAutofillStandalone").to_string(),
                        palette.accent,
                    )
                } else {
                    (
                        t!("savedConnections.importWizardAutofillLinked").to_string(),
                        palette.primary,
                    )
                };
                div()
                    .w_full()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                    .text_color(rgb(tone))
                    .child(div().min_w_0().truncate().child(SharedString::from(label)))
                    .children((!row.standalone && row.account_name != row.name).then(|| {
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(palette.text_dimmed))
                            .child(SharedString::from(row.account_name.clone()))
                    }))
                    .into_any_element()
            }
            CredentialColumn::Username => {
                text_cell(palette, row.username.clone().unwrap_or_default())
            }
            CredentialColumn::Password => password_cell(palette, row.has_password),
            CredentialColumn::Prompts => prompt_summary_cell(
                palette,
                row.username_prompt_regex.as_deref(),
                row.password_prompt_regex.as_deref(),
            ),
            CredentialColumn::Status => {
                let (label, tone) = autofill_fate(palette, &row);
                div()
                    .w_full()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                    .text_color(rgb(tone))
                    .child(div().flex_none().size(px(5.)).rounded_full().bg(rgb(tone)))
                    .child(div().min_w_0().truncate().child(label))
                    .into_any_element()
            }
        }
    }
}

/// Column that only some rows fill; a dash keeps the cell from looking broken.
fn placeholder_cell(palette: ThemePalette) -> AnyElement {
    div()
        .w_full()
        .h_full()
        .flex()
        .items_center()
        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
        .text_color(rgb(palette.text_dimmed))
        .child(SharedString::from("—"))
        .into_any_element()
}

/// Both prompt patterns on one line, so the 34 px row never has to grow: the
/// patterns already say "username" / "password", so the labels stay off and the
/// scarce horizontal space goes to the patterns themselves.
fn prompt_summary_cell(
    palette: ThemePalette,
    username: Option<&str>,
    password: Option<&str>,
) -> AnyElement {
    let clean = |value: Option<&str>| {
        value
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    let (username, password) = (clean(username), clean(password));
    if username.is_none() && password.is_none() {
        return placeholder_cell(palette);
    }
    let mut cell = div()
        .w_full()
        .min_w_0()
        .h_full()
        .flex()
        .items_center()
        .gap_1()
        .text_size(nyaterm_ui::typography::UI_MICRO_REMS);
    for (position, pattern) in [username, password].into_iter().enumerate() {
        let Some(pattern) = pattern else {
            continue;
        };
        if position == 1 {
            cell = cell.child(
                div()
                    .flex_none()
                    .text_color(rgb(palette.text_dimmed))
                    .child(SharedString::from("·")),
            );
        }
        cell = cell.child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(rgb(palette.text_muted))
                .child(SharedString::from(pattern)),
        );
    }
    cell.into_any_element()
}
