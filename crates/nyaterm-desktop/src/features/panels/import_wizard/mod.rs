//! Single-window import wizard: source and files, sessions, credentials, then
//! progress and results. Each step is a projection over the same prepared
//! import, and the store is written once, only from the last step.

mod accounts;
mod batch;
pub(in crate::features) mod credential_table;
mod credentials;
mod result;
pub(in crate::features) mod result_table;
mod rows;
pub(in crate::features) mod session_table;
mod sessions;
mod source;
mod window;

use rust_i18n::t;

use gpui::{
    AnyElement, Context, IntoElement, SharedString, Window, div,
    prelude::{InteractiveElement as _, ParentElement as _, Styled as _},
    px, rgb,
};
use nyaterm_core::{CredentialKind, DuplicateConfidence, ImportAction};
use nyaterm_ui::{NyaButton, NyaButtonVariant, activate_child_window};

use crate::features::NyaTermApp;
use crate::features::connections::state::import_wizard::{
    ACTION_SLOTS, BulkScope, CredentialSection, ImportWizard, ResultBucket, WizardFilter,
    WizardOutcomeKind, WizardPhase, WizardStep,
};
use crate::theme::ThemePalette;

use rows::toolbar_button;

impl NyaTermApp {
    /// Open the wizard on step 1. This is the only import entry point.
    pub(in crate::features) fn open_session_import_wizard(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.connection_state.import_path_prompt_active()
            || self.connection_state.import_wizard_window_is_open()
        {
            if let Some(handle) = self.connection_state.import_wizard_window_handle() {
                activate_child_window(
                    &cx.entity(),
                    handle,
                    |app: &mut NyaTermApp| app.connection_state.import_wizard_window_slot(),
                    cx,
                );
            }
            return;
        }
        if self.settings.config_path_prompt_active() {
            self.shell
                .set_status(t!("savedConnections.importWizardBusy").to_string());
            cx.notify();
            return;
        }
        if !self.connection_state.begin_import_wizard()
            || !self.connection_state.begin_import_wizard_window_open()
        {
            return;
        }
        self.shell
            .set_status(t!("savedConnections.importWizardStepSource").to_string());
        let app = cx.entity();
        cx.defer(move |cx| window::open_import_wizard_window_now(app, cx));
        cx.notify();
    }

    /// Drop the wizard without writing anything.
    pub(in crate::features) fn discard_import_wizard(&mut self, cx: &mut Context<Self>) {
        self.forget_text_inputs("import-wizard.");
        self.connection_state.finish_import_path_prompt();
        self.connection_state.clear_import_wizard_window();
        self.shell
            .set_status(t!("savedConnections.importCancelled").to_string());
        cx.notify();
    }

    pub(in crate::features) fn close_import_wizard(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.discard_import_wizard(cx);
        window.remove_window();
    }

    /// The wizard's body inside its own window: the stepper and footer are
    /// fixed, and the step content takes every remaining pixel so the tables
    /// grow with the window when it is resized or maximised.
    pub(in crate::features) fn import_wizard_surface(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let Some((step, phase, stepper)) = self
            .connection_state
            .import_wizard()
            .map(|wizard| (wizard.step, wizard.phase.clone(), step_bar(palette, wizard)))
        else {
            return div().into_any_element();
        };
        let body = match step {
            WizardStep::Source => self.import_wizard_source_step(window, cx),
            WizardStep::Sessions => self.import_wizard_sessions_step(window, cx),
            WizardStep::Accounts => self.import_wizard_accounts_step(window, cx),
            WizardStep::Credentials => self.import_wizard_credentials_step(window, cx),
            WizardStep::Result => self.import_wizard_result_step(window, cx),
        };
        let footer = self.import_wizard_footer(step, &phase, palette, cx);

        div()
            .id("import-wizard")
            .debug_selector(|| "import-wizard".to_owned())
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .gap_3()
            .px(px(20.))
            .pt(px(16.))
            .pb(px(16.))
            .child(stepper)
            .child(
                div()
                    .id("import-wizard-body")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .w_full()
                    .child(body),
            )
            .child(footer)
            .into_any_element()
    }

