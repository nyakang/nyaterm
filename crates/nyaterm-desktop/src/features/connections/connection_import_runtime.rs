//! Import parsing, planning and the single writing transaction.
//!
//! The wizard in `features/panels/import_wizard` owns all state; this module
//! only performs the blocking work: browse for files, parse the chosen source,
//! recompute plans when the catalog moved, and commit once.

use nyaterm_i18n::t;

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nyaterm_core::SecretString;
use nyaterm_core::session_import::mobaxterm::{
    MobaXtermCredentialDiagnosticKind, prepare_mobaxterm_import,
};
use nyaterm_core::session_import::{
    SessionImportError, SessionImportNoticeKind, SessionImportOptions,
    prepare_session_import_with_options, prepare_windterm_preview,
};
use nyaterm_core::{
    CatalogFingerprint, CredentialPlan, ImportCatalog, ImportPlan, PreparedSessionImport,
    plan_credentials, plan_import,
};
use nyaterm_store::{
    ImportCommitReport, ImportCommitSummary, ImportOutcomeTarget, ImportProgress,
    ImportProgressPhase, StoreBlockingClient, StoreDomain, prepare_backup_import_source,
};

use gpui::{Context, PathPromptOptions, SharedString, Window};
use zeroize::Zeroize as _;

use crate::features::NyaTermApp;
use crate::features::connections::state::import::{
    ConnectionImportReportView, ConnectionImportSourceReport,
};
use crate::features::connections::state::import_wizard::{
    ImportWizard, WizardOutcomeKind, WizardSlot,
};
use crate::features::runtime_jobs::await_blocking_job;
use crate::models::ConnectionImportSource;

/// Masked fields of step 1, read only when parsing starts.
const MASTER_PASSWORD_ID: &str = "import-wizard.master-password";
const ONEKEY_PASSWORD_ID: &str = "import-wizard.onekey-password";

/// A parsed import with both duplicate plans ready for the wizard.
struct WizardSeed {
    incomplete: usize,
    report: Option<ConnectionImportSourceReport>,
    prepared: PreparedSessionImport,
    plan: ImportPlan,
    credentials: CredentialPlan,
    expected: CatalogFingerprint,
    /// Name and username of every credential already stored, so the credential
    /// step can say which imported ones are duplicates. Credentials are written
    /// outside the plan, so this comparison happens here instead.
    existing_credentials: Vec<(String, String)>,
}

struct PreparedConnectionImport {
    prepared: PreparedSessionImport,
    report: Option<ConnectionImportSourceReport>,
    /// Accounts whose encrypted payload could not be read. A wrong master
    /// password silently degrades every session that references them, so the
    /// wizard must treat this as a rejected password instead of importing
    /// sessions with substituted credentials.
    unreadable_accounts: usize,
}

/// Everything the background parse needs, captured before it starts so the
/// wizard state stays untouched while the job runs.
struct WizardParseRequest {
    source: ConnectionImportSource,
    path: Option<PathBuf>,
    passwords_path: Option<PathBuf>,
    master_password: Option<SecretString>,
    skip_encrypted_credentials: bool,
}

enum WizardParseOutcome {
    Ready(Box<WizardSeed>),
    Failed {
        /// The source answered "wrong or missing password" rather than "bad file".
        password_rejected: bool,
        error: String,
    },
}

