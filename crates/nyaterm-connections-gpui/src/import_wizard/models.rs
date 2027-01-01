use nyaterm_core::{
    CredentialAction, CredentialConfidence, CredentialKind, DuplicateConfidence, ImportAction,
    session_import::SessionImportNoticeKind,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResultTarget {
    Connection,
    Account,
    SshKey,
}

/// Which half of the credential plan a step decides.
///
/// Accounts and SSH keys arrive in one plan because they are compared the same
/// way, but they are written to different places and the user decides them one
/// table at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CredentialSection {
    Accounts,
    Credentials,
}

impl CredentialSection {
    pub fn matches(self, kind: CredentialKind) -> bool {
        match self {
            Self::Accounts => kind == CredentialKind::Account,
            Self::Credentials => kind != CredentialKind::Account,
        }
    }
}

/// Row filter shared by the session and credential tables.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WizardFilter {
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

/// Where a row's current action came from. Later layers overwrite earlier ones:
/// single row > bulk > rule default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DecisionOrigin {
    #[default]
    Default,
    Bulk,
    Manual,
}

/// Which of the three result cards a row belongs to. Clicking a card narrows
/// the result table to that destination.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResultBucket {
    Sessions,
    Accounts,
    Credentials,
}

/// One session row of step 2.
#[derive(Clone, Debug)]
pub struct WizardSessionRow {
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
    pub fn is_duplicate(&self) -> bool {
        self.confidence.is_some()
    }

    pub fn is_suspect(&self) -> bool {
        matches!(self.confidence, Some(DuplicateConfidence::Suspect))
    }

    pub fn is_undecided(&self) -> bool {
        self.is_suspect() && self.origin == DecisionOrigin::Default
    }
}

/// One account or SSH key row of step 3.
#[derive(Clone, Debug)]
pub struct WizardCredentialRow {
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
    pub fn is_duplicate(&self) -> bool {
        self.confidence.is_some()
    }

    pub fn is_suspect(&self) -> bool {
        matches!(self.confidence, Some(CredentialConfidence::SameNameOnly))
    }

    pub fn is_undecided(&self) -> bool {
        self.is_suspect() && self.origin == DecisionOrigin::Default
    }
}

/// One autofill credential the source defined next to an account.
///
/// Credentials are not planned as rows: each one follows the account it points
/// at, so step 3 only reports which account it rides along with and what that
/// account's decision does to it. A credential with no account to follow is
/// written on its own instead, carrying its own login.
#[derive(Clone, Debug)]
pub struct WizardAutofillRow {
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
pub struct WizardResultRow {
    pub target: ResultTarget,
    pub name: String,
    pub outcome: WizardOutcomeKind,
    /// Existing record the row was merged into or replaced from.
    pub detail: Option<String>,
    pub reason: WizardResultReason,
    /// A terminal autofill credential: it is written next to its account instead
    /// of being planned, so it carries no plan target of its own.
    pub autofill: bool,
    /// Stored record id carried by the commit outcome, when one was written.
    /// `None` for skipped/failed rows and for entries that write nothing.
    pub record_id: Option<String>,
}

impl WizardResultRow {
    /// Card of the result page this row is listed under.
    pub fn bucket(&self) -> ResultBucket {
        match self.target {
            ResultTarget::Connection => ResultBucket::Sessions,
            ResultTarget::Account => ResultBucket::Accounts,
            ResultTarget::SshKey => ResultBucket::Credentials,
        }
    }

    /// Whether the row can be ticked on the result page: only a session that
    /// was actually written can be opened in the asset list afterwards.
    pub fn is_selectable(&self) -> bool {
        matches!(self.target, ResultTarget::Connection)
            && matches!(self.outcome, WizardOutcomeKind::Written)
            && self.record_id.is_some()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WizardOutcomeKind {
    Written,
    Ignored,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WizardResultReason {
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
pub const ACTION_SLOTS: usize = 4;

pub fn action_of_credential(action: &CredentialAction) -> ImportAction {
    match action {
        CredentialAction::Create | CredentialAction::Reuse(_) => ImportAction::Create,
        CredentialAction::Merge(_) => ImportAction::Merge,
        CredentialAction::Replace(_) => ImportAction::Replace,
        CredentialAction::Skip => ImportAction::Skip,
    }
}

/// Actions offered for a credential row, most conservative first. A row without
/// a stored counterpart can only be created or skipped.
pub fn credential_actions(row: &WizardCredentialRow) -> Vec<CredentialAction> {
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

/// Browsable file slots of step 1. Passwords are typed, not browsed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WizardSlot {
    Session,
    Passwords,
}

/// What step 1 still needs before parsing can start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MissingRequirement {
    Source,
    SessionPath,
    MasterPassword,
}

/// Which rows a bulk action touches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BulkScope {
    #[default]
    All,
    Filtered,
    Selected,
    Undecided,
}
