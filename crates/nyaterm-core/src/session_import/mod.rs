//! Import sessions from Xshell (.xts), MobaXterm (.mxtsessions), WindTerm (.sessions),
//! SecureCRT (.xml), FinalShell conn directories, NyaTerm JSON files, Electerm
//! bookmarks, and Termius IndexedDB data.

use crate::{AiExecutionProfile, ConnectionAuth, ConnectionType, SavedPassword, SshKey};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use thiserror::Error;

pub mod credential_plan;
pub mod dedupe;
mod electerm;
mod finalshell;
pub mod mobaxterm;
mod mobaxterm_crypto;
mod nyaterm_json;
mod securecrt;
mod ssh_config;
mod termius;
mod windterm;
mod xshell;

use mobaxterm::parse_mobaxterm;
use windterm::parse_windterm;
use xshell::parse_xshell;

pub use windterm::{
    WindtermAccountAction, WindtermAccountDecision, WindtermAccountPreview, WindtermImportOutcome,
    WindtermImportReport, WindtermMissingOneKey, WindtermOneKeyConfigState, WindtermPreview,
    WindtermUnlinkedReason, WindtermUnlinkedSession, prepare_windterm_import_with_decisions,
    prepare_windterm_preview,
};

const SESSION_IMPORT_MAX_BYTES: u64 = 16 * 1024 * 1024;
const XSHELL_ARCHIVE_MAX_BYTES: u64 = 64 * 1024 * 1024;
const XSHELL_ENTRY_MAX_BYTES: u64 = 1024 * 1024;
const XSHELL_ENTRY_LIMIT: usize = 10_000;

#[derive(Debug, Error)]
pub enum SessionImportError {
    #[error("WindTerm master password is required")]
    WindTermMasterPasswordRequired,
    #[error("MobaXterm credentials require a master password or cannot be decrypted automatically")]
    MobaXtermMasterPasswordRequired,
    #[error("MobaXterm master password is incorrect or credential data is damaged")]
    MobaXtermCredentialDecryptionFailed,
    #[error("{0}")]
    Config(String),
    #[error("{0}")]
    Crypto(String),
}

type AppError = SessionImportError;
type AppResult<T> = Result<T, SessionImportError>;

#[derive(Default)]
pub struct SessionImportOptions<'a> {
    pub windterm_master_password: Option<&'a str>,
    /// Optional `MobaXterm Stored Passwords.txt` chosen alongside the session file.
    pub mobaxterm_passwords_path: Option<&'a Path>,
    pub mobaxterm_master_password: Option<&'a str>,
    pub mobaxterm_skip_encrypted_credentials: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionImportWarningKind {
    MissingProfileConfig,
    UnreadableProfileConfig,
    UnreadableAutoLogin,
    UnreadablePrivateKey,
    UnreadableMobaXtermCredential,
}

/// Import diagnostics contain only a source index and a reason, never user data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionImportWarning {
    pub session_index: usize,
    pub kind: SessionImportWarningKind,
}

/// Why a source entry was skipped, or why an imported entry uses defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionImportNoticeKind {
    SkippedUnsupportedType,
    SkippedMalformedEntry,
    SkippedMissingEndpoint,
    SkippedMissingSerialPort,
    SerialSettingsDefaulted,
    VncSettingsDefaulted,
    MissingOtpReference,
    MissingProxyReference,
    MissingProxyGroupReference,
    MissingCredentialReference,
}

impl SessionImportNoticeKind {
    /// Only entries that were not imported count as skipped.
    pub fn is_skipped(self) -> bool {
        !matches!(
            self,
            Self::SerialSettingsDefaulted | Self::VncSettingsDefaulted
        )
    }
}

/// Per-entry import notice shown in the result. The session name is user data,
/// so `Debug` deliberately omits it.
#[derive(Clone, PartialEq, Eq)]
pub struct SessionImportNotice {
    pub session_name: String,
    pub kind: SessionImportNoticeKind,
}

impl std::fmt::Debug for SessionImportNotice {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SessionImportNotice")
            .field("kind", &self.kind)
            .field("session_name_len", &self.session_name.chars().count())
            .finish()
    }
}