impl ConnectionImportSource {
    pub(in crate::features) fn prompt_label(self) -> Cow<'static, str> {
        match self {
            Self::NyatermBackup => Cow::Borrowed("Import NyaTerm backup"),
            Self::Xshell => Cow::Borrowed("Import Xshell .xts sessions"),
            Self::MobaXterm => Cow::Borrowed("Import MobaXterm .mxtsessions or .ini"),
            Self::WindTerm => Cow::Borrowed("Import WindTerm .sessions file"),
            Self::SecureCrt => Cow::Borrowed("Import SecureCRT .xml sessions"),
            Self::FinalShell => Cow::Borrowed("Import FinalShell conn directory"),
            Self::Termius => Cow::Borrowed("Import Termius IndexedDB directory"),
            Self::SshConfig => t!("savedConnections.importSshConfigPrompt"),
            Self::Electerm => Cow::Borrowed("Import Electerm bookmarks JSON"),
            Self::NyatermJson => Cow::Borrowed("Import NyaTerm sessions JSON"),
        }
    }

    /// Program name only, for source tiles and the step-1 detail header.
    pub(in crate::features) fn display_name(self) -> Cow<'static, str> {
        match self {
            Self::NyatermBackup => Cow::Borrowed("NyaTerm backup"),
            Self::Xshell => Cow::Borrowed("Xshell"),
            Self::MobaXterm => Cow::Borrowed("MobaXterm"),
            Self::WindTerm => Cow::Borrowed("WindTerm"),
            Self::SecureCrt => Cow::Borrowed("SecureCRT"),
            Self::FinalShell => Cow::Borrowed("FinalShell"),
            Self::Termius => Cow::Borrowed("Termius"),
            Self::SshConfig => Cow::Borrowed("SSH config"),
            Self::Electerm => Cow::Borrowed("Electerm"),
            Self::NyatermJson => Cow::Borrowed("NyaTerm JSON"),
        }
    }

    pub(in crate::features) fn selecting_status(self) -> Cow<'static, str> {
        match self {
            Self::NyatermBackup => Cow::Borrowed("selecting NyaTerm backup"),
            Self::Xshell => Cow::Borrowed("selecting Xshell session import file"),
            Self::MobaXterm => Cow::Borrowed("selecting MobaXterm session import file"),
            Self::WindTerm => Cow::Borrowed("selecting WindTerm session import file"),
            Self::SecureCrt => Cow::Borrowed("selecting SecureCRT session XML"),
            Self::FinalShell => Cow::Borrowed("selecting FinalShell conn directory"),
            Self::Termius => Cow::Borrowed("selecting Termius IndexedDB directory"),
            Self::SshConfig => t!("savedConnections.importSshConfigSelecting"),
            Self::Electerm => Cow::Borrowed("selecting Electerm bookmarks JSON"),
            Self::NyatermJson => Cow::Borrowed("selecting NyaTerm session JSON"),
        }
    }

    pub(in crate::features) fn uses_directory_picker(self) -> bool {
        matches!(self, Self::FinalShell | Self::Termius)
    }
}

impl NyaTermApp {
    // ---- step 1 --------------------------------------------------------

    /// Whether step 1 holds everything parsing needs.
    pub(in crate::features) fn import_wizard_can_parse(&mut self, cx: &mut Context<Self>) -> bool {
        let has_password = self.import_wizard_has_master_password(cx);
        self.connection_state
            .import_wizard()
            .is_some_and(|wizard| wizard.can_parse(has_password))
    }

    /// Whether the master password field of step 1 carries text. A backup is
    /// encrypted as a whole, so the footer waits for the password exactly like
    /// it waits for the file.
    pub(in crate::features) fn import_wizard_has_master_password(
        &self,
        cx: &mut Context<Self>,
    ) -> bool {
        self.existing_text_input(MASTER_PASSWORD_ID)
            .is_some_and(|field| !field.read(cx).value(cx).is_empty())
    }

    /// Short reason why parsing cannot start yet.
    pub(in crate::features) fn import_wizard_missing_hint(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        use crate::features::connections::state::import_wizard::MissingRequirement;
        let has_password = self.import_wizard_has_master_password(cx);
        let missing = self
            .connection_state
            .import_wizard()?
            .missing_requirement(has_password)?;
        Some(match missing {
            MissingRequirement::Source => t!("savedConnections.importWizardNeedSource").to_string(),
            MissingRequirement::SessionPath => {
                t!("savedConnections.importWizardNeedFile").to_string()
            }
            MissingRequirement::MasterPassword => {
                t!("savedConnections.importWizardNeedPassword").to_string()
            }
        })
    }

