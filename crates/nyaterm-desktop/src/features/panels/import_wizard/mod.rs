//! The child window and all five steps share one locally updated wizard.
mod accounts;
mod batch;
mod credentials;
mod result;
mod sessions;
mod source;
mod window;

use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, IntoElement, Render, Subscription, Window,
};
use nyaterm_connections_gpui::import_wizard::chrome::{Footer, Navigation, footer, surface};
use nyaterm_connections_gpui::import_wizard::{
    ALL_FILTERS, ImportWizardAction, WizardHandler, credential_table, filter_row,
    models::ResultTarget, result_table, rows, session_table, step_bar,
};
use nyaterm_core::SecretString;
use nyaterm_i18n::t;
use nyaterm_ui::{
    NyaInputEvent, NyaInputKind, NyaInputState, activate_child_window, table::NyaTableState,
};

use crate::features::NyaTermApp;
use crate::features::connections::state::import_wizard::{
    ImportWizard, WizardPhase, WizardSlot, WizardStep,
};
use crate::features::local_form::{AppearanceChanged, FormAppearance};

#[derive(Clone, Copy)]
pub(in crate::features) enum ImportWizardEvent {
    Browse(WizardSlot),
    Parse,
    CancelParse,
    Retry,
    Submit,
    CopyReport,
    ExportReport,
    Close,
    OpenInAssets,
}

#[derive(Default)]
struct Tables {
    sessions: Option<Entity<NyaTableState<session_table::SessionTableDelegate>>>,
    accounts: Option<Entity<NyaTableState<credential_table::CredentialTableDelegate>>>,
    credentials: Option<Entity<NyaTableState<credential_table::CredentialTableDelegate>>>,
    result: Option<Entity<NyaTableState<result_table::ResultTableDelegate>>>,
}

pub(in crate::features) struct ImportWizardPanel {
    pub(in crate::features) wizard: ImportWizard,
    appearance: FormAppearance,
    tables: Tables,
    search: Entity<NyaInputState>,
    master: Entity<NyaInputState>,
    onekey: Entity<NyaInputState>,
    _subscriptions: Vec<Subscription>,
    generation: u64,
    closed: bool,
    #[cfg(test)]
    renders: usize,
}

impl EventEmitter<AppearanceChanged> for ImportWizardPanel {}
impl EventEmitter<ImportWizardEvent> for ImportWizardPanel {}

impl NyaTermApp {
    pub(in crate::features) fn open_session_import_wizard(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(handle) = self.connection_state.import_wizard_window_handle() {
            activate_child_window(
                &cx.entity(),
                handle,
                |app: &mut NyaTermApp| app.connection_state.import_wizard_window_slot(),
                cx,
            );
            return;
        }
        if let Some(panel) = self.connection_state.import_wizard() {
            if panel.read(cx).wizard.is_committing() {
                self.shell
                    .set_status(t!("savedConnections.importInProgress"));
                cx.notify();
            }
            return;
        }
        if self.settings.config_path_prompt_active() {
            self.shell
                .set_status(t!("savedConnections.importWizardBusy").to_string());
            cx.notify();
            return;
        }
        if let Some(panel) = self.start_import_wizard(cx) {
            self.shell
                .set_status(t!("savedConnections.importWizardStepSource").to_string());
            let app = cx.entity();
            cx.defer(move |cx| window::open_import_wizard_window_now(app, panel, cx));
            cx.notify();
        }
    }

    fn start_import_wizard(&mut self, cx: &mut Context<Self>) -> Option<Entity<ImportWizardPanel>> {
        let appearance = FormAppearance::from_app(self);
        let panel = cx.new(|cx| ImportWizardPanel::new(appearance, cx));
        let subscription = cx.subscribe(&panel, Self::handle_import_wizard_event);
        self.connection_state
            .begin_import_wizard(panel.clone(), subscription)
            .then_some(panel)
    }

    pub(in crate::features) fn sync_import_wizard_appearance(&self, cx: &mut App) {
        if let Some(panel) = self.connection_state.import_wizard() {
            let appearance = FormAppearance::from_app(self);
            if panel.read(cx).appearance != appearance {
                panel.update(cx, |panel, cx| {
                    panel.appearance = appearance;
                    cx.emit(AppearanceChanged);
                    panel.search.update(cx, |input, cx| {
                        input.set_placeholder(
                            t!("savedConnections.importWizardSearchPlaceholder").to_string(),
                            cx,
                        )
                    });
                    cx.notify();
                });
            }
        }
    }
}

