//! Single-window import wizard: source and files, sessions, credentials, then
//! progress and results. Each step is a projection over the same prepared
//! import, and the store is written once, only from the last step.

mod accounts;
mod batch;
mod credentials;
mod result;
mod sessions;
mod source;
mod window;

use nyaterm_i18n::t;

use gpui::{AnyElement, Context, IntoElement, Window, div};
use nyaterm_connections_gpui::import_wizard::chrome::{Footer, Navigation, footer, surface};
use nyaterm_connections_gpui::import_wizard::{
    ALL_FILTERS, ImportWizardAction, WizardHandler, credential_table, filter_row,
    models::ResultTarget, result_table, rows, session_table, step_bar,
};

use nyaterm_core::{CredentialKind, ImportAction};
use nyaterm_ui::activate_child_window;

use crate::features::NyaTermApp;
use crate::features::connections::state::import_wizard::{
    BulkScope, CredentialSection, ImportWizard, ResultBucket, WizardFilter, WizardOutcomeKind,
    WizardPhase, WizardStep,
};
use crate::theme::ThemePalette;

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
        let Some((step, phase, stepper)) = self.connection_state.import_wizard().map(|wizard| {
            (
                wizard.step,
                wizard.phase.clone(),
                step_bar(
                    palette,
                    wizard.step.index(),
                    wizard.has_accounts(),
                    wizard.has_credential_entries(),
                ),
            )
        }) else {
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
        surface(stepper, body, footer)
    }

    fn import_wizard_footer(
        &mut self,
        step: WizardStep,
        phase: &WizardPhase,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = match (step, phase) {
            (_, WizardPhase::Committing) => Footer::Committing,
            (WizardStep::Source, WizardPhase::Parsing) => Footer::Parsing,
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
                Footer::Source {
                    can_parse,
                    can_resume,
                    missing,
                }
            }
            (WizardStep::Result, WizardPhase::Done) => {
                let (written, ignored, failed) = self
                    .connection_state
                    .import_wizard()
                    .map(ImportWizard::result_counts)
                    .unwrap_or_default();
                Footer::Done {
                    written,
                    ignored,
                    failed,
                }
            }
            (WizardStep::Result, WizardPhase::Failed(_)) => Footer::Failed,
            (WizardStep::Result, _) => Footer::Review,
            (_, WizardPhase::Done) => Footer::ReadOnly,
            _ => {
                let has_next =
                    self.connection_state
                        .import_wizard()
                        .is_some_and(|wizard| match step {
                            WizardStep::Sessions => {
                                wizard.has_accounts() || wizard.has_credential_entries()
                            }
                            WizardStep::Accounts => wizard.has_credential_entries(),
                            _ => false,
                        });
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
                Footer::Decisions { has_next, pending }
            }
        };
        let app = cx.weak_entity();
        footer(state, palette, move |action, window, cx| {
            app.update(cx, |app, cx| match action {
                Navigation::CancelParse => {
                    app.cancel_import_wizard_parse(cx);
                }
                Navigation::Close => {
                    app.close_import_wizard(window, cx);
                }
                Navigation::Resume => {
                    app.import_wizard_resume(cx);
                }
                Navigation::Parse => {
                    app.begin_import_wizard_parse(window, cx);
                }
                Navigation::Retry => {
                    app.import_wizard_retry(window, cx);
                }
                Navigation::Back => {
                    app.import_wizard_back(cx);
                }
                Navigation::Submit => {
                    app.submit_import_wizard(window, cx);
                }
                Navigation::ShowResult => {
                    app.import_wizard_show_result(cx);
                }
                Navigation::Next => {
                    app.import_wizard_next(cx);
                }
            })
            .ok();
        })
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

fn wizard_handler(cx: &Context<NyaTermApp>) -> WizardHandler {
    let app = cx.weak_entity();
    std::rc::Rc::new(move |action, cx| {
        app.update(cx, |app, cx| match action {
            ImportWizardAction::ApplySessions(action) => {
                app.import_wizard_apply_session_bulk(action, cx)
            }
            ImportWizardAction::ResetSessions => app.import_wizard_reset_sessions(cx),
            ImportWizardAction::ApplyCredentials(section, action) => {
                app.import_wizard_apply_credential_bulk_in(Some(section), action, cx)
            }
            ImportWizardAction::ResetCredentials(section) => {
                app.import_wizard_reset_credentials_in(Some(section), cx)
            }
            ImportWizardAction::Scope(scope) => app.import_wizard_set_bulk_scope(scope, cx),
            ImportWizardAction::Undo => app.import_wizard_undo(cx),
            ImportWizardAction::Redo => app.import_wizard_redo(cx),
            ImportWizardAction::SessionSelection(all) => {
                if all {
                    app.import_wizard_clear_selection(false, cx)
                } else {
                    app.import_wizard_select_all(false, cx)
                }
            }
            ImportWizardAction::CredentialSelection(section, indices, all) => {
                if all {
                    app.import_wizard_clear_selection_in(section, cx)
                } else {
                    app.import_wizard_select_all_in(section, cx)
                }
                app.import_wizard_set_autofill_skipped_all(indices, all, cx);
            }
            ImportWizardAction::Toggle(index, credential) => {
                app.import_wizard_toggle_select(index, credential, cx)
            }
            ImportWizardAction::Session(index, action) => {
                app.import_wizard_set_session_action(index, action, cx)
            }
            ImportWizardAction::Credential(kind, index, action) => {
                app.import_wizard_set_credential_action(kind, index, action, cx)
            }
            ImportWizardAction::SkipAutofill(index, skip) => {
                app.import_wizard_set_autofill_skipped(index, skip, cx)
            }
            ImportWizardAction::Filter(filter) => app.import_wizard_set_filter(filter, cx),
            ImportWizardAction::Bucket(bucket) => app.import_wizard_set_result_bucket(bucket, cx),
            ImportWizardAction::Outcome(bucket, outcome) => {
                app.import_wizard_set_result_outcome(bucket, outcome, cx)
            }
            ImportWizardAction::Locate(target, name) => app.import_wizard_locate(
                match target {
                    ResultTarget::Connection => nyaterm_store::ImportOutcomeTarget::Connection,
                    ResultTarget::Account => nyaterm_store::ImportOutcomeTarget::Account,
                    ResultTarget::SshKey => nyaterm_store::ImportOutcomeTarget::SshKey,
                },
                name,
                cx,
            ),
        })
        .ok();
    })
}