    /// Pick the file or folder for one slot of step 1.
    pub(in crate::features) fn import_wizard_browse(
        &mut self,
        slot: WizardSlot,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(wizard) = self.connection_state.import_wizard() else {
            return;
        };
        let Some(source) = wizard.draft.source else {
            return;
        };
        let directory = if slot == WizardSlot::Session {
            switch_picks_directory(source)
        } else {
            false
        };
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: !directory,
            directories: directory,
            multiple: false,
            prompt: Some(SharedString::from(source.prompt_label().to_string())),
        });
        self.shell.set_status(source.selecting_status().to_string());
        cx.spawn(async move |this, cx| {
            let picked = receiver.await;
            let Ok(Ok(Some(paths))) = picked else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |app, cx| {
                if let Some(wizard) = app.connection_state.import_wizard_mut() {
                    wizard.set_slot(slot, path);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Read the draft, hand it to the blocking parser, and put the parsed plans
    /// straight back into the same wizard.
    pub(in crate::features) fn begin_import_wizard_parse(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self
            .connection_state
            .import_wizard()
            .map(|wizard| wizard.draft.clone())
        else {
            return;
        };
        let Some(source) = draft.source else {
            return;
        };
        let started = self
            .connection_state
            .import_wizard_mut()
            .is_some_and(ImportWizard::begin_parse);
        if !started {
            return;
        }

        let master = self
            .import_secret(MASTER_PASSWORD_ID, cx)
            .or_else(|| self.import_secret(ONEKEY_PASSWORD_ID, cx));
        let request = WizardParseRequest {
            source,
            path: draft.session_path.clone(),
            passwords_path: draft.passwords_path.clone(),
            master_password: master,
            skip_encrypted_credentials: draft.skip_encrypted_credentials,
        };

        self.shell
            .set_status(t!("savedConnections.importWizardParsing").to_string());
        let store = self.store_blocking_client();
        let scheduler = self.blocking_jobs.clone();

        cx.spawn(async move |this, cx| {
            let task = scheduler.submit_task("connection-import", move |_| {
                parse_wizard_draft(&store, request)
            });
            let outcome = match await_blocking_job(task).await {
                Ok(outcome) => outcome,
                Err(error) => WizardParseOutcome::Failed {
                    password_rejected: false,
                    error,
                },
            };
            let _ = this.update(cx, |app, cx| app.apply_wizard_parse(outcome, cx));
        })
        .detach();
        cx.notify();
    }

    pub(in crate::features) fn cancel_import_wizard_parse(&mut self, cx: &mut Context<Self>) {
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            wizard.cancel_parse();
        }
        self.shell
            .set_status(t!("savedConnections.importCancelled").to_string());
        cx.notify();
    }

    fn apply_wizard_parse(&mut self, outcome: WizardParseOutcome, cx: &mut Context<Self>) {
        match outcome {
            WizardParseOutcome::Ready(seed) => {
                let WizardSeed {
                    incomplete,
                    report,
                    prepared,
                    plan,
                    credentials,
                    expected,
                    existing_credentials,
                } = *seed;
                let source = self
                    .connection_state
                    .import_wizard()
                    .and_then(|wizard| wizard.draft.source);
                if let Some(wizard) = self.connection_state.import_wizard_mut() {
                    wizard.attach_parsed(
                        prepared,
                        plan,
                        credentials,
                        expected,
                        existing_credentials,
                        report,
                        incomplete,
                    );
                }
                if source.is_some() {
                    self.shell
                        .set_status(t!("savedConnections.importWizardStepSessions").to_string());
                }
            }
            WizardParseOutcome::Failed {
                password_rejected,
                error,
            } => {
                if let Some(wizard) = self.connection_state.import_wizard_mut() {
                    wizard.fail_parse(error.clone(), password_rejected);
                }
                self.shell.set_status(error);
            }
        }
        cx.notify();
    }

    fn import_secret(&self, id: &str, cx: &mut Context<Self>) -> Option<SecretString> {
        let field = self.existing_text_input(id)?;
        let value = field.read(cx).value(cx).to_string();
        if value.is_empty() {
            return None;
        }
        Some(SecretString::from(value))
    }

    // ---- step 4 --------------------------------------------------------

    /// Recompute the plans against the current catalog, keep every decision the
    /// user already made, then retry the single transaction.
    pub(in crate::features) fn import_wizard_retry(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(prepared) = self
            .connection_state
            .import_wizard()
            .and_then(|wizard| wizard.commit_input())
            .map(|(prepared, ..)| prepared)
        else {
            return;
        };
        let store = self.store_blocking_client();
        let scheduler = self.blocking_jobs.clone();
        let window_handle = window.window_handle();
        self.shell
            .set_status(t!("savedConnections.importWizardRetrying").to_string());
        cx.spawn(async move |this, cx| {
            let task = scheduler.submit_task("connection-import", move |_| {
                plan_against_catalog(&store, prepared)
            });
            let replanned = await_blocking_job(task).await;
            let _ = window_handle.update(cx, |_, window, cx| {
                let _ = this.update(cx, |app, cx| match replanned {
                    Ok(Ok((plan, credentials, expected))) => {
                        if let Some(wizard) = app.connection_state.import_wizard_mut() {
                            wizard.revalidate(plan, credentials, expected);
                        }
                        app.submit_import_wizard(window, cx);
                    }
                    Ok(Err(error)) | Err(error) => {
                        if let Some(wizard) = app.connection_state.import_wizard_mut() {
                            wizard.fail(error.clone());
                        }
                        app.shell.set_status(error);
                        cx.notify();
                    }
                });
            });
        })
        .detach();
        cx.notify();
    }

    /// Copy the visible result table as TSV.
    pub(in crate::features) fn import_wizard_copy_report(&mut self, cx: &mut Context<Self>) {
        let Some(wizard) = self.connection_state.import_wizard() else {
            return;
        };
        let text = import_report_tsv(wizard);
        cx.write_clipboard(
            gpui::ClipboardKind::Standard,
            gpui::ClipboardItem::new_string(text),
        );
        let message = t!("savedConnections.importWizardCopied").to_string();
        self.shell.set_status(message.clone());
        // The wizard owns its own feedback: the status bar lives in the main
        // window, which is behind this one while the import is being reviewed.
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            wizard.set_report_feedback(Some(message));
        }
        cx.notify();
    }

    /// Write the visible result table next to the user's temporary directory and
    /// report the path both in the status bar and inside the wizard.
    pub(in crate::features) fn import_wizard_export_report(&mut self, cx: &mut Context<Self>) {
        let Some(wizard) = self.connection_state.import_wizard() else {
            return;
        };
        let text = import_report_tsv(wizard);
        let path = std::env::temp_dir().join("nyaterm-import-report.tsv");
        let message = match std::fs::write(&path, text) {
            Ok(()) => t!(
                "savedConnections.importWizardExported",
                path = path.display().to_string()
            )
            .to_string(),
            Err(error) => t!(
                "savedConnections.importWizardExportFailed",
                error = error.to_string()
            )
            .to_string(),
        };
        self.shell.set_status(message.clone());
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            wizard.set_report_feedback(Some(message));
        }
        cx.notify();
    }

    /// Write everything the wizard collected. One transaction covers sessions,
    /// accounts and keys; progress is polled from the UI while it runs.
    pub(in crate::features) fn submit_import_wizard(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((prepared, plan, credentials, expected)) = self
            .connection_state
            .import_wizard_mut()
            .and_then(|wizard| {
                let input = wizard.commit_input();
                wizard.begin_commit();
                input
            })
        else {
            return;
        };
        self.shell
            .set_status(t!("savedConnections.importInProgress"));
        let progress = Arc::new(Mutex::new(ImportProgress {
            phase: ImportProgressPhase::Preparing,
            done: 0,
            total: prepared.connections.len(),
        }));
        let store = self.store_blocking_client();
        let scheduler = self.blocking_jobs.clone();
        let window_handle = window.window_handle();

        {
            let progress = progress.clone();
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(80))
                        .await;
                    let snapshot = progress.lock().map(|slot| *slot).ok();
                    let still_committing = this
                        .update(cx, |app, cx| {
                            let Some(wizard) = app.connection_state.import_wizard_mut() else {
                                return false;
                            };
                            if !wizard.is_committing() {
                                return false;
                            }
                            if let Some(snapshot) = snapshot {
                                wizard.apply_progress(snapshot);
                            }
                            cx.notify();
                            true
                        })
                        .unwrap_or(false);
                    if !still_committing {
                        break;
                    }
                }
            })
            .detach();
        }

        cx.spawn(async move |this, cx| {
            let slot = progress.clone();
            let task = scheduler.submit_task("connection-import", move |_| {
                let slot = slot.clone();
                store.request_mutation_fn(StoreDomain::Connections, move |database| {
                    let mut sink = |update: ImportProgress| {
                        if let Ok(mut guard) = slot.lock() {
                            *guard = update;
                        }
                    };
                    database.commit_import_plan(
                        prepared,
                        plan,
                        Some(credentials),
                        Some(expected),
                        &mut sink,
                    )
                })
            });
            let outcome = await_blocking_job(task).await;
            let _ = window_handle.update(cx, |_, _, cx| {
                let _ = this.update(cx, |app, cx| app.finish_import_wizard(outcome, cx));
            });
        })
        .detach();
        cx.notify();
    }

    fn finish_import_wizard(
        &mut self,
        outcome: Result<Result<ImportCommitReport, nyaterm_store::StoreClientError>, String>,
        cx: &mut Context<Self>,
    ) {
        match outcome {
            Ok(Ok(report)) => {
                let summary = report.summary;
                // Finish first: the banner must read the same rows the wizard's
                // result page shows, so both counts come from one source.
                if let Some(wizard) = self.connection_state.import_wizard_mut() {
                    wizard.finish(report);
                }
                let view = self
                    .connection_state
                    .import_wizard()
                    .map(|wizard| import_report_view(wizard, summary));
                self.refresh_store_from_runtime_and_sync_theme(cx);
                self.connection_state.expand_all_catalog_groups();
                if let Some((view, message)) = view {
                    self.connection_state.set_import_report(view);
                    self.shell.set_status(message.clone());
                    self.settings.update_store_status(message, true);
                }
            }
            Ok(Err(error)) => {
                let message = if error.category() == "stale_import_plan" {
                    t!("savedConnections.importStalePlan").to_string()
                } else {
                    error.to_string()
                };
                if let Some(wizard) = self.connection_state.import_wizard_mut() {
                    wizard.fail(message.clone());
                }
                self.shell.set_status(message.clone());
                self.settings.update_store_status(message, false);
            }
            Err(error) => {
                if let Some(wizard) = self.connection_state.import_wizard_mut() {
                    wizard.fail(error.clone());
                }
                let message = t!("savedConnections.importFailed", error = error).to_string();
                self.shell.set_status(message.clone());
                self.settings.update_store_status(message, false);
            }
        }
        cx.notify();
    }
}

