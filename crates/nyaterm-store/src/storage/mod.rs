pub mod runtime_auth;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::{Engine, engine::general_purpose::STANDARD as B64};
use rand::RngExt;
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition, TableHandle as _};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use thiserror::Error;

use nyaterm_core::models::networktools::NetworkToolsSettings;
use nyaterm_core::models::quick_commands::category_edit::{CategoryEdit, CategoryEditError};
use nyaterm_core::regex_engine::RegexEnginePolicy;
use nyaterm_core::{
    AiSettings, AssetMetadata, ConnectionType, CredentialCrypto, CredentialCryptoError, Group,
    KeywordHighlightConfig, KeywordHighlightImportResult, KeywordHighlightRule,
    PortableSnapshotError, ProxyConfig, ProxyGroup, ProxyGroupsConfig, QuickCommand,
    QuickCommandCategory, QuickCommandsConfig, SavedConnection, SessionsConfig,
    TranslationSettings, TunnelConfig, TunnelGroup, TunnelGroupsConfig, ai_settings_has_secret,
    merge_masked_ai_settings, merge_masked_translation_settings, migrate_legacy_ssh_agent_settings,
    normalize_ai_settings, translation_settings_has_secret, uuid,
    validate_ssh_agent_forwarding_config,
};

mod ai_attachments;
mod ai_history;
mod app_settings;
pub use app_settings::WorkspaceStartupRestore;
mod backup_import;
pub use backup_import::{
    BackupImportError, BackupImportSource, prepare_backup_import as prepare_backup_import_source,
};
mod cloud_sync;
mod cloud_sync_v4;
mod command_history;
mod completion_history;
mod config_backup;
mod connection_tree;
mod history_retention;
mod keyword_highlights;
mod known_hosts;
pub mod maintenance;
mod monitoring_dashboards;
mod notes;
mod notes_editor;
mod portable;
pub use portable::PreparedPortableImport;
mod remote_file_backend;
pub mod session_export;
mod session_import;
pub use session_import::{
    ImportCommitReport, ImportCommitSummary, ImportOutcome, ImportOutcomeResult,
    ImportOutcomeTarget, ImportProgress, ImportProgressPhase,
};
mod terminal_macros;
mod themes;
pub use themes::ThemeCommitOutcome;
mod vault;
mod vnc_known_hosts;
mod window_state;

use self::command_history::replace_command_history_in_txn;
pub use self::config_backup::ConfigBackupInfo;
pub(crate) use self::config_backup::{
    MAX_CONFIG_BACKUP_BYTES as CONFIG_BACKUP_MAX_BYTES,
    read_config_backup_bytes as read_bounded_config_backup, replace_file as replace_backup_file,
};
use self::config_backup::{
    copy_config_database, ensure_not_same_existing_file, ensure_parent_dir,
    validate_config_backup_source, write_portable_snapshot_file,
};
use self::keyword_highlights::{
    keyword_highlight_import_error, merge_keyword_highlight_rules,
    normalize_keyword_highlight_rule, parse_keyword_highlight_import,
};
use self::known_hosts::replace_known_hosts_text_in_txn;
pub use self::known_hosts::{
    KnownHostCheck, KnownHostEntry, RdpCertificateMetadata, RdpKnownHostCheck,
};
pub use self::remote_file_backend::{RemoteFileBackendCache, RemoteFileBackendCacheEntry};

const DATABASE_FILE: &str = "nyaterm.redb";
const GROUP_PREFIX: &str = "groups/";
const CONNECTION_PREFIX: &str = "connections/";
const TUNNEL_PREFIX: &str = "tunnels/";
const SSH_KEY_PREFIX: &str = "credentials/key/";
const CREDENTIAL_PREFIX: &str = "credentials/credential/";
const PASSWORD_PREFIX: &str = "credentials/password/";
const CONNECTION_PASSWORD_PREFIX: &str = "credentials/connection-password/";
const SSH_KEY_FILE_IMPORT_MAX_BYTES: u64 = 1024 * 1024;
const OTP_PREFIX: &str = "otp_accounts/";
const PROXY_PREFIX: &str = "proxies/";
const KNOWN_HOST_PREFIX: &str = "known_hosts/";
const KNOWN_HOST_RAW_PREFIX: &str = "known_hosts/raw/";
const RDP_KNOWN_HOST_PREFIX: &str = "rdp_known_hosts/";
const COMMAND_HISTORY_PREFIX: &str = "command_history/";
const NOTE_FOLDER_PREFIX: &str = "note_folders/";
const NOTE_DOCUMENT_PREFIX: &str = "notes/";
const NOTE_SUMMARY_PREFIX: &str = "note_summaries/";
const NOTE_SNAPSHOT_EXTRA_KEY: &str = "snapshot_extra";
const META_NOTE_SUMMARY_INDEX_VERSION: &str = "notes/summary_index_version";
const META_MASTER_KEY: &str = "security/master_key";
const META_PORTABLE_SOURCE_PAYLOAD_HASH: &str = "portable_snapshot/source_payload_hash";
const META_PORTABLE_SOURCE_SCHEMA_VERSION: &str = "portable_snapshot/source_schema_version";
const LEGACY_TEXT_MASTER_KEY: &str = "master.key";
const LEGACY_TEXT_KNOWN_HOSTS: &str = "known_hosts";
const SETTINGS_DEFAULT: &str = "settings/default";
const SETTINGS_AI_FIELD: &str = "ai";
const SETTINGS_TRANSLATION_FIELD: &str = "translation";
const SETTINGS_NETWORKTOOLS_FIELD: &str = "networktools";
const SETTINGS_AI_HISTORY: &str = "settings/doc/ai-history";
const SETTINGS_AI_AUDIT: &str = "settings/doc/ai-audit";
const SETTINGS_TUNNEL_GROUPS: &str = "settings/doc/tunnel-groups";
const SETTINGS_PROXY_GROUPS: &str = "settings/doc/proxy-groups";
const SETTINGS_CLOUD_SYNC: &str = "settings/doc/cloud-sync";
const SETTINGS_QUICK_COMMANDS: &str = "settings/doc/quick-command";
const SETTINGS_TERMINAL_MACROS: &str = "settings/doc/terminal-macros";
const SETTINGS_CLOUD_SYNC_STATE: &str = "settings/doc/cloud-sync-state";
const SETTINGS_REMOTE_FILE_BACKEND_CACHE: &str = "settings/doc/file-backend-cache";
pub(crate) const SETTINGS_MONITORING_DASHBOARDS: &str = "settings/doc/monitoring-dashboards";
const SETTINGS_MAIN_WINDOW_STATE: &str = "settings/window_state";
const SETTINGS_DEVICE_WINDOW_MANIFEST: &str = "settings/window_states_v2";
const LEGACY_TEXT_CLOUD_SYNC_STATE: &str = "cloud-sync-state";
const LEGACY_TEXT_REMOTE_FILE_BACKEND_CACHE: &str = "file-backend-cache";

const META_TABLE: TableDefinition<&str, &str> = TableDefinition::new("meta");
const TEXT_DOCS_TABLE: TableDefinition<&str, &str> = TableDefinition::new("text_docs");
const GROUPS_TABLE: TableDefinition<&str, &[u8]> = TableDefinition::new("groups");
const CONNECTIONS_TABLE: TableDefinition<&str, &[u8]> = TableDefinition::new("connections");
const TUNNELS_TABLE: TableDefinition<&str, &[u8]> = TableDefinition::new("tunnels");
const PROXIES_TABLE: TableDefinition<&str, &[u8]> = TableDefinition::new("proxies");
const CREDENTIALS_TABLE: TableDefinition<&str, &[u8]> = TableDefinition::new("credentials");
const OTP_ACCOUNTS_TABLE: TableDefinition<&str, &[u8]> = TableDefinition::new("otp_accounts");
const KNOWN_HOSTS_TABLE: TableDefinition<&str, &[u8]> = TableDefinition::new("known_hosts");
const VNC_KNOWN_HOSTS_TABLE: TableDefinition<&str, &[u8]> = TableDefinition::new("vnc_known_hosts");
const RDP_KNOWN_HOSTS_TABLE: TableDefinition<&str, &[u8]> = TableDefinition::new("rdp_known_hosts");
const PORTABLE_OPAQUE_ENTITIES_TABLE: TableDefinition<&str, &str> =
    TableDefinition::new("portable_snapshot_opaque_entities");
const COMMAND_HISTORY_TABLE: TableDefinition<&str, &[u8]> = TableDefinition::new("command_history");
const NOTE_FOLDERS_TABLE: TableDefinition<&str, &[u8]> = TableDefinition::new("note_folders");
const NOTES_TABLE: TableDefinition<&str, &[u8]> = TableDefinition::new("notes");
const NOTE_SUMMARIES_TABLE: TableDefinition<&str, &[u8]> = TableDefinition::new("note_summaries");
const SETTINGS_TABLE: TableDefinition<&str, &[u8]> = TableDefinition::new("settings");
const IDX_CONNECTIONS_BY_GROUP_TABLE: TableDefinition<&str, &str> =
    TableDefinition::new("idx_connections_by_group");
const IDX_CONNECTIONS_BY_LAST_USED_TABLE: TableDefinition<&str, &str> =
    TableDefinition::new("idx_connections_by_last_used");
const IDX_CONNECTIONS_BY_PROTOCOL_TABLE: TableDefinition<&str, &str> =
    TableDefinition::new("idx_connections_by_protocol");

// Older proxy records store a plaintext password. Only this explicit marker
// selects encrypted decoding; malformed new ciphertext must never fall back.
const PROXY_SECRET_PREFIX: &str = "nyaterm-proxy-secret-v4:";

