//! State of the single-window connection import wizard.
//!
//! The wizard owns the source draft, the decrypted prepared import, both
//! duplicate plans and every per-row decision from the first click until the
//! commit finishes, so a closed dialog discards everything and nothing leaks
//! into the next import. Steps are pure projections over that state; only the
//! last step writes to the store, once.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

use nyaterm_core::session_import::{SessionImportNotice, SessionImportNoticeKind};
use nyaterm_core::{
    CatalogFingerprint, CredentialAction, CredentialCandidate, CredentialConfidence,
    CredentialKind, CredentialPlan, DuplicateConfidence, ImportAction, ImportPlan,
    PreparedSessionImport, SavedCredential, SavedPassword, credential_login_matches_account,
};
use nyaterm_store::{
    ImportCommitReport, ImportOutcome, ImportOutcomeResult, ImportOutcomeTarget, ImportProgress,
    ImportProgressPhase,
};

use crate::models::ConnectionImportSource;

use super::import::ConnectionImportSourceReport;

/// One of the five wizard steps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::features) enum WizardStep {
    #[default]
    Source,
    Sessions,
    Accounts,
    Credentials,
    Result,
}

impl WizardStep {
    pub(in crate::features) fn index(self) -> usize {
        match self {
            Self::Source => 0,
            Self::Sessions => 1,
            Self::Accounts => 2,
            Self::Credentials => 3,
            Self::Result => 4,
        }
    }

    /// Accounts and credentials are two steps now, so every per-kind control
    /// needs to know which half of the credential plan it acts on.
    pub(in crate::features) fn section(self) -> Option<CredentialSection> {
        match self {
            Self::Accounts => Some(CredentialSection::Accounts),
            Self::Credentials => Some(CredentialSection::Credentials),
            Self::Source | Self::Sessions | Self::Result => None,
        }
    }
}

/// Which half of the credential plan a step decides.
///
/// Accounts and SSH keys arrive in one plan because they are compared the same
/// way, but they are written to different places and the user decides them one
/// table at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::features) enum CredentialSection {
    Accounts,
    Credentials,
}

impl CredentialSection {
    fn matches(self, kind: CredentialKind) -> bool {
        match self {
            Self::Accounts => kind == CredentialKind::Account,
            Self::Credentials => kind != CredentialKind::Account,
        }
    }
}

/// What the wizard is doing right now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::features) enum WizardPhase {
    /// Step 1, waiting for a source and its files.
    #[default]
    Idle,
    /// Step 1, parsing in the background.
    Parsing,
    /// Steps 2 and 3: the plans exist and the user decides.
    Deciding,
    /// Step 4, the single write transaction is running.
    Committing,
    /// Step 4, the write finished.
    Done,
    /// The write failed; retrying is safe because nothing was committed.
    Failed(String),
}

/// Row filter shared by the session and credential tables.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::features) enum WizardFilter {
    #[default]
    All,
    /// Entries that matched a stored record.
    Duplicate,
    /// Only name matched, so the decision is a guess.
    Suspect,
    /// Entries without a stored counterpart.
    New,
    /// Suspect entries nobody looked at yet.
    Undecided,
}

impl WizardFilter {}

/// Where a row's current action came from. Later layers overwrite earlier ones:
/// single row > bulk > rule default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::features) enum DecisionOrigin {
    #[default]
    Default,
    Bulk,
    Manual,
}

/// Default-action template. Strict keeps suspects out of the database, loose
/// merges everything that matched by name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::features) enum RuleProfile {
    #[default]
    Strict,
    Loose,
}

/// Which rows a bulk action touches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::features) enum BulkScope {
    #[default]
    All,
    Filtered,
    Selected,
    Undecided,
}

/// Which of the three result cards a row belongs to. Clicking a card narrows
/// the result table to that destination.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::features) enum ResultBucket {
    Sessions,
    Accounts,
    Credentials,
}

/// Failures are what a user must act on, so a finished import opens on them when
/// there are any and on the whole list otherwise.
fn default_result_outcome(counts: (usize, usize, usize)) -> Option<WizardOutcomeKind> {
    (counts.2 > 0).then_some(WizardOutcomeKind::Failed)
}

/// Browsable file slots of step 1. Passwords are typed, not browsed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::features) enum WizardSlot {
    Session,
    Passwords,
}

/// What step 1 still needs before parsing can start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::features) enum MissingRequirement {
    Source,
    SessionPath,
    MasterPassword,
}

/// The unparsed draft: source choice, file slots and non-secret switches.
/// Passwords live in the masked text inputs and are only read when parsing.
#[derive(Clone, Debug, Default)]
pub(in crate::features) struct SourceDraft {
    pub source: Option<ConnectionImportSource>,
    pub session_path: Option<PathBuf>,
    pub passwords_path: Option<PathBuf>,
    pub termius_auto: bool,
    pub skip_encrypted_credentials: bool,
    /// Set after a password-protected source rejected the master password, so
    /// the field is rendered and highlighted.
    pub master_password_required: bool,
}

impl SourceDraft {
    fn reset(&mut self, source: ConnectionImportSource) {
        *self = Self {
            source: Some(source),
            termius_auto: source == ConnectionImportSource::Termius,
            ..Self::default()
        };
    }

    /// MobaXterm only needs the master password for encrypted credentials, so
    /// the field is offered up front and required once the parser asks.
    pub(in crate::features) fn master_password_optional(&self) -> bool {
        matches!(
            self.source,
            Some(ConnectionImportSource::MobaXterm | ConnectionImportSource::WindTerm)
        )
    }

    /// A `.nya` file is encrypted as a whole, so nothing can be read without
    /// the password the backup was written with.
    pub(in crate::features) fn master_password_mandatory(&self) -> bool {
        matches!(self.source, Some(ConnectionImportSource::NyatermBackup))
    }

    /// Sources that show a master password field at all.
    pub(in crate::features) fn needs_master_password(&self) -> bool {
        self.master_password_mandatory() || self.master_password_optional()
    }

    pub(in crate::features) fn needs_onekey_password(&self) -> bool {
        matches!(self.source, Some(ConnectionImportSource::WindTerm))
    }

    pub(in crate::features) fn needs_passwords_slot(&self) -> bool {
        matches!(self.source, Some(ConnectionImportSource::MobaXterm))
    }

    pub(in crate::features) fn picks_directory(&self) -> bool {
        matches!(
            self.source,
            Some(ConnectionImportSource::FinalShell | ConnectionImportSource::Termius)
        )
    }

    pub(in crate::features) fn termius_automatic(&self) -> bool {
        matches!(self.source, Some(ConnectionImportSource::Termius)) && self.termius_auto
    }

    /// Files and folders this draft still needs.
    pub(in crate::features) fn missing(&self) -> Option<MissingRequirement> {
        let Some(source) = self.source else {
            return Some(MissingRequirement::Source);
        };
        if source == ConnectionImportSource::Termius && self.termius_auto {
            return None;
        }
        if self.session_path.is_none() {
            return Some(MissingRequirement::SessionPath);
        }
        if source == ConnectionImportSource::NyatermBackup {
            // The password itself is validated from the input when parsing; the
            // draft only knows that this source cannot start without one.
            return Some(MissingRequirement::MasterPassword);
        }
        None
    }

    fn set_slot_path(&mut self, slot: WizardSlot, path: PathBuf) {
        match slot {
            WizardSlot::Session => self.session_path = Some(path),
            WizardSlot::Passwords => self.passwords_path = Some(path),
        }
    }

    fn clear_slot(&mut self, slot: WizardSlot) -> bool {
        match slot {
            WizardSlot::Session => self.session_path.take().is_some(),
            WizardSlot::Passwords => self.passwords_path.take().is_some(),
        }
    }
}

/// One session row of step 2.
#[derive(Clone, Debug)]
pub(in crate::features) struct WizardSessionRow {
    pub entry_index: usize,
    pub name: String,
    pub endpoint: String,
    pub kind: String,
    pub group: String,
    pub existing_name: Option<String>,
    pub differing: usize,
    pub confidence: Option<DuplicateConfidence>,
    pub action: ImportAction,
    pub origin: DecisionOrigin,
}

impl WizardSessionRow {
    pub(in crate::features) fn is_duplicate(&self) -> bool {
        self.confidence.is_some()
    }

    pub(in crate::features) fn is_suspect(&self) -> bool {
        matches!(self.confidence, Some(DuplicateConfidence::Suspect))
    }

    pub(in crate::features) fn is_undecided(&self) -> bool {
        self.is_suspect() && self.origin == DecisionOrigin::Default
    }
}

/// One account or SSH key row of step 3.
#[derive(Clone, Debug)]
pub(in crate::features) struct WizardCredentialRow {
    pub kind: CredentialKind,
    pub index: usize,
    /// Position in `CredentialPlan::entries`.
    pub entry_index: usize,
    pub name: String,
    /// Username for accounts, `None` for SSH keys.
    pub username: Option<String>,
    /// The source carried a secret for this row; the table only shows a mask.
    pub has_password: bool,
    pub existing_id: Option<String>,
    pub existing_name: Option<String>,
    pub confidence: Option<CredentialConfidence>,
    pub action: CredentialAction,
    pub origin: DecisionOrigin,
}

impl WizardCredentialRow {
    pub(in crate::features) fn is_duplicate(&self) -> bool {
        self.confidence.is_some()
    }

    pub(in crate::features) fn is_suspect(&self) -> bool {
        matches!(self.confidence, Some(CredentialConfidence::SameNameOnly))
    }

    pub(in crate::features) fn is_undecided(&self) -> bool {
        self.is_suspect() && self.origin == DecisionOrigin::Default
    }
}

/// Whether an imported session row survives one filter, query aside.
fn session_row_matches_filter(row: &WizardSessionRow, filter: WizardFilter) -> bool {
    match filter {
        WizardFilter::All => true,
        WizardFilter::Duplicate => row.is_duplicate(),
        WizardFilter::Suspect => row.is_suspect(),
        WizardFilter::New => !row.is_duplicate(),
        WizardFilter::Undecided => row.is_undecided(),
    }
}

/// Whether a planned account or key row survives one filter, query aside.
fn credential_row_matches_filter(row: &WizardCredentialRow, filter: WizardFilter) -> bool {
    match filter {
        WizardFilter::All => true,
        WizardFilter::Duplicate => row.is_duplicate(),
        WizardFilter::Suspect => row.is_suspect(),
        WizardFilter::New => !row.is_duplicate(),
        WizardFilter::Undecided => row.is_undecided(),
    }
}

/// The same for an autofill credential. Nothing about it is a guess, so the two
/// guess-shaped filters never match one.
fn autofill_row_matches_filter(row: &WizardAutofillRow, filter: WizardFilter) -> bool {
    match filter {
        WizardFilter::All => true,
        WizardFilter::Duplicate => row.duplicate_of.is_some(),
        WizardFilter::New => row.duplicate_of.is_none(),
        WizardFilter::Suspect | WizardFilter::Undecided => false,
    }
}

/// One autofill credential the source defined next to an account.
///
/// Credentials are not planned as rows: each one follows the account it points
/// at, so step 3 only reports which account it rides along with and what that
/// account's decision does to it. A credential with no account to follow is
/// written on its own instead, carrying its own login.
#[derive(Clone, Debug)]
pub(in crate::features) struct WizardAutofillRow {
    /// Position in `PreparedSessionImport::credentials`.
    pub index: usize,
    pub name: String,
    /// Account the credential ends up pointing at.
    pub account_name: String,
    /// No account to follow, so the credential is written standalone with the
    /// imported account's username and password filled in.
    pub standalone: bool,
    /// Username the standalone credential is filled with, when the source
    /// account is known.
    pub username: Option<String>,
    /// A secret the credential can offer, either its own or its account's.
    pub has_password: bool,
    /// The user chose not to import this credential.
    pub skipped: bool,
    /// Name of an already stored credential with the same name and username, so
    /// the row can say it will be ignored instead of claiming to be new.
    pub duplicate_of: Option<String>,
    pub username_prompt_regex: Option<String>,
    pub password_prompt_regex: Option<String>,
}