fn switch_picks_directory(source: ConnectionImportSource) -> bool {
    source.uses_directory_picker()
}

/// Parse one draft on the blocking pool. Passwords are zeroized when the job
/// ends, whether it succeeded or not.
fn parse_wizard_draft(
    store: &StoreBlockingClient,
    request: WizardParseRequest,
) -> WizardParseOutcome {
    let WizardParseRequest {
        source,
        path,
        passwords_path,
        master_password,
        skip_encrypted_credentials,
    } = request;

    let password = master_password.as_deref();
    if source == ConnectionImportSource::NyatermBackup {
        let outcome = parse_backup_draft(store, path.as_deref(), password);
        drop(master_password);
        return outcome;
    }
    let password_provided = master_password.is_some();
    let parsed = if source == ConnectionImportSource::WindTerm {
        prepare_windterm_source(path.as_deref(), password).map(|prepared| {
            PreparedConnectionImport {
                prepared: prepared.prepared,
                report: prepared.report,
                unreadable_accounts: prepared.unreadable_accounts,
            }
        })
    } else if source == ConnectionImportSource::MobaXterm {
        path.as_deref()
            .ok_or_else(|| {
                SessionImportError::Config("connection import path was not selected".into())
            })
            .and_then(|path| {
                prepare_mobaxterm_import(
                    path,
                    SessionImportOptions {
                        mobaxterm_passwords_path: passwords_path.as_deref(),
                        mobaxterm_master_password: password,
                        mobaxterm_skip_encrypted_credentials: skip_encrypted_credentials,
                        ..SessionImportOptions::default()
                    },
                )
            })
            .map(|outcome| PreparedConnectionImport {
                prepared: outcome.prepared,
                report: Some(ConnectionImportSourceReport::Mobaxterm(outcome.report)),
                unreadable_accounts: 0,
            })
    } else {
        prepare_connection_source(source, path.as_deref(), password, passwords_path.as_deref()).map(
            |prepared| PreparedConnectionImport {
                prepared,
                report: None,
                unreadable_accounts: 0,
            },
        )
    };
    drop(master_password);

    match parsed {
        Ok(PreparedConnectionImport {
            prepared,
            report,
            unreadable_accounts,
        }) => {
            // A password that decrypts nothing is a wrong password: the parse
            // succeeds, but every linked session falls back to placeholder
            // credentials, which would import silently wrong data. Without a
            // typed password the source simply has no readable credentials, and
            // the existing "missing credentials" warnings stay in charge.
            if password_provided && unreadable_accounts > 0 {
                return WizardParseOutcome::Failed {
                    password_rejected: true,
                    error: t!("savedConnections.importWizardPasswordRejected").to_string(),
                };
            }
            let incomplete = prepared.incomplete_credentials_count();
            match prepare_wizard_seed(store, prepared, report, incomplete) {
                Ok(seed) => WizardParseOutcome::Ready(Box::new(seed)),
                Err(error) => WizardParseOutcome::Failed {
                    password_rejected: false,
                    error,
                },
            }
        }
        Err(
            SessionImportError::WindTermMasterPasswordRequired
            | SessionImportError::MobaXtermMasterPasswordRequired
            | SessionImportError::MobaXtermCredentialDecryptionFailed,
        ) => WizardParseOutcome::Failed {
            password_rejected: true,
            error: t!("savedConnections.importWizardPasswordRejected").to_string(),
        },
        Err(error) => WizardParseOutcome::Failed {
            password_rejected: false,
            error: error.to_string(),
        },
    }
}