    fn import_wizard_footer(
        &mut self,
        step: WizardStep,
        phase: &WizardPhase,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut left = div().flex().items_center().gap_2();
        let mut right = div().flex().items_center().gap_2();
        // After the commit the tables are a record, not a decision surface.
        let read_only = matches!(phase, WizardPhase::Done);

        match (step, phase) {
            (_, WizardPhase::Committing) => {
                left = left.child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(t!("savedConnections.importWizardCommitting")),
                );
                right = right.child(
                    NyaButton::new(
                        "import-wizard.close-committing",
                        t!("savedConnections.importWizardClose").to_string(),
                    )
                    .variant(NyaButtonVariant::Secondary)
                    .disabled(true),
                );
            }
            (WizardStep::Source, WizardPhase::Parsing) => {
                left = left.child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(t!("savedConnections.importWizardParsing")),
                );
                right = right.child(
                    NyaButton::new(
                        "import-wizard.cancel-parse",
                        t!("savedConnections.importWizardCancelParsing").to_string(),
                    )
                    .variant(NyaButtonVariant::Secondary)
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.cancel_import_wizard_parse(cx);
                    })),
                );
            }
            (WizardStep::Source, _) => {
                let can_parse = self.import_wizard_can_parse(cx);
                let can_resume = self
                    .connection_state
                    .import_wizard()
                    .is_some_and(ImportWizard::can_resume);
                let has_source = self
                    .connection_state
                    .import_wizard()
                    .is_some_and(|wizard| wizard.draft.source.is_some());
                // The source panel already spells out what is missing next to the
                // field that needs it, so the footer only speaks up while no
                // source is chosen at all.
                let missing = if has_source {
                    None
                } else {
                    self.import_wizard_missing_hint(cx)
                };
                if let Some(missing) = missing {
                    left = left.child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(missing),
                    );
                }
                right = right.child(
                    NyaButton::new("import-wizard.cancel", t!("common.cancel").to_string())
                        .variant(NyaButtonVariant::Secondary)
                        .on_click(cx.listener(|app, _, window, cx| {
                            app.close_import_wizard(window, cx);
                        })),
                );
                if can_resume {
                    // Re-reading throws every decision away, so going back to the
                    // tables is offered as its own action.
                    right = right.child(
                        NyaButton::new(
                            "import-wizard.resume",
                            t!("savedConnections.importWizardResume").to_string(),
                        )
                        .variant(NyaButtonVariant::Secondary)
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.import_wizard_resume(cx);
                        })),
                    );
                }
                right = right.child(
                    NyaButton::new(
                        "import-wizard.parse",
                        if can_resume {
                            t!("savedConnections.importWizardReparse").to_string()
                        } else {
                            t!("savedConnections.importWizardNext").to_string()
                        },
                    )
                    .variant(NyaButtonVariant::Primary)
                    .disabled(!can_parse)
                    .on_click(cx.listener(|app, _, window, cx| {
                        app.begin_import_wizard_parse(window, cx);
                    })),
                );
            }
            (WizardStep::Result, WizardPhase::Done) => {
                let (written, ignored, failed) = self
                    .connection_state
                    .import_wizard()
                    .map(ImportWizard::result_counts)
                    .unwrap_or_default();
                left = left.child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(t!(
                            "savedConnections.importWizardResultSummary",
                            written = written,
                            ignored = ignored,
                            failed = failed
                        )),
                );
                right = right.child(
                    NyaButton::new(
                        "import-wizard.review-done",
                        t!("savedConnections.importWizardReview").to_string(),
                    )
                    .variant(NyaButtonVariant::Secondary)
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.import_wizard_back(cx);
                    })),
                );
                right = right.child(
                    NyaButton::new(
                        "import-wizard.close-done",
                        t!("savedConnections.importWizardClose").to_string(),
                    )
                    .variant(NyaButtonVariant::Primary)
                    .on_click(cx.listener(|app, _, window, cx| {
                        app.close_import_wizard(window, cx);
                    })),
                );
            }
            (WizardStep::Result, WizardPhase::Failed(_)) => {
                left = left.child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.danger))
                        .child(t!("savedConnections.importWizardFailedHint")),
                );
                right = right
                    .child(
                        NyaButton::new(
                            "import-wizard.retry",
                            t!("savedConnections.importWizardRetry").to_string(),
                        )
                        .variant(NyaButtonVariant::Primary)
                        .on_click(cx.listener(|app, _, window, cx| {
                            app.import_wizard_retry(window, cx);
                        })),
                    )
                    .child(
                        NyaButton::new(
                            "import-wizard.review",
                            t!("savedConnections.importWizardReview").to_string(),
                        )
                        .variant(NyaButtonVariant::Secondary)
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.import_wizard_back(cx);
                        })),
                    );
            }
            (WizardStep::Result, _) => {
                // The last click before the write must stay reversible.
                left = left.child(
                    NyaButton::new(
                        "import-wizard.back-review",
                        t!("savedConnections.importWizardBack").to_string(),
                    )
                    .variant(NyaButtonVariant::Secondary)
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.import_wizard_back(cx);
                    })),
                );
                right = right.child(
                    NyaButton::new(
                        "import-wizard.start",
                        t!("savedConnections.importWizardStart").to_string(),
                    )
                    .variant(NyaButtonVariant::Primary)
                    .on_click(cx.listener(|app, _, window, cx| {
                        app.submit_import_wizard(window, cx);
                    })),
                );
            }
            (
                WizardStep::Sessions | WizardStep::Accounts | WizardStep::Credentials,
                WizardPhase::Done,
            ) => {
                // The read-only note already sits above the table; the footer
                // only offers the way back.
                right = right
                    .child(
                        NyaButton::new(
                            "import-wizard.back-to-result",
                            t!("savedConnections.importWizardBackToResult").to_string(),
                        )
                        .variant(NyaButtonVariant::Secondary)
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.import_wizard_show_result(cx);
                        })),
                    )
                    .child(
                        NyaButton::new(
                            "import-wizard.close-readonly",
                            t!("savedConnections.importWizardClose").to_string(),
                        )
                        .variant(NyaButtonVariant::Primary)
                        .on_click(cx.listener(|app, _, window, cx| {
                            app.close_import_wizard(window, cx);
                        })),
                    );
            }
            (WizardStep::Sessions, _) => {
                left = left.child(
                    NyaButton::new(
                        "import-wizard.back",
                        t!("savedConnections.importWizardBack").to_string(),
                    )
                    .variant(NyaButtonVariant::Secondary)
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.import_wizard_back(cx);
                    })),
                );
                right = right.child(
                    NyaButton::new(
                        "import-wizard.next",
                        if self.connection_state.import_wizard().is_some_and(|wizard| {
                            wizard.has_accounts() || wizard.has_credential_entries()
                        }) {
                            t!("savedConnections.importWizardNext").to_string()
                        } else {
                            t!("savedConnections.importWizardReview").to_string()
                        },
                    )
                    .variant(NyaButtonVariant::Primary)
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.import_wizard_next(cx);
                    })),
                );
            }
            (WizardStep::Accounts, _) => {
                left = left.child(
                    NyaButton::new(
                        "import-wizard.back",
                        t!("savedConnections.importWizardBack").to_string(),
                    )
                    .variant(NyaButtonVariant::Secondary)
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.import_wizard_back(cx);
                    })),
                );
                right = right.child(
                    NyaButton::new(
                        "import-wizard.next",
                        if self
                            .connection_state
                            .import_wizard()
                            .is_some_and(ImportWizard::has_credential_entries)
                        {
                            t!("savedConnections.importWizardNext").to_string()
                        } else {
                            t!("savedConnections.importWizardReview").to_string()
                        },
                    )
                    .variant(NyaButtonVariant::Primary)
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.import_wizard_next(cx);
                    })),
                );
            }
            (WizardStep::Credentials, _) => {
                left = left.child(
                    NyaButton::new(
                        "import-wizard.back",
                        t!("savedConnections.importWizardBack").to_string(),
                    )
                    .variant(NyaButtonVariant::Secondary)
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.import_wizard_back(cx);
                    })),
                );
                right = right.child(
                    NyaButton::new(
                        "import-wizard.next",
                        t!("savedConnections.importWizardReview").to_string(),
                    )
                    .variant(NyaButtonVariant::Primary)
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.import_wizard_next(cx);
                    })),
                );
            }
        }

        if matches!(
            step,
            WizardStep::Sessions | WizardStep::Accounts | WizardStep::Credentials
        ) && !read_only
        {
            // Count what this step still needs, not the whole import: the
            // account table cannot be blamed for an undecided key on step 4.
            let pending = self
                .connection_state
                .import_wizard_mut()
                .map(|wizard| match step.section() {
                    Some(section) => wizard.credential_undecided_count_in(section),
                    None => wizard.session_undecided_count(),
                })
                .unwrap_or(0);
            if pending > 0 {
                left = left.child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.warning))
                        .child(t!(
                            "savedConnections.importWizardPendingNotice",
                            count = pending
                        )),
                );
            }
            right = right.child(
                NyaButton::new("import-wizard.cancel", t!("common.cancel").to_string())
                    .variant(NyaButtonVariant::Secondary)
                    .on_click(cx.listener(|app, _, window, cx| {
                        app.close_import_wizard(window, cx);
                    })),
            );
        }

        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .border_t_1()
            .border_color(rgb(palette.border))
            .pt_3()
            .child(left)
            .child(right)
            .into_any_element()
    }

    // ---- navigation ----------------------------------------------------

    pub(in crate::features) fn import_wizard_next(&mut self, cx: &mut Context<Self>) {
        self.move_wizard_step(ImportWizard::advance, cx);
    }

    pub(in crate::features) fn import_wizard_back(&mut self, cx: &mut Context<Self>) {
        self.move_wizard_step(ImportWizard::back, cx);
    }

    /// Step change shared by the footer's two arrows. A query typed on the
    /// previous step has nothing to do with the rows of the next one, so the
    /// search field starts empty instead of silently hiding rows.
    fn move_wizard_step(
        &mut self,
        step: impl FnOnce(&mut ImportWizard) -> bool,
        cx: &mut Context<Self>,
    ) {
        let moved = self
            .connection_state
            .import_wizard_mut()
            .map(step)
            .unwrap_or(false);
        if moved {
            self.import_wizard_clear_query(cx);
        }
        cx.notify();
    }

    /// Go back to the tables without reading the source again.
    pub(in crate::features) fn import_wizard_resume(&mut self, cx: &mut Context<Self>) {
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            wizard.resume();
        }
        cx.notify();
    }

    /// Return to the result page from a read-only table.
    pub(in crate::features) fn import_wizard_show_result(&mut self, cx: &mut Context<Self>) {
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            wizard.show_result();
        }
        cx.notify();
    }

    /// Jump to the step that owns an entry and narrow the table to it.
    pub(in crate::features) fn import_wizard_locate(
        &mut self,
        target: nyaterm_store::ImportOutcomeTarget,
        name: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            wizard.locate(target, &name);
        }
        self.forget_text_inputs("import-wizard.search");
        cx.notify();
    }

    pub(in crate::features) fn import_wizard_set_result_bucket(
        &mut self,
        bucket: ResultBucket,
        cx: &mut Context<Self>,
    ) {
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            wizard.set_result_bucket(bucket);
        }
        cx.notify();
    }

    pub(in crate::features) fn import_wizard_set_result_outcome(
        &mut self,
        bucket: ResultBucket,
        outcome: WizardOutcomeKind,
        cx: &mut Context<Self>,
    ) {
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            wizard.set_result_outcome(bucket, outcome);
        }
        cx.notify();
    }

    pub(in crate::features) fn import_wizard_clear_result_filter(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            wizard.clear_result_filter();
        }
        cx.notify();
    }

    // ---- step 1 --------------------------------------------------------

    pub(in crate::features) fn import_wizard_select_source(
        &mut self,
        source: crate::models::ConnectionImportSource,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            wizard.select_source(source);
        }
        cx.notify();
    }

    /// A `.nya` backup replaces the whole profile instead of merging sessions,
    /// so it hands off to the existing snapshot restore flow. Picking the tile
    /// only selects it; this explicit action closes the wizard and raises the
    /// restore prompt on the main window.
    pub(in crate::features) fn import_wizard_start_backup_restore(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.discard_import_wizard(cx);
        window.remove_window();
        if let Some(main) = self.shell.main_window() {
            let app = cx.entity();
            cx.defer(move |cx| {
                let _ = main.update(cx, |_, window, cx| {
                    app.update(cx, |app, cx| {
                        app.prompt_encrypted_portable_snapshot_import(window, cx);
                    });
                });
            });
        }
    }

    pub(in crate::features) fn import_wizard_clear_slot(
        &mut self,
        slot: crate::features::connections::state::import_wizard::WizardSlot,
        cx: &mut Context<Self>,
    ) {
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            wizard.clear_slot(slot);
        }
        cx.notify();
    }

    pub(in crate::features) fn import_wizard_toggle_skip_encrypted(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            let skip = !wizard.draft.skip_encrypted_credentials;
            wizard.set_skip_encrypted_credentials(skip);
        }
        cx.notify();
    }

    // ---- steps 2 and 3 -------------------------------------------------

    pub(in crate::features) fn import_wizard_set_filter(
        &mut self,
        filter: WizardFilter,
        cx: &mut Context<Self>,
    ) {
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            wizard.set_filter(filter);
        }
        cx.notify();
    }

    pub(in crate::features) fn import_wizard_set_bulk_scope(
        &mut self,
        scope: BulkScope,
        cx: &mut Context<Self>,
    ) {
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            wizard.bulk_scope = scope;
        }
        cx.notify();
    }

    /// Push the search field's text into the wizard; called from the render
    /// pass so typing filters without an extra change callback.
    pub(in crate::features) fn sync_import_wizard_query(&mut self, cx: &mut Context<Self>) {
        let Some(field) = self.existing_text_input("import-wizard.search") else {
            return;
        };
        let value = field.read(cx).value(cx).to_string();
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            wizard.set_query(value);
        }
    }

    /// Empty the search field and drop the filter it applied.
    pub(in crate::features) fn import_wizard_clear_query(&mut self, cx: &mut Context<Self>) {
        self.reset_text_input("import-wizard.search", "", cx);
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            wizard.set_query(String::new());
        }
        cx.notify();
    }

    pub(in crate::features) fn import_wizard_apply_session_bulk(
        &mut self,
        action: ImportAction,
        cx: &mut Context<Self>,
    ) {
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            let scope = wizard.bulk_scope;
            wizard.apply_session_bulk(scope, action);
        }
        cx.notify();
    }

    pub(in crate::features) fn import_wizard_reset_sessions(&mut self, cx: &mut Context<Self>) {
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            let scope = wizard.bulk_scope;
            wizard.reset_sessions(scope);
        }
        cx.notify();
    }

    /// Same, limited to the step the user is standing on.
    pub(in crate::features) fn import_wizard_apply_credential_bulk_in(
        &mut self,
        section: Option<CredentialSection>,
        action: nyaterm_core::CredentialAction,
        cx: &mut Context<Self>,
    ) {
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            let scope = wizard.bulk_scope;
            wizard.apply_credential_bulk_in(section, scope, action);
        }
        cx.notify();
    }

    pub(in crate::features) fn import_wizard_reset_credentials_in(
        &mut self,
        section: Option<CredentialSection>,
        cx: &mut Context<Self>,
    ) {
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            let scope = wizard.bulk_scope;
            wizard.reset_credentials_in(section, scope);
        }
        cx.notify();
    }

    /// Re-decide exactly one row. The tables show no action buttons, so this is
    /// reached by double clicking a row's status cell.
    pub(in crate::features) fn import_wizard_set_session_action(
        &mut self,
        entry_index: usize,
        action: ImportAction,
        cx: &mut Context<Self>,
    ) {
        if let Some(wizard) = self.connection_state.import_wizard_mut()
            && !wizard.set_session_action(entry_index, action)
        {
            return;
        }
        cx.notify();
    }

    pub(in crate::features) fn import_wizard_set_credential_action(
        &mut self,
        kind: CredentialKind,
        index: usize,
        action: nyaterm_core::CredentialAction,
        cx: &mut Context<Self>,
    ) {
        if let Some(wizard) = self.connection_state.import_wizard_mut()
            && !wizard.set_credential_action(kind, index, action)
        {
            return;
        }
        cx.notify();
    }

    /// Switch one autofill credential off, or back to following its account.
    pub(in crate::features) fn import_wizard_set_autofill_skipped(
        &mut self,
        index: usize,
        skipped: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(wizard) = self.connection_state.import_wizard_mut()
            && !wizard.set_autofill_skipped(index, skipped)
        {
            return;
        }
        cx.notify();
    }

    /// Tick or untick a whole table of autofill credentials from the header
    /// checkbox, without disturbing the rows a filter hides.
    pub(in crate::features) fn import_wizard_set_autofill_skipped_all(
        &mut self,
        indices: Vec<usize>,
        skipped: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(wizard) = self.connection_state.import_wizard_mut()
            && !wizard.set_autofill_skipped_bulk(&indices, skipped)
        {
            return;
        }
        cx.notify();
    }

    pub(in crate::features) fn import_wizard_toggle_select(
        &mut self,
        entry_index: usize,
        credential: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            if credential {
                wizard.toggle_credential_selection(entry_index);
            } else {
                wizard.toggle_session_selection(entry_index);
            }
        }
        cx.notify();
    }

    pub(in crate::features) fn import_wizard_select_all(
        &mut self,
        credential: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            wizard.select_all_visible(credential);
        }
        cx.notify();
    }

    /// Tick every visible row of one step.
    pub(in crate::features) fn import_wizard_select_all_in(
        &mut self,
        section: CredentialSection,
        cx: &mut Context<Self>,
    ) {
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            wizard.select_all_visible_in(section);
        }
        cx.notify();
    }

    /// Clear the ticks of one step, leaving the other step's ticks alone.
    pub(in crate::features) fn import_wizard_clear_selection_in(
        &mut self,
        section: CredentialSection,
        cx: &mut Context<Self>,
    ) {
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            wizard.clear_selection_in(section);
        }
        cx.notify();
    }

    pub(in crate::features) fn import_wizard_clear_selection(
        &mut self,
        credential: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            wizard.clear_selection(credential);
        }
        cx.notify();
    }

    pub(in crate::features) fn import_wizard_undo(&mut self, cx: &mut Context<Self>) {
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            wizard.undo();
        }
        cx.notify();
    }

    pub(in crate::features) fn import_wizard_redo(&mut self, cx: &mut Context<Self>) {
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            wizard.redo();
        }
        cx.notify();
    }
}