impl ImportWizardPanel {
    fn new(appearance: FormAppearance, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| {
            NyaInputState::new(cx, "")
                .placeholder(t!("savedConnections.importWizardSearchPlaceholder").to_string())
        });
        let password = |cx: &mut Context<Self>| {
            cx.new(|cx| {
                NyaInputState::new(cx, "")
                    .kind(NyaInputKind::Secret)
                    .masked(true)
            })
        };
        let master = password(cx);
        let onekey = password(cx);
        let mut subscriptions = vec![cx.subscribe(&search, |panel, _, event, cx| {
            if let NyaInputEvent::Changed(value) = event {
                panel.wizard.set_query(value.clone());
                cx.notify();
            }
        })];
        for input in [&master, &onekey] {
            subscriptions.push(cx.subscribe(input, |_, _, _: &NyaInputEvent, cx| cx.notify()));
        }
        Self {
            wizard: ImportWizard::draft(),
            appearance,
            tables: Tables::default(),
            search,
            master,
            onekey,
            _subscriptions: subscriptions,
            generation: 0,
            closed: false,
            #[cfg(test)]
            renders: 0,
        }
    }

    pub(in crate::features) fn hide_secrets(&self, cx: &mut App) {
        for input in [&self.master, &self.onekey] {
            input.update(cx, |input, cx| input.hide_secret(cx));
        }
    }

    fn discard_passwords(&self, cx: &mut App) {
        for input in [&self.master, &self.onekey] {
            input.update(cx, |input, cx| input.discard_content(cx));
        }
    }

    fn has_master_password(&self, cx: &App) -> bool {
        !self.master.read(cx).value(cx).is_empty()
    }

    pub(in crate::features) fn parse_password(&self, cx: &App) -> Option<SecretString> {
        [&self.master, &self.onekey].into_iter().find_map(|input| {
            let value = input.read(cx).value(cx);
            (!value.is_empty()).then(|| SecretString::from(value))
        })
    }

    pub(in crate::features) fn can_parse(&self, cx: &App) -> bool {
        self.wizard.step == WizardStep::Source
            && self.wizard.can_parse(self.has_master_password(cx))
    }

    pub(in crate::features) fn next_generation(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.generation
    }

    pub(in crate::features) fn accepts(&self, generation: u64) -> bool {
        self.generation == generation && (!self.closed || self.wizard.is_committing())
    }

    pub(in crate::features) fn closed(&self) -> bool {
        self.closed
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if self.closed {
            return;
        }
        self.closed = true;
        self.tables = Tables::default();
        self.discard_passwords(cx);
        self.search
            .update(cx, |field, cx| field.discard_content(cx));
        cx.emit(ImportWizardEvent::Close);
    }

    fn invalidate_source_request(&mut self) {
        self.next_generation();
        self.wizard.cancel_parse();
    }

    pub(in crate::features) fn sync_query(&self, cx: &mut App) {
        self.search.update(cx, |input, cx| {
            input.set_content_silent(&self.wizard.query, cx)
        });
    }

    fn clear_query(&mut self, cx: &mut Context<Self>) {
        self.wizard.set_query(String::new());
        self.sync_query(cx);
        cx.notify();
    }

    fn navigate(&mut self, action: Navigation, window: &mut Window, cx: &mut Context<Self>) {
        use ImportWizardEvent as Event;
        match action {
            Navigation::Close => {
                self.close(cx);
                window.remove_window();
            }
            Navigation::CancelParse => cx.emit(Event::CancelParse),
            Navigation::Parse => cx.emit(Event::Parse),
            Navigation::Retry => cx.emit(Event::Retry),
            Navigation::Submit => cx.emit(Event::Submit),
            Navigation::Back | Navigation::Next => {
                let moved = if matches!(action, Navigation::Next) {
                    self.wizard.advance()
                } else {
                    self.wizard.back()
                };
                if moved {
                    self.clear_query(cx);
                }
            }
            Navigation::Resume => {
                if self.wizard.resume() {
                    self.next_generation();
                    cx.notify();
                }
            }
            Navigation::ShowResult => {
                self.wizard.show_result();
                cx.notify();
            }
        }
    }

    fn handle_action(&mut self, action: ImportWizardAction, cx: &mut Context<Self>) {
        use ImportWizardAction as Action;
        let wizard = &mut self.wizard;
        let scope = wizard.bulk_scope;
        match action {
            Action::ApplySessions(action) => {
                wizard.apply_session_bulk(scope, action);
            }
            Action::ResetSessions => {
                wizard.reset_sessions(scope);
            }
            Action::ApplyCredentials(section, action) => {
                wizard.apply_credential_bulk_in(Some(section), scope, action);
            }
            Action::ResetCredentials(section) => {
                wizard.reset_credentials_in(Some(section), scope);
            }
            Action::Scope(scope) => wizard.bulk_scope = scope,
            Action::Undo => {
                wizard.undo();
            }
            Action::Redo => {
                wizard.redo();
            }
            Action::SessionSelection(all) => {
                if all {
                    wizard.clear_selection(false);
                } else {
                    wizard.select_all_visible(false);
                }
            }
            Action::CredentialSelection(section, indices, all) => {
                if all {
                    wizard.clear_selection_in(section);
                } else {
                    wizard.select_all_visible_in(section);
                }
                wizard.set_autofill_skipped_bulk(&indices, all);
            }
            Action::Toggle(index, credential) => {
                if credential {
                    wizard.toggle_credential_selection(index);
                } else {
                    wizard.toggle_session_selection(index);
                }
            }
            Action::Session(index, action) => {
                wizard.set_session_action(index, action);
            }
            Action::Credential(kind, index, action) => {
                wizard.set_credential_action(kind, index, action);
            }
            Action::SkipAutofill(index, skip) => {
                wizard.set_autofill_skipped(index, skip);
            }
            Action::Filter(filter) => {
                wizard.set_filter(filter);
            }
            Action::Bucket(bucket) => {
                wizard.set_result_bucket(bucket);
            }
            Action::Outcome(bucket, outcome) => {
                wizard.set_result_outcome(bucket, outcome);
            }
            Action::Locate(target, name) => {
                use nyaterm_store::ImportOutcomeTarget;
                wizard.locate(
                    match target {
                        ResultTarget::Connection => ImportOutcomeTarget::Connection,
                        ResultTarget::Account => ImportOutcomeTarget::Account,
                        ResultTarget::SshKey => ImportOutcomeTarget::SshKey,
                    },
                    &name,
                );
                self.sync_query(cx);
            }
            Action::ToggleResultRow(record_id, selected) => {
                wizard.toggle_result_row(&record_id, selected);
            }
            Action::ToggleResultAll(selected) => {
                let visible = wizard.result_view_rows();
                wizard.set_result_all(selected, &visible);
            }
        }
        cx.notify();
    }
}