/// A `.nya` is one encrypted file, so the password decides whether anything at
/// all can be read. The records inside are planned like any other source: the
/// wizard merges them, it never replaces the profile.
fn parse_backup_draft(
    store: &StoreBlockingClient,
    path: Option<&Path>,
    password: Option<&str>,
) -> WizardParseOutcome {
    let rejected = t!("savedConnections.importWizardPasswordRejected").to_string();
    let Some(path) = path else {
        return WizardParseOutcome::Failed {
            password_rejected: false,
            error: t!("savedConnections.importWizardNeedFile").to_string(),
        };
    };
    let source = match prepare_backup_import_source(path, password.unwrap_or_default()) {
        Ok(source) => source,
        Err(error) => {
            return WizardParseOutcome::Failed {
                password_rejected: error.password_rejected(),
                error: if error.password_rejected() {
                    rejected
                } else {
                    error.to_string()
                },
            };
        }
    };
    // A vault key that does not unwrap leaves every secret unreadable, which is
    // a wrong password rather than a file without secrets.
    if source.unreadable_secrets > 0 {
        return WizardParseOutcome::Failed {
            password_rejected: true,
            error: rejected,
        };
    }
    match prepare_wizard_seed(store, source.prepared, None, 0) {
        Ok(seed) => WizardParseOutcome::Ready(Box::new(seed)),
        Err(error) => WizardParseOutcome::Failed {
            password_rejected: false,
            error,
        },
    }
}