/// Five-node step indicator. Steps the import does not need stay dimmed.
fn step_bar(palette: ThemePalette, wizard: &ImportWizard) -> AnyElement {
    let current = wizard.step.index();
    let accounts_available = wizard.has_accounts();
    let credentials_available = wizard.has_credential_entries();
    let labels = [
        (
            t!("savedConnections.importWizardStepSource").to_string(),
            true,
        ),
        (
            t!("savedConnections.importWizardStepSessions").to_string(),
            true,
        ),
        (
            t!("savedConnections.importWizardStepAccounts").to_string(),
            accounts_available,
        ),
        (
            t!("savedConnections.importWizardStepCredentials").to_string(),
            credentials_available,
        ),
        (
            t!("savedConnections.importWizardStepResult").to_string(),
            true,
        ),
    ];
    let last = labels.len();

    let mut bar = div().flex().items_center().gap_2().w_full();
    for (index, (label, available)) in labels.into_iter().enumerate() {
        let active = index == current;
        let done = index < current;
        let color = if active {
            palette.primary
        } else if done {
            palette.success
        } else if available {
            palette.text_muted
        } else {
            palette.text_dimmed
        };
        bar = bar.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_none()
                        .size(px(18.))
                        .rounded_full()
                        .border_1()
                        .border_color(rgb(color))
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(color))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(SharedString::from(format!("{}", index + 1))),
                )
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(color))
                        .child(SharedString::from(label)),
                ),
        );
        if index + 1 < last {
            bar = bar.child(
                div()
                    .flex_1()
                    .h(px(1.))
                    .bg(rgb(palette.border))
                    .min_w(px(16.)),
            );
        }
    }
    bar.into_any_element()
}