struct ImportedSession {
    name: String,
    host: String,
    port: u16,
    username: String,
    auth_type: String,
    /// Hierarchical group path segments, e.g. ["Production", "Web"].
    group_path: Option<Vec<String>>,
    description: Option<String>,
}

#[derive(Clone)]
pub struct PreparedSessionConnection {
    pub saved: Option<crate::models::sessions::SavedConnection>,
    pub name: String,
    pub config: ConnectionType,
    pub group_path: Option<Vec<String>>,
    pub description: Option<String>,
    pub sort_order: i32,
    pub icon: Option<String>,
    pub auth: Option<ConnectionAuth>,
}

#[derive(Clone)]
pub struct PreparedSessionImport {
    pub warnings: Vec<SessionImportWarning>,
    pub custom_icons: Vec<crate::models::sessions::ConnectionCustomIcon>,
    pub groups: Vec<Vec<String>>,
    pub passwords: Vec<SavedPassword>,
    pub ssh_keys: Vec<SshKey>,
    /// Autofill credentials that point at an imported account instead of
    /// carrying their own secret.
    pub credentials: Vec<crate::models::credentials::SavedCredential>,
    /// OTP entries imported from a portable backup.
    pub otp_entries: Vec<crate::models::credentials::OtpEntry>,
    /// Proxy records imported from a portable backup.
    pub proxies: Vec<crate::models::network::ProxyConfig>,
    /// Proxy groups imported from a portable backup.
    pub proxy_groups: Vec<crate::models::network::ProxyGroup>,
    pub connections: Vec<PreparedSessionConnection>,
    /// Entries skipped during parsing, plus entries imported with defaults.
    pub notices: Vec<SessionImportNotice>,
}

type PreparedJsonConnection = PreparedSessionConnection;
type PreparedJsonImport = PreparedSessionImport;

impl std::fmt::Debug for PreparedSessionImport {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PreparedSessionImport")
            .field("group_count", &self.groups.len())
            .field("password_count", &self.passwords.len())
            .field("ssh_key_count", &self.ssh_keys.len())
            .field("otp_count", &self.otp_entries.len())
            .field("proxy_count", &self.proxies.len())
            .field("proxy_group_count", &self.proxy_groups.len())
            .field("connection_count", &self.connections.len())
            .field("warning_count", &self.warnings.len())
            .field("notice_count", &self.notices.len())
            .finish()
    }
}

impl PreparedSessionImport {
    pub fn incomplete_credentials_count(&self) -> usize {
        self.warnings
            .iter()
            .map(|warning| warning.session_index)
            .collect::<std::collections::HashSet<_>>()
            .len()
    }
}

/// Detect BOM (UTF-8/UTF-16) and decode accordingly; fall back to GBK.
fn decode_bytes(raw: &[u8]) -> String {
    if let Some((enc, bom_len)) = encoding_rs::Encoding::for_bom(raw) {
        let (decoded, _, _) = enc.decode(&raw[bom_len..]);
        return decoded.into_owned();
    }
    match std::str::from_utf8(raw) {
        Ok(s) => s.to_string(),
        Err(_) => {
            let (decoded, _, _) = encoding_rs::GBK.decode(raw);
            decoded.into_owned()
        }
    }
}

fn read_file_limited(path: impl AsRef<Path>, label: &str, max_bytes: u64) -> AppResult<Vec<u8>> {
    let file = std::fs::File::open(path)
        .map_err(|error| AppError::Config(format!("Cannot open {label}: {error}")))?;
    let size = file
        .metadata()
        .map_err(|error| AppError::Config(format!("Cannot inspect {label}: {error}")))?
        .len();
    if size > max_bytes {
        return Err(AppError::Config(format!(
            "{label} exceeds the {} MiB import limit",
            max_bytes / (1024 * 1024)
        )));
    }

    let mut raw = Vec::with_capacity(size as usize);
    file.take(max_bytes + 1)
        .read_to_end(&mut raw)
        .map_err(|error| AppError::Config(format!("Cannot read {label}: {error}")))?;
    if raw.len() as u64 > max_bytes {
        return Err(AppError::Config(format!(
            "{label} exceeds the {} MiB import limit",
            max_bytes / (1024 * 1024)
        )));
    }
    Ok(raw)
}