/// Plan against the current catalog. Nothing is written until the user confirms
/// in the result step.
fn prepare_wizard_seed(
    store: &StoreBlockingClient,
    prepared: PreparedSessionImport,
    report: Option<ConnectionImportSourceReport>,
    incomplete: usize,
) -> Result<WizardSeed, String> {
    let (catalog, existing_credentials) = store
        .request_fn(StoreDomain::Connections, |database| {
            let catalog = database.import_catalog()?;
            // Credentials are written next to the plan, so the wizard needs
            // their stored names to mark duplicates; no secret leaves the store.
            let existing = database
                .list_credentials()?
                .into_iter()
                .map(|credential| {
                    (
                        credential.name.trim().to_lowercase(),
                        credential.username.trim().to_lowercase(),
                    )
                })
                .collect::<Vec<_>>();
            Ok((catalog, existing))
        })
        .map_err(|error| error.to_string())?;
    Ok(build_wizard_seed(
        prepared,
        report,
        incomplete,
        &catalog,
        existing_credentials,
    ))
}

/// Re-plan an already prepared import, used when the catalog changed under us.
fn plan_against_catalog(
    store: &StoreBlockingClient,
    prepared: PreparedSessionImport,
) -> Result<(ImportPlan, CredentialPlan, CatalogFingerprint), String> {
    let catalog = store
        .request_fn(StoreDomain::Connections, |database| {
            database.import_catalog()
        })
        .map_err(|error| error.to_string())?;
    Ok((
        plan_import(&prepared, &catalog),
        plan_credentials(&prepared, &catalog),
        catalog.fingerprint(),
    ))
}

fn build_wizard_seed(
    prepared: PreparedSessionImport,
    report: Option<ConnectionImportSourceReport>,
    incomplete: usize,
    catalog: &ImportCatalog,
    existing_credentials: Vec<(String, String)>,
) -> WizardSeed {
    let plan = plan_import(&prepared, catalog);
    let credentials = plan_credentials(&prepared, catalog);
    WizardSeed {
        incomplete,
        report,
        prepared,
        plan,
        credentials,
        expected: catalog.fingerprint(),
        existing_credentials,
    }
}

/// Rows of the result step as tab-separated text, for copying and export.
fn import_report_tsv(wizard: &ImportWizard) -> String {
    let mut out = String::from("kind\tname\toutcome\treason\n");
    for row in wizard.result_rows() {
        let kind = match row.target {
            nyaterm_store::ImportOutcomeTarget::Connection => "session",
            nyaterm_store::ImportOutcomeTarget::Account => "account",
            nyaterm_store::ImportOutcomeTarget::SshKey => "ssh-key",
        };
        let outcome = match row.outcome {
            crate::features::connections::state::import_wizard::WizardOutcomeKind::Written => {
                "written"
            }
            crate::features::connections::state::import_wizard::WizardOutcomeKind::Ignored => {
                "ignored"
            }
            crate::features::connections::state::import_wizard::WizardOutcomeKind::Failed => {
                "failed"
            }
        };
        out.push_str(&format!(
            "{kind}\t{}\t{outcome}\t{}\n",
            row.name,
            import_reason_text(&row.reason)
        ));
    }
    out
}

/// Reason column of the exported report, in the user's language.
fn import_reason_text(
    reason: &crate::features::connections::state::import_wizard::WizardResultReason,
) -> String {
    use crate::features::connections::state::import_wizard::WizardResultReason;
    match reason {
        WizardResultReason::None => String::new(),
        WizardResultReason::UserSkipped => {
            t!("savedConnections.importWizardReasonSkipped").to_string()
        }
        WizardResultReason::DuplicateUnconfirmed => {
            t!("savedConnections.importWizardReasonUnconfirmed").to_string()
        }
        WizardResultReason::ReusedExisting => {
            t!("savedConnections.importWizardReasonReused").to_string()
        }
        WizardResultReason::ParsingNotice(kind) => connection_import_notice_reason(*kind),
        WizardResultReason::Failed(message) => message.clone(),
    }
}