#[derive(Debug, Error)]
pub enum StorageError {
    #[error(transparent)]
    TerminalMacro(#[from] nyaterm_core::terminal_macro::MacroError),
    #[error(transparent)]
    CredentialResolution(#[from] nyaterm_core::models::credentials::CredentialResolveError),
    #[error("database is missing: {0}")]
    MissingDatabase(PathBuf),
    #[error("database is empty: {0}")]
    EmptyDatabase(PathBuf),
    #[error("invalid redb file header: {0}")]
    InvalidDatabaseHeader(PathBuf),
    #[error("database is not a regular file: {0}")]
    NotRegularDatabase(PathBuf),
    #[error("unsupported NyaTerm database layout: {0}")]
    UnsupportedDatabaseLayout(PathBuf),
    #[error("failed to inspect database {path}: {source}")]
    InspectDatabase {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("failed to create storage directory {path}: {source}")]
    CreateDir {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("failed to open redb database {path}: {source}")]
    Open {
        path: PathBuf,
        source: redb::DatabaseError,
    },
    #[error("redb table error: {0}")]
    Table(#[from] redb::TableError),
    #[error("redb storage error: {0}")]
    Storage(#[from] redb::StorageError),
    #[error("redb transaction error: {0}")]
    Transaction(#[from] redb::TransactionError),
    #[error("redb commit error: {0}")]
    Commit(#[from] redb::CommitError),
    #[error("completion history error: {0}")]
    CompletionHistory(&'static str),
    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("portable snapshot error: {0}")]
    PortableSnapshot(#[from] PortableSnapshotError),
    #[error("portable snapshot entity '{entity}' is invalid: {message}")]
    PortableSnapshotEntity { entity: String, message: String },
    #[error("credential crypto error: {0}")]
    Crypto(#[from] CredentialCryptoError),
    #[error("encrypted credential material exists but master key is missing")]
    MissingMasterKey,
    #[error("the connection catalog changed while the import was being confirmed")]
    StaleImportPlan,
    #[error("portable encryption key is missing: {path}")]
    MissingPortableKey { path: PathBuf },
    #[error("failed to create portable encryption key {path}: {source}")]
    CreatePortableKey {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("configuration backup does not exist: {path}")]
    ConfigBackupMissing { path: PathBuf },
    #[error("configuration backup path is not a file: {path}")]
    ConfigBackupNotFile { path: PathBuf },
    #[error("failed to read configuration backup: {0}")]
    ConfigBackupRead(std::io::Error),
    #[error("configuration backup source and destination are the same path: {path}")]
    ConfigBackupSamePath { path: PathBuf },
    #[error("failed to copy configuration database from {from} to {to}: {source}")]
    ConfigBackupCopy {
        from: PathBuf,
        to: PathBuf,
        source: std::io::Error,
    },
    #[error("failed to remove configuration database {path}: {source}")]
    ConfigBackupRemove {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("failed to rename configuration database from {from} to {to}: {source}")]
    ConfigBackupRename {
        from: PathBuf,
        to: PathBuf,
        source: std::io::Error,
    },
    #[error("invalid data: {0}")]
    InvalidData(String),
    #[error("history safety backup I/O failed: {0}")]
    HistoryBackupIo(#[from] std::io::Error),
    #[error("local configuration changed during cloud sync")]
    CloudSyncLocalChanged,
}

/// A stored connection record that this build could not deserialize.
///
/// Records are reported instead of aborting the whole list load: a single
/// unknown protocol (for example a `browser` record written by a newer build)
/// must not make every other connection unreachable. The raw bytes stay in the
/// database untouched, so the record remains readable by the build that wrote
/// it and is never rewritten or dropped by this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedConnectionRecord {
    /// Storage key of the record, without the connection prefix stripped.
    pub key: String,
    /// Deserialization failure, for diagnostics only. Never shown verbatim to users.
    pub error: String,
}

#[derive(Debug)]
pub struct ConnectionStore {
    db: Database,
    db_path: PathBuf,
    portable_key_path: Option<PathBuf>,
    completion_generation: std::sync::Arc<std::sync::atomic::AtomicU64>,
    pub(crate) credential_generation: std::sync::Arc<std::sync::atomic::AtomicU64>,
    history_retention: std::sync::Mutex<history_retention::RetentionState>,
    repaired_on_open: bool,
}

#[derive(Clone, Serialize, Deserialize)]
struct ConnectionPasswordRecord {
    id: String,
    connection_id: String,
    password: nyaterm_core::SecretString,
    created_at_ms: u64,
    updated_at_ms: u64,
}

struct PreparedConnectionForStorage(SavedConnection);

impl ConnectionStore {
    pub fn open(config_dir: impl AsRef<Path>) -> Result<Self, StorageError> {
        Self::open_with_portable_key_path(config_dir, None)
    }

    /// Opens an ephemeral in-memory redb database without creating files on disk.
    ///
    /// Retains the nominal `config_dir/nyaterm.redb` path for diagnostics and
    /// optional sidecar operations while keeping table reads and writes in RAM.
    pub fn open_in_memory(config_dir: impl AsRef<Path>) -> Result<Self, StorageError> {
        let db_path = config_dir.as_ref().join(DATABASE_FILE);
        let db = Database::builder()
            .create_with_backend(redb::backends::InMemoryBackend::new())
            .map_err(|source| StorageError::Open {
                path: db_path.clone(),
                source,
            })?;
        Self::from_database(db, db_path, None)
    }

    pub fn open_with_portable_key_path(
        config_dir: impl AsRef<Path>,
        portable_key_path: Option<PathBuf>,
    ) -> Result<Self, StorageError> {
        let config_dir = config_dir.as_ref();
        std::fs::create_dir_all(config_dir).map_err(|source| StorageError::CreateDir {
            path: config_dir.to_path_buf(),
            source,
        })?;
        let db_path = config_dir.join(DATABASE_FILE);
        let db = Database::create(&db_path).map_err(|source| StorageError::Open {
            path: db_path.clone(),
            source,
        })?;
        Self::from_database(db, db_path, portable_key_path)
    }

    pub(crate) fn from_database(
        db: Database,
        db_path: PathBuf,
        portable_key_path: Option<PathBuf>,
    ) -> Result<Self, StorageError> {
        let store = Self {
            db,
            db_path,
            portable_key_path,
            completion_generation: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
            credential_generation: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
            history_retention: std::sync::Mutex::new(history_retention::RetentionState::default()),
            repaired_on_open: false,
        };
        store.ensure_tables()?;
        store.initialize_completion_history()?;
        store.ensure_portable_key()?;
        store.migrate_legacy_panel_visibility()?;
        store.migrate_legacy_rdp_known_hosts()?;
        store.import_legacy_known_hosts_if_needed()?;
        Ok(store)
    }

    /// Opens only existing user data. Never initializes a missing/empty file.
    pub fn open_existing(config_dir: &Path) -> Result<Self, StorageError> {
        let path = config_dir.join(DATABASE_FILE);
        let (db, repaired) = Self::validate_existing_file_status(&path)?;
        let mut store = Self::from_database(db, path, None)?;
        store.repaired_on_open = repaired;
        Ok(store)
    }

    pub fn repaired_on_open(&self) -> bool {
        self.repaired_on_open
    }

    pub(crate) fn validate_existing_file(path: &Path) -> Result<Database, StorageError> {
        Self::validate_existing_file_status(path).map(|(db, _)| db)
    }

    fn validate_existing_file_status(path: &Path) -> Result<(Database, bool), StorageError> {
        let metadata = std::fs::symlink_metadata(path).map_err(|source| {
            if source.kind() == std::io::ErrorKind::NotFound {
                StorageError::MissingDatabase(path.into())
            } else {
                StorageError::InspectDatabase {
                    path: path.into(),
                    source,
                }
            }
        })?;
        if !metadata.is_file() {
            return Err(StorageError::NotRegularDatabase(path.into()));
        }
        if metadata.len() == 0 {
            return Err(StorageError::EmptyDatabase(path.into()));
        }
        let db = Database::open(path).map_err(|source| {
            // redb reports its magic mismatch as I/O InvalidData. Independently
            // confirm that fixed file marker rather than matching error strings
            // or treating every I/O/record decoding failure as corruption.
            if matches!(&source, redb::DatabaseError::Storage(redb::StorageError::Io(error)) if error.kind() == std::io::ErrorKind::InvalidData) {
                use std::io::Read as _;
                let header = (|| {
                    let mut file = std::fs::File::open(path)?;
                    let mut marker = [0u8; 9];
                    match file.read_exact(&mut marker) {
                        Ok(()) => Ok(marker != [b'r', b'e', b'd', b'b', 0x1A, 0x0A, 0xA9, 0x0D, 0x0A]),
                        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => Ok(true),
                        Err(error) => Err(error),
                    }
                })();
                match header {
                    Ok(true) => return StorageError::InvalidDatabaseHeader(path.into()),
                    Err(source) => return StorageError::InspectDatabase { path: path.into(), source },
                    Ok(false) => {}
                }
            }
            StorageError::Open { path: path.into(), source }
        })?;
        Self::validate_opened_database(db, path)
    }

    fn validate_opened_database(
        mut db: Database,
        path: &Path,
    ) -> Result<(Database, bool), StorageError> {
        let repaired = !db.check_integrity().map_err(|source| StorageError::Open {
            path: path.into(),
            source,
        })?;
        let txn = db.begin_read()?;
        let tables = txn
            .list_tables()?
            .map(|table| table.name().to_string())
            .collect::<Vec<_>>();
        if !tables
            .iter()
            .any(|name| matches!(name.as_str(), "settings" | "connections" | "text_docs"))
        {
            return Err(StorageError::UnsupportedDatabaseLayout(path.into()));
        }
        for definition in [
            GROUPS_TABLE,
            CONNECTIONS_TABLE,
            SETTINGS_TABLE,
            CREDENTIALS_TABLE,
            TUNNELS_TABLE,
            PROXIES_TABLE,
            OTP_ACCOUNTS_TABLE,
            KNOWN_HOSTS_TABLE,
            VNC_KNOWN_HOSTS_TABLE,
            RDP_KNOWN_HOSTS_TABLE,
            COMMAND_HISTORY_TABLE,
            NOTE_FOLDERS_TABLE,
            NOTES_TABLE,
            NOTE_SUMMARIES_TABLE,
        ] {
            if tables.iter().any(|name| name == definition.name()) {
                let table = txn.open_table(definition)?;
                for entry in table.iter()? {
                    let (key, bytes) = entry?;
                    let value: serde_json::Value = serde_json::from_slice(bytes.value())?;
                    if definition.name() == "connections"
                        && key.value().starts_with(CONNECTION_PREFIX)
                    {
                        serde_json::from_value::<SavedConnection>(value)?;
                    }
                }
            }
        }
        drop(txn);
        Ok((db, repaired))
    }

    /// Content identity excludes redb's mutable allocator/header bookkeeping.
    pub(crate) fn database_fingerprint(db: &Database) -> Result<String, StorageError> {
        let txn = db.begin_read()?;
        Self::transaction_fingerprint(&txn)
    }

    pub(super) fn transaction_fingerprint(
        txn: &redb::ReadTransaction,
    ) -> Result<String, StorageError> {
        if txn.list_multimap_tables()?.next().is_some() {
            return Err(StorageError::InvalidData(
                "unsupported multimap database layout".into(),
            ));
        }
        let mut names = txn
            .list_tables()?
            .map(|table| table.name().to_string())
            .collect::<Vec<_>>();
        names.sort();
        let mut hash = Sha256::new();
        fn add(hash: &mut Sha256, value: &[u8]) {
            hash.update((value.len() as u64).to_le_bytes());
            hash.update(value);
        }
        for name in names {
            add(&mut hash, name.as_bytes());
            match txn.open_table(TableDefinition::<&str, &str>::new(&name)) {
                Ok(table) => {
                    add(&mut hash, b"str");
                    for row in table.iter()? {
                        let (key, value) = row?;
                        add(&mut hash, key.value().as_bytes());
                        add(&mut hash, value.value().as_bytes());
                    }
                    continue;
                }
                Err(redb::TableError::TableTypeMismatch { .. }) => {}
                Err(e) => return Err(e.into()),
            }
            match txn.open_table(TableDefinition::<&str, &[u8]>::new(&name)) {
                Ok(table) => {
                    add(&mut hash, b"bytes");
                    for row in table.iter()? {
                        let (key, value) = row?;
                        add(&mut hash, key.value().as_bytes());
                        add(&mut hash, value.value());
                    }
                    continue;
                }
                Err(redb::TableError::TableTypeMismatch { .. }) => {}
                Err(e) => return Err(e.into()),
            }
            let table = txn.open_table(TableDefinition::<&str, u64>::new(&name))?;
            add(&mut hash, b"u64");
            for row in table.iter()? {
                let (key, value) = row?;
                add(&mut hash, key.value().as_bytes());
                add(&mut hash, &value.value().to_le_bytes());
            }
        }
        Ok(hex::encode(hash.finalize()))
    }

    pub(crate) fn content_fingerprint(&self) -> Result<String, StorageError> {
        Self::database_fingerprint(&self.db)
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    pub fn load_sessions(&self) -> Result<SessionsConfig, StorageError> {
        Ok(self.load_sessions_with_report()?.0)
    }

    /// Loads sessions while reporting connection records this build cannot decode.
    ///
    /// A newer build may store a protocol this build does not know. Those records
    /// must not make the rest of the configuration unreachable, so they are
    /// skipped, reported, and left in the database byte-for-byte.
    pub fn load_sessions_with_report(
        &self,
    ) -> Result<(SessionsConfig, Vec<SkippedConnectionRecord>), StorageError> {
        let groups = self.list_groups()?;
        let (mut connections, skipped) = self.list_connections_with_report()?;
        self.hydrate_connection_passwords(&mut connections)?;
        let mut custom_icons = self.list_connection_custom_icons()?;
        for connection in &mut connections {
            let Some(value) = connection.icon.as_deref() else {
                continue;
            };
            let Some(icon) =
                nyaterm_core::models::sessions::ConnectionCustomIcon::from_legacy_data_url(
                    value,
                    connection.name.clone(),
                    current_time_ms(),
                )
            else {
                continue;
            };
            if !custom_icons.iter().any(|existing| existing.id == icon.id) {
                self.save_connection_custom_icon(&icon)?;
                custom_icons.push(icon.clone());
            }
            connection.icon = Some(icon.id);
        }
        Ok((
            SessionsConfig {
                custom_icons,
                groups,
                connections,
            },
            skipped,
        ))
    }

    pub fn list_connection_custom_icons(
        &self,
    ) -> Result<Vec<nyaterm_core::models::sessions::ConnectionCustomIcon>, StorageError> {
        let mut icons: Vec<nyaterm_core::models::sessions::ConnectionCustomIcon> =
            self.list_json_by_prefix(CONNECTIONS_TABLE, "connection_custom_icons/")?;
        icons.sort_by(|left, right| left.name.cmp(&right.name).then(left.id.cmp(&right.id)));
        Ok(icons)
    }

    pub fn save_connection_custom_icon(
        &self,
        icon: &nyaterm_core::models::sessions::ConnectionCustomIcon,
    ) -> Result<(), StorageError> {
        let txn = self.db.begin_write()?;
        write_json_in_txn(
            &txn,
            CONNECTIONS_TABLE,
            &entity_key("connection_custom_icons/", &icon.id),
            icon,
        )?;
        txn.commit()?;
        Ok(())
    }

    pub fn delete_connection_custom_icon(&self, id: &str) -> Result<(), StorageError> {
        let txn = self.db.begin_write()?;
        cloud_sync_v4::record_remove(
            &txn,
            CONNECTIONS_TABLE,
            &entity_key("connection_custom_icons/", id),
        )?;
        txn.open_table(CONNECTIONS_TABLE)?
            .remove(entity_key("connection_custom_icons/", id).as_str())?;
        let connections = {
            let table = txn.open_table(CONNECTIONS_TABLE)?;
            let mut values = Vec::new();
            for row in table.iter()? {
                let (key, bytes) = row?;
                if key.value().starts_with(CONNECTION_PREFIX) {
                    values.push((
                        key.value().to_string(),
                        deserialize_json::<SavedConnection>(bytes.value())?,
                    ));
                }
            }
            values
        };
        for (key, mut connection) in connections {
            let matches = connection.icon.as_deref().is_some_and(|value| {
                value == id
                    || nyaterm_core::models::sessions::ConnectionCustomIcon::from_legacy_data_url(
                        value,
                        String::new(),
                        0,
                    )
                    .is_some_and(|icon| icon.id == id)
            });
            if matches {
                connection.icon = None;
                write_json_in_txn(&txn, CONNECTIONS_TABLE, &key, &connection)?;
            }
        }
        txn.commit()?;
        Ok(())
    }

    pub fn list_tunnels(&self) -> Result<Vec<TunnelConfig>, StorageError> {
        let mut tunnels: Vec<TunnelConfig> =
            self.list_json_by_prefix(TUNNELS_TABLE, TUNNEL_PREFIX)?;
        tunnels.sort_by(|left, right| {
            left.group_id
                .cmp(&right.group_id)
                .then(left.name.cmp(&right.name))
                .then(left.id.cmp(&right.id))
        });
        Ok(tunnels)
    }

    pub fn list_tunnel_groups(&self) -> Result<Vec<TunnelGroup>, StorageError> {
        let value = self.load_settings_doc_value(SETTINGS_TUNNEL_GROUPS, serde_json::json!({}))?;
        let mut groups: Vec<TunnelGroup> =
            serde_json::from_value::<TunnelGroupsConfig>(value)?.groups;
        groups.sort_by(|left, right| {
            left.sort_order
                .cmp(&right.sort_order)
                .then(left.name.cmp(&right.name))
                .then(left.id.cmp(&right.id))
        });
        Ok(groups)
    }

    pub fn replace_tunnels(&self, tunnels: &[TunnelConfig]) -> Result<(), StorageError> {
        let txn = self.db.begin_write()?;
        clear_prefix_in_txn(&txn, TUNNELS_TABLE, TUNNEL_PREFIX)?;
        for tunnel in tunnels {
            write_json_in_txn(
                &txn,
                TUNNELS_TABLE,
                &entity_key(TUNNEL_PREFIX, &tunnel.id),
                tunnel,
            )?;
        }
        txn.commit()?;
        Ok(())
    }

    pub fn replace_tunnel_groups(&self, groups: &[TunnelGroup]) -> Result<(), StorageError> {
        self.save_settings_doc_value(
            SETTINGS_TUNNEL_GROUPS,
            &serde_json::json!({ "groups": groups }),
        )
    }

    pub fn list_proxies(&self) -> Result<Vec<ProxyConfig>, StorageError> {
        let mut proxies: Vec<ProxyConfig> =
            self.list_json_by_prefix(PROXIES_TABLE, PROXY_PREFIX)?;
        let crypto = self.credential_crypto()?;
        let token = self.load_master_key_token()?;
        for proxy in &mut proxies {
            if let Some(ciphertext) = proxy
                .password
                .as_deref()
                .and_then(|value| value.strip_prefix(PROXY_SECRET_PREFIX))
            {
                proxy.password = Some(
                    crypto
                        .decrypt_secret(
                            token.as_deref().ok_or(StorageError::MissingMasterKey)?,
                            ciphertext,
                        )?
                        .into(),
                );
            }
        }
        proxies.sort_by(|left, right| {
            left.group_id
                .cmp(&right.group_id)
                .then(left.name.cmp(&right.name))
                .then(left.id.cmp(&right.id))
        });
        Ok(proxies)
    }

    pub fn list_proxy_groups(&self) -> Result<Vec<ProxyGroup>, StorageError> {
        let value = self.load_settings_doc_value(SETTINGS_PROXY_GROUPS, serde_json::json!({}))?;
        let mut groups: Vec<ProxyGroup> =
            serde_json::from_value::<ProxyGroupsConfig>(value)?.groups;
        groups.sort_by(|left, right| {
            left.sort_order
                .cmp(&right.sort_order)
                .then(left.name.cmp(&right.name))
                .then(left.id.cmp(&right.id))
        });
        Ok(groups)
    }

    pub fn replace_proxies(&self, proxies: &[ProxyConfig]) -> Result<(), StorageError> {
        let crypto = self.credential_crypto()?;
        let token = if proxies.iter().any(|proxy| {
            proxy
                .password
                .as_ref()
                .is_some_and(|password| !password.is_empty())
        }) {
            Some(self.get_or_create_master_key_token(&crypto)?)
        } else {
            None
        };
        let mut encrypted = proxies.to_vec();
        for proxy in &mut encrypted {
            if let Some(password) = proxy
                .password
                .as_ref()
                .filter(|password| !password.is_empty())
            {
                proxy.password = Some(
                    format!(
                        "{PROXY_SECRET_PREFIX}{}",
                        crypto.encrypt_secret(
                            token.as_deref().ok_or(StorageError::MissingMasterKey)?,
                            password.expose_secret()
                        )?
                    )
                    .into(),
                );
            }
        }
        let txn = self.db.begin_write()?;
        clear_prefix_in_txn(&txn, PROXIES_TABLE, PROXY_PREFIX)?;
        for proxy in &encrypted {
            write_json_in_txn(
                &txn,
                PROXIES_TABLE,
                &entity_key(PROXY_PREFIX, &proxy.id),
                proxy,
            )?;
        }
        txn.commit()?;
        Ok(())
    }

    pub fn replace_proxy_groups(&self, groups: &[ProxyGroup]) -> Result<(), StorageError> {
        self.save_settings_doc_value(
            SETTINGS_PROXY_GROUPS,
            &serde_json::json!({ "groups": groups }),
        )
    }

    pub fn replace_sessions(&self, config: &SessionsConfig) -> Result<(), StorageError> {
        let prepared_connections = self.prepare_connections_for_storage(&config.connections)?;
        let txn = self.db.begin_write()?;
        replace_sessions_in_txn(&txn, config, &prepared_connections)?;
        txn.commit()?;
        Ok(())
    }

    pub fn list_groups(&self) -> Result<Vec<Group>, StorageError> {
        let mut groups = self.list_json_by_prefix(GROUPS_TABLE, GROUP_PREFIX)?;
        groups.sort_by(|left: &Group, right| {
            left.sort_order
                .cmp(&right.sort_order)
                .then(left.name.cmp(&right.name))
                .then(left.id.cmp(&right.id))
        });
        Ok(groups)
    }

    pub fn save_group(&self, group: &Group) -> Result<(), StorageError> {
        let txn = self.db.begin_write()?;
        save_group_in_txn(&txn, group)?;
        txn.commit()?;
        Ok(())
    }

    pub fn delete_group(&self, group_id: &str) -> Result<(), StorageError> {
        let groups = self.list_groups()?;
        let connections = self.list_connections()?;
        let mut group_ids = std::collections::HashSet::from([group_id.to_string()]);
        let mut changed = true;
        while changed {
            changed = false;
            for group in &groups {
                if group
                    .parent_id
                    .as_ref()
                    .is_some_and(|parent| group_ids.contains(parent))
                    && group_ids.insert(group.id.clone())
                {
                    changed = true;
                }
            }
        }

        let txn = self.db.begin_write()?;
        let connection_ids = connections
            .iter()
            .filter(|connection| {
                connection
                    .group_id
                    .as_ref()
                    .is_some_and(|id| group_ids.contains(id))
            })
            .map(|connection| connection.id.as_str())
            .collect();
        delete_connections_in_txn(&txn, &connection_ids)?;
        for id in group_ids {
            cloud_sync_v4::record_remove(&txn, GROUPS_TABLE, &entity_key(GROUP_PREFIX, &id))?;
            txn.open_table(GROUPS_TABLE)?
                .remove(entity_key(GROUP_PREFIX, &id).as_str())?;
        }
        cloud_sync_v4::record_change(&txn)?;
        txn.commit()?;
        Ok(())
    }

    pub fn list_connections(&self) -> Result<Vec<SavedConnection>, StorageError> {
        Ok(self.list_connections_with_report()?.0)
    }

    /// Lists connections while reporting records this build cannot decode.
    ///
    /// Callers that surface storage health should use this instead of
    /// [`Self::list_connections`]; the plain variant drops the report.
    pub fn list_connections_with_report(
        &self,
    ) -> Result<(Vec<SavedConnection>, Vec<SkippedConnectionRecord>), StorageError> {
        let (mut connections, skipped) =
            self.list_json_by_prefix_tolerant(CONNECTIONS_TABLE, CONNECTION_PREFIX)?;
        for connection in &mut connections {
            migrate_legacy_ssh_agent_settings(connection);
        }
        sort_connections(&mut connections);
        Ok((connections, skipped))
    }

    pub fn get_connection(
        &self,
        connection_id: &str,
    ) -> Result<Option<SavedConnection>, StorageError> {
        let txn = self.db.begin_read()?;
        let table = match txn.open_table(CONNECTIONS_TABLE) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let key = entity_key(CONNECTION_PREFIX, connection_id);
        let Some(raw) = table.get(key.as_str())? else {
            return Ok(None);
        };
        let mut connection: SavedConnection = deserialize_json(raw.value())?;
        migrate_legacy_ssh_agent_settings(&mut connection);
        drop(table);
        drop(txn);
        self.hydrate_connection_passwords(std::slice::from_mut(&mut connection))?;
        Ok(Some(connection))
    }

    pub fn save_connection(&self, connection: &SavedConnection) -> Result<(), StorageError> {
        let connection = self.prepare_connection_for_storage(connection)?;
        let txn = self.db.begin_write()?;
        save_connection_in_txn(&txn, &connection)?;
        txn.commit()?;
        Ok(())
    }

    /// Patch the current record in place. The indexes are independent of the name,
    /// and neither credentials nor unknown configuration fields need rewriting.
    pub fn rename_connection(
        &self,
        id: &str,
        expected: &str,
        name: &str,
    ) -> Result<(), StorageError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(StorageError::InvalidData("empty connection name".into()));
        }
        let txn = self.db.begin_write()?;
        let key = entity_key(CONNECTION_PREFIX, id);
        let mut value: serde_json::Value = {
            let table = txn.open_table(CONNECTIONS_TABLE)?;
            let raw = table.get(key.as_str())?.ok_or_else(|| {
                StorageError::InvalidData("connection no longer available".into())
            })?;
            deserialize_json(raw.value())?
        };
        let current: SavedConnection = serde_json::from_value(value.clone())?;
        if current.id != id || current.name != expected {
            return Err(StorageError::InvalidData(
                "connection changed during rename".into(),
            ));
        }
        if expected == name {
            return Ok(());
        }
        value["name"] = name.into();
        value["updated_at_ms"] = current_time_ms().into();
        cloud_sync_v4::record_change(&txn)?;
        write_json_in_txn(&txn, CONNECTIONS_TABLE, &key, &value)?;
        txn.commit()?;
        Ok(())
    }

    /// Persist a prepared batch in one transaction, including secrets, indexes and sync changes.
    /// No catalog-wide replacement is performed; unselected records are untouched.
    pub fn save_connections_atomic(
        &self,
        connections: &[SavedConnection],
    ) -> Result<(), StorageError> {
        let mut ids = std::collections::HashSet::new();
        for connection in connections {
            if connection.id.is_empty() || !ids.insert(&connection.id) {
                return Err(StorageError::InvalidData(
                    "empty or duplicate connection id in batch".into(),
                ));
            }
            self.validate_changed_connection_references(connection)?;
        }
        // Validate changed Agent settings, while retaining unrelated legacy or
        // foreign-platform settings verbatim during common-field edits.
        let mut validate_agents = Vec::with_capacity(connections.len());
        for connection in connections {
            let previous = self.get_connection(&connection.id)?;
            validate_agents.push(previous.as_ref().is_none_or(|old| {
                match (&old.config, &connection.config) {
                    (
                        ConnectionType::Ssh {
                            agent_forwarding_config: old,
                            ..
                        },
                        ConnectionType::Ssh {
                            agent_forwarding_config: new,
                            ..
                        },
                    ) => old != new,
                    _ => true,
                }
            }));
        }
        let prepared = self.prepare_connections_for_storage(connections)?;
        let txn = self.db.begin_write()?;
        for (connection, validate_agent) in prepared.iter().zip(validate_agents) {
            remove_connection_index_entries(&txn, &connection.0.id)?;
            save_connection_with_clean_indexes_checked_in_txn(&txn, connection, validate_agent)?;
        }
        txn.commit()?;
        Ok(())
    }

    /// Validate only explicit reference patches; legacy references on untouched fields are retained.
    pub fn validate_connection_batch_references(
        &self,
        edit: &nyaterm_core::models::connection_batch::ConnectionBatchEdit,
    ) -> Result<(), StorageError> {
        use nyaterm_core::models::connection_batch::BatchField;
        let missing = |label: &str| {
            StorageError::InvalidData(format!(
                "missing {label} reference; reopen the batch editor"
            ))
        };
        for field in [&edit.account_id, &edit.password_id] {
            if let BatchField::Set(id) = field
                && self.load_password_by_id(id)?.is_none()
            {
                return Err(missing("account"));
            }
        }
        if let BatchField::Set(id) = &edit.key_id
            && self.load_ssh_key_by_id(id)?.is_none()
        {
            return Err(missing("SSH key"));
        }
        if let BatchField::Set(id) = &edit.otp_id
            && self.load_otp_entry_by_id(id)?.is_none()
        {
            return Err(missing("OTP"));
        }
        if let BatchField::Set(id) = &edit.proxy_id
            && !self
                .list_json_by_prefix::<ProxyConfig>(PROXIES_TABLE, PROXY_PREFIX)?
                .iter()
                .any(|value| &value.id == id)
        {
            return Err(missing("proxy"));
        }
        if let BatchField::Set(id) = &edit.group_id
            && !self.list_groups()?.iter().any(|value| &value.id == id)
        {
            return Err(missing("group"));
        }
        if let BatchField::Set(id) = &edit.proxy_jump_id {
            let jump = self
                .get_connection(id)?
                .ok_or_else(|| missing("jump host"))?;
            if !matches!(jump.config, ConnectionType::Ssh { .. }) {
                return Err(missing("SSH jump host"));
            }
        }
        Ok(())
    }

    fn validate_changed_connection_references(
        &self,
        connection: &SavedConnection,
    ) -> Result<(), StorageError> {
        let previous = self.get_connection(&connection.id)?;
        let old_auth = previous.as_ref().and_then(|value| value.auth.as_ref());
        let missing = |label: &str| {
            StorageError::InvalidData(format!(
                "missing {label} reference; reopen the batch editor"
            ))
        };
        if let Some(auth) = &connection.auth {
            for id in [&auth.account_id, &auth.password_id].into_iter().flatten() {
                let unchanged = old_auth.is_some_and(|old| {
                    old.account_id.as_ref() == Some(id) || old.password_id.as_ref() == Some(id)
                });
                if !unchanged && self.load_password_by_id(id)?.is_none() {
                    return Err(missing("account"));
                }
            }
            if let Some(id) = &auth.key_id
                && old_auth.and_then(|old| old.key_id.as_ref()) != Some(id)
                && self.load_ssh_key_by_id(id)?.is_none()
            {
                return Err(missing("SSH key"));
            }
            if let Some(id) = &auth.otp_id
                && old_auth.and_then(|old| old.otp_id.as_ref()) != Some(id)
                && self.load_otp_entry_by_id(id)?.is_none()
            {
                return Err(missing("OTP"));
            }
        }
        if let Some(network) = &connection.network {
            let old = previous.as_ref().and_then(|value| value.network.as_ref());
            if let Some(id) = &network.proxy_id
                && old.and_then(|old| old.proxy_id.as_ref()) != Some(id)
                && !self
                    .list_json_by_prefix::<ProxyConfig>(PROXIES_TABLE, PROXY_PREFIX)?
                    .iter()
                    .any(|proxy| &proxy.id == id)
            {
                return Err(missing("proxy"));
            }
            if let Some(id) = &network.proxy_jump_id
                && old.and_then(|old| old.proxy_jump_id.as_ref()) != Some(id)
            {
                let jump = self
                    .get_connection(id)?
                    .ok_or_else(|| missing("jump host"))?;
                if id == &connection.id || !matches!(jump.config, ConnectionType::Ssh { .. }) {
                    return Err(StorageError::InvalidData(
                        "jump host must reference another SSH connection".into(),
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn save_group_and_connection(
        &self,
        group: &Group,
        connection: &SavedConnection,
    ) -> Result<(), StorageError> {
        let connection = self.prepare_connection_for_storage(connection)?;
        let txn = self.db.begin_write()?;
        save_group_in_txn(&txn, group)?;
        save_connection_in_txn(&txn, &connection)?;
        txn.commit()?;
        Ok(())
    }

    pub fn delete_connection(&self, connection_id: &str) -> Result<(), StorageError> {
        let txn = self.db.begin_write()?;
        delete_connections_in_txn(&txn, &std::collections::BTreeSet::from([connection_id]))?;
        txn.commit()?;
        Ok(())
    }

    /// Delete records, their passwords, indexes and sync edits in one transaction.
    /// Missing IDs are harmless; duplicate IDs are processed once.
    pub fn delete_connections(&self, connection_ids: &[String]) -> Result<(), StorageError> {
        if connection_ids.is_empty() {
            return Ok(());
        }
        let ids = connection_ids.iter().map(String::as_str).collect();
        let txn = self.db.begin_write()?;
        delete_connections_in_txn(&txn, &ids)?;
        txn.commit()?;
        Ok(())
    }

    pub fn mark_connection_used(&self, connection_id: &str) -> Result<(), StorageError> {
        let txn = self.db.begin_write()?;
        let key = entity_key(CONNECTION_PREFIX, connection_id);
        let mut connection = {
            let table = txn.open_table(CONNECTIONS_TABLE)?;
            let Some(raw) = table.get(key.as_str())? else {
                return Ok(());
            };
            deserialize_json::<SavedConnection>(raw.value())?
        };
        migrate_legacy_ssh_agent_settings(&mut connection);
        connection.last_used_at_ms = Some(current_time_ms());
        write_json_in_txn(&txn, CONNECTIONS_TABLE, &key, &connection)?;
        remove_connection_index_entries(&txn, connection_id)?;
        insert_connection_indexes(&txn, &connection)?;
        txn.commit()?;
        Ok(())
    }

    /// Update only an automatically detected icon, preserving concurrent user
    /// edits, unknown fields, timestamps and the separately stored password.
    pub fn update_auto_detected_connection_icon(
        &self,
        connection_id: &str,
        icon: &str,
    ) -> Result<bool, StorageError> {
        let txn = self.db.begin_write()?;
        let key = entity_key(CONNECTION_PREFIX, connection_id);
        let mut value: serde_json::Value = {
            let table = txn.open_table(CONNECTIONS_TABLE)?;
            let Some(raw) = table.get(key.as_str())? else {
                return Ok(false);
            };
            deserialize_json(raw.value())?
        };
        let connection: SavedConnection = serde_json::from_value(value.clone())?;
        if !matches!(connection.config, ConnectionType::Ssh { .. })
            || connection.ssh_profile == nyaterm_core::SshProfile::NetworkDevice
            || !connection.icon_auto_detect_enabled()
            || connection.icon.as_deref() == Some(icon)
        {
            return Ok(false);
        }
        value["icon"] = serde_json::Value::String(icon.to_string());
        value["icon_auto_detect"] = serde_json::Value::Bool(true);
        write_json_in_txn(&txn, CONNECTIONS_TABLE, &key, &value)?;
        txn.commit()?;
        Ok(true)
    }

    /// Merges a monitoring-derived asset patch into one connection atomically.
    ///
    /// Reads the stored connection, applies [`AssetMetadata::merge_monitoring_patch`],
    /// and writes it back inside a single write transaction so concurrent
    /// monitoring updates cannot interleave a lost update. Returns `Ok(true)`
    /// only when the merge actually changed the persisted asset, so callers can
    /// skip redundant change notifications; a missing connection yields
    /// `Ok(false)` rather than an error, matching the "best effort" nature of
    /// background monitoring. The connection's own inline password lives in a
    /// separate table and is untouched here.
    pub fn merge_connection_asset_from_monitoring(
        &self,
        connection_id: &str,
        patch: AssetMetadata,
    ) -> Result<bool, StorageError> {
        let txn = self.db.begin_write()?;
        let key = entity_key(CONNECTION_PREFIX, connection_id);
        let mut connection = {
            let table = txn.open_table(CONNECTIONS_TABLE)?;
            let Some(raw) = table.get(key.as_str())? else {
                return Ok(false);
            };
            deserialize_json::<SavedConnection>(raw.value())?
        };
        migrate_legacy_ssh_agent_settings(&mut connection);

        let mut next_asset = connection.asset.clone().unwrap_or_default();
        next_asset.merge_monitoring_patch(patch);
        if connection.asset.as_ref() == Some(&next_asset) {
            return Ok(false);
        }
        connection.asset = Some(next_asset);

        write_json_in_txn(&txn, CONNECTIONS_TABLE, &key, &connection)?;
        remove_connection_index_entries(&txn, connection_id)?;
        insert_connection_indexes(&txn, &connection)?;
        txn.commit()?;
        Ok(true)
    }

    pub fn load_translation_settings(&self) -> Result<TranslationSettings, StorageError> {
        let value = self.load_settings_value()?;
        let mut settings = value
            .get(SETTINGS_TRANSLATION_FIELD)
            .cloned()
            .map(serde_json::from_value::<TranslationSettings>)
            .transpose()?
            .unwrap_or_default();
        self.decrypt_translation_settings(&mut settings)?;
        if settings.target_language.trim().is_empty() {
            settings.target_language = TranslationSettings::default().target_language;
        }
        Ok(settings)
    }

    pub fn save_translation_settings(
        &self,
        next: TranslationSettings,
    ) -> Result<TranslationSettings, StorageError> {
        let current = self.load_translation_settings()?;
        let mut merged = merge_masked_translation_settings(&current, next);
        if merged.target_language.trim().is_empty() {
            merged.target_language = TranslationSettings::default().target_language;
        }
        let encrypted = self.encrypt_translation_settings(merged.clone())?;
        let mut value = self.load_settings_value()?;
        set_nested_json_value(
            &mut value,
            &[SETTINGS_TRANSLATION_FIELD],
            serde_json::to_value(encrypted)?,
        );
        self.save_settings_value(&value)?;
        Ok(merged)
    }

    pub fn load_networktools_settings(&self) -> Result<NetworkToolsSettings, StorageError> {
        let value = self.load_settings_value()?;
        let settings = value
            .get(SETTINGS_NETWORKTOOLS_FIELD)
            .cloned()
            .map(serde_json::from_value::<NetworkToolsSettings>)
            .transpose()?
            .unwrap_or_default();
        Ok(settings)
    }

    /// Merge only the known `networktools` fields, leaving unknown keys inside
    /// the subtree (and every other settings key) untouched.
    pub fn save_networktools_settings(
        &self,
        next: NetworkToolsSettings,
    ) -> Result<NetworkToolsSettings, StorageError> {
        self.update_networktools_settings(|settings| *settings = next)
    }

    /// Read and merge inside one write transaction. Each configuration window
    /// supplies only its own change, even when several saves are in flight.
    pub fn update_networktools_settings(
        &self,
        update: impl FnOnce(&mut NetworkToolsSettings),
    ) -> Result<NetworkToolsSettings, StorageError> {
        let txn = self.db.begin_write()?;
        let mut value = {
            let table = txn.open_table(SETTINGS_TABLE)?;
            match table.get(SETTINGS_DEFAULT)? {
                Some(raw) => deserialize_json(raw.value())?,
                None => default_settings_value(),
            }
        };
        let object = value.as_object_mut().ok_or_else(|| {
            StorageError::InvalidData("settings document must be an object".into())
        })?;
        let subtree = object
            .entry(SETTINGS_NETWORKTOOLS_FIELD)
            .or_insert_with(|| serde_json::json!({}));
        if !subtree.is_object()
            || ["tftp", "ftp", "http"]
                .iter()
                .any(|key| subtree.get(*key).is_some_and(|v| !v.is_object()))
        {
            return Err(StorageError::InvalidData(
                "unsupported networktools settings format".into(),
            ));
        }
        let mut next = serde_json::from_value::<NetworkToolsSettings>(subtree.clone())?;
        update(&mut next);
        next.validate()
            .map_err(|error| StorageError::InvalidData(error.to_string()))?;
        merge_json_objects(subtree, serde_json::to_value(&next)?);
        write_json_in_txn(&txn, SETTINGS_TABLE, SETTINGS_DEFAULT, &value)?;
        txn.commit()?;
        Ok(next)
    }

    pub fn load_keyword_highlights(&self) -> Result<KeywordHighlightConfig, StorageError> {
        let value = self.load_settings_value()?;
        let rules = json_path(&value, &["terminal", "keyword_highlights"])
            .cloned()
            .map(serde_json::from_value::<Vec<KeywordHighlightRule>>)
            .transpose()?
            .unwrap_or_default()
            .into_iter()
            .filter_map(normalize_keyword_highlight_rule)
            .collect();
        let builtin_rules = json_path(&value, &["terminal", "keyword_highlight_builtin_rules"])
            .cloned()
            .map(serde_json::from_value::<std::collections::HashMap<String, bool>>)
            .transpose()?
            .unwrap_or_default();
        // The policy serializes itself, so the stored name and the enum
        // cannot drift apart.
        let engine_policy = json_path(&value, &["terminal", "keyword_highlights_engine_policy"])
            .cloned()
            .and_then(|value| serde_json::from_value::<RegexEnginePolicy>(value).ok())
            .unwrap_or_default();
        Ok(KeywordHighlightConfig {
            enabled: json_bool(&value, &["terminal", "keyword_highlights_enabled"], false),
            across_wrapped_lines: json_bool(
                &value,
                &["terminal", "keyword_highlights_across_wrapped_lines"],
                false,
            ),
            builtin_rules,
            engine_policy,
            rules,
        })
    }

    pub fn save_keyword_highlights(
        &self,
        config: &KeywordHighlightConfig,
    ) -> Result<KeywordHighlightConfig, StorageError> {
        let mut value = self.load_settings_value()?;
        set_nested_json_value(
            &mut value,
            &["terminal", "keyword_highlights_enabled"],
            serde_json::Value::Bool(config.enabled),
        );
        set_nested_json_value(
            &mut value,
            &["terminal", "keyword_highlights_across_wrapped_lines"],
            serde_json::Value::Bool(config.across_wrapped_lines),
        );
        set_nested_json_value(
            &mut value,
            &["terminal", "keyword_highlight_builtin_rules"],
            serde_json::to_value(&config.builtin_rules)?,
        );
        // An older client sees a missing or future policy as Auto. Preserve
        // either representation when only the rules were edited.
        let path = &["terminal", "keyword_highlights_engine_policy"];
        let current = json_path(&value, path)
            .and_then(|raw| serde_json::from_value::<RegexEnginePolicy>(raw.clone()).ok())
            .unwrap_or_default();
        if current != config.engine_policy {
            set_nested_json_value(
                &mut value,
                path,
                serde_json::to_value(config.engine_policy)?,
            );
        }
        let rules = config
            .rules
            .iter()
            .cloned()
            .filter_map(normalize_keyword_highlight_rule)
            .collect::<Vec<_>>();
        set_nested_json_value(
            &mut value,
            &["terminal", "keyword_highlights"],
            serde_json::to_value(rules)?,
        );
        self.save_settings_value(&value)?;
        self.load_keyword_highlights()
    }

    pub fn import_keyword_highlights_json(
        &self,
        raw: &str,
    ) -> Result<(KeywordHighlightConfig, KeywordHighlightImportResult), StorageError> {
        let imported = parse_keyword_highlight_import(raw)?;
        let mut config = self.load_keyword_highlights()?;
        let policy = config.engine_policy;
        let result = merge_keyword_highlight_rules(&mut config.rules, imported, policy);
        if result.imported_rules == 0 && result.updated_rules == 0 {
            return Err(StorageError::InvalidData(keyword_highlight_import_error(
                &result,
            )));
        }
        let saved = self.save_keyword_highlights(&config)?;
        Ok((saved, result))
    }

    pub fn load_quick_commands(&self) -> Result<QuickCommandsConfig, StorageError> {
        self.read_json_table::<QuickCommandsConfig>(SETTINGS_TABLE, SETTINGS_QUICK_COMMANDS)
            .map(|config| config.unwrap_or_default())
    }

    /// Revalidate against the latest catalog while holding the writer lock.
    /// Creating or renaming keeps every category ID, so macros stay attached.
    pub fn edit_quick_command_category(
        &self,
        edit: CategoryEdit,
        name: &str,
    ) -> Result<(QuickCommandsConfig, Result<(), CategoryEditError>), StorageError> {
        let txn = self.db.begin_write()?;
        let mut config = self.load_quick_commands()?;
        let outcome = edit.apply(&mut config.categories, name);
        if outcome.is_ok() {
            write_json_in_txn(&txn, SETTINGS_TABLE, SETTINGS_QUICK_COMMANDS, &config)?;
            txn.commit()?;
        }
        Ok((config, outcome))
    }

    pub fn save_quick_commands(&self, config: QuickCommandsConfig) -> Result<(), StorageError> {
        // Hold the writer lock across reads so category cleanup cannot overwrite a newer macro.
        let txn = self.db.begin_write()?;
        let previous = self.load_quick_commands()?;
        let removed: std::collections::BTreeSet<_> = previous
            .categories
            .iter()
            .filter(|old| {
                !config
                    .categories
                    .iter()
                    .any(|category| category.id == old.id)
            })
            .map(|category| category.id.as_str())
            .collect();
        let macros = if removed.is_empty() {
            None
        } else {
            let mut catalog = self.load_terminal_macros()?;
            for document in &mut catalog.macros {
                if document
                    .category_id
                    .as_deref()
                    .is_some_and(|id| removed.contains(id))
                {
                    document.category_id = None;
                }
            }
            Some(catalog)
        };
        write_json_in_txn(&txn, SETTINGS_TABLE, SETTINGS_QUICK_COMMANDS, &config)?;
        if let Some(catalog) = macros {
            write_json_in_txn(&txn, SETTINGS_TABLE, SETTINGS_TERMINAL_MACROS, &catalog)?;
        }
        txn.commit()?;
        Ok(())
    }

    pub fn upsert_quick_command(
        &self,
        mut command: QuickCommand,
        new_category: Option<QuickCommandCategory>,
    ) -> Result<QuickCommandsConfig, StorageError> {
        let mut config = self.load_quick_commands()?;
        let now = current_time_ms();

        if let Some(category) = new_category
            && !config.categories.iter().any(|item| item.id == category.id)
        {
            config.categories.push(category);
        }

        command.updated_at = Some(now);
        if let Some(existing) = config
            .commands
            .iter_mut()
            .find(|item| item.id == command.id)
        {
            let original_created_at = existing.created_at;
            let original_use_count = existing.use_count;
            *existing = command;
            if original_created_at.is_some() {
                existing.created_at = original_created_at;
            }
            if original_use_count.is_some() {
                existing.use_count = original_use_count;
            }
        } else {
            command.created_at = command.created_at.or(Some(now));
            config.commands.push(command);
        }

        self.save_quick_commands(config.clone())?;
        Ok(config)
    }

    pub fn increment_quick_command_use_count(&self, id: &str) -> Result<(), StorageError> {
        let mut config = self.load_quick_commands()?;
        if let Some(command) = config.commands.iter_mut().find(|command| command.id == id) {
            command.use_count = Some(command.use_count.unwrap_or_default().saturating_add(1));
            command.updated_at = Some(current_time_ms());
            self.save_quick_commands(config)?;
        }
        Ok(())
    }

    pub fn load_ai_settings(&self) -> Result<AiSettings, StorageError> {
        let value = self.load_settings_value()?;
        let mut settings = value
            .get(SETTINGS_AI_FIELD)
            .cloned()
            .map(serde_json::from_value::<AiSettings>)
            .transpose()?
            .unwrap_or_default();
        self.decrypt_ai_settings(&mut settings)?;
        normalize_ai_settings(&mut settings);
        Ok(settings)
    }

    pub fn save_ai_settings(&self, next: AiSettings) -> Result<AiSettings, StorageError> {
        let current = self.load_ai_settings()?;
        let merged = merge_masked_ai_settings(&current, next);
        if let Some(token) = &merged.external_mcp.http_fixed_token {
            nyaterm_core::ai::mcp_http::validate_http_token(token.expose_secret())
                .map_err(|message| StorageError::InvalidData(message.into()))?;
        }
        for (index, credential) in merged.provider_credentials.iter().enumerate() {
            nyaterm_core::ai::provider_settings::custom_header_pairs(credential).map_err(
                |error| StorageError::InvalidData(format!("AI provider {}: {error}", index + 1)),
            )?;
        }
        let mut agent_ids = std::collections::HashSet::new();
        for profile in merged.external_agents.iter().flatten() {
            profile
                .validate()
                .map_err(|message| StorageError::InvalidData(message.into()))?;
            if !agent_ids.insert(&profile.id) {
                return Err(StorageError::InvalidData(
                    "Duplicate Agent profile identity".into(),
                ));
            }
        }
        let encrypted = self.encrypt_ai_settings(merged.clone())?;
        let mut value = self.load_settings_value()?;
        let mut encrypted_value = serde_json::to_value(encrypted)?;
        if let Some(current_value) = value.get(SETTINGS_AI_FIELD) {
            let mut current_value = current_value.clone();
            // Loading repairs missing/duplicate header IDs without reordering or
            // dropping rows. Align the raw IDs before merging extension fields,
            // so that repairs do not discard fields from imported documents.
            if let Some(credentials) = current_value
                .get_mut("provider_credentials")
                .and_then(serde_json::Value::as_array_mut)
            {
                for credential in credentials {
                    let Some(normalized) = current.provider_credentials.iter().find(|item| {
                        credential.get("id").and_then(serde_json::Value::as_str)
                            == Some(item.id.as_str())
                    }) else {
                        continue;
                    };
                    if let Some(headers) = credential
                        .get_mut("extra_headers")
                        .and_then(serde_json::Value::as_array_mut)
                    {
                        for (raw, header) in headers.iter_mut().zip(&normalized.extra_headers) {
                            raw["id"] = serde_json::Value::String(header.id.clone());
                        }
                    }
                }
            }
            merge_unknown_json(&current_value, &mut encrypted_value);
        }
        drop_deprecated_ai_fields(&mut encrypted_value);
        set_nested_json_value(&mut value, &[SETTINGS_AI_FIELD], encrypted_value);
        self.save_settings_value(&value)?;
        Ok(merged)
    }

    fn ensure_tables(&self) -> Result<(), StorageError> {
        let read = self.db.begin_read()?;
        let existing = read
            .list_tables()?
            .map(|table| table.name().to_string())
            .collect::<std::collections::HashSet<_>>();
        let expected = [
            META_TABLE.name(),
            TEXT_DOCS_TABLE.name(),
            GROUPS_TABLE.name(),
            CONNECTIONS_TABLE.name(),
            TUNNELS_TABLE.name(),
            PROXIES_TABLE.name(),
            CREDENTIALS_TABLE.name(),
            OTP_ACCOUNTS_TABLE.name(),
            KNOWN_HOSTS_TABLE.name(),
            RDP_KNOWN_HOSTS_TABLE.name(),
            VNC_KNOWN_HOSTS_TABLE.name(),
            PORTABLE_OPAQUE_ENTITIES_TABLE.name(),
            COMMAND_HISTORY_TABLE.name(),
            completion_history::COMPLETION_HISTORY_TABLE.name(),
            NOTE_FOLDERS_TABLE.name(),
            NOTES_TABLE.name(),
            NOTE_SUMMARIES_TABLE.name(),
            SETTINGS_TABLE.name(),
            IDX_CONNECTIONS_BY_GROUP_TABLE.name(),
            IDX_CONNECTIONS_BY_LAST_USED_TABLE.name(),
            IDX_CONNECTIONS_BY_PROTOCOL_TABLE.name(),
        ];
        if expected.iter().all(|name| existing.contains(*name)) {
            return Ok(());
        }
        drop(read);
        let txn = self.db.begin_write()?;
        txn.open_table(META_TABLE)?;
        txn.open_table(TEXT_DOCS_TABLE)?;
        txn.open_table(GROUPS_TABLE)?;
        txn.open_table(CONNECTIONS_TABLE)?;
        txn.open_table(TUNNELS_TABLE)?;
        txn.open_table(PROXIES_TABLE)?;
        txn.open_table(CREDENTIALS_TABLE)?;
        txn.open_table(OTP_ACCOUNTS_TABLE)?;
        txn.open_table(KNOWN_HOSTS_TABLE)?;
        txn.open_table(RDP_KNOWN_HOSTS_TABLE)?;
        txn.open_table(VNC_KNOWN_HOSTS_TABLE)?;
        txn.open_table(PORTABLE_OPAQUE_ENTITIES_TABLE)?;
        txn.open_table(COMMAND_HISTORY_TABLE)?;
        txn.open_table(completion_history::COMPLETION_HISTORY_TABLE)?;
        txn.open_table(NOTE_FOLDERS_TABLE)?;
        txn.open_table(NOTES_TABLE)?;
        txn.open_table(NOTE_SUMMARIES_TABLE)?;
        txn.open_table(SETTINGS_TABLE)?;
        txn.open_table(IDX_CONNECTIONS_BY_GROUP_TABLE)?;
        txn.open_table(IDX_CONNECTIONS_BY_LAST_USED_TABLE)?;
        txn.open_table(IDX_CONNECTIONS_BY_PROTOCOL_TABLE)?;
        txn.commit()?;
        Ok(())
    }

    fn list_json_by_prefix<T>(
        &self,
        definition: TableDefinition<&str, &[u8]>,
        prefix: &str,
    ) -> Result<Vec<T>, StorageError>
    where
        T: DeserializeOwned,
    {
        let txn = self.db.begin_read()?;
        let table = match txn.open_table(definition) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let mut values = Vec::new();
        for entry in table.iter()? {
            let (key, value) = entry?;
            if key.value().starts_with(prefix) {
                values.push(deserialize_json(value.value())?);
            }
        }
        Ok(values)
    }

    /// Same as [`Self::list_json_by_prefix`] except that undecodable records are
    /// skipped and reported rather than failing the whole listing.
    fn list_json_by_prefix_tolerant<T>(
        &self,
        definition: TableDefinition<&str, &[u8]>,
        prefix: &str,
    ) -> Result<(Vec<T>, Vec<SkippedConnectionRecord>), StorageError>
    where
        T: DeserializeOwned,
    {
        let txn = self.db.begin_read()?;
        let table = match txn.open_table(definition) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok((Vec::new(), Vec::new())),
            Err(error) => return Err(error.into()),
        };
        let mut values = Vec::new();
        let mut skipped = Vec::new();
        for entry in table.iter()? {
            let (key, value) = entry?;
            if !key.value().starts_with(prefix) {
                continue;
            }
            match deserialize_json(value.value()) {
                Ok(decoded) => values.push(decoded),
                Err(error) => skipped.push(SkippedConnectionRecord {
                    key: key.value().to_string(),
                    error: error.to_string(),
                }),
            }
        }
        Ok((values, skipped))
    }

    fn read_json_table<T>(
        &self,
        definition: TableDefinition<&str, &[u8]>,
        key: &str,
    ) -> Result<Option<T>, StorageError>
    where
        T: DeserializeOwned,
    {
        let txn = self.db.begin_read()?;
        let table = match txn.open_table(definition) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let Some(raw) = table.get(key)? else {
            return Ok(None);
        };
        Ok(Some(deserialize_json(raw.value())?))
    }

    fn hydrate_connection_passwords(
        &self,
        connections: &mut [SavedConnection],
    ) -> Result<(), StorageError> {
        let mut master_key_token = self.load_master_key_token()?;
        let crypto = self.credential_crypto()?;
        let records = {
            let txn = self.db.begin_read()?;
            let table = match txn.open_table(CREDENTIALS_TABLE) {
                Ok(table) => table,
                Err(redb::TableError::TableDoesNotExist(_)) => return Ok(()),
                Err(error) => return Err(error.into()),
            };
            let mut records: Vec<(usize, ConnectionPasswordRecord)> = Vec::new();
            for (index, connection) in connections.iter_mut().enumerate() {
                let Some(auth) = connection.auth.as_mut() else {
                    continue;
                };
                if let (Some(master_key_token), Some(password)) = (
                    master_key_token.as_deref(),
                    auth.password
                        .as_ref()
                        .map(nyaterm_core::SecretString::expose_secret),
                ) && let Ok(plaintext) = crypto.decrypt_secret(master_key_token, password)
                {
                    auth.password = Some(plaintext.into());
                    auth.has_password = false;
                    continue;
                }
                let key = entity_key(CONNECTION_PASSWORD_PREFIX, &connection.id);
                if let Some(raw) = table.get(key.as_str())? {
                    records.push((index, deserialize_json(raw.value())?));
                }
            }
            records
        };

        let mut migrated_records = Vec::new();
        for (index, mut record) in records {
            let stored_password = record.password.expose_secret();
            let auth = connections[index]
                .auth
                .as_mut()
                .expect("connection auth existed while reading its password record");
            if let Some(master_key_token) = master_key_token.as_deref()
                && let Ok(plaintext) = crypto.decrypt_secret(master_key_token, stored_password)
            {
                auth.password = Some(plaintext.into());
                auth.has_password = false;
                continue;
            }

            if !could_be_current_secret_ciphertext(stored_password) {
                let token = match master_key_token.clone() {
                    Some(token) => token,
                    None => match self.get_or_create_master_key_token(&crypto) {
                        Ok(token) => {
                            master_key_token = Some(token.clone());
                            token
                        }
                        Err(_) => {
                            auth.password = Some(record.password);
                            auth.has_password = true;
                            continue;
                        }
                    },
                };
                if let Ok(ciphertext) = crypto.encrypt_secret(&token, stored_password) {
                    let plaintext = record.password.clone();
                    record.password = ciphertext.into();
                    record.updated_at_ms = current_time_ms();
                    migrated_records.push(record);
                    auth.password = Some(plaintext);
                    auth.has_password = false;
                    continue;
                }
            }

            auth.password = Some(record.password);
            auth.has_password = true;
        }

        if !migrated_records.is_empty() {
            let txn = self.db.begin_write()?;
            for record in &migrated_records {
                write_json_in_txn(
                    &txn,
                    CREDENTIALS_TABLE,
                    &entity_key(CONNECTION_PASSWORD_PREFIX, &record.connection_id),
                    record,
                )?;
            }
            txn.commit()?;
        }
        Ok(())
    }

    fn prepare_connection_for_storage(
        &self,
        connection: &SavedConnection,
    ) -> Result<PreparedConnectionForStorage, StorageError> {
        let mut prepared =
            self.prepare_connections_for_storage(std::slice::from_ref(connection))?;
        Ok(prepared.remove(0))
    }

    fn prepare_connections_for_storage(
        &self,
        connections: &[SavedConnection],
    ) -> Result<Vec<PreparedConnectionForStorage>, StorageError> {
        for connection in connections {
            if let ConnectionType::Et { et, .. } = &connection.config {
                et.validate()
                    .map_err(|error| StorageError::InvalidData(error.into()))?;
            }
            if let ConnectionType::Mosh { mosh, .. } = &connection.config {
                mosh.validate()
                    .map_err(|error| StorageError::InvalidData(error.into()))?;
            }
        }
        let crypto = self.credential_crypto()?;
        let master_key_token = if connections
            .iter()
            .any(connection_inline_password_requires_encryption)
        {
            Some(self.get_or_create_master_key_token(&crypto)?)
        } else {
            None
        };
        prepare_connections_for_storage(connections, &crypto, master_key_token.as_deref())
    }

    fn credential_crypto(&self) -> Result<CredentialCrypto, StorageError> {
        let bootstrap = CredentialCrypto::new(self.portable_key_path.clone(), None);
        let master_password = self
            .load_encrypted_master_password()?
            .and_then(|token| bootstrap.decrypt_settings_secret(&token).ok())
            .map(Into::into);
        Ok(CredentialCrypto::new(
            self.portable_key_path.clone(),
            master_password,
        ))
    }

    fn ensure_portable_key(&self) -> Result<(), StorageError> {
        let Some(path) = self.portable_key_path.as_deref() else {
            return Ok(());
        };

        match validate_portable_key(path) {
            Ok(()) => return Ok(()),
            Err(CredentialCryptoError::ReadPortableKey { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }

        if self.load_master_key_token()?.is_some()
            || self.load_encrypted_master_password()?.is_some()
        {
            return Err(StorageError::MissingPortableKey {
                path: path.to_path_buf(),
            });
        }

        create_portable_key(path)
    }

    fn load_encrypted_master_password(&self) -> Result<Option<String>, StorageError> {
        let value = self.load_settings_value()?;
        Ok(value
            .get("security")
            .and_then(|security| security.get("master_password"))
            .and_then(|master_password| master_password.as_str())
            .filter(|master_password| !master_password.is_empty())
            .map(ToOwned::to_owned))
    }

    fn load_settings_value(&self) -> Result<serde_json::Value, StorageError> {
        let txn = self.db.begin_read()?;
        let table = match txn.open_table(SETTINGS_TABLE) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(default_settings_value()),
            Err(error) => return Err(error.into()),
        };
        let Some(raw) = table.get(SETTINGS_DEFAULT)? else {
            return Ok(default_settings_value());
        };
        deserialize_json(raw.value())
    }

    fn load_settings_doc_value(
        &self,
        key: &str,
        fallback: serde_json::Value,
    ) -> Result<serde_json::Value, StorageError> {
        let txn = self.db.begin_read()?;
        let table = match txn.open_table(SETTINGS_TABLE) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(fallback),
            Err(error) => return Err(error.into()),
        };
        let Some(raw) = table.get(key)? else {
            return Ok(fallback);
        };
        deserialize_json(raw.value())
    }

    fn save_settings_value(&self, value: &serde_json::Value) -> Result<(), StorageError> {
        let txn = self.db.begin_write()?;
        write_json_in_txn(&txn, SETTINGS_TABLE, SETTINGS_DEFAULT, value)?;
        txn.commit()?;
        Ok(())
    }

    fn save_settings_doc_value(
        &self,
        key: &str,
        value: &serde_json::Value,
    ) -> Result<(), StorageError> {
        let txn = self.db.begin_write()?;
        write_json_in_txn(&txn, SETTINGS_TABLE, key, value)?;
        txn.commit()?;
        Ok(())
    }

    fn decrypt_ai_settings(&self, settings: &mut AiSettings) -> Result<(), StorageError> {
        let crypto = self.credential_crypto()?;
        let master_key_token = self.load_master_key_token()?;
        let master_key_token = master_key_token.as_deref();
        settings.external_mcp.http_fixed_token = decrypt_optional_secret(
            &crypto,
            master_key_token,
            &settings.external_mcp.http_fixed_token,
        )?;
        for profile in settings.external_agents.iter_mut().flatten() {
            for variable in &mut profile.environment {
                variable.value = decrypt_optional_secret(
                    &crypto,
                    master_key_token,
                    &Some(variable.value.clone()),
                )?
                .unwrap_or_default();
            }
        }
        settings.proxy.password =
            decrypt_optional_secret(&crypto, master_key_token, &settings.proxy.password)?;
        for profile in &mut settings.provider_profiles {
            profile.api_key = decrypt_optional_secret(&crypto, master_key_token, &profile.api_key)?;
        }
        for credential in &mut settings.provider_credentials {
            credential.api_key =
                decrypt_optional_secret(&crypto, master_key_token, &credential.api_key)?;
            for header in &mut credential.extra_headers {
                let value = std::mem::take(&mut header.value);
                header.value = decrypt_optional_secret(
                    &crypto,
                    master_key_token,
                    &Some(value).filter(|value| !value.is_empty()),
                )?
                .unwrap_or_default();
            }
        }
        Ok(())
    }

    fn encrypt_ai_settings(&self, mut settings: AiSettings) -> Result<AiSettings, StorageError> {
        let crypto = self.credential_crypto()?;
        let master_key_token = if ai_settings_has_secret(&settings) {
            Some(self.get_or_create_master_key_token(&crypto)?)
        } else {
            None
        };
        encrypt_ai_settings_secrets(&mut settings, &crypto, master_key_token.as_deref())?;
        Ok(settings)
    }

    fn decrypt_translation_settings(
        &self,
        settings: &mut TranslationSettings,
    ) -> Result<(), StorageError> {
        let crypto = self.credential_crypto()?;
        let master_key_token = self.load_master_key_token()?;
        let master_key_token = master_key_token.as_deref();
        settings.deepl_api_key =
            decrypt_legacy_plaintext_secret(&crypto, master_key_token, &settings.deepl_api_key)?;
        settings.baidu_app_key =
            decrypt_legacy_plaintext_secret(&crypto, master_key_token, &settings.baidu_app_key)?;
        settings.ali_app_key =
            decrypt_legacy_plaintext_secret(&crypto, master_key_token, &settings.ali_app_key)?;
        settings.youdao_app_key =
            decrypt_legacy_plaintext_secret(&crypto, master_key_token, &settings.youdao_app_key)?;
        Ok(())
    }

    fn encrypt_translation_settings(
        &self,
        mut settings: TranslationSettings,
    ) -> Result<TranslationSettings, StorageError> {
        let crypto = self.credential_crypto()?;
        let master_key_token = if translation_settings_has_secret(&settings) {
            Some(self.get_or_create_master_key_token(&crypto)?)
        } else {
            None
        };
        let master_key_token = master_key_token.as_deref();
        settings.deepl_api_key =
            encrypt_string_secret(&crypto, master_key_token, &settings.deepl_api_key)?;
        settings.baidu_app_key =
            encrypt_string_secret(&crypto, master_key_token, &settings.baidu_app_key)?;
        settings.ali_app_key =
            encrypt_string_secret(&crypto, master_key_token, &settings.ali_app_key)?;
        settings.youdao_app_key =
            encrypt_string_secret(&crypto, master_key_token, &settings.youdao_app_key)?;
        Ok(settings)
    }

    fn get_or_create_master_key_token(
        &self,
        crypto: &CredentialCrypto,
    ) -> Result<String, StorageError> {
        if let Some(token) = self.load_master_key_token()? {
            return Ok(token);
        }
        let token = crypto.generate_master_key_token()?;
        self.save_master_key_token(&token)?;
        Ok(token)
    }

    fn save_master_key_token(&self, token: &str) -> Result<(), StorageError> {
        let txn = self.db.begin_write()?;
        txn.open_table(META_TABLE)?.insert(META_MASTER_KEY, token)?;
        txn.open_table(TEXT_DOCS_TABLE)?
            .insert(LEGACY_TEXT_MASTER_KEY, token)?;
        txn.commit()?;
        Ok(())
    }

    fn load_master_key_token(&self) -> Result<Option<String>, StorageError> {
        if let Some(token) = self.read_string_table(META_TABLE, META_MASTER_KEY)? {
            return Ok(Some(token));
        }
        self.read_string_table(TEXT_DOCS_TABLE, LEGACY_TEXT_MASTER_KEY)
    }

    fn read_string_table(
        &self,
        definition: TableDefinition<&str, &str>,
        key: &str,
    ) -> Result<Option<String>, StorageError> {
        let txn = self.db.begin_read()?;
        let table = match txn.open_table(definition) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        Ok(table.get(key)?.map(|raw| raw.value().to_string()))
    }

    fn list_raw_by_prefix(
        &self,
        definition: TableDefinition<&str, &[u8]>,
        prefix: &str,
    ) -> Result<Vec<(String, Vec<u8>)>, StorageError> {
        let txn = self.db.begin_read()?;
        let table = match txn.open_table(definition) {
            Ok(table) => table,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let mut values = Vec::new();
        for entry in table.iter()? {
            let (key, value) = entry?;
            if key.value().starts_with(prefix) {
                values.push((key.value().to_string(), value.value().to_vec()));
            }
        }
        Ok(values)
    }

    fn list_raw_json_values_by_prefix(
        &self,
        definition: TableDefinition<&str, &[u8]>,
        prefix: &str,
    ) -> Result<Vec<serde_json::Value>, StorageError> {
        self.list_raw_by_prefix(definition, prefix)?
            .into_iter()
            .map(|(_, value)| serde_json::from_slice(&value).map_err(StorageError::from))
            .collect()
    }
}

fn encrypt_ai_settings_secrets(
    settings: &mut AiSettings,
    crypto: &CredentialCrypto,
    master_key_token: Option<&str>,
) -> Result<(), StorageError> {
    settings.external_mcp.http_fixed_token = encrypt_optional_secret(
        crypto,
        master_key_token,
        &settings.external_mcp.http_fixed_token,
    )?;
    for profile in settings.external_agents.iter_mut().flatten() {
        for variable in &mut profile.environment {
            variable.value =
                encrypt_optional_secret(crypto, master_key_token, &Some(variable.value.clone()))?
                    .unwrap_or_default();
        }
    }
    settings.proxy.password =
        encrypt_optional_secret(crypto, master_key_token, &settings.proxy.password)?;
    for profile in &mut settings.provider_profiles {
        profile.api_key = encrypt_optional_secret(crypto, master_key_token, &profile.api_key)?;
    }
    for credential in &mut settings.provider_credentials {
        credential.api_key =
            encrypt_optional_secret(crypto, master_key_token, &credential.api_key)?;
        for header in &mut credential.extra_headers {
            let value = std::mem::take(&mut header.value);
            header.value = encrypt_optional_secret(
                crypto,
                master_key_token,
                &Some(value).filter(|value| !value.is_empty()),
            )?
            .unwrap_or_default();
        }
    }
    Ok(())
}

fn merge_unknown_json(current: &serde_json::Value, next: &mut serde_json::Value) {
    match (current, next) {
        (serde_json::Value::Object(current), serde_json::Value::Object(next)) => {
            for (key, current_value) in current {
                if let Some(next_value) = next.get_mut(key) {
                    merge_unknown_json(current_value, next_value);
                } else {
                    next.insert(key.clone(), current_value.clone());
                }
            }
        }
        (serde_json::Value::Array(current), serde_json::Value::Array(next)) => {
            for next_item in next {
                let Some(id) = next_item.get("id").and_then(serde_json::Value::as_str) else {
                    continue;
                };
                if let Some(current_item) = current
                    .iter()
                    .find(|item| item.get("id").and_then(serde_json::Value::as_str) == Some(id))
                {
                    merge_unknown_json(current_item, next_item);
                }
            }
        }
        _ => {}
    }
}

fn drop_deprecated_ai_fields(value: &mut serde_json::Value) {
    if let Some(external_mcp) = value
        .get_mut("external_mcp")
        .and_then(serde_json::Value::as_object_mut)
    {
        external_mcp.remove("server_mode");
        external_mcp.remove("idle_timeout_minutes");
    }
}

fn lower_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        encoded.push(HEX[(byte >> 4) as usize] as char);
        encoded.push(HEX[(byte & 0x0f) as usize] as char);
    }
    encoded
}

fn validate_portable_key(path: &Path) -> Result<(), CredentialCryptoError> {
    let material =
        std::fs::read_to_string(path).map_err(|source| CredentialCryptoError::ReadPortableKey {
            path: path.to_path_buf(),
            source,
        })?;
    if material.trim().is_empty() {
        return Err(CredentialCryptoError::EmptyPortableKey(path.to_path_buf()));
    }
    Ok(())
}

fn create_portable_key(path: &Path) -> Result<(), StorageError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| StorageError::CreateDir {
            path: parent.to_path_buf(),
            source,
        })?;
    }

    let material = B64.encode(rand::rng().random::<[u8; 32]>());
    let mut file = match OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(file) => file,
        Err(source) if source.kind() == std::io::ErrorKind::AlreadyExists => {
            return validate_portable_key(path).map_err(Into::into);
        }
        Err(source) => {
            return Err(StorageError::CreatePortableKey {
                path: path.to_path_buf(),
                source,
            });
        }
    };

    if let Err(source) = file
        .write_all(material.as_bytes())
        .and_then(|()| file.sync_all())
    {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(StorageError::CreatePortableKey {
            path: path.to_path_buf(),
            source,
        });
    }
    Ok(())
}

fn connection_inline_password_requires_encryption(connection: &SavedConnection) -> bool {
    connection.auth.as_ref().is_some_and(|auth| {
        !auth.has_password
            && auth
                .password
                .as_ref()
                .is_some_and(|password| !password.is_empty())
    })
}

fn prepare_connections_for_storage(
    connections: &[SavedConnection],
    crypto: &CredentialCrypto,
    master_key_token: Option<&str>,
) -> Result<Vec<PreparedConnectionForStorage>, StorageError> {
    connections
        .iter()
        .map(|connection| {
            let mut connection = connection.clone();
            if let Some(auth) = connection.auth.as_mut()
                && !auth.has_password
                && let Some(password) = auth
                    .password
                    .as_ref()
                    .filter(|password| !password.is_empty())
            {
                let token = master_key_token.ok_or(StorageError::MissingMasterKey)?;
                auth.password = Some(
                    crypto
                        .encrypt_secret(token, password.expose_secret())?
                        .into(),
                );
                auth.has_password = true;
            }
            Ok(PreparedConnectionForStorage(connection))
        })
        .collect()
}

fn could_be_current_secret_ciphertext(value: &str) -> bool {
    B64.decode(value.trim())
        .is_ok_and(|decoded| decoded.len() >= 12 + 16)
}

fn replace_sessions_in_txn(
    txn: &redb::WriteTransaction,
    config: &SessionsConfig,
    prepared_connections: &[PreparedConnectionForStorage],
) -> Result<(), StorageError> {
    clear_prefix_in_txn(txn, GROUPS_TABLE, GROUP_PREFIX)?;
    clear_prefix_in_txn(txn, CONNECTIONS_TABLE, CONNECTION_PREFIX)?;
    clear_prefix_in_txn(txn, CREDENTIALS_TABLE, CONNECTION_PASSWORD_PREFIX)?;
    clear_string_table(txn, IDX_CONNECTIONS_BY_GROUP_TABLE)?;
    clear_string_table(txn, IDX_CONNECTIONS_BY_LAST_USED_TABLE)?;
    clear_string_table(txn, IDX_CONNECTIONS_BY_PROTOCOL_TABLE)?;
    clear_prefix_in_txn(txn, CONNECTIONS_TABLE, "connection_custom_icons/")?;
    for icon in &config.custom_icons {
        write_json_in_txn(
            txn,
            CONNECTIONS_TABLE,
            &entity_key("connection_custom_icons/", &icon.id),
            icon,
        )?;
    }
    for group in &config.groups {
        save_group_in_txn(txn, group)?;
    }
    for connection in prepared_connections {
        save_connection_with_clean_indexes_in_txn(txn, connection)?;
    }
    Ok(())
}

fn save_group_in_txn(txn: &redb::WriteTransaction, group: &Group) -> Result<(), StorageError> {
    let mut group = group.clone();
    let now = current_time_ms();
    let key = entity_key(GROUP_PREFIX, &group.id);
    if group.created_at_ms.is_none() {
        group.created_at_ms = existing_group_created_at(txn, &key)?.or(Some(now));
    }
    group.updated_at_ms = Some(now);
    let current = txn
        .open_table(GROUPS_TABLE)?
        .get(key.as_str())?
        .map(|raw| serde_json::from_slice::<serde_json::Value>(raw.value()))
        .transpose()?;
    let reparented = current.as_ref().is_some_and(|old| {
        old.get("parent_id").and_then(serde_json::Value::as_str) != group.parent_id.as_deref()
    });
    if reparented || (current.is_none() && group.tree_order.is_none()) {
        group.tree_order =
            connection_tree::append_tree_order_in_txn(txn, group.parent_id.as_deref())?;
    }
    let mut next = serde_json::to_value(&group)?;
    if let (Some(current), Some(next)) = (
        current.as_ref().and_then(serde_json::Value::as_object),
        next.as_object_mut(),
    ) {
        // Group has no extension map. Preserve unknown persisted properties
        // while allowing every known optional field to be explicitly cleared.
        for (field, value) in current {
            if !matches!(
                field.as_str(),
                "id" | "name"
                    | "parent_id"
                    | "sort_order"
                    | "tree_order"
                    | "created_at_ms"
                    | "updated_at_ms"
            ) {
                next.insert(field.clone(), value.clone());
            }
        }
    }
    write_json_in_txn(txn, GROUPS_TABLE, &key, &next)
}

fn existing_group_created_at(
    txn: &redb::WriteTransaction,
    key: &str,
) -> Result<Option<u64>, StorageError> {
    let table = txn.open_table(GROUPS_TABLE)?;
    let Some(raw) = table.get(key)? else {
        return Ok(None);
    };
    let group: Group = deserialize_json(raw.value())?;
    Ok(group.created_at_ms)
}

fn save_connection_in_txn(
    txn: &redb::WriteTransaction,
    connection: &PreparedConnectionForStorage,
) -> Result<(), StorageError> {
    remove_connection_index_entries(txn, &connection.0.id)?;
    save_connection_with_clean_indexes_in_txn(txn, connection)
}

/// Call only after removing every index entry for the affected identities in
/// this transaction. Bulk writers clean the indexes once, including stale
/// entries written by older versions, instead of scanning for every resource.
fn save_connection_with_clean_indexes_in_txn(
    txn: &redb::WriteTransaction,
    connection: &PreparedConnectionForStorage,
) -> Result<(), StorageError> {
    save_connection_with_clean_indexes_checked_in_txn(txn, connection, true)
}

fn save_connection_with_clean_indexes_checked_in_txn(
    txn: &redb::WriteTransaction,
    connection: &PreparedConnectionForStorage,
    validate_agent: bool,
) -> Result<(), StorageError> {
    // User configuration writes also invalidate an in-flight V4 Apply when
    // only a device-local binding changed. Runtime usage/monitoring writes use
    // their own paths and do not pass through this user-save boundary.
    cloud_sync_v4::record_change(txn)?;
    let mut connection = connection.0.clone();
    // Canonicalize legacy fields before every write so input-only aliases are
    // never silently discarded by unrelated updates.
    migrate_legacy_ssh_agent_settings(&mut connection);
    if let ConnectionType::Ssh {
        auth_agent_policy, ..
    }
    | ConnectionType::Et {
        auth_agent_policy, ..
    }
    | ConnectionType::Mosh {
        auth_agent_policy, ..
    } = &connection.config
    {
        auth_agent_policy.validate().map_err(|error| {
            StorageError::InvalidData(format!("invalid SSH Agent login policy: {error:?}"))
        })?;
    }
    if validate_agent
        && let ConnectionType::Ssh {
            agent_forwarding_config: Some(config),
            ..
        } = &connection.config
    {
        validate_ssh_agent_forwarding_config(config).map_err(|error| {
            StorageError::InvalidData(format!(
                "invalid SSH Agent forwarding configuration: {error:?}"
            ))
        })?;
    }
    let now = current_time_ms();
    let connection_key = entity_key(CONNECTION_PREFIX, &connection.id);
    let previous: Option<SavedConnection> = txn
        .open_table(CONNECTIONS_TABLE)?
        .get(connection_key.as_str())?
        .map(|raw| deserialize_json(raw.value()))
        .transpose()?;
    if previous
        .as_ref()
        .is_some_and(|old| old.group_id != connection.group_id)
        || (previous.is_none() && connection.tree_order.is_none())
    {
        connection.tree_order =
            connection_tree::append_tree_order_in_txn(txn, connection.group_id.as_deref())?;
    }

    if connection.created_at_ms.is_none() {
        connection.created_at_ms =
            existing_connection_created_at(txn, &connection_key)?.or(Some(now));
    }
    connection.updated_at_ms = Some(now);

    delete_connection_password_in_txn(txn, &connection.id)?;
    if let Some(auth) = connection.auth.as_mut() {
        if let Some(password) = auth.password.take().filter(|value| !value.is_empty()) {
            if !auth.has_password {
                return Err(StorageError::InvalidData(
                    "connection inline password reached storage without encryption".to_string(),
                ));
            }
            let record = ConnectionPasswordRecord {
                id: connection.id.clone(),
                connection_id: connection.id.clone(),
                password,
                created_at_ms: now,
                updated_at_ms: now,
            };
            write_json_in_txn(
                txn,
                CREDENTIALS_TABLE,
                &entity_key(CONNECTION_PASSWORD_PREFIX, &connection.id),
                &record,
            )?;
        }
        auth.has_password = false;
    }

    write_json_in_txn(txn, CONNECTIONS_TABLE, &connection_key, &connection)?;
    insert_connection_indexes(txn, &connection)?;
    Ok(())
}

fn existing_connection_created_at(
    txn: &redb::WriteTransaction,
    key: &str,
) -> Result<Option<u64>, StorageError> {
    let table = txn.open_table(CONNECTIONS_TABLE)?;
    let Some(raw) = table.get(key)? else {
        return Ok(None);
    };
    let mut connection: SavedConnection = deserialize_json(raw.value())?;
    migrate_legacy_ssh_agent_settings(&mut connection);
    Ok(connection.created_at_ms)
}

fn delete_connections_in_txn(
    txn: &redb::WriteTransaction,
    connection_ids: &std::collections::BTreeSet<&str>,
) -> Result<(), StorageError> {
    for connection_id in connection_ids {
        let key = entity_key(CONNECTION_PREFIX, connection_id);
        cloud_sync_v4::record_remove(txn, CONNECTIONS_TABLE, &key)?;
        txn.open_table(CONNECTIONS_TABLE)?.remove(key.as_str())?;
        delete_connection_password_in_txn(txn, connection_id)?;
    }
    // Scan each index once for the entire batch, including stale legacy rows.
    remove_connection_indexes_for_ids(txn, connection_ids)
}

fn delete_connection_password_in_txn(
    txn: &redb::WriteTransaction,
    connection_id: &str,
) -> Result<(), StorageError> {
    cloud_sync_v4::record_change(txn)?;
    txn.open_table(CREDENTIALS_TABLE)?
        .remove(entity_key(CONNECTION_PASSWORD_PREFIX, connection_id).as_str())?;
    Ok(())
}

fn insert_connection_indexes(
    txn: &redb::WriteTransaction,
    connection: &SavedConnection,
) -> Result<(), StorageError> {
    let group_id = connection.group_id.as_deref().unwrap_or_default();
    let group_key = format!(
        "{}|{}|{}",
        group_id,
        padded_i64(i64::from(connection.sort_order)),
        connection.id
    );
    txn.open_table(IDX_CONNECTIONS_BY_GROUP_TABLE)?
        .insert(group_key.as_str(), connection.id.as_str())?;

    let last_used = connection.last_used_at_ms.unwrap_or_default();
    let reverse = u64::MAX.saturating_sub(last_used);
    let last_used_key = format!("{reverse:020}|{}", connection.id);
    txn.open_table(IDX_CONNECTIONS_BY_LAST_USED_TABLE)?
        .insert(last_used_key.as_str(), connection.id.as_str())?;

    let protocol_key = format!(
        "{}|{}",
        connection.kind_label().to_lowercase(),
        connection.id
    );
    txn.open_table(IDX_CONNECTIONS_BY_PROTOCOL_TABLE)?
        .insert(protocol_key.as_str(), connection.id.as_str())?;

    Ok(())
}

fn remove_connection_index_entries(
    txn: &redb::WriteTransaction,
    connection_id: &str,
) -> Result<(), StorageError> {
    remove_connection_indexes_for_ids(txn, &std::collections::BTreeSet::from([connection_id]))
}

fn remove_connection_indexes_for_ids(
    txn: &redb::WriteTransaction,
    connection_ids: &std::collections::BTreeSet<&str>,
) -> Result<(), StorageError> {
    if connection_ids.is_empty() {
        return Ok(());
    }
    // Match suffixes at every separator, preserving the compatibility cleanup
    // even for legacy IDs containing `|` or rows with an inconsistent value.
    for definition in [
        IDX_CONNECTIONS_BY_GROUP_TABLE,
        IDX_CONNECTIONS_BY_LAST_USED_TABLE,
        IDX_CONNECTIONS_BY_PROTOCOL_TABLE,
    ] {
        let mut table = txn.open_table(definition)?;
        let mut keys = Vec::new();
        for entry in table.iter()? {
            let (key, value) = entry?;
            if connection_ids.contains(value.value())
                || key
                    .value()
                    .match_indices('|')
                    .any(|(index, _)| connection_ids.contains(&key.value()[index + 1..]))
            {
                keys.push(key.value().to_string());
            }
        }
        for key in keys {
            table.remove(key.as_str())?;
        }
    }
    Ok(())
}

fn clear_prefix_in_txn(
    txn: &redb::WriteTransaction,
    definition: TableDefinition<&str, &[u8]>,
    prefix: &str,
) -> Result<(), StorageError> {
    let table = txn.open_table(definition)?;
    let mut keys = Vec::new();
    for entry in table.iter()? {
        let (key, _) = entry?;
        if key.value().starts_with(prefix) {
            keys.push(key.value().to_string());
        }
    }
    drop(table);

    for key in &keys {
        cloud_sync_v4::record_remove(txn, definition, key)?;
    }
    let mut table = txn.open_table(definition)?;
    for key in keys {
        table.remove(key.as_str())?;
    }
    Ok(())
}

fn clear_string_table(
    txn: &redb::WriteTransaction,
    definition: TableDefinition<&str, &str>,
) -> Result<(), StorageError> {
    let table = txn.open_table(definition)?;
    let keys = table
        .iter()?
        .map(|entry| entry.map(|(key, _)| key.value().to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    drop(table);

    let mut table = txn.open_table(definition)?;
    for key in keys {
        table.remove(key.as_str())?;
    }
    Ok(())
}

fn decrypt_optional_secret(
    crypto: &CredentialCrypto,
    master_key_token: Option<&str>,
    value: &Option<nyaterm_core::SecretString>,
) -> Result<Option<nyaterm_core::SecretString>, StorageError> {
    let Some(value) = value
        .as_ref()
        .map(nyaterm_core::SecretString::expose_secret)
        .filter(|value| !value.is_empty())
    else {
        return Ok(None);
    };
    let Some(master_key_token) = master_key_token else {
        return Err(StorageError::MissingMasterKey);
    };
    crypto
        .decrypt_secret(master_key_token, value)
        .map(Into::into)
        .map(Some)
        .map_err(StorageError::from)
}

fn encrypt_optional_secret(
    crypto: &CredentialCrypto,
    master_key_token: Option<&str>,
    value: &Option<nyaterm_core::SecretString>,
) -> Result<Option<nyaterm_core::SecretString>, StorageError> {
    let Some(value) = value
        .as_ref()
        .map(nyaterm_core::SecretString::expose_secret)
        .filter(|value| !value.is_empty())
    else {
        return Ok(None);
    };
    let Some(master_key_token) = master_key_token else {
        return Err(StorageError::MissingMasterKey);
    };
    crypto
        .encrypt_secret(master_key_token, value)
        .map(Into::into)
        .map(Some)
        .map_err(StorageError::from)
}

fn decrypt_legacy_plaintext_secret(
    crypto: &CredentialCrypto,
    master_key_token: Option<&str>,
    value: &nyaterm_core::SecretString,
) -> Result<nyaterm_core::SecretString, StorageError> {
    let value = value.expose_secret().trim();
    if value.is_empty() {
        return Ok(nyaterm_core::SecretString::default());
    }
    let Some(master_key_token) = master_key_token else {
        return Ok(value.into());
    };
    Ok(crypto
        .decrypt_secret(master_key_token, value)
        .unwrap_or_else(|_| value.to_string())
        .into())
}

fn encrypt_string_secret(
    crypto: &CredentialCrypto,
    master_key_token: Option<&str>,
    value: &nyaterm_core::SecretString,
) -> Result<nyaterm_core::SecretString, StorageError> {
    let value = value.expose_secret().trim();
    if value.is_empty() {
        return Ok(nyaterm_core::SecretString::default());
    }
    let Some(master_key_token) = master_key_token else {
        return Err(StorageError::MissingMasterKey);
    };
    crypto
        .encrypt_secret(master_key_token, value)
        .map(Into::into)
        .map_err(StorageError::from)
}

fn optional_secret_present(value: &Option<nyaterm_core::SecretString>) -> bool {
    value.as_ref().is_some_and(|value| !value.is_empty())
}

fn write_json_in_txn<T>(
    txn: &redb::WriteTransaction,
    definition: TableDefinition<&str, &[u8]>,
    key: &str,
    value: &T,
) -> Result<(), StorageError>
where
    T: Serialize,
{
    let bytes = serde_json::to_vec(value)?;
    cloud_sync_v4::record_write(txn, definition, key, &bytes)?;
    txn.open_table(definition)?.insert(key, bytes.as_slice())?;
    Ok(())
}

fn deserialize_json<T>(value: &[u8]) -> Result<T, StorageError>
where
    T: DeserializeOwned,
{
    Ok(serde_json::from_slice(value)?)
}

fn entity_key(prefix: &str, id: &str) -> String {
    format!("{prefix}{id}")
}

fn sort_connections(connections: &mut [SavedConnection]) {
    connections.sort_by(|left, right| {
        left.group_id
            .cmp(&right.group_id)
            .then(left.sort_order.cmp(&right.sort_order))
            .then(left.name.cmp(&right.name))
            .then(left.id.cmp(&right.id))
    });
}

fn default_settings_value() -> serde_json::Value {
    serde_json::json!({
        "general": {
            "startup_restore": false,
            "startup_restore_window_layout": true,
            "minimize_to_tray": false,
            "launch_at_login": false,
            "quake_mode_hotkey": "",
            "confirm_on_close": true
        },
        "appearance": {
            "theme": "github-dark",
            "theme_mode": "manual",
            "light_theme": "github-light",
            "dark_theme": "github-dark",
            "font_family": "JetBrains Mono",
            "font_size": 16.0
        },
        "translation": {
            "target_language": "zh-CN",
            "deepl_api_key": "",
            "baidu_app_id": "",
            "baidu_app_key": "",
            "ali_app_id": "",
            "ali_app_key": "",
            "youdao_app_id": "",
            "youdao_app_key": ""
        },
        "security": {
            "use_os_keyring": true,
            "enable_screen_lock": false,
            "idle_lock_minutes": 0,
            "master_password": null,
            "host_key_policy": "prompt"
        },
        "transfer": {
            "duplicate_strategy": "ask"
        }
    })
}

fn json_bool(value: &serde_json::Value, path: &[&str], fallback: bool) -> bool {
    json_path(value, path)
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(fallback)
}

fn json_string_vec(value: &serde_json::Value, path: &[&str], limit: usize) -> Vec<String> {
    json_path(value, path)
        .and_then(serde_json::Value::as_array)
        .map(|array| {
            array
                .iter()
                .filter_map(|entry| {
                    entry
                        .as_str()
                        .map(str::trim)
                        .filter(|entry| !entry.is_empty())
                        .map(ToOwned::to_owned)
                })
                .fold(Vec::<String>::new(), |mut values, entry| {
                    if !values.iter().any(|existing| existing == &entry) {
                        values.push(entry);
                    }
                    values
                })
                .into_iter()
                .take(limit)
                .collect()
        })
        .unwrap_or_default()
}

fn json_path<'a>(value: &'a serde_json::Value, path: &[&str]) -> Option<&'a serde_json::Value> {
    let mut current = value;
    for key in path {
        current = current.get(*key)?;
    }
    Some(current)
}

fn set_nested_json_value(
    value: &mut serde_json::Value,
    path: &[&str],
    new_value: serde_json::Value,
) {
    if !value.is_object() {
        *value = serde_json::Value::Object(Default::default());
    }
    let mut current = value;
    for key in &path[..path.len().saturating_sub(1)] {
        if !current.get(*key).is_some_and(serde_json::Value::is_object) {
            current[*key] = serde_json::Value::Object(Default::default());
        }
        current = current.get_mut(*key).expect("object child exists");
    }
    if let Some(key) = path.last() {
        current[*key] = new_value;
    }
}

/// Recursively overlay `source` onto `target`. Known fields from the typed
/// settings replace their values; keys the current build does not know about
/// survive so a newer build's data is never silently discarded.
fn merge_json_objects(target: &mut serde_json::Value, source: serde_json::Value) {
    let (serde_json::Value::Object(target), serde_json::Value::Object(source)) = (target, source)
    else {
        return;
    };
    for (key, value) in source {
        match (target.get_mut(&key), value) {
            (Some(existing), value) if existing.is_object() && value.is_object() => {
                merge_json_objects(existing, value);
            }
            (_, value) => {
                target.insert(key, value);
            }
        }
    }
}

fn padded_i64(value: i64) -> String {
    let shifted = i128::from(value) - i128::from(i64::MIN);
    format!("{shifted:020}")
}

fn stable_id(value: &str) -> String {
    let digest = Sha256::digest(value.as_bytes());
    let mut output = String::with_capacity(32);
    for byte in &digest[..16] {
        output.push_str(&format!("{byte:02x}"));
    }
    output
}

fn validate_config_backup_file(
    source: &Path,
    portable_key_path: Option<PathBuf>,
) -> Result<(), StorageError> {
    let validation_dir = std::env::temp_dir().join(format!(
        "nyaterm-config-backup-validate-{}-{}-{}",
        std::process::id(),
        current_time_ms(),
        uuid()
    ));
    std::fs::create_dir_all(&validation_dir).map_err(|source| StorageError::CreateDir {
        path: validation_dir.clone(),
        source,
    })?;
    let result = (|| {
        let validation_db = validation_dir.join(DATABASE_FILE);
        copy_config_database(source, &validation_db)?;
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(
            || -> Result<(), StorageError> {
                let store = ConnectionStore::open_with_portable_key_path(
                    &validation_dir,
                    portable_key_path,
                )?;
                store.load_sessions()?;
                store.load_app_settings_summary()?;
                store.list_tunnels()?;
                drop(store);
                Ok(())
            },
        ))
        .map_err(|_| {
            StorageError::InvalidData(format!(
                "configuration backup is not a valid redb database: {}",
                source.display()
            ))
        })?
    })();
    std::fs::remove_dir_all(&validation_dir).ok();
    result
}

fn current_time_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}

#[cfg(test)]
mod connection_delete_tests;
#[cfg(test)]
mod connection_tolerance_tests;
#[cfg(test)]
mod tests;