fn wizard_handler(cx: &Context<ImportWizardPanel>) -> WizardHandler {
    let panel = cx.weak_entity();
    std::rc::Rc::new(move |action, cx| {
        let _ = panel.update(cx, |panel, cx| panel.handle_action(action, cx));
    })
}

impl Render for ImportWizardPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.renders += 1;
        }
        let palette = self.appearance.palette;
        let wizard = &mut self.wizard;
        let step = wizard.step;
        let stepper = step_bar(
            palette,
            step.index(),
            wizard.has_accounts(),
            wizard.has_credential_entries(),
        );
        let body = match step {
            WizardStep::Source => self.import_wizard_source_step(window, cx),
            WizardStep::Sessions => self.import_wizard_sessions_step(window, cx),
            WizardStep::Accounts => self.import_wizard_accounts_step(window, cx),
            WizardStep::Credentials => self.import_wizard_credentials_step(window, cx),
            WizardStep::Result => self.import_wizard_result_step(window, cx),
        };
        let has_password = step == WizardStep::Source && self.has_master_password(cx);
        let wizard = &mut self.wizard;
        let state = match (step, &wizard.phase) {
            (_, WizardPhase::Committing | WizardPhase::Replanning) => Footer::Committing,
            (WizardStep::Source, WizardPhase::Parsing) => Footer::Parsing,
            (WizardStep::Source, _) => Footer::Source {
                can_parse: wizard.can_parse(has_password),
                can_resume: wizard.can_resume(),
                missing: wizard
                    .draft
                    .source
                    .is_none()
                    .then(|| t!("savedConnections.importWizardNeedSource").to_string()),
            },
            (WizardStep::Result, WizardPhase::Done) => {
                let (written, ignored, failed) = wizard.result_counts();
                Footer::Done {
                    written,
                    ignored,
                    failed,
                }
            }
            (WizardStep::Result, WizardPhase::Failed(_)) => Footer::Failed,
            (WizardStep::Result, _) => Footer::Review,
            (_, WizardPhase::Done) => Footer::ReadOnly,
            _ => Footer::Decisions {
                has_next: match step {
                    WizardStep::Sessions => {
                        wizard.has_accounts() || wizard.has_credential_entries()
                    }
                    WizardStep::Accounts => wizard.has_credential_entries(),
                    _ => false,
                },
                pending: match step.section() {
                    Some(section) => wizard.credential_undecided_count_in(section),
                    None => wizard.session_undecided_count(),
                },
            },
        };
        let panel = cx.weak_entity();
        let footer = footer(state, palette, move |action, window, cx| {
            let _ = panel.update(cx, |panel, cx| panel.navigate(action, window, cx));
        });
        surface(stepper, body, footer)
    }
}

#[cfg(test)]
mod tests;