/// Summaries for the status bar and the connection panel's import card.
fn import_report_view(
    wizard: &ImportWizard,
    summary: ImportCommitSummary,
) -> (ConnectionImportReportView, String) {
    let ImportCommitSummary {
        merged,
        replaced,
        proxy_downgraded,
        ..
    } = summary;
    let notices = &wizard.notices;
    let report = wizard.report.as_ref();

    // The wizard's result page and this banner describe one commit, so every
    // number here is read back from the wizard's own result rows instead of
    // re-deriving counts from the commit: a reused credential writes nothing and
    // must never show up as written.
    let mut written = 0;
    let mut connections_written = 0;
    let mut ignored = 0;
    let mut failed = 0;
    for row in wizard.result_rows() {
        match row.outcome {
            WizardOutcomeKind::Written => {
                written += 1;
                if row.target == ImportOutcomeTarget::Connection {
                    connections_written += 1;
                }
            }
            WizardOutcomeKind::Ignored => ignored += 1,
            WizardOutcomeKind::Failed => failed += 1,
        }
    }
    let base = t!(
        "savedConnections.importWizardResultSummary",
        written = written,
        ignored = ignored,
        failed = failed
    );
    let mut notice_messages = notices
        .iter()
        .map(|notice| {
            format!(
                "{} — {}",
                notice.session_name,
                connection_import_notice_reason(notice.kind)
            )
        })
        .collect::<Vec<_>>();
    if let Some(ConnectionImportSourceReport::Mobaxterm(report)) = report {
        notice_messages.push(
            t!(
                "savedConnections.mobaxtermLinkedCredentials",
                count = report.linked_credentials
            )
            .to_string(),
        );
        notice_messages.extend(report.diagnostics.iter().map(|diagnostic| {
            let key = match diagnostic.kind {
                MobaXtermCredentialDiagnosticKind::RegistryOnly => {
                    "savedConnections.mobaxtermRegistryOnly"
                }
                MobaXtermCredentialDiagnosticKind::SkippedEncrypted => {
                    "savedConnections.mobaxtermSkippedEncrypted"
                }
                MobaXtermCredentialDiagnosticKind::Undecryptable => {
                    "savedConnections.mobaxtermUndecryptable"
                }
                MobaXtermCredentialDiagnosticKind::MissingReference => {
                    "savedConnections.mobaxtermMissingReference"
                }
                MobaXtermCredentialDiagnosticKind::AmbiguousMatch => {
                    "savedConnections.mobaxtermAmbiguousMatch"
                }
                MobaXtermCredentialDiagnosticKind::Unmatched => {
                    "savedConnections.mobaxtermUnmatched"
                }
            };
            t!(key, count = diagnostic.count).to_string()
        }));
    }
    if proxy_downgraded > 0 {
        notice_messages.push(
            t!(
                "savedConnections.importProxyDowngraded",
                count = proxy_downgraded
            )
            .to_string(),
        );
    }
    let mut report_view = match report {
        Some(ConnectionImportSourceReport::Windterm(report)) => {
            ConnectionImportReportView::from_windterm(report)
        }
        _ => ConnectionImportReportView::default(),
    };
    report_view.summary_line = Some(base.to_string());
    report_view.imported = connections_written;
    report_view.merged = merged;
    report_view.replaced = replaced;
    report_view.skipped = ignored;
    report_view.failed = failed;
    report_view.proxy_downgraded = proxy_downgraded;
    report_view.notice_messages.splice(0..0, notice_messages);
    let missing = report_view.missing_one_key.len();
    let one_key_notice = report_view.one_key_state.map(|state| match state {
        nyaterm_core::WindtermOneKeyConfigState::Absent => {
            t!("savedConnections.windtermOneKeysConfigMissing").to_string()
        }
        nyaterm_core::WindtermOneKeyConfigState::Unreadable => {
            t!("savedConnections.windtermOneKeysConfigUnreadable").to_string()
        }
        nyaterm_core::WindtermOneKeyConfigState::Readable => String::new(),
    });
    let message = match (missing, one_key_notice.filter(|notice| !notice.is_empty())) {
        (0, None) => base.to_string(),
        (0, Some(notice)) => format!("{base}；{notice}"),
        (missing, notice) => {
            let missing_message = t!(
                "savedConnections.windtermMissingOneKeySummary",
                count = missing
            );
            match notice {
                Some(notice) => format!("{base}；{missing_message}；{notice}"),
                None => format!("{base}；{missing_message}"),
            }
        }
    };
    (report_view, message)
}