/// Confidence label shared by the session and credential tables.
pub(super) fn confidence_label(confidence: DuplicateConfidence) -> SharedString {
    SharedString::from(match confidence {
        DuplicateConfidence::ExactSourceId => {
            t!("savedConnections.importWizardStatusDuplicateId").to_string()
        }
        DuplicateConfidence::ExactFingerprint => {
            t!("savedConnections.importWizardStatusDuplicate").to_string()
        }
        DuplicateConfidence::Suspect => {
            t!("savedConnections.importWizardStatusSuspect").to_string()
        }
    })
}

/// Tone of one decision, shared by the status cells and the count chips so a
/// glance at the toolbar matches a glance at the table.
pub(super) fn action_tone(palette: ThemePalette, action: ImportAction) -> u32 {
    match action {
        ImportAction::Create => palette.success,
        ImportAction::Merge => palette.accent,
        ImportAction::Replace => palette.warning,
        ImportAction::Skip => palette.text_muted,
    }
}

/// Outcome counts as coloured chips. A count of zero stays dimmed so the eye
/// lands on the decisions that actually happen.
pub(super) fn distribution_chips(
    palette: ThemePalette,
    counts: [usize; ACTION_SLOTS],
) -> AnyElement {
    let mut row = div().flex().items_center().flex_wrap().gap_3();
    for (action, key, count) in [
        (
            ImportAction::Create,
            "savedConnections.importWizardActionCreate",
            counts[0],
        ),
        (
            ImportAction::Merge,
            "savedConnections.importWizardActionMerge",
            counts[1],
        ),
        (
            ImportAction::Replace,
            "savedConnections.importWizardActionReplace",
            counts[2],
        ),
        (
            ImportAction::Skip,
            "savedConnections.importWizardActionSkip",
            counts[3],
        ),
    ] {
        let tone = if count == 0 {
            palette.text_dimmed
        } else {
            action_tone(palette, action)
        };
        row = row.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(div().flex_none().size(px(6.)).rounded_full().bg(rgb(tone)))
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(tone))
                        .child(SharedString::from(format!("{} {count}", t!(key)))),
                ),
        );
    }
    row.into_any_element()
}