/// One row of the step 4 tables.
#[derive(Clone, Debug)]
pub(in crate::features) struct WizardResultRow {
    pub target: ImportOutcomeTarget,
    pub name: String,
    pub outcome: WizardOutcomeKind,
    /// Existing record the row was merged into or replaced from.
    pub detail: Option<String>,
    pub reason: WizardResultReason,
    /// A terminal autofill credential: it is written next to its account instead
    /// of being planned, so it carries no plan target of its own.
    pub autofill: bool,
}

impl WizardResultRow {
    /// Card of the result page this row is listed under.
    pub(in crate::features) fn bucket(&self) -> ResultBucket {
        match self.target {
            ImportOutcomeTarget::Connection => ResultBucket::Sessions,
            ImportOutcomeTarget::Account => ResultBucket::Accounts,
            ImportOutcomeTarget::SshKey => ResultBucket::Credentials,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::features) enum WizardOutcomeKind {
    Written,
    Ignored,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::features) enum WizardResultReason {
    /// Written without further comment.
    None,
    /// The user chose to skip the row.
    UserSkipped,
    /// A name-only match left at the default policy.
    DuplicateUnconfirmed,
    /// Nothing was written because the stored credential was kept as it is.
    ReusedExisting,
    /// The parser dropped the entry before it reached the tables.
    ParsingNotice(SessionImportNoticeKind),
    Failed(String),
}

/// Every 0-based action slot, for fast distribution counters.
pub(in crate::features) const ACTION_SLOTS: usize = 4;

pub(in crate::features) fn action_slot(action: ImportAction) -> usize {
    match action {
        ImportAction::Create => 0,
        ImportAction::Merge => 1,
        ImportAction::Replace => 2,
        ImportAction::Skip => 3,
    }
}

/// Same slots for credentials, where pointing at a stored record counts as a
/// create because nothing is written for it.
pub(in crate::features) fn credential_action_slot(action: &CredentialAction) -> usize {
    match action {
        CredentialAction::Create | CredentialAction::Reuse(_) => 0,
        CredentialAction::Merge(_) => 1,
        CredentialAction::Replace(_) => 2,
        CredentialAction::Skip => 3,
    }
}

#[derive(Clone)]
struct Snapshot {
    plan: ImportPlan,
    /// Sources without accounts or credentials still record undo steps, so a
    /// session-only import can be taken back too.
    credentials: Option<CredentialPlan>,
    session_origins: Vec<DecisionOrigin>,
    credential_origins: Vec<DecisionOrigin>,
    /// Autofill credentials the user switched off, so a batch "do not import"
    /// can be taken back like any other decision.
    autofill_skipped: BTreeSet<usize>,
}

/// The whole wizard session.
pub(in crate::features) struct ImportWizard {
    pub draft: SourceDraft,
    pub report: Option<ConnectionImportSourceReport>,
    pub notices: Vec<SessionImportNotice>,
    pub incomplete: usize,
    prepared: Option<PreparedSessionImport>,
    plan: Option<ImportPlan>,
    credentials: Option<CredentialPlan>,
    expected: Option<CatalogFingerprint>,
    /// Folded name and username of the stored credentials, so the credential
    /// step can flag the imported ones that already exist.
    existing_credentials: Vec<(String, String)>,
    session_origins: Vec<DecisionOrigin>,
    credential_origins: Vec<DecisionOrigin>,
    pub step: WizardStep,
    pub phase: WizardPhase,
    pub filter: WizardFilter,
    pub bulk_scope: BulkScope,
    pub query: String,
    pub rule_profile: RuleProfile,
    pub progress: ImportProgress,
    /// Result page filters: the card (destination) and the outcome chip. Both are
    /// cleared by clicking the active one again.
    pub result_bucket: Option<ResultBucket>,
    pub result_outcome: Option<WizardOutcomeKind>,
    pub parse_error: Option<String>,
    /// Feedback of the last copy/export on the result page, shown inside the
    /// wizard window instead of only in the main window's status bar.
    pub report_feedback: Option<String>,
    /// Set when the parser rejected a password, so the field turns red instead
    /// of showing a generic failure.
    pub password_rejected: bool,
    /// Autofill credentials the user switched off, by their position in
    /// `prepared.credentials`. They are dropped from the commit input.
    autofill_skipped: BTreeSet<usize>,
    outcomes: Vec<ImportOutcome>,
    /// Autofill credentials the last commit wrote next to the accounts.
    selection: BTreeSet<usize>,
    credential_selection: BTreeSet<usize>,
    session_rows: Option<Vec<WizardSessionRow>>,
    credential_rows: Option<Vec<WizardCredentialRow>>,
    autofill_rows: Option<Vec<WizardAutofillRow>>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
}

impl std::fmt::Debug for ImportWizard {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ImportWizard")
            .field("source", &self.draft.source)
            .field("step", &self.step)
            .field("phase", &self.phase)
            .field("sessions", &self.session_count())
            .field("accounts", &self.account_count())
            .field("ssh_keys", &self.ssh_key_count())
            .finish()
    }
}

impl ImportWizard {
    /// A wizard that has not parsed anything yet: step 1 holds only the draft.
    pub(in crate::features) fn draft() -> Self {
        Self {
            draft: SourceDraft::default(),
            report: None,
            notices: Vec::new(),
            incomplete: 0,
            prepared: None,
            plan: None,
            credentials: None,
            expected: None,
            existing_credentials: Vec::new(),
            session_origins: Vec::new(),
            credential_origins: Vec::new(),
            step: WizardStep::Source,
            phase: WizardPhase::Idle,
            filter: WizardFilter::All,
            bulk_scope: BulkScope::Filtered,
            query: String::new(),
            rule_profile: RuleProfile::Strict,
            progress: ImportProgress {
                phase: ImportProgressPhase::Preparing,
                done: 0,
                total: 0,
            },
            result_bucket: None,
            result_outcome: None,
            parse_error: None,
            report_feedback: None,
            password_rejected: false,
            autofill_skipped: BTreeSet::new(),
            outcomes: Vec::new(),
            selection: BTreeSet::new(),
            credential_selection: BTreeSet::new(),
            session_rows: None,
            credential_rows: None,
            autofill_rows: None,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    // A parsed wizard, used by tests and by callers that already have plans.
    // ---- step 1: draft -------------------------------------------------

    pub(in crate::features) fn select_source(&mut self, source: ConnectionImportSource) {
        if self.draft.source == Some(source) {
            return;
        }
        self.draft.reset(source);
        self.parse_error = None;
        self.password_rejected = false;
    }

    pub(in crate::features) fn set_slot(&mut self, slot: WizardSlot, path: PathBuf) {
        self.draft.set_slot_path(slot, path);
        self.parse_error = None;
    }

    pub(in crate::features) fn clear_slot(&mut self, slot: WizardSlot) -> bool {
        self.parse_error = None;
        self.draft.clear_slot(slot)
    }

    pub(in crate::features) fn set_termius_auto(&mut self, automatic: bool) {
        self.draft.termius_auto = automatic;
        if automatic {
            self.draft.session_path = None;
        }
        self.parse_error = None;
    }

    pub(in crate::features) fn set_skip_encrypted_credentials(&mut self, skip: bool) {
        self.draft.skip_encrypted_credentials = skip;
    }

    /// Whether the parsed draft can be handed to the background parser.
    pub(in crate::features) fn missing_requirement(
        &self,
        has_backup_password: bool,
    ) -> Option<MissingRequirement> {
        match self.draft.missing() {
            Some(MissingRequirement::MasterPassword) if has_backup_password => None,
            Some(MissingRequirement::MasterPassword) => Some(MissingRequirement::MasterPassword),
            other => other,
        }
    }

    pub(in crate::features) fn can_parse(&self, has_backup_password: bool) -> bool {
        self.missing_requirement(has_backup_password).is_none()
    }

    pub(in crate::features) fn begin_parse(&mut self) -> bool {
        if !matches!(
            self.phase,
            WizardPhase::Idle | WizardPhase::Failed(_) | WizardPhase::Deciding
        ) {
            return false;
        }
        self.phase = WizardPhase::Parsing;
        self.parse_error = None;
        self.password_rejected = false;
        true
    }

    /// Attach a finished parse and move to the session table.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::features) fn attach_parsed(
        &mut self,
        prepared: PreparedSessionImport,
        plan: ImportPlan,
        credentials: CredentialPlan,
        expected: CatalogFingerprint,
        existing_credentials: Vec<(String, String)>,
        report: Option<ConnectionImportSourceReport>,
        incomplete: usize,
    ) {
        self.notices = prepared.notices.clone();
        self.incomplete = incomplete;
        self.report = report;
        self.existing_credentials = existing_credentials;
        self.session_origins = vec![DecisionOrigin::Default; plan.entries.len()];
        self.credential_origins = vec![DecisionOrigin::Default; credentials.entries.len()];
        self.prepared = Some(prepared);
        self.plan = Some(plan);
        self.credentials = Some(credentials);
        self.expected = Some(expected);
        self.phase = WizardPhase::Deciding;
        self.step = WizardStep::Sessions;
        self.filter = WizardFilter::All;
        self.query.clear();
        self.selection.clear();
        self.credential_selection.clear();
        self.autofill_skipped.clear();
        self.undo.clear();
        self.redo.clear();
        self.apply_rule_profile_values();
        // Duplicates are left out by default, and the terminal credentials are
        // no exception: the ones a stored record already covers start switched
        // off with the rest of the duplicates.
        self.autofill_skipped = self.default_autofill_skips();
        self.invalidate();
    }

    pub(in crate::features) fn fail_parse(&mut self, message: String, password_rejected: bool) {
        self.phase = WizardPhase::Idle;
        self.step = WizardStep::Source;
        self.parse_error = Some(message);
        self.password_rejected = password_rejected;
        if password_rejected {
            self.draft.master_password_required = true;
        }
    }

    pub(in crate::features) fn cancel_parse(&mut self) {
        if matches!(self.phase, WizardPhase::Parsing) {
            self.phase = WizardPhase::Idle;
        }
    }

    // ---- shared projections -------------------------------------------

    pub(in crate::features) fn session_count(&self) -> usize {
        self.plan.as_ref().map_or(0, |plan| plan.entries.len())
    }

    pub(in crate::features) fn account_count(&self) -> usize {
        self.prepared
            .as_ref()
            .map_or(0, |prepared| prepared.passwords.len())
    }

    pub(in crate::features) fn ssh_key_count(&self) -> usize {
        self.prepared
            .as_ref()
            .map_or(0, |prepared| prepared.ssh_keys.len())
    }

    /// Autofill credentials the source defined next to its accounts. They are
    /// written with the account they follow, so they are not planned as rows.
    pub(in crate::features) fn autofill_credential_count(&self) -> usize {
        self.prepared
            .as_ref()
            .map_or(0, |prepared| prepared.credentials.len())
    }

    pub(in crate::features) fn session_rows(&mut self) -> &[WizardSessionRow] {
        if self.session_rows.is_none() {
            self.session_rows = Some(self.build_session_rows());
        }
        self.session_rows.as_deref().unwrap_or(&[])
    }

    fn build_session_rows(&self) -> Vec<WizardSessionRow> {
        let (Some(prepared), Some(plan)) = (self.prepared.as_ref(), self.plan.as_ref()) else {
            return Vec::new();
        };
        plan.entries
            .iter()
            .enumerate()
            .map(|(entry_index, entry)| {
                let connection = prepared.connections.get(entry_index);
                let name = connection
                    .map(|connection| connection.name.clone())
                    .unwrap_or_else(|| entry.identity.endpoint.clone());
                let group = connection
                    .and_then(|connection| connection.group_path.as_ref())
                    .map(|segments| segments.join(" / "))
                    .unwrap_or_default();
                let candidate = entry.primary();
                WizardSessionRow {
                    entry_index,
                    name,
                    endpoint: entry.identity.endpoint.clone(),
                    kind: entry.identity.kind.to_string(),
                    group,
                    existing_name: candidate.map(|candidate| candidate.existing_name.clone()),
                    differing: candidate.map_or(0, |candidate| candidate.differing_fields.len()),
                    confidence: entry.confidence(),
                    action: entry.action,
                    origin: self
                        .session_origins
                        .get(entry_index)
                        .copied()
                        .unwrap_or_default(),
                }
            })
            .collect()
    }

    pub(in crate::features) fn credential_rows(&mut self) -> &[WizardCredentialRow] {
        if self.credential_rows.is_none() {
            self.credential_rows = Some(self.build_credential_rows());
        }
        self.credential_rows.as_deref().unwrap_or(&[])
    }

    fn build_credential_rows(&self) -> Vec<WizardCredentialRow> {
        let (Some(prepared), Some(credentials)) =
            (self.prepared.as_ref(), self.credentials.as_ref())
        else {
            return Vec::new();
        };
        credentials
            .entries
            .iter()
            .enumerate()
            .map(|(entry_index, entry)| {
                let (name, username, has_password) = match entry.kind {
                    CredentialKind::Account => prepared
                        .passwords
                        .get(entry.index)
                        .map(|account| {
                            (
                                account.name.clone(),
                                Some(account.username.clone()),
                                account.password.is_some(),
                            )
                        })
                        .unwrap_or_else(|| (entry.identity.name.clone(), None, false)),
                    CredentialKind::SshKey => prepared
                        .ssh_keys
                        .get(entry.index)
                        .map(|key| (key.name.clone(), None, false))
                        .unwrap_or_else(|| (entry.identity.name.clone(), None, false)),
                };
                WizardCredentialRow {
                    kind: entry.kind,
                    index: entry.index,
                    entry_index,
                    name,
                    username,
                    has_password,
                    existing_id: entry
                        .primary()
                        .map(|candidate| candidate.existing.id.clone()),
                    existing_name: entry
                        .primary()
                        .map(|candidate| candidate.existing.name.clone()),
                    confidence: entry.confidence(),
                    action: entry.action.clone(),
                    origin: self
                        .credential_origins
                        .get(entry_index)
                        .copied()
                        .unwrap_or_default(),
                }
            })
            .collect()
    }

    /// Autofill credentials of this import, each tied to the account it follows.
    /// Autofill credentials a stored record already covers. They are the
    /// duplicate rows of this step, so they start switched off: the import only
    /// writes what is new unless the user turns one back on.
    fn default_autofill_skips(&self) -> BTreeSet<usize> {
        self.build_autofill_rows()
            .into_iter()
            .filter(|row| row.duplicate_of.is_some())
            .map(|row| row.index)
            .collect()
    }

    pub(in crate::features) fn autofill_rows(&mut self) -> &[WizardAutofillRow] {
        if self.autofill_rows.is_none() {
            self.autofill_rows = Some(self.build_autofill_rows());
        }
        self.autofill_rows.as_deref().unwrap_or(&[])
    }

    fn build_autofill_rows(&self) -> Vec<WizardAutofillRow> {
        let (Some(prepared), Some(credentials)) =
            (self.prepared.as_ref(), self.credentials.as_ref())
        else {
            return Vec::new();
        };
        prepared
            .credentials
            .iter()
            .enumerate()
            .map(|(index, credential)| {
                let account_index = credential.account_id.as_deref().and_then(|id| {
                    prepared
                        .passwords
                        .iter()
                        .position(|password| password.id == id)
                });
                let entry = account_index
                    .and_then(|index| credentials.entry(CredentialKind::Account, index));
                let account_action = entry
                    .map(|entry| entry.action.clone())
                    .unwrap_or(CredentialAction::Create);
                // Merge, replace, reuse and a skip that still has a stored
                // duplicate all point the credential at that stored account.
                let existing_name = match &account_action {
                    CredentialAction::Create => None,
                    CredentialAction::Skip => entry
                        .and_then(|entry| entry.primary())
                        .map(|candidate| candidate.existing.name.clone()),
                    CredentialAction::Reuse(existing)
                    | CredentialAction::Merge(existing)
                    | CredentialAction::Replace(existing) => Some(existing.name.clone()),
                };
                let source_account = account_index.and_then(|index| prepared.passwords.get(index));
                // Linking is an authorization, not a convenience: the credential
                // only rides along with an account when it carries that
                // account's exact username and password itself. A credential
                // that merely points at an account is written standalone with
                // that account's login filled in.
                let matches = source_account
                    .is_some_and(|account| credential_login_matches_account(credential, account));
                let linked_name = match (&account_action, matches) {
                    (CredentialAction::Skip, _) | (_, false) => None,
                    (CredentialAction::Create, true) => {
                        source_account.map(|account| account.name.clone())
                    }
                    (_, true) => existing_name
                        .clone()
                        .or_else(|| source_account.map(|account| account.name.clone())),
                };
                let standalone = linked_name.is_none();
                let account_name = linked_name
                    .or_else(|| source_account.map(|password| password.name.clone()))
                    .unwrap_or_else(|| credential.name.clone());
                // Credentials bypass the plan, so the stored names are compared
                // here: a match means the commit will keep the stored record.
                let (username, duplicate_of) =
                    self.autofill_login_and_duplicate(credential, source_account);
                WizardAutofillRow {
                    index,
                    name: credential.name.clone(),
                    account_name,
                    standalone,
                    username: (!username.trim().is_empty()).then_some(username),
                    has_password: credential.password.is_some()
                        || source_account.is_some_and(|account| account.password.is_some()),
                    skipped: self.autofill_skipped.contains(&index),
                    duplicate_of,
                    username_prompt_regex: credential.username_prompt_regex.clone(),
                    password_prompt_regex: credential.password_prompt_regex.clone(),
                }
            })
            .collect()
    }

    /// Login a credential row shows, and the stored credential it duplicates.
    ///
    /// A credential carrying its own login shows it; one that only points at an
    /// account borrows that account's username, which is the same rule the store
    /// applies when it decides to keep a stored credential as it is.
    fn autofill_login_and_duplicate(
        &self,
        credential: &SavedCredential,
        source_account: Option<&SavedPassword>,
    ) -> (String, Option<String>) {
        let username = Some(credential.username.clone())
            .filter(|username| !username.trim().is_empty())
            .or_else(|| {
                source_account
                    .map(|password| password.username.clone())
                    .filter(|username| !username.trim().is_empty())
            })
            .unwrap_or_default();
        let (name_key, username_key) = (
            credential.name.trim().to_lowercase(),
            username.trim().to_lowercase(),
        );
        let duplicate_of = self
            .existing_credentials
            .iter()
            .any(|(name, user)| *name == name_key && *user == username_key)
            .then(|| credential.name.clone());
        (username, duplicate_of)
    }

    /// Accounts this import decides on step 3.
    pub(in crate::features) fn has_accounts(&self) -> bool {
        self.credentials.as_ref().is_some_and(|credentials| {
            credentials
                .entries
                .iter()
                .any(|entry| entry.kind == CredentialKind::Account)
        })
    }

    /// Everything step 4 decides: SSH keys, which are planned like accounts,
    /// plus the terminal autofill credentials that follow an account.
    pub(in crate::features) fn has_credential_entries(&self) -> bool {
        let planned = self.credentials.as_ref().is_some_and(|credentials| {
            credentials
                .entries
                .iter()
                .any(|entry| entry.kind != CredentialKind::Account)
        });
        planned || self.autofill_credential_count() > 0
    }

    /// Entry count of one half of the plan, for the step's own counters.
    pub(in crate::features) fn credential_entry_count_in(
        &self,
        section: CredentialSection,
    ) -> usize {
        self.credentials.as_ref().map_or(0, |credentials| {
            credentials
                .entries
                .iter()
                .filter(|entry| section.matches(entry.kind))
                .count()
        })
    }

    pub(in crate::features) fn credential_entry_count(&self) -> usize {
        self.credentials
            .as_ref()
            .map_or(0, |credentials| credentials.entries.len())
    }

    /// Duplicates of one step's half of the plan.
    pub(in crate::features) fn duplicate_credentials_in(
        &self,
        section: CredentialSection,
    ) -> usize {
        self.credentials.as_ref().map_or(0, |credentials| {
            credentials
                .entries
                .iter()
                .filter(|entry| section.matches(entry.kind) && entry.action.is_duplicate())
                .count()
        })
    }

    pub(in crate::features) fn session_undecided_count(&mut self) -> usize {
        let rows = self.session_rows().to_vec();
        rows.iter().filter(|row| row.is_undecided()).count()
    }

    pub(in crate::features) fn credential_undecided_count(&mut self) -> usize {
        let rows = self.credential_rows().to_vec();
        rows.iter().filter(|row| row.is_undecided()).count()
    }

    /// Undecided rows of one step, so the footer never blames step 3 for a
    /// pending key on step 4.
    pub(in crate::features) fn credential_undecided_count_in(
        &mut self,
        section: CredentialSection,
    ) -> usize {
        let rows = self.credential_rows().to_vec();
        rows.iter()
            .filter(|row| section.matches(row.kind) && row.is_undecided())
            .count()
    }

    pub(in crate::features) fn duplicate_sessions(&self) -> usize {
        self.plan
            .as_ref()
            .map_or(0, |plan| plan.duplicate_entry_count())
    }

    /// Suspect rows nobody looked at yet, in both tables.
    pub(in crate::features) fn pending_decisions(&mut self) -> usize {
        let sessions = self
            .session_rows()
            .iter()
            .filter(|row| row.is_undecided())
            .count();
        sessions
            + self
                .credential_rows()
                .iter()
                .filter(|row| row.is_undecided())
                .count()
    }

    /// `[create, merge, replace, skip]` over the current session plan.
    pub(in crate::features) fn session_action_counts(&self) -> [usize; ACTION_SLOTS] {
        let mut counts = [0usize; ACTION_SLOTS];
        if let Some(plan) = self.plan.as_ref() {
            for entry in &plan.entries {
                counts[action_slot(entry.action)] += 1;
            }
        }
        counts
    }

    pub(in crate::features) fn credential_action_counts(&self) -> [usize; ACTION_SLOTS] {
        let mut counts = [0usize; ACTION_SLOTS];
        if let Some(credentials) = self.credentials.as_ref() {
            for entry in &credentials.entries {
                counts[credential_action_slot(&entry.action)] += 1;
            }
        }
        counts
    }

    /// Outcome counts of one step's half of the plan.
    pub(in crate::features) fn credential_action_counts_in(
        &self,
        section: CredentialSection,
    ) -> [usize; ACTION_SLOTS] {
        let mut counts = [0usize; ACTION_SLOTS];
        if let Some(credentials) = self.credentials.as_ref() {
            for entry in credentials
                .entries
                .iter()
                .filter(|entry| section.matches(entry.kind))
            {
                counts[credential_action_slot(&entry.action)] += 1;
            }
        }
        counts
    }

    /// `(entries, duplicates, [create, merge, replace, skip])` for one kind, so
    /// a summary can report accounts and SSH keys separately instead of hiding
    /// both behind one credential number.
    pub(in crate::features) fn credential_kind_summary(
        &self,
        kind: CredentialKind,
    ) -> (usize, usize, [usize; ACTION_SLOTS]) {
        let mut counts = [0usize; ACTION_SLOTS];
        let (mut total, mut duplicates) = (0usize, 0usize);
        if let Some(credentials) = self.credentials.as_ref() {
            for entry in credentials
                .entries
                .iter()
                .filter(|entry| entry.kind == kind)
            {
                total += 1;
                // Same split as the session summary: duplicates are counted by
                // the candidate found in the store, so skipping a brand-new
                // record never turns it into a duplicate.
                if !entry.candidates.is_empty() {
                    duplicates += 1;
                }
                counts[credential_action_slot(&entry.action)] += 1;
            }
        }
        (total, duplicates, counts)
    }

    // ---- filtering -----------------------------------------------------

    pub(in crate::features) fn set_filter(&mut self, filter: WizardFilter) {
        if self.filter == filter {
            return;
        }
        self.filter = filter;
        self.invalidate();
    }

    pub(in crate::features) fn set_query(&mut self, query: String) {
        if self.query == query {
            return;
        }
        self.query = query;
        self.invalidate();
    }

    /// Free-text filter over the visible cells of a row. Every field is
    /// lowercased and compared by substring, so one query can reach a name, an
    /// address, a group and a protocol ("ssh", "telnet", ...) at once.
    fn matches_query(fields: &[&str], needle: &str) -> bool {
        let needle = needle.trim().to_lowercase();
        if needle.is_empty() {
            return true;
        }
        fields
            .iter()
            .any(|field| field.to_lowercase().contains(&needle))
    }

    fn session_visible(&self, row: &WizardSessionRow) -> bool {
        session_row_matches_filter(row, self.filter)
            && Self::matches_query(
                &[&row.name, &row.endpoint, &row.group, &row.kind],
                self.query.as_str(),
            )
    }

    fn credential_visible(&self, row: &WizardCredentialRow) -> bool {
        credential_row_matches_filter(row, self.filter)
            && Self::matches_query(
                &[
                    &row.name,
                    row.username.as_deref().unwrap_or_default(),
                    row.kind.label(),
                ],
                self.query.as_str(),
            )
    }

    /// Autofill credentials answer the same filter as planned rows. Nothing
    /// about them is a guess, so they are never suspect nor undecided; they know
    /// whether a stored credential already covers them, which is exactly what
    /// "重复" and "新建" ask.
    pub(in crate::features) fn autofill_visible(&self, row: &WizardAutofillRow) -> bool {
        autofill_row_matches_filter(row, self.filter)
            && Self::matches_query(&[&row.name, &row.account_name], self.query.as_str())
    }

    /// The session side of the same question.
    pub(in crate::features) fn session_filter_can_match(&mut self, filter: WizardFilter) -> bool {
        if filter == WizardFilter::All {
            return true;
        }
        let rows = self.session_rows().to_vec();
        rows.iter()
            .any(|row| session_row_matches_filter(row, filter))
    }

    /// Whether a filter toggle can match anything in this step at all. A toggle
    /// that can only ever empty the table is a dead end, so the step leaves it
    /// out instead of letting a click wipe the table.
    pub(in crate::features) fn credential_filter_can_match(
        &mut self,
        section: CredentialSection,
        filter: WizardFilter,
    ) -> bool {
        // "All" is the way back to a full list, so it is offered even when this
        // step has nothing to show yet.
        if filter == WizardFilter::All {
            return true;
        }
        let rows = self.credential_rows().to_vec();
        if rows
            .iter()
            .any(|row| section.matches(row.kind) && credential_row_matches_filter(row, filter))
        {
            return true;
        }
        section == CredentialSection::Credentials
            && self
                .autofill_rows()
                .iter()
                .any(|row| autofill_row_matches_filter(row, filter))
    }

    /// Indices into `session_rows()` that survive the filter and the query.
    pub(in crate::features) fn visible_session_rows(&mut self) -> Vec<usize> {
        let rows = self.session_rows().to_vec();
        rows.iter()
            .enumerate()
            .filter(|(_, row)| self.session_visible(row))
            .map(|(index, _)| index)
            .collect()
    }

    pub(in crate::features) fn visible_credential_rows(&mut self) -> Vec<usize> {
        let rows = self.credential_rows().to_vec();
        rows.iter()
            .enumerate()
            .filter(|(_, row)| self.credential_visible(row))
            .map(|(index, _)| index)
            .collect()
    }

    /// Visible rows of one step only: the account step never lists keys, and the
    /// credential step never lists accounts.
    pub(in crate::features) fn visible_credential_rows_in(
        &mut self,
        section: CredentialSection,
    ) -> Vec<usize> {
        let rows = self.credential_rows().to_vec();
        rows.iter()
            .enumerate()
            .filter(|(_, row)| section.matches(row.kind) && self.credential_visible(row))
            .map(|(index, _)| index)
            .collect()
    }

    /// Switch one autofill credential off (or back on). The credential keeps
    /// following its account; this only says whether it is written at all.
    pub(in crate::features) fn set_autofill_skipped(
        &mut self,
        index: usize,
        skipped: bool,
    ) -> bool {
        if !self.is_editable() || index >= self.autofill_credential_count() {
            return false;
        }
        if self.autofill_skipped.contains(&index) == skipped {
            return false;
        }
        self.push_undo();
        if skipped {
            self.autofill_skipped.insert(index);
        } else {
            self.autofill_skipped.remove(&index);
        }
        self.invalidate();
        true
    }

    /// Switch a whole batch of autofill credentials on or off. The header
    /// checkbox is one action to the user, so it has to be one undo step and one
    /// repaint instead of one per row.
    pub(in crate::features) fn set_autofill_skipped_bulk(
        &mut self,
        indices: &[usize],
        skipped: bool,
    ) -> bool {
        if !self.is_editable() {
            return false;
        }
        let count = self.autofill_credential_count();
        let changed: Vec<usize> = indices
            .iter()
            .copied()
            .filter(|index| *index < count)
            .filter(|index| self.autofill_skipped.contains(index) != skipped)
            .collect();
        if changed.is_empty() {
            return false;
        }
        self.push_undo();
        for index in changed {
            if skipped {
                self.autofill_skipped.insert(index);
            } else {
                self.autofill_skipped.remove(&index);
            }
        }
        self.invalidate();
        true
    }

    pub(in crate::features) fn select_all_visible(&mut self, credential: bool) {
        if !self.is_editable() {
            return;
        }
        if credential {
            let visible = self.visible_credential_rows();
            let rows = self.credential_rows.clone().unwrap_or_default();
            for index in visible {
                self.credential_selection.insert(rows[index].entry_index);
            }
        } else {
            let visible = self.visible_session_rows();
            let rows = self.session_rows.clone().unwrap_or_default();
            for index in visible {
                self.selection.insert(rows[index].entry_index);
            }
        }
    }

    /// Tick every visible row of one step. The two steps share one selection set
    /// only so a decision survives a walk between them; each step still ticks
    /// exactly its own rows.
    pub(in crate::features) fn select_all_visible_in(&mut self, section: CredentialSection) {
        if !self.is_editable() {
            return;
        }
        let visible = self.visible_credential_rows_in(section);
        let rows = self.credential_rows.clone().unwrap_or_default();
        for index in visible {
            if let Some(row) = rows.get(index) {
                self.credential_selection.insert(row.entry_index);
            }
        }
    }

    /// Clear the ticks of one table. The two steps keep separate selections, so
    /// clearing one must not disturb the other.
    pub(in crate::features) fn clear_selection(&mut self, credential: bool) {
        if credential {
            self.credential_selection.clear();
        } else {
            self.selection.clear();
        }
    }

    /// Clear only the ticks of one step.
    pub(in crate::features) fn clear_selection_in(&mut self, section: CredentialSection) {
        let rows = self.credential_rows().to_vec();
        let owned: Vec<usize> = rows
            .iter()
            .filter(|row| section.matches(row.kind))
            .map(|row| row.entry_index)
            .collect();
        for entry_index in owned {
            self.credential_selection.remove(&entry_index);
        }
    }

    /// Ticked rows of one step, so the "已选" scope of step 4 never counts an
    /// account ticked on step 3.
    pub(in crate::features) fn selected_credentials_in(
        &mut self,
        section: CredentialSection,
    ) -> usize {
        let rows = self.credential_rows().to_vec();
        rows.iter()
            .filter(|row| {
                section.matches(row.kind) && self.credential_selection.contains(&row.entry_index)
            })
            .count()
    }

    pub(in crate::features) fn selected_sessions(&self) -> usize {
        self.selection.len()
    }

    pub(in crate::features) fn selected_credentials(&self) -> usize {
        self.credential_selection.len()
    }

    pub(in crate::features) fn toggle_session_selection(&mut self, entry_index: usize) {
        if !self.is_editable() {
            return;
        }
        if !self.selection.remove(&entry_index) {
            self.selection.insert(entry_index);
        }
    }

    pub(in crate::features) fn toggle_credential_selection(&mut self, entry_index: usize) {
        if !self.is_editable() {
            return;
        }
        if !self.credential_selection.remove(&entry_index) {
            self.credential_selection.insert(entry_index);
        }
    }

    pub(in crate::features) fn is_session_selected(&self, entry_index: usize) -> bool {
        self.selection.contains(&entry_index)
    }

    pub(in crate::features) fn is_credential_selected(&self, entry_index: usize) -> bool {
        self.credential_selection.contains(&entry_index)
    }

    // ---- decisions -----------------------------------------------------

    fn push_undo(&mut self) {
        if let Some(snapshot) = self.snapshot() {
            self.push_undo_snapshot(snapshot);
        }
    }

    fn push_undo_snapshot(&mut self, snapshot: Snapshot) {
        self.undo.push(snapshot);
        if self.undo.len() > 20 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub(in crate::features) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub(in crate::features) fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub(in crate::features) fn undo(&mut self) -> bool {
        if !self.is_editable() {
            return false;
        }
        let Some(snapshot) = self.undo.pop() else {
            return false;
        };
        let current = self.snapshot();
        if let Some(current) = current {
            self.redo.push(current);
        }
        self.restore(snapshot);
        true
    }

    pub(in crate::features) fn redo(&mut self) -> bool {
        if !self.is_editable() {
            return false;
        }
        let Some(snapshot) = self.redo.pop() else {
            return false;
        };
        let current = self.snapshot();
        if let Some(current) = current {
            self.undo.push(current);
        }
        self.restore(snapshot);
        true
    }

    fn snapshot(&self) -> Option<Snapshot> {
        Some(Snapshot {
            plan: self.plan.clone()?,
            credentials: self.credentials.clone(),
            session_origins: self.session_origins.clone(),
            credential_origins: self.credential_origins.clone(),
            autofill_skipped: self.autofill_skipped.clone(),
        })
    }

    fn restore(&mut self, snapshot: Snapshot) {
        self.plan = Some(snapshot.plan);
        self.credentials = snapshot.credentials;
        self.session_origins = snapshot.session_origins;
        self.credential_origins = snapshot.credential_origins;
        self.autofill_skipped = snapshot.autofill_skipped;
        self.invalidate();
    }

    fn invalidate(&mut self) {
        self.session_rows = None;
        self.credential_rows = None;
        self.autofill_rows = None;
    }

    /// Rule defaults for the active profile, applied to untouched rows.
    fn apply_rule_profile_values(&mut self) {
        let loose = self.rule_profile == RuleProfile::Loose;
        if let Some(plan) = self.plan.as_mut() {
            for (index, entry) in plan.entries.iter_mut().enumerate() {
                if self
                    .session_origins
                    .get(index)
                    .is_some_and(|origin| *origin != DecisionOrigin::Default)
                {
                    continue;
                }
                entry.action = session_rule_action(entry.confidence(), loose);
            }
        }
        if let Some(credentials) = self.credentials.as_mut() {
            for (index, entry) in credentials.entries.iter_mut().enumerate() {
                if self
                    .credential_origins
                    .get(index)
                    .is_some_and(|origin| *origin != DecisionOrigin::Default)
                {
                    continue;
                }
                let Some(primary) = entry.primary() else {
                    entry.action = CredentialAction::Create;
                    continue;
                };
                let existing = primary.existing.clone();
                entry.action = credential_rule_action(Some(primary.confidence), existing, loose);
            }
        }
    }

    /// Switch the default-action template. The wizard no longer exposes the
    /// strict/loose chips, so this stays a state-level entry point that the
    /// tests drive; the plan keeps reading `rule_profile` either way.
    #[allow(dead_code)]
    pub(in crate::features) fn set_rule_profile(&mut self, profile: RuleProfile) {
        if self.rule_profile == profile || !self.is_editable() {
            return;
        }
        self.push_undo();
        self.rule_profile = profile;
        self.apply_rule_profile_values();
        self.invalidate();
    }

    pub(in crate::features) fn set_session_action(
        &mut self,
        entry_index: usize,
        action: ImportAction,
    ) -> bool {
        if !self.is_editable() {
            return false;
        }
        let Some(plan) = self.plan.as_ref() else {
            return false;
        };
        // Landing on the action a row already carries changes nothing, so it
        // must not leave an undo step behind.
        if plan
            .entries
            .iter()
            .find(|entry| entry.index == entry_index)
            .is_some_and(|entry| entry.action == action)
        {
            return false;
        }
        let before = self.snapshot();
        let Some(plan) = self.plan.as_mut() else {
            return false;
        };
        if !plan.set_entry(entry_index, action) {
            return false;
        }
        if let Some(origin) = self.session_origins.get_mut(entry_index) {
            *origin = DecisionOrigin::Manual;
        }
        if let Some(before) = before {
            self.push_undo_snapshot(before);
        }
        self.invalidate();
        true
    }

    pub(in crate::features) fn set_credential_action(
        &mut self,
        kind: CredentialKind,
        index: usize,
        action: CredentialAction,
    ) -> bool {
        if !self.is_editable() {
            return false;
        }
        let rebound = {
            let Some(credentials) = self.credentials.as_ref() else {
                return false;
            };
            let Some(entry) = credentials.entry(kind, index) else {
                return false;
            };
            let Some(primary) = entry.primary() else {
                return false;
            };
            let rebound = rebind(action, primary);
            if entry.action == rebound {
                return false;
            }
            rebound
        };
        let before = self.snapshot();
        let Some(credentials) = self.credentials.as_mut() else {
            return false;
        };
        if !credentials.set_entry(kind, index, rebound) {
            return false;
        }
        if let Some(position) = self.credentials.as_ref().and_then(|credentials| {
            credentials
                .entries
                .iter()
                .position(|entry| entry.kind == kind && entry.index == index)
        }) && let Some(origin) = self.credential_origins.get_mut(position)
        {
            *origin = DecisionOrigin::Manual;
        }
        if let Some(before) = before {
            self.push_undo_snapshot(before);
        }
        self.invalidate();
        true
    }

    fn session_scope(&mut self, scope: BulkScope) -> Vec<usize> {
        match scope {
            BulkScope::All => (0..self.session_count()).collect(),
            BulkScope::Filtered => self
                .visible_session_rows()
                .into_iter()
                .map(|index| {
                    self.session_rows
                        .as_ref()
                        .and_then(|rows| rows.get(index))
                        .map_or(index, |row| row.entry_index)
                })
                .collect(),
            BulkScope::Selected => self.selection.iter().copied().collect(),
            BulkScope::Undecided => {
                let rows = self.session_rows().to_vec();
                rows.iter()
                    .filter(|row| row.is_undecided())
                    .map(|row| row.entry_index)
                    .collect()
            }
        }
    }

    /// Positions in `CredentialPlan::entries` the scope covers. `section` limits
    /// the scope to one step's rows; `None` means the whole plan.
    /// Autofill credentials answering one bulk scope. They never carry a
    /// duplicate decision of their own, so only their write/skip state is in
    /// play here and "undecided" can never match one.
    fn autofill_scope(
        &mut self,
        section: Option<CredentialSection>,
        scope: BulkScope,
    ) -> Vec<usize> {
        if section.is_some_and(|section| section != CredentialSection::Credentials) {
            return Vec::new();
        }
        let rows = self.autofill_rows().to_vec();
        match scope {
            BulkScope::All => rows.iter().map(|row| row.index).collect(),
            BulkScope::Filtered => rows
                .iter()
                .filter(|row| self.autofill_visible(row))
                .map(|row| row.index)
                .collect::<Vec<_>>(),
            // "Selected" means the rows the import will write, which for these
            // credentials is exactly the ones not switched off.
            BulkScope::Selected => rows
                .iter()
                .filter(|row| !row.skipped)
                .map(|row| row.index)
                .collect(),
            BulkScope::Undecided => Vec::new(),
        }
    }

    fn credential_scope_in(
        &mut self,
        section: Option<CredentialSection>,
        scope: BulkScope,
    ) -> Vec<usize> {
        let entries = self.credentials.as_ref().map_or(0, |c| c.entries.len());
        let in_section = |wizard: &ImportWizard, position: usize| match section {
            Some(section) => wizard
                .credentials
                .as_ref()
                .and_then(|credentials| credentials.entries.get(position))
                .is_some_and(|entry| section.matches(entry.kind)),
            None => true,
        };
        match scope {
            BulkScope::All => (0..entries).filter(|&p| in_section(self, p)).collect(),
            BulkScope::Filtered => {
                let visible = match section {
                    Some(section) => self.visible_credential_rows_in(section),
                    None => self.visible_credential_rows(),
                };
                visible
                    .into_iter()
                    .map(|index| {
                        self.credential_rows
                            .as_ref()
                            .and_then(|rows| rows.get(index))
                            .map_or(index, |row| row.entry_index)
                    })
                    .collect()
            }
            BulkScope::Selected => self
                .credential_selection
                .iter()
                .copied()
                .filter(|&p| in_section(self, p))
                .collect(),
            BulkScope::Undecided => {
                let rows = self.credential_rows().to_vec();
                rows.iter()
                    .filter(|row| row.is_undecided())
                    .filter(|row| section.is_none_or(|section| section.matches(row.kind)))
                    .map(|row| row.entry_index)
                    .collect()
            }
        }
    }

    /// Apply one action to every session entry in `scope`.
    pub(in crate::features) fn apply_session_bulk(
        &mut self,
        scope: BulkScope,
        action: ImportAction,
    ) -> usize {
        if !self.is_editable() {
            return 0;
        }
        let indices = self.session_scope(scope);
        if indices.is_empty() {
            return 0;
        }
        self.push_undo();
        let mut applied = 0;
        for &index in &indices {
            let Some(plan) = self.plan.as_mut() else {
                break;
            };
            if plan.set_entry(index, action) {
                applied += 1;
            }
            if let Some(origin) = self.session_origins.get_mut(index) {
                *origin = DecisionOrigin::Bulk;
            }
        }
        self.invalidate();
        applied
    }

    /// Apply one action to every credential entry of one step's half of the plan
    /// in `scope`. Entries without a stored counterpart degrade to `Create`
    /// instead of being skipped.
    pub(in crate::features) fn apply_credential_bulk_in(
        &mut self,
        section: Option<CredentialSection>,
        scope: BulkScope,
        action: CredentialAction,
    ) -> usize {
        if !self.is_editable() {
            return 0;
        }
        let indices = self.credential_scope_in(section, scope);
        let autofill = self.autofill_scope(section, scope);
        if indices.is_empty() && autofill.is_empty() {
            return 0;
        }
        self.push_undo();
        let mut applied = 0;
        for position in indices {
            let Some(credentials) = self.credentials.as_mut() else {
                break;
            };
            let Some(entry) = credentials.entries.get(position) else {
                continue;
            };
            let (kind, index) = (entry.kind, entry.index);
            match credentials
                .entry(kind, index)
                .and_then(|entry| entry.primary())
            {
                Some(primary) => {
                    let rebound = rebind(action.clone(), primary);
                    if credentials.set_entry(kind, index, rebound) {
                        applied += 1;
                    }
                }
                // A brand-new credential has nothing to merge into, so only the
                // skip template carries over.
                None => {
                    let entry = &mut credentials.entries[position];
                    entry.action = match action {
                        CredentialAction::Skip => CredentialAction::Skip,
                        _ => CredentialAction::Create,
                    };
                    applied += 1;
                }
            }
            if let Some(origin) = self.credential_origins.get_mut(position) {
                *origin = DecisionOrigin::Bulk;
            }
        }
        // Terminal credentials answer the same buttons: merging keeps the stored
        // record where one exists, skipping leaves the credential out entirely.
        let skip_autofill = matches!(action, CredentialAction::Skip);
        for index in autofill {
            if self.autofill_skipped.contains(&index) != skip_autofill {
                if skip_autofill {
                    self.autofill_skipped.insert(index);
                } else {
                    self.autofill_skipped.remove(&index);
                }
            }
            applied += 1;
        }
        self.invalidate();
        applied
    }

    /// Return `scope` to the rule defaults.
    pub(in crate::features) fn reset_sessions(&mut self, scope: BulkScope) -> usize {
        if !self.is_editable() {
            return 0;
        }
        let indices = self.session_scope(scope);
        if indices.is_empty() {
            return 0;
        }
        self.push_undo();
        let loose = self.rule_profile == RuleProfile::Loose;
        let mut applied = 0;
        for &index in &indices {
            let Some(plan) = self.plan.as_mut() else {
                break;
            };
            let Some(entry) = plan.entries.get_mut(index) else {
                continue;
            };
            entry.action = session_rule_action(entry.confidence(), loose);
            applied += 1;
            if let Some(origin) = self.session_origins.get_mut(index) {
                *origin = DecisionOrigin::Default;
            }
        }
        self.invalidate();
        applied
    }

    pub(in crate::features) fn reset_credentials_in(
        &mut self,
        section: Option<CredentialSection>,
        scope: BulkScope,
    ) -> usize {
        if !self.is_editable() {
            return 0;
        }
        let indices = self.credential_scope_in(section, scope);
        let autofill = self.autofill_scope(section, scope);
        if indices.is_empty() && autofill.is_empty() {
            return 0;
        }
        self.push_undo();
        let loose = self.rule_profile == RuleProfile::Loose;
        let mut applied = 0;
        for position in indices {
            let Some(credentials) = self.credentials.as_mut() else {
                break;
            };
            let Some(entry) = credentials.entries.get_mut(position) else {
                continue;
            };
            let Some(primary) = entry.primary() else {
                entry.action = CredentialAction::Create;
                applied += 1;
                if let Some(origin) = self.credential_origins.get_mut(position) {
                    *origin = DecisionOrigin::Default;
                }
                continue;
            };
            entry.action =
                credential_rule_action(Some(primary.confidence), primary.existing.clone(), loose);
            applied += 1;
            if let Some(origin) = self.credential_origins.get_mut(position) {
                *origin = DecisionOrigin::Default;
            }
        }
        // Terminal credentials go back to their own default: a duplicate is
        // switched off again, a new one is written again.
        let defaults = self.default_autofill_skips();
        for index in autofill {
            let skip = defaults.contains(&index);
            if skip {
                self.autofill_skipped.insert(index);
            } else {
                self.autofill_skipped.remove(&index);
            }
            applied += 1;
        }
        self.invalidate();
        applied
    }

    // ---- navigation ----------------------------------------------------

    /// Decisions can only change while the user is still deciding. After the
    /// commit the tables stay readable, but locked.
    pub(in crate::features) fn is_editable(&self) -> bool {
        matches!(self.phase, WizardPhase::Deciding)
    }

    /// Steps 2 to 4 can be walked while deciding and, read-only, after the
    /// commit, so locating a result row never strands the user on a step whose
    /// buttons do nothing.
    pub(in crate::features) fn can_navigate(&self) -> bool {
        matches!(self.phase, WizardPhase::Deciding | WizardPhase::Done)
    }

    #[cfg(test)]
    pub(in crate::features) fn can_advance(&self) -> bool {
        self.is_editable()
    }

    /// Whether step 1 can go back to the tables instead of reading again.
    pub(in crate::features) fn can_resume(&self) -> bool {
        self.is_editable() && self.plan.is_some()
    }

    /// Return to the session table without re-reading the source, so every
    /// decision made so far survives a detour through step 1.
    pub(in crate::features) fn resume(&mut self) -> bool {
        if !self.can_resume() {
            return false;
        }
        self.step = WizardStep::Sessions;
        true
    }

    /// Jump straight back to the result page from a read-only table.
    pub(in crate::features) fn show_result(&mut self) -> bool {
        if !self.can_navigate() {
            return false;
        }
        self.step = WizardStep::Result;
        true
    }

    pub(in crate::features) fn advance(&mut self) -> bool {
        if !self.can_navigate() {
            return false;
        }
        let moved = self.advance_step();
        if moved {
            // A bulk scope carried over from the previous table would point at a
            // selection that does not exist here, so each step starts neutral.
            self.bulk_scope = BulkScope::Filtered;
        }
        moved
    }

    fn advance_step(&mut self) -> bool {
        match self.step {
            WizardStep::Source => false,
            WizardStep::Sessions => {
                self.step = if self.has_accounts() {
                    WizardStep::Accounts
                } else if self.has_credential_entries() {
                    WizardStep::Credentials
                } else {
                    WizardStep::Result
                };
                true
            }
            WizardStep::Accounts => {
                self.step = if self.has_credential_entries() {
                    WizardStep::Credentials
                } else {
                    WizardStep::Result
                };
                true
            }
            WizardStep::Credentials => {
                self.step = WizardStep::Result;
                true
            }
            WizardStep::Result => false,
        }
    }

    pub(in crate::features) fn back(&mut self) -> bool {
        let moved = self.back_step();
        if moved {
            self.bulk_scope = BulkScope::Filtered;
        }
        moved
    }

    fn back_step(&mut self) -> bool {
        if !self.can_navigate() {
            return false;
        }
        match self.step {
            WizardStep::Source => false,
            WizardStep::Sessions => {
                // After the commit there is nothing left to read, so step 1 is
                // out of reach and the tables stay browsable.
                if !self.is_editable() {
                    return false;
                }
                self.step = WizardStep::Source;
                true
            }
            WizardStep::Accounts => {
                self.step = WizardStep::Sessions;
                true
            }
            WizardStep::Credentials => {
                self.step = if self.has_accounts() {
                    WizardStep::Accounts
                } else {
                    WizardStep::Sessions
                };
                true
            }
            WizardStep::Result => {
                // The committed outcomes are the record of what happened; only a
                // pre-commit review may discard them.
                if self.is_editable() {
                    self.outcomes.clear();
                }
                self.step = if self.has_credential_entries() {
                    WizardStep::Credentials
                } else if self.has_accounts() {
                    WizardStep::Accounts
                } else {
                    WizardStep::Sessions
                };
                true
            }
        }
    }

    /// Jump to the step that owns an entry and narrow the table to it.
    pub(in crate::features) fn locate(&mut self, target: ImportOutcomeTarget, name: &str) -> bool {
        self.filter = WizardFilter::All;
        self.query = name.to_string();
        self.invalidate();
        self.step = match target {
            ImportOutcomeTarget::Connection => WizardStep::Sessions,
            ImportOutcomeTarget::Account => WizardStep::Accounts,
            ImportOutcomeTarget::SshKey => WizardStep::Credentials,
        };
        // A credential located from the result page lives in the credential
        // table, whether the plan proposed it or it only follows an account.
        if matches!(target, ImportOutcomeTarget::SshKey) {
            self.filter = WizardFilter::All;
        }
        true
    }

    /// Narrow the result table to one card. Clicking the active card again shows
    /// every row, so the filter never needs a separate reset.
    pub(in crate::features) fn set_result_bucket(&mut self, bucket: ResultBucket) {
        self.result_bucket = if self.result_bucket == Some(bucket) {
            None
        } else {
            Some(bucket)
        };
    }

    /// Filter the result table by one outcome chip of a card. The chip also
    /// selects its card, so the list always belongs to the chip that was clicked.
    pub(in crate::features) fn set_result_outcome(
        &mut self,
        bucket: ResultBucket,
        outcome: WizardOutcomeKind,
    ) {
        let active = self.result_bucket == Some(bucket) && self.result_outcome == Some(outcome);
        self.result_bucket = Some(bucket);
        self.result_outcome = if active { None } else { Some(outcome) };
    }

    pub(in crate::features) fn clear_result_filter(&mut self) {
        self.result_bucket = None;
        self.result_outcome = None;
    }

    /// Remember what the last copy/export did so the wizard window can say it.
    pub(in crate::features) fn set_report_feedback(&mut self, message: Option<String>) {
        self.report_feedback = message;
    }

    // ---- commit --------------------------------------------------------

    /// The store's last stage (`Committing`) restarts `done` at zero for the
    /// single transaction, so the bar would jump back to empty right before it
    /// finishes. Progress therefore only ever moves forward within one commit.
    pub(in crate::features) fn apply_progress(&mut self, progress: ImportProgress) {
        let done = progress.done.max(self.progress.done);
        self.progress = ImportProgress {
            phase: progress.phase,
            done,
            total: progress.total.max(done),
        };
    }

    pub(in crate::features) fn finish(&mut self, report: ImportCommitReport) {
        self.outcomes = report.outcomes;
        self.notices.extend(report.notices);
        self.phase = WizardPhase::Done;
        self.report_feedback = None;
        self.clear_result_filter();
        self.result_outcome = default_result_outcome(self.result_counts());
    }

    pub(in crate::features) fn fail(&mut self, message: String) {
        self.phase = WizardPhase::Failed(message);
        self.result_outcome = Some(WizardOutcomeKind::Failed);
    }

    #[cfg(test)]
    pub(in crate::features) fn is_failed(&self) -> bool {
        matches!(self.phase, WizardPhase::Failed(_))
    }

    pub(in crate::features) fn is_committing(&self) -> bool {
        matches!(self.phase, WizardPhase::Committing)
    }

    pub(in crate::features) fn is_parsing(&self) -> bool {
        matches!(self.phase, WizardPhase::Parsing)
    }

    /// Snapshot handed to the blocking commit.
    pub(in crate::features) fn commit_input(
        &self,
    ) -> Option<(
        PreparedSessionImport,
        ImportPlan,
        CredentialPlan,
        CatalogFingerprint,
    )> {
        let mut prepared = self.prepared.clone()?;
        if !self.autofill_skipped.is_empty() {
            // A credential the user switched off must not reach the store, and
            // the resolver matches credentials by account id, so dropping the
            // entries here is enough.
            let mut index = 0;
            prepared.credentials.retain(|_| {
                let keep = !self.autofill_skipped.contains(&index);
                index += 1;
                keep
            });
        }
        Some((
            prepared,
            self.plan.clone()?,
            self.credentials.clone()?,
            self.expected?,
        ))
    }

    pub(in crate::features) fn begin_commit(&mut self) {
        self.step = WizardStep::Result;
        self.phase = WizardPhase::Committing;
        self.outcomes.clear();
        self.report_feedback = None;
        self.progress = ImportProgress {
            phase: ImportProgressPhase::Preparing,
            done: 0,
            total: self.session_count(),
        };
    }

    pub(in crate::features) fn progress_ratio(&self) -> f32 {
        let total = self.progress.total.max(1);
        (self.progress.done as f32 / total as f32).clamp(0.0, 1.0)
    }

    /// Replace the plans after a stale-catalog failure while keeping every
    /// decision the user already made (by entry index and action).
    pub(in crate::features) fn revalidate(
        &mut self,
        plan: ImportPlan,
        credentials: CredentialPlan,
        expected: CatalogFingerprint,
    ) {
        let previous: Vec<ImportAction> = self
            .plan
            .as_ref()
            .map(|plan| plan.entries.iter().map(|entry| entry.action).collect())
            .unwrap_or_default();
        let previous_credentials: Vec<CredentialAction> = self
            .credentials
            .as_ref()
            .map(|credentials| {
                credentials
                    .entries
                    .iter()
                    .map(|entry| entry.action.clone())
                    .collect()
            })
            .unwrap_or_default();
        let origins = self.session_origins.clone();
        let credential_origins = self.credential_origins.clone();
        self.plan = Some(plan);
        self.credentials = Some(credentials);
        self.expected = Some(expected);
        self.session_origins = vec![DecisionOrigin::Default; self.session_count()];
        for (index, action) in previous.into_iter().enumerate() {
            if let Some(plan) = self.plan.as_mut()
                && let Some(entry) = plan.entries.get_mut(index)
            {
                entry.action = action;
                self.session_origins[index] = origins.get(index).copied().unwrap_or_default();
            }
        }
        let credential_len = self
            .credentials
            .as_ref()
            .map_or(0, |credentials| credentials.entries.len());
        self.credential_origins = vec![DecisionOrigin::Default; credential_len];
        for (index, action) in previous_credentials.into_iter().enumerate() {
            if let Some(credentials) = self.credentials.as_mut()
                && let Some(entry) = credentials.entries.get_mut(index)
            {
                entry.action = action;
                self.credential_origins[index] =
                    credential_origins.get(index).copied().unwrap_or_default();
            }
        }
        self.phase = WizardPhase::Deciding;
        self.invalidate();
    }

    /// Rows for the step 4 tables: commit outcomes plus parser notices.
    pub(in crate::features) fn result_rows(&self) -> Vec<WizardResultRow> {
        let mut rows = Vec::new();
        let names = self.row_names();
        for outcome in &self.outcomes {
            let name = if outcome.name.trim().is_empty() {
                names
                    .get(&(outcome.target, outcome.index))
                    .cloned()
                    .unwrap_or_default()
            } else {
                outcome.name.clone()
            };
            let skip_reason = self.skip_reason_for(outcome.target, outcome.index);
            let (outcome_kind, detail, reason) = match &outcome.result {
                ImportOutcomeResult::Created { .. } => {
                    (WizardOutcomeKind::Written, None, WizardResultReason::None)
                }
                ImportOutcomeResult::Merged { id } => (
                    WizardOutcomeKind::Written,
                    self.existing_name_by_id(id),
                    WizardResultReason::None,
                ),
                ImportOutcomeResult::Replaced { id } => (
                    WizardOutcomeKind::Written,
                    self.existing_name_by_id(id),
                    WizardResultReason::None,
                ),
                // A reused credential writes nothing: the stored record was kept
                // as it is, so it belongs with the ignored rows and must not be
                // counted as written anywhere.
                ImportOutcomeResult::Reused { id } => (
                    WizardOutcomeKind::Ignored,
                    self.existing_name_by_id(id),
                    WizardResultReason::ReusedExisting,
                ),
                ImportOutcomeResult::Skipped => (
                    WizardOutcomeKind::Ignored,
                    None,
                    skip_reason.unwrap_or(WizardResultReason::UserSkipped),
                ),
                ImportOutcomeResult::Failed { message } => (
                    WizardOutcomeKind::Failed,
                    None,
                    WizardResultReason::Failed(message.clone()),
                ),
            };
            rows.push(WizardResultRow {
                target: outcome.target,
                name,
                outcome: outcome_kind,
                detail,
                reason,
                autofill: false,
            });
        }
        for notice in &self.notices {
            if !notice.kind.is_skipped() {
                continue;
            }
            rows.push(WizardResultRow {
                target: ImportOutcomeTarget::Connection,
                name: notice.session_name.clone(),
                outcome: WizardOutcomeKind::Ignored,
                detail: None,
                reason: WizardResultReason::ParsingNotice(notice.kind),
                autofill: false,
            });
        }
        rows
    }

    /// Rows of the result page: the commit outcomes plus the terminal autofill
    /// credentials, which have no plan row but are written (or kept) like any
    /// other entry. Only a finished import can say what happened to them.
    pub(in crate::features) fn result_display_rows(&mut self) -> Vec<WizardResultRow> {
        let mut rows = self.result_rows();
        if !matches!(self.phase, WizardPhase::Done) {
            return rows;
        }
        for row in self.autofill_rows().to_vec() {
            // A credential already stored under the same name and login is not
            // rewritten, and one the user switched off is not touched at all.
            let (outcome, reason) = if row.skipped {
                (WizardOutcomeKind::Ignored, WizardResultReason::UserSkipped)
            } else if row.duplicate_of.is_some() {
                (
                    WizardOutcomeKind::Ignored,
                    WizardResultReason::ReusedExisting,
                )
            } else {
                (WizardOutcomeKind::Written, WizardResultReason::None)
            };
            rows.push(WizardResultRow {
                target: ImportOutcomeTarget::SshKey,
                name: row.name,
                outcome,
                detail: row.duplicate_of,
                reason,
                autofill: true,
            });
        }
        rows
    }

    /// Rows the result table shows under the current card and chip filters.
    pub(in crate::features) fn result_view_rows(&mut self) -> Vec<WizardResultRow> {
        let bucket = self.result_bucket;
        let outcome = self.result_outcome;
        self.result_display_rows()
            .into_iter()
            .filter(|row| bucket.is_none_or(|bucket| row.bucket() == bucket))
            .filter(|row| outcome.is_none_or(|outcome| row.outcome == outcome))
            .collect()
    }

    /// `(written, ignored, failed)` per card, in
    /// `[sessions, accounts, credentials]` order, so every card's chips count the
    /// same rows its click lists.
    pub(in crate::features) fn result_bucket_counts(&mut self) -> [(usize, usize, usize); 3] {
        let mut tally = [(0usize, 0usize, 0usize); 3];
        for row in self.result_display_rows() {
            let slot = match row.bucket() {
                ResultBucket::Sessions => 0,
                ResultBucket::Accounts => 1,
                ResultBucket::Credentials => 2,
            };
            let entry = &mut tally[slot];
            match row.outcome {
                WizardOutcomeKind::Written => entry.0 += 1,
                WizardOutcomeKind::Ignored => entry.1 += 1,
                WizardOutcomeKind::Failed => entry.2 += 1,
            }
        }
        tally
    }

    /// Name of the stored record a merge, replace or reuse targeted.
    fn existing_name_by_id(&self, id: &str) -> Option<String> {
        if let Some(plan) = self.plan.as_ref() {
            for entry in &plan.entries {
                for candidate in &entry.candidates {
                    if candidate.existing_id == id {
                        return Some(candidate.existing_name.clone());
                    }
                }
            }
        }
        if let Some(credentials) = self.credentials.as_ref() {
            for entry in &credentials.entries {
                for candidate in &entry.candidates {
                    if candidate.existing.id == id {
                        return Some(candidate.existing.name.clone());
                    }
                }
            }
        }
        None
    }

    fn skip_reason_for(
        &self,
        target: ImportOutcomeTarget,
        index: usize,
    ) -> Option<WizardResultReason> {
        match target {
            ImportOutcomeTarget::Connection => self.plan.as_ref().and_then(|plan| {
                let entry = plan.entries.get(index)?;
                Some(match entry.confidence() {
                    Some(DuplicateConfidence::Suspect) => WizardResultReason::DuplicateUnconfirmed,
                    _ => WizardResultReason::UserSkipped,
                })
            }),
            ImportOutcomeTarget::Account | ImportOutcomeTarget::SshKey => {
                let credentials = self.credentials.as_ref()?;
                let entry = credentials.entries.iter().find(|entry| {
                    entry.index == index
                        && matches!(
                            (entry.kind, target),
                            (CredentialKind::Account, ImportOutcomeTarget::Account)
                                | (CredentialKind::SshKey, ImportOutcomeTarget::SshKey)
                        )
                })?;
                Some(match entry.confidence() {
                    Some(CredentialConfidence::SameNameOnly) => {
                        WizardResultReason::DuplicateUnconfirmed
                    }
                    _ => WizardResultReason::UserSkipped,
                })
            }
        }
    }

    fn row_names(&self) -> HashMap<(ImportOutcomeTarget, usize), String> {
        let mut names = HashMap::new();
        if let Some(prepared) = self.prepared.as_ref() {
            for (index, connection) in prepared.connections.iter().enumerate() {
                names.insert(
                    (ImportOutcomeTarget::Connection, index),
                    connection.name.clone(),
                );
            }
            for (index, account) in prepared.passwords.iter().enumerate() {
                names.insert((ImportOutcomeTarget::Account, index), account.name.clone());
            }
            for (index, key) in prepared.ssh_keys.iter().enumerate() {
                names.insert((ImportOutcomeTarget::SshKey, index), key.name.clone());
            }
        }
        names
    }

    pub(in crate::features) fn result_counts(&self) -> (usize, usize, usize) {
        let rows = self.result_rows();
        let count = |kind: WizardOutcomeKind| rows.iter().filter(|row| row.outcome == kind).count();
        (
            count(WizardOutcomeKind::Written),
            count(WizardOutcomeKind::Ignored),
            count(WizardOutcomeKind::Failed),
        )
    }
}

/// The default decision for one planned session. A duplicate is left out of the
/// import unless the user says otherwise: the source is usually re-read only to
/// pick up what is new, so writing over stored sessions must be an explicit
/// choice. The loose profile keeps the aggressive one-click behaviour.
fn session_rule_action(confidence: Option<DuplicateConfidence>, loose: bool) -> ImportAction {
    match confidence {
        Some(DuplicateConfidence::ExactSourceId | DuplicateConfidence::ExactFingerprint) => {
            if loose {
                ImportAction::Replace
            } else {
                ImportAction::Skip
            }
        }
        Some(DuplicateConfidence::Suspect) => {
            if loose {
                ImportAction::Merge
            } else {
                ImportAction::Skip
            }
        }
        None => ImportAction::Create,
    }
}

/// The same rule for accounts and SSH keys.
fn credential_rule_action(
    confidence: Option<CredentialConfidence>,
    existing: nyaterm_core::ExistingCredential,
    loose: bool,
) -> CredentialAction {
    match confidence {
        Some(CredentialConfidence::Exact) => {
            if loose {
                CredentialAction::Replace(existing)
            } else {
                CredentialAction::Skip
            }
        }
        Some(CredentialConfidence::SameNameOnly) => {
            if loose {
                CredentialAction::Merge(existing)
            } else {
                CredentialAction::Skip
            }
        }
        None => CredentialAction::Create,
    }
}

pub(in crate::features) fn action_of_credential(action: &CredentialAction) -> ImportAction {
    match action {
        CredentialAction::Create | CredentialAction::Reuse(_) => ImportAction::Create,
        CredentialAction::Merge(_) => ImportAction::Merge,
        CredentialAction::Replace(_) => ImportAction::Replace,
        CredentialAction::Skip => ImportAction::Skip,
    }
}

fn rebind(action: CredentialAction, primary: &CredentialCandidate) -> CredentialAction {
    let existing = primary.existing.clone();
    match action {
        CredentialAction::Create | CredentialAction::Skip => action,
        CredentialAction::Reuse(_) => CredentialAction::Reuse(existing),
        CredentialAction::Merge(_) => CredentialAction::Merge(existing),
        CredentialAction::Replace(_) => CredentialAction::Replace(existing),
    }
}

/// Actions offered for a credential row, most conservative first. A row without
/// a stored counterpart can only be created or skipped.
pub(in crate::features) fn credential_actions(row: &WizardCredentialRow) -> Vec<CredentialAction> {
    let existing = row
        .existing_id
        .clone()
        .map(|id| nyaterm_core::ExistingCredential {
            id,
            name: row.existing_name.clone().unwrap_or_default(),
        });
    match existing {
        Some(existing) => vec![
            CredentialAction::Merge(existing.clone()),
            CredentialAction::Skip,
            CredentialAction::Replace(existing),
        ],
        None => vec![CredentialAction::Create, CredentialAction::Skip],
    }
}

// Behavioural tests for the import wizard state: the wizard is the only place
// that decides what a 1000-row import does, so these drive the bulk paths rather
// than single clicks - scopes, undo/redo, rule templates and result reasons.

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use nyaterm_core::{
        CatalogFingerprint, CredentialAction, CredentialConfidence, CredentialPlan,
        DuplicateConfidence, ExistingCredential, ImportAction, ImportPlan, PreparedSessionImport,
    };
    use nyaterm_store::{
        ImportOutcome, ImportOutcomeResult, ImportOutcomeTarget, ImportProgress,
        ImportProgressPhase,
    };

    use super::{
        BulkScope, CredentialSection, DecisionOrigin, ImportWizard, MissingRequirement,
        ResultBucket, RuleProfile, WizardFilter, WizardOutcomeKind, WizardPhase,
        WizardResultReason, WizardSlot, WizardStep, credential_rule_action, default_result_outcome,
        session_rule_action,
    };
    use crate::models::ConnectionImportSource;

    fn empty_prepared() -> PreparedSessionImport {
        PreparedSessionImport {
            warnings: Vec::new(),
            custom_icons: Vec::new(),
            groups: Vec::new(),
            passwords: Vec::new(),
            ssh_keys: Vec::new(),
            credentials: Vec::new(),
            otp_entries: Vec::new(),
            proxies: Vec::new(),
            proxy_groups: Vec::new(),
            connections: Vec::new(),
            notices: Vec::new(),
        }
    }

    /// A wizard that has parsed `sessions` brand-new sessions and no credentials.
    fn wizard(sessions: usize) -> ImportWizard {
        let mut wizard = ImportWizard::draft();
        wizard.attach_parsed(
            empty_prepared(),
            ImportPlan::import_all(sessions),
            CredentialPlan::empty(CatalogFingerprint::default()),
            CatalogFingerprint::default(),
            Vec::new(),
            None,
            0,
        );
        wizard
    }

    fn actions(wizard: &mut ImportWizard) -> Vec<ImportAction> {
        wizard.session_rows().iter().map(|row| row.action).collect()
    }

    #[test]
    fn the_wizard_walks_source_sessions_result_and_back() {
        let mut wizard = wizard(3);
        assert_eq!(wizard.step, WizardStep::Sessions);
        assert_eq!(wizard.phase, WizardPhase::Deciding);
        assert!(wizard.can_advance());

        // No credentials to review, so step 3 is skipped entirely.
        assert!(wizard.advance());
        assert_eq!(wizard.step, WizardStep::Result);

        assert!(wizard.back());
        assert_eq!(wizard.step, WizardStep::Sessions);
        assert!(wizard.back());
        assert_eq!(wizard.step, WizardStep::Source);
        assert!(!wizard.back(), "the source step has no previous step");
    }

    #[test]
    fn a_query_can_match_a_connection_type() {
        // Step 2 shows the protocol as a badge, so typing it has to narrow the
        // table the same way a name, an address or a group does.
        let fields = ["3.11-3F-AS1", "dyq@10.11.3.11:22", "机房", "telnet"];
        assert!(ImportWizard::matches_query(&fields, "telnet"));
        assert!(
            ImportWizard::matches_query(&fields, "TEL"),
            "the query is case insensitive"
        );
        assert!(
            ImportWizard::matches_query(&fields, " 10.11.3 "),
            "a padded query is trimmed"
        );
        assert!(ImportWizard::matches_query(&fields, "机房"));
        assert!(!ImportWizard::matches_query(&fields, "ssh"));
        assert!(
            ImportWizard::matches_query(&fields, "   "),
            "a blank query keeps every row"
        );
    }

    #[test]
    fn a_filter_that_can_match_nothing_is_not_offered() {
        // Brand-new sessions: nothing is a duplicate, nothing is a guess.
        let mut wizard = wizard(5);
        assert!(wizard.session_filter_can_match(WizardFilter::All));
        assert!(wizard.session_filter_can_match(WizardFilter::New));
        assert!(!wizard.session_filter_can_match(WizardFilter::Duplicate));
        assert!(!wizard.session_filter_can_match(WizardFilter::Suspect));
        assert!(!wizard.session_filter_can_match(WizardFilter::Undecided));

        // No credentials at all: only "All" survives, which keeps a way back to
        // the full table instead of stranding the step on an empty filter.
        assert!(
            wizard.credential_filter_can_match(CredentialSection::Credentials, WizardFilter::All)
        );
        assert!(
            !wizard.credential_filter_can_match(
                CredentialSection::Credentials,
                WizardFilter::Duplicate
            )
        );
        assert!(
            !wizard.credential_filter_can_match(CredentialSection::Accounts, WizardFilter::New)
        );
    }

    #[test]
    fn a_bulk_decision_covers_a_thousand_rows_and_can_be_undone() {
        let mut wizard = wizard(1200);
        assert_eq!(wizard.session_count(), 1200);

        assert_eq!(
            wizard.apply_session_bulk(BulkScope::All, ImportAction::Skip),
            1200
        );
        assert!(
            wizard
                .session_rows()
                .iter()
                .all(|row| row.action == ImportAction::Skip)
        );
        assert!(
            wizard
                .session_rows()
                .iter()
                .all(|row| row.origin == DecisionOrigin::Bulk)
        );
        assert!(wizard.can_undo());

        assert!(wizard.undo());
        assert!(
            wizard
                .session_rows()
                .iter()
                .all(|row| row.action == ImportAction::Create)
        );

        assert!(wizard.redo());
        assert!(
            wizard
                .session_rows()
                .iter()
                .all(|row| row.action == ImportAction::Skip)
        );
    }

    #[test]
    fn the_selected_scope_touches_only_the_checked_rows() {
        let mut wizard = wizard(5);
        wizard.toggle_session_selection(1);
        wizard.toggle_session_selection(3);

        assert_eq!(
            wizard.apply_session_bulk(BulkScope::Selected, ImportAction::Skip),
            2
        );
        assert_eq!(
            actions(&mut wizard),
            vec![
                ImportAction::Create,
                ImportAction::Skip,
                ImportAction::Create,
                ImportAction::Skip,
                ImportAction::Create,
            ]
        );
    }

    #[test]
    fn the_filtered_scope_follows_the_active_filter() {
        let mut wizard = wizard(8);
        wizard.set_filter(WizardFilter::Duplicate);
        assert_eq!(wizard.visible_session_rows().len(), 0);
        assert_eq!(
            wizard.apply_session_bulk(BulkScope::Filtered, ImportAction::Skip),
            0,
            "no duplicate rows are visible, so the filtered scope is empty"
        );

        wizard.set_filter(WizardFilter::All);
        assert_eq!(
            wizard.apply_session_bulk(BulkScope::Filtered, ImportAction::Skip),
            8
        );
    }

    #[test]
    fn reset_restores_the_rule_defaults_of_the_active_profile() {
        let mut wizard = wizard(6);
        wizard.apply_session_bulk(BulkScope::All, ImportAction::Skip);
        assert_eq!(wizard.reset_sessions(BulkScope::All), 6);
        assert!(
            wizard
                .session_rows()
                .iter()
                .all(|row| row.action == ImportAction::Create)
        );

        assert_eq!(wizard.rule_profile, RuleProfile::Strict);
        wizard.set_rule_profile(RuleProfile::Loose);
        assert_eq!(wizard.rule_profile, RuleProfile::Loose);
    }

    #[test]
    fn the_rule_templates_only_act_on_rows_with_a_stored_counterpart() {
        assert_eq!(session_rule_action(None, false), ImportAction::Create);
        // A duplicate is left out by default; overwriting it is opt-in.
        assert_eq!(
            session_rule_action(Some(DuplicateConfidence::ExactFingerprint), false),
            ImportAction::Skip
        );
        assert_eq!(
            session_rule_action(Some(DuplicateConfidence::ExactFingerprint), true),
            ImportAction::Replace
        );
        assert_eq!(
            session_rule_action(Some(DuplicateConfidence::Suspect), false),
            ImportAction::Skip
        );
        assert_eq!(
            session_rule_action(Some(DuplicateConfidence::Suspect), true),
            ImportAction::Merge
        );

        let existing = ExistingCredential {
            id: "cred-1".to_string(),
            name: "root".to_string(),
        };
        assert_eq!(
            credential_rule_action(None, existing.clone(), false),
            CredentialAction::Create
        );
        assert_eq!(
            credential_rule_action(Some(CredentialConfidence::Exact), existing.clone(), false),
            CredentialAction::Skip
        );
        assert_eq!(
            credential_rule_action(Some(CredentialConfidence::Exact), existing.clone(), true),
            CredentialAction::Replace(existing.clone())
        );
        assert_eq!(
            credential_rule_action(
                Some(CredentialConfidence::SameNameOnly),
                existing.clone(),
                false
            ),
            CredentialAction::Skip
        );
        assert_eq!(
            credential_rule_action(Some(CredentialConfidence::SameNameOnly), existing, true),
            CredentialAction::Merge(ExistingCredential {
                id: "cred-1".to_string(),
                name: "root".to_string(),
            })
        );
    }

    #[test]
    fn result_rows_explain_skips_and_failures() {
        let mut wizard = wizard(2);
        wizard.apply_session_bulk(BulkScope::All, ImportAction::Skip);
        wizard.outcomes = vec![
            ImportOutcome {
                target: ImportOutcomeTarget::Connection,
                index: 0,
                name: "a".to_string(),
                result: ImportOutcomeResult::Skipped,
            },
            ImportOutcome {
                target: ImportOutcomeTarget::Connection,
                index: 1,
                name: "b".to_string(),
                result: ImportOutcomeResult::Failed {
                    message: "boom".to_string(),
                },
            },
        ];

        let rows = wizard.result_rows();
        assert_eq!(rows[0].outcome, WizardOutcomeKind::Ignored);
        assert_eq!(rows[0].reason, WizardResultReason::UserSkipped);
        assert_eq!(rows[1].outcome, WizardOutcomeKind::Failed);
        assert_eq!(
            rows[1].reason,
            WizardResultReason::Failed("boom".to_string())
        );
        assert_eq!(wizard.result_counts(), (0, 1, 1));
    }

    #[test]
    fn the_result_view_opens_on_failures_only_when_there_are_some() {
        assert_eq!(default_result_outcome((0, 0, 0)), None);
        assert_eq!(default_result_outcome((5, 2, 0)), None);
        assert_eq!(
            default_result_outcome((5, 2, 1)),
            Some(WizardOutcomeKind::Failed)
        );
        assert_eq!(default_result_outcome((0, 3, 0)), None);
    }

    #[test]
    fn the_result_cards_and_chips_filter_their_own_rows() {
        let mut wizard = wizard(2);
        wizard.phase = WizardPhase::Done;
        wizard.outcomes = vec![
            ImportOutcome {
                target: ImportOutcomeTarget::Connection,
                index: 0,
                name: "a".to_string(),
                result: ImportOutcomeResult::Skipped,
            },
            ImportOutcome {
                target: ImportOutcomeTarget::Account,
                index: 0,
                name: "root".to_string(),
                result: ImportOutcomeResult::Created {
                    id: "acc-1".to_string(),
                },
            },
        ];

        assert_eq!(
            wizard.result_bucket_counts(),
            [(0, 1, 0), (1, 0, 0), (0, 0, 0)]
        );

        // A card click narrows to its destination, a second click shows all.
        wizard.set_result_bucket(ResultBucket::Accounts);
        assert_eq!(wizard.result_view_rows().len(), 1);
        wizard.set_result_bucket(ResultBucket::Accounts);
        assert!(wizard.result_bucket.is_none());
        assert_eq!(wizard.result_view_rows().len(), 2);

        // A chip click selects its card and outcome; clicking it again keeps the
        // card but drops the outcome filter.
        wizard.set_result_outcome(ResultBucket::Sessions, WizardOutcomeKind::Ignored);
        assert_eq!(wizard.result_view_rows().len(), 1);
        wizard.set_result_outcome(ResultBucket::Sessions, WizardOutcomeKind::Ignored);
        assert!(wizard.result_outcome.is_none());
        assert_eq!(wizard.result_bucket, Some(ResultBucket::Sessions));
        assert_eq!(wizard.result_view_rows().len(), 1);
    }

    #[test]
    fn a_reused_credential_is_ignored_because_nothing_was_written() {
        let mut wizard = wizard(1);
        wizard.outcomes = vec![ImportOutcome {
            target: ImportOutcomeTarget::Account,
            index: 0,
            name: "root".to_string(),
            result: ImportOutcomeResult::Reused {
                id: "cred-1".to_string(),
            },
        }];

        let rows = wizard.result_rows();
        assert_eq!(rows[0].outcome, WizardOutcomeKind::Ignored);
        assert_eq!(rows[0].reason, WizardResultReason::ReusedExisting);
        assert_eq!(wizard.result_counts(), (0, 1, 0));
    }

    #[test]
    fn a_finished_import_stays_browsable_but_locked() {
        let mut wizard = wizard(2);
        wizard.phase = WizardPhase::Done;
        wizard.outcomes = vec![ImportOutcome {
            target: ImportOutcomeTarget::Connection,
            index: 0,
            name: "a".to_string(),
            result: ImportOutcomeResult::Skipped,
        }];

        // Locating a result row must not strand the user on a dead step.
        assert!(wizard.locate(ImportOutcomeTarget::Connection, "a"));
        assert_eq!(wizard.step, WizardStep::Sessions);
        assert!(!wizard.is_editable());
        assert_eq!(
            wizard.apply_session_bulk(BulkScope::All, ImportAction::Skip),
            0,
            "decisions are frozen once the write finished"
        );
        assert!(!wizard.back(), "step 1 is out of reach after the commit");
        assert!(wizard.advance());
        assert_eq!(wizard.step, WizardStep::Result);
        assert!(wizard.back());
        assert_eq!(wizard.step, WizardStep::Sessions);
        assert_eq!(
            wizard.outcomes.len(),
            1,
            "browsing keeps the committed record"
        );
    }

    #[test]
    fn a_failed_commit_is_not_a_failed_parse() {
        let mut wizard = wizard(1);
        wizard.fail_parse("bad file".to_string(), true);
        assert_eq!(wizard.step, WizardStep::Source);
        assert_eq!(wizard.phase, WizardPhase::Idle);
        assert!(!wizard.is_failed(), "a parse error is not a commit failure");
        assert!(wizard.password_rejected);
        assert_eq!(wizard.parse_error.as_deref(), Some("bad file"));
    }

    #[test]
    fn the_source_step_reports_the_first_missing_input() {
        let mut wizard = ImportWizard::draft();
        assert_eq!(
            wizard.missing_requirement(false),
            Some(MissingRequirement::Source)
        );
        assert!(!wizard.can_parse(false));

        wizard.select_source(ConnectionImportSource::Xshell);
        assert_eq!(
            wizard.missing_requirement(false),
            Some(MissingRequirement::SessionPath)
        );

        wizard.set_slot(WizardSlot::Session, PathBuf::from("sessions.xts"));
        assert!(wizard.can_parse(false));
    }

    #[test]
    fn progress_is_clamped_between_zero_and_one() {
        let mut wizard = wizard(4);
        wizard.begin_commit();
        assert_eq!(wizard.phase, WizardPhase::Committing);
        assert_eq!(wizard.progress.total, 4);
        wizard.apply_progress(ImportProgress {
            phase: ImportProgressPhase::Committing,
            done: 9,
            total: 4,
        });
        assert_eq!(wizard.progress_ratio(), 1.0);
    }
}