pub(in crate::features) fn connection_import_notice_reason(
    kind: SessionImportNoticeKind,
) -> String {
    match kind {
        SessionImportNoticeKind::SkippedUnsupportedType => {
            t!("savedConnections.importNoticeUnsupportedType").to_string()
        }
        SessionImportNoticeKind::SkippedMalformedEntry => {
            t!("savedConnections.importNoticeMalformedEntry").to_string()
        }
        SessionImportNoticeKind::SkippedMissingEndpoint => {
            t!("savedConnections.importNoticeMissingEndpoint").to_string()
        }
        SessionImportNoticeKind::SkippedMissingSerialPort => {
            t!("savedConnections.importNoticeMissingSerialPort").to_string()
        }
        SessionImportNoticeKind::SerialSettingsDefaulted => {
            t!("savedConnections.importNoticeSerialDefaults").to_string()
        }
        SessionImportNoticeKind::VncSettingsDefaulted => {
            t!("savedConnections.importNoticeVncDefaults").to_string()
        }
        SessionImportNoticeKind::MissingOtpReference => {
            t!("savedConnections.importNoticeMissingOtp").to_string()
        }
        SessionImportNoticeKind::MissingProxyReference => {
            t!("savedConnections.importNoticeMissingProxy").to_string()
        }
        SessionImportNoticeKind::MissingProxyGroupReference => {
            t!("savedConnections.importNoticeMissingProxyGroup").to_string()
        }
        SessionImportNoticeKind::MissingCredentialReference => {
            t!("savedConnections.importNoticeMissingCredential").to_string()
        }
    }
}

fn prepare_windterm_source(
    path: Option<&Path>,
    master_password: Option<&str>,
) -> Result<PreparedConnectionImport, SessionImportError> {
    let path = path.ok_or_else(|| {
        SessionImportError::Config("connection import path was not selected".to_string())
    })?;
    let preview = prepare_windterm_preview(path, master_password)?;
    // Referenced OneKey accounts are already folded into the prepared sessions
    // by the parser, so the wizard edits accounts through the credential plan.
    let unreadable_accounts = preview.unreadable_account_count;
    let report = ConnectionImportSourceReport::Windterm(preview.report());
    Ok(PreparedConnectionImport {
        prepared: preview.prepared,
        report: Some(report),
        unreadable_accounts,
    })
}

fn prepare_connection_source(
    source: ConnectionImportSource,
    path: Option<&Path>,
    master_password: Option<&str>,
    mobaxterm_passwords: Option<&Path>,
) -> Result<PreparedSessionImport, SessionImportError> {
    match source {
        ConnectionImportSource::Termius => {
            let mut local_key =
                load_termius_local_key_secret().map_err(SessionImportError::Config)?;
            let result = nyaterm_core::prepare_termius_session_import(path, &local_key);
            local_key.zeroize();
            result
        }
        ConnectionImportSource::SshConfig => {
            let path = path.ok_or_else(|| {
                SessionImportError::Config(
                    t!("savedConnections.importSshConfigPathMissing").to_string(),
                )
            })?;
            nyaterm_core::prepare_ssh_config_import(path)
        }
        _ => {
            let path = path.ok_or_else(|| {
                SessionImportError::Config("connection import path was not selected".to_string())
            })?;
            prepare_session_import_with_options(
                path,
                SessionImportOptions {
                    windterm_master_password: master_password,
                    mobaxterm_passwords_path: mobaxterm_passwords,
                    ..SessionImportOptions::default()
                },
            )
        }
    }
}

fn load_termius_local_key_secret() -> Result<Vec<u8>, String> {
    let mut errors = Vec::new();

    #[cfg(target_os = "windows")]
    {
        match keyring::Entry::new_with_target("Termius/localKey", "Termius", "localKey")
            .and_then(|entry| entry.get_secret())
        {
            Ok(secret) => return Ok(secret),
            Err(error) => errors.push(format!(
                "target=Termius/localKey service=Termius user=localKey: {error}"
            )),
        }
    }

    for (service, user) in [("Termius/localKey", "localKey"), ("Termius", "localKey")] {
        match keyring::Entry::new(service, user).and_then(|entry| entry.get_secret()) {
            Ok(secret) => return Ok(secret),
            Err(error) => errors.push(format!("{service}/{user}: {error}")),
        }
    }

    Err(format!(
        "Cannot read Termius localKey from the system keychain. Tried {}",
        errors.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::ConnectionImportSource;

    #[test]
    fn connection_import_sources_choose_expected_picker_kind() {
        assert!(!ConnectionImportSource::Xshell.uses_directory_picker());
        assert!(!ConnectionImportSource::SecureCrt.uses_directory_picker());
        assert!(!ConnectionImportSource::Electerm.uses_directory_picker());
        assert!(!ConnectionImportSource::SshConfig.uses_directory_picker());
        assert!(ConnectionImportSource::FinalShell.uses_directory_picker());
        assert!(ConnectionImportSource::Termius.uses_directory_picker());
        assert_eq!(
            ConnectionImportSource::Termius.prompt_label(),
            "Import Termius IndexedDB directory"
        );
    }
}