fn read_text_file_limited(path: impl AsRef<Path>, label: &str) -> AppResult<String> {
    let raw = read_file_limited(path, label, SESSION_IMPORT_MAX_BYTES)?;
    String::from_utf8(raw)
        .map_err(|error| AppError::Config(format!("{label} is not valid UTF-8: {error}")))
}

fn normalize_optional_string(value: Option<String>) -> Option<String> {
    value.and_then(|value| {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

fn normalize_optional_secret(value: Option<crate::SecretString>) -> Option<crate::SecretString> {
    value.and_then(|value| {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            None
        } else if trimmed.len() == value.len() {
            Some(value)
        } else {
            Some(trimmed.to_owned().into())
        }
    })
}

fn parse_ini_sections(content: &str) -> HashMap<String, HashMap<String, String>> {
    let mut sections: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut current_section = String::new();

    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            current_section = line[1..line.len() - 1].to_string();
            sections.entry(current_section.clone()).or_default();
        } else if let Some((key, value)) = line.split_once('=')
            && let Some(section) = sections.get_mut(&current_section)
        {
            section.insert(key.trim().to_string(), value.trim().to_string());
        }
    }

    sections
}

// Shared import persistence helpers

fn prepare_legacy_sessions(imported: Vec<ImportedSession>) -> PreparedSessionImport {
    let connections = imported
        .into_iter()
        .map(|session| PreparedSessionConnection {
            saved: None,
            name: session.name,
            config: ConnectionType::Ssh {
                host: session.host,
                port: session.port,
                username: session.username,
                backspace_mode: "del".to_string(),
                ai_execution_profile: AiExecutionProfile::Auto,
                x11_forwarding: false,
                auth_agent_endpoint: None,
                auth_agent_policy: Default::default(),
                agent_forwarding_config: None,
                legacy_agent_forwarding: None,
                encoding: String::new(),
                dynamic_tab_title: false,
            },
            group_path: session.group_path,
            description: session.description,
            sort_order: 0,
            icon: None,
            auth: Some(ConnectionAuth {
                mode: session.auth_type,
                ..ConnectionAuth::default()
            }),
        })
        .collect();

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
        connections,
        notices: Vec::new(),
    }
}

pub fn prepare_session_import(
    file_path: &Path,
) -> Result<PreparedSessionImport, SessionImportError> {
    prepare_session_import_with_options(file_path, SessionImportOptions::default())
}

pub fn prepare_session_import_with_options(
    file_path: &Path,
    options: SessionImportOptions<'_>,
) -> Result<PreparedSessionImport, SessionImportError> {
    if file_path.is_dir() {
        return Ok(prepare_legacy_sessions(finalshell::parse_finalshell(
            file_path,
        )?));
    }

    let path = file_path.to_string_lossy();
    let lower = path.to_ascii_lowercase();
    let prepared = if lower.ends_with(".xts") {
        prepare_legacy_sessions(parse_xshell(&path)?)
    } else if lower.ends_with(".mxtsessions") || lower.ends_with(".ini") {
        parse_mobaxterm(file_path, options)?
    } else if lower.ends_with(".sessions") {
        parse_windterm(file_path, options.windterm_master_password)?
    } else if lower.ends_with(".xml") {
        prepare_legacy_sessions(securecrt::parse_securecrt(file_path)?)
    } else if lower.ends_with(".json") {
        electerm::parse_json_import(file_path)?
    } else {
        return Err(AppError::Config(
            "Unsupported file format. Please use .xts (Xshell), .mxtsessions or MobaXterm .ini, .sessions (WindTerm), .xml (SecureCRT), .json (NyaTerm JSON or Electerm bookmarks), or a FinalShell conn directory."
                .to_string(),
        ));
    };

    Ok(prepared)
}

pub fn prepare_termius_session_import(
    indexed_db_path: Option<&Path>,
    local_key: &[u8],
) -> Result<PreparedSessionImport, SessionImportError> {
    termius::parse_termius_indexed_db(indexed_db_path, local_key)
}

pub fn prepare_ssh_config_import(
    config_path: &Path,
) -> Result<PreparedSessionImport, SessionImportError> {
    ssh_config::prepare_ssh_config_import(config_path)
}

#[cfg(test)]
mod tests;