/// Status cell of a deciding row. It reports the evidence the decision rests on,
/// never the action wording: a duplicate reads as "重复 → 名称" and a plain new
/// row reads as "新建". The decision is carried by the tone of the text and a
/// small dot, so a 1000-row table stays scannable while the bulk bar keeps the
/// per-action counts.
pub(super) fn decision_status(
    palette: ThemePalette,
    action: ImportAction,
    undecided: bool,
    evidence: Option<SharedString>,
) -> AnyElement {
    let fallback = match action {
        ImportAction::Create => t!("savedConnections.importWizardStatusNew"),
        ImportAction::Merge => t!("savedConnections.importWizardActionMerge"),
        ImportAction::Replace => t!("savedConnections.importWizardActionReplace"),
        ImportAction::Skip => t!("savedConnections.importWizardActionSkip"),
    };
    let tone = action_tone(palette, action);
    let color = if undecided { palette.warning } else { tone };
    let mut text: SharedString = evidence.unwrap_or_else(|| fallback.to_string().into());
    if undecided {
        text = SharedString::from(format!(
            "{} · {}",
            text,
            t!("savedConnections.importWizardNeedsDecision")
        ));
    }
    // The dot is the only decision marker; plain creations stay quiet.
    let dot = (!matches!(action, ImportAction::Create) || undecided)
        .then(|| div().flex_none().size(px(5.)).rounded_full().bg(rgb(color)));
    let mut cell = div()
        .min_w_0()
        .flex()
        .items_center()
        .gap_2()
        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
        .text_color(rgb(color));
    if let Some(dot) = dot {
        cell = cell.child(dot);
    }
    cell.child(div().min_w_0().truncate().child(text))
        .into_any_element()
}

/// Every filter, in display order: the steps that always have all five kinds of
/// row pass this array.
pub(super) const ALL_FILTERS: [WizardFilter; 5] = [
    WizardFilter::All,
    WizardFilter::Duplicate,
    WizardFilter::Suspect,
    WizardFilter::New,
    WizardFilter::Undecided,
];

/// Filter toggle shared by the deciding steps. `available` lists the filters
/// that can match a row of the current step, in display order.
pub(super) fn filter_row(
    palette: ThemePalette,
    filter: WizardFilter,
    available: &[WizardFilter],
    cx: &mut Context<NyaTermApp>,
) -> AnyElement {
    let mut row = div()
        .flex()
        .items_center()
        .gap_2()
        // Caption so the filter toggles are not mistaken for the bulk scope
        // buttons that sit on the same line.
        .child(
            div()
                .flex_none()
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(palette.text_dimmed))
                .child(t!("savedConnections.importWizardFilterCaption").to_string()),
        );
    for (value, key) in [
        (WizardFilter::All, "savedConnections.importWizardFilterAll"),
        (
            WizardFilter::Duplicate,
            "savedConnections.importWizardFilterDuplicate",
        ),
        (
            WizardFilter::Suspect,
            "savedConnections.importWizardFilterSuspect",
        ),
        (WizardFilter::New, "savedConnections.importWizardFilterNew"),
        (
            WizardFilter::Undecided,
            "savedConnections.importWizardFilterUndecided",
        ),
    ] {
        // Every step shows the same five toggles, so they sit in the same place
        // everywhere. One that cannot match a row of the current data is shown
        // greyed out: a click can never empty the table.
        row = row.child(
            toolbar_button(
                format!("import-wizard.filter.{}", filter_slug(value)),
                t!(key).to_string(),
                filter == value,
            )
            .disabled(!available.contains(&value))
            .on_click(cx.listener(move |app, _, _, cx| {
                app.import_wizard_set_filter(value, cx);
            })),
        );
    }

    row.into_any_element()
}

pub(super) fn filter_slug(filter: WizardFilter) -> &'static str {
    match filter {
        WizardFilter::All => "all",
        WizardFilter::Duplicate => "duplicate",
        WizardFilter::Suspect => "suspect",
        WizardFilter::New => "new",
        WizardFilter::Undecided => "undecided",
    }
}
