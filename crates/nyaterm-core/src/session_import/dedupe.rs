//! Duplicate detection for connection and session imports.
//!
//! The planner is pure: it compares a prepared import against a read-only
//! catalog snapshot and never touches storage. [`ImportPlan`] is the contract
//! between the desktop confirmation dialog and the storage writer, which keeps
//! duplicate resolution inside a single transaction.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use crate::{
    ConnectionAuth, ConnectionType, Group, OtpEntry, PreparedSessionConnection,
    PreparedSessionImport, ProxyConfig, ProxyGroup, SavedConnection, SavedPassword, SshKey,
};

/// Read-only view of the stored catalog used to detect duplicates.
///
/// Build it from the store's own lists; it deliberately carries no decrypted
/// secret material (account and key records are only matched by name).
pub struct ImportCatalog {
    pub connections: Vec<SavedConnection>,
    pub groups: Vec<Group>,
    pub passwords: Vec<SavedPassword>,
    pub ssh_keys: Vec<SshKey>,
    pub otp_entries: Vec<OtpEntry>,
    pub proxies: Vec<ProxyConfig>,
    pub proxy_groups: Vec<ProxyGroup>,
    /// A store-provided, secret-free identity hash of saved autofill
    /// credentials. The core planner does not retain credential secrets.
    pub credential_fingerprint: u64,
}

impl ImportCatalog {
    pub fn empty() -> Self {
        Self {
            connections: Vec::new(),
            groups: Vec::new(),
            passwords: Vec::new(),
            ssh_keys: Vec::new(),
            otp_entries: Vec::new(),
            proxies: Vec::new(),
            proxy_groups: Vec::new(),
            credential_fingerprint: 0,
        }
    }

    /// Cheap optimistic-concurrency token: counts plus the newest update stamp.
    pub fn fingerprint(&self) -> CatalogFingerprint {
        // Counts and timestamps are useful fast paths, but they are not
        // sufficient when two edits happen within one millisecond. Include a
        // deterministic digest of the non-secret catalog records so a plan
        // cannot silently survive a same-timestamp edit or a group change.
        let mut connections = self
            .connections
            .iter()
            .filter_map(|connection| serde_json::to_string(connection).ok())
            .collect::<Vec<_>>();
        connections.sort();
        let mut groups = self
            .groups
            .iter()
            .filter_map(|group| serde_json::to_string(group).ok())
            .collect::<Vec<_>>();
        groups.sort();
        let mut otp_entries = self
            .otp_entries
            .iter()
            .filter_map(|entry| serde_json::to_string(entry).ok())
            .collect::<Vec<_>>();
        otp_entries.sort();
        let mut proxies = self
            .proxies
            .iter()
            .filter_map(|proxy| serde_json::to_string(proxy).ok())
            .collect::<Vec<_>>();
        proxies.sort();
        let mut proxy_groups = self
            .proxy_groups
            .iter()
            .filter_map(|group| serde_json::to_string(group).ok())
            .collect::<Vec<_>>();
        proxy_groups.sort();
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        connections.hash(&mut hasher);
        groups.hash(&mut hasher);
        otp_entries.hash(&mut hasher);
        proxies.hash(&mut hasher);
        proxy_groups.hash(&mut hasher);
        CatalogFingerprint {
            connection_count: self.connections.len(),
            latest_connection_update: self
                .connections
                .iter()
                .filter_map(|connection| connection.updated_at_ms)
                .max()
                .unwrap_or(0),
            password_count: self.passwords.len(),
            ssh_key_count: self.ssh_keys.len(),
            otp_count: self.otp_entries.len(),
            proxy_count: self.proxies.len(),
            proxy_group_count: self.proxy_groups.len(),
            credential_fingerprint: self.credential_fingerprint,
            group_count: self.groups.len(),
            latest_group_update: self
                .groups
                .iter()
                .filter_map(|group| group.updated_at_ms)
                .max()
                .unwrap_or(0),
            catalog_digest: hasher.finish(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CatalogFingerprint {
    pub connection_count: usize,
    pub latest_connection_update: u64,
    pub password_count: usize,
    pub ssh_key_count: usize,
    pub otp_count: usize,
    pub proxy_count: usize,
    pub proxy_group_count: usize,
    pub credential_fingerprint: u64,
    pub group_count: usize,
    pub latest_group_update: u64,
    pub catalog_digest: u64,
}

/// Normalized identity of one importable endpoint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionIdentity {
    /// Protocol discriminator such as `ssh` or `rdp`.
    pub kind: &'static str,
    /// Secret-free endpoint summary for the confirmation dialog.
    pub endpoint: String,
    /// Opaque, normalized comparison key. Never shown to the user.
    pub key: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DuplicateConfidence {
    /// The import file carries the same stable id as a stored connection.
    ExactSourceId,
    /// Every normalized endpoint field matches.
    ExactFingerprint,
    /// Only the display name matches, so the user has to decide.
    Suspect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportAction {
    /// Not a duplicate; always written as a new connection.
    Create,
    /// Leave the stored connection untouched.
    Skip,
    /// Keep the stored connection, filling only empty fields.
    Merge,
    /// Overwrite the stored connection with the imported record.
    Replace,
}

impl ImportAction {
    pub fn is_duplicate(self) -> bool {
        !matches!(self, Self::Create)
    }
}

#[derive(Clone, Debug)]
pub struct DuplicateCandidate {
    pub existing_id: String,
    pub existing_name: String,
    pub confidence: DuplicateConfidence,
    /// Field names that differ, for the merge/replace explanation.
    pub differing_fields: Vec<&'static str>,
}

#[derive(Clone, Debug)]
pub struct PlannedEntry {
    /// Index into `PreparedSessionImport::connections`.
    pub index: usize,
    pub identity: SessionIdentity,
    /// Ordered strongest first; the first entry is the merge/replace target.
    pub candidates: Vec<DuplicateCandidate>,
    pub action: ImportAction,
}

impl PlannedEntry {
    pub fn confidence(&self) -> Option<DuplicateConfidence> {
        self.candidates
            .first()
            .map(|candidate| candidate.confidence)
    }

    pub fn primary(&self) -> Option<&DuplicateCandidate> {
        self.candidates.first()
    }
}

/// One decision unit in the confirmation dialog: every imported entry that
/// resolves to the same endpoint shares a single action.
#[derive(Clone, Debug)]
pub struct DuplicateCluster {
    pub identity: SessionIdentity,
    pub entry_indices: Vec<usize>,
    pub existing_ids: Vec<String>,
    pub confidence: DuplicateConfidence,
    pub default_action: ImportAction,
}

#[derive(Clone, Debug)]
pub struct ImportPlan {
    pub entries: Vec<PlannedEntry>,
    pub clusters: Vec<DuplicateCluster>,
    pub fingerprint: CatalogFingerprint,
}

impl ImportPlan {
    /// Plan used by callers that write every entry as new (legacy behavior).
    pub fn import_all(connection_count: usize) -> Self {
        Self {
            entries: (0..connection_count)
                .map(|index| PlannedEntry {
                    index,
                    identity: SessionIdentity {
                        kind: "unknown",
                        endpoint: String::new(),
                        key: String::new(),
                    },
                    candidates: Vec::new(),
                    action: ImportAction::Create,
                })
                .collect(),
            clusters: Vec::new(),
            fingerprint: CatalogFingerprint::default(),
        }
    }

    pub fn has_duplicates(&self) -> bool {
        !self.clusters.is_empty()
    }

    /// Number of imported entries that resolve to an existing connection.
    ///
    /// This is evidence about the data, not about the decision: an entry whose
    /// stored counterpart is skipped, merged or replaced is a duplicate either
    /// way, and an entry the user skipped although nothing matched is not.
    pub fn duplicate_entry_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| !entry.candidates.is_empty())
            .count()
    }

    /// Apply one action to every cluster, leaving non-duplicates as creates.
    pub fn set_all(&mut self, action: ImportAction) {
        for entry in &mut self.entries {
            // Entries without a candidate can only be created or skipped, so
            // merge and replace degrade to `Create` for them.
            entry.action = if entry.candidates.is_empty() {
                match action {
                    ImportAction::Skip => ImportAction::Skip,
                    _ => ImportAction::Create,
                }
            } else {
                action
            };
        }
        for cluster in &mut self.clusters {
            cluster.default_action = action;
        }
    }

    pub fn set_cluster(&mut self, cluster_index: usize, action: ImportAction) -> bool {
        let Some(cluster) = self.clusters.get_mut(cluster_index) else {
            return false;
        };
        cluster.default_action = action;
        for entry_index in cluster.entry_indices.clone() {
            if let Some(entry) = self
                .entries
                .iter_mut()
                .find(|entry| entry.index == entry_index)
            {
                entry.action = action;
            }
        }
        true
    }

    pub fn cluster_action(&self, cluster_index: usize) -> Option<ImportAction> {
        self.clusters
            .get(cluster_index)
            .map(|cluster| cluster.default_action)
    }

    /// Set one entry's action and keep its cluster summary in step.
    ///
    /// Per-row controls act on a single entry, so the owning cluster reports the
    /// action only when every member agrees; otherwise it keeps the mixed state
    /// of its first member for display purposes.
    pub fn set_entry(&mut self, index: usize, action: ImportAction) -> bool {
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.index == index) else {
            return false;
        };
        // A brand-new entry can be created or skipped; merge and replace need a
        // stored counterpart to target.
        if entry.candidates.is_empty()
            && matches!(action, ImportAction::Merge | ImportAction::Replace)
        {
            return false;
        }
        entry.action = action;
        for cluster in &mut self.clusters {
            if !cluster.entry_indices.contains(&index) {
                continue;
            }
            cluster.default_action = cluster
                .entry_indices
                .iter()
                .filter_map(|entry_index| {
                    self.entries
                        .iter()
                        .find(|entry| entry.index == *entry_index)
                        .map(|entry| entry.action)
                })
                .next()
                .unwrap_or(action);
        }
        true
    }

    /// Keep only the entries at `indices`, renumbering them for a new import.
    ///
    /// Used by "retry the failed rows": the caller re-parses the same source and
    /// rebuilds a plan containing just the rows that never reached storage.
    pub fn retain(&self, indices: &[usize]) -> Self {
        let mut entries = Vec::with_capacity(indices.len());
        for (position, index) in indices.iter().enumerate() {
            if let Some(entry) = self.entries.iter().find(|entry| entry.index == *index) {
                let mut entry = entry.clone();
                entry.index = position;
                entries.push(entry);
            }
        }
        let clusters = build_clusters(&entries);
        Self {
            entries,
            clusters,
            fingerprint: self.fingerprint,
        }
    }

    pub fn entry(&self, index: usize) -> Option<&PlannedEntry> {
        self.entries.iter().find(|entry| entry.index == index)
    }
}

pub fn plan_import(prepared: &PreparedSessionImport, catalog: &ImportCatalog) -> ImportPlan {
    let group_paths = build_group_path_map(&catalog.groups);
    let mut by_identity: HashMap<String, Vec<usize>> = HashMap::new();
    let mut by_source_id: HashMap<&str, usize> = HashMap::new();
    let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();

    for (position, connection) in catalog.connections.iter().enumerate() {
        by_identity
            .entry(identity_of(&connection.config).key)
            .or_default()
            .push(position);
        by_source_id.insert(connection.id.as_str(), position);
        by_name
            .entry(fold_name(&connection.name))
            .or_default()
            .push(position);
    }

    let mut entries = Vec::with_capacity(prepared.connections.len());
    for (index, connection) in prepared.connections.iter().enumerate() {
        let identity = identity_of(&connection.config);
        let mut candidates: Vec<DuplicateCandidate> = Vec::new();
        let mut matched_positions: Vec<usize> = Vec::new();

        if let Some(saved) = connection.saved.as_ref()
            && let Some(&position) = by_source_id.get(saved.id.as_str())
        {
            matched_positions.push(position);
            candidates.push(candidate_for(
                connection,
                &catalog.connections[position],
                &group_paths,
                DuplicateConfidence::ExactSourceId,
            ));
        }

        if let Some(positions) = by_identity.get(&identity.key) {
            for &position in positions {
                if matched_positions.contains(&position) {
                    continue;
                }
                matched_positions.push(position);
                candidates.push(candidate_for(
                    connection,
                    &catalog.connections[position],
                    &group_paths,
                    DuplicateConfidence::ExactFingerprint,
                ));
            }
        }

        if candidates.is_empty()
            && let Some(positions) = by_name.get(&fold_name(&connection.name))
        {
            for &position in positions {
                matched_positions.push(position);
                candidates.push(candidate_for(
                    connection,
                    &catalog.connections[position],
                    &group_paths,
                    DuplicateConfidence::Suspect,
                ));
            }
        }

        // Stored connections are listed newest-first for the "several existing
        // copies" case, so the merge target is the most recently touched one.
        candidates.sort_by_key(|candidate| match candidate.confidence {
            DuplicateConfidence::ExactSourceId => 0,
            DuplicateConfidence::ExactFingerprint => 1,
            DuplicateConfidence::Suspect => 2,
        });

        let action = default_action(candidates.first().map(|candidate| candidate.confidence));
        entries.push(PlannedEntry {
            index,
            identity,
            candidates,
            action,
        });
    }

    let clusters = build_clusters(&entries);
    ImportPlan {
        entries,
        clusters,
        fingerprint: catalog.fingerprint(),
    }
}

fn default_action(confidence: Option<DuplicateConfidence>) -> ImportAction {
    match confidence {
        Some(DuplicateConfidence::ExactSourceId | DuplicateConfidence::ExactFingerprint) => {
            ImportAction::Merge
        }
        Some(DuplicateConfidence::Suspect) => ImportAction::Skip,
        None => ImportAction::Create,
    }
}

fn candidate_for(
    prepared: &PreparedSessionConnection,
    existing: &SavedConnection,
    group_paths: &HashMap<String, Vec<String>>,
    confidence: DuplicateConfidence,
) -> DuplicateCandidate {
    let mut differing_fields = Vec::new();
    if prepared.name.trim() != existing.name.trim() {
        differing_fields.push("name");
    }
    let existing_path = existing
        .group_id
        .as_deref()
        .and_then(|id| group_paths.get(id))
        .cloned()
        .unwrap_or_default();
    let prepared_path = prepared.group_path.clone().unwrap_or_default();
    if existing_path != prepared_path {
        differing_fields.push("group");
    }
    if prepared.description.is_some() != existing.description.is_some() {
        differing_fields.push("description");
    }
    if prepared.icon.as_deref().map(str::trim) != existing.icon.as_deref().map(str::trim) {
        differing_fields.push("icon");
    }
    if identity_of(&prepared.config).key != identity_of(&existing.config).key {
        differing_fields.push("endpoint");
    }

    DuplicateCandidate {
        existing_id: existing.id.clone(),
        existing_name: existing.name.clone(),
        confidence,
        differing_fields,
    }
}

fn build_clusters(entries: &[PlannedEntry]) -> Vec<DuplicateCluster> {
    let mut order: Vec<String> = Vec::new();
    let mut grouped: HashMap<String, Vec<usize>> = HashMap::new();
    for entry in entries {
        if entry.candidates.is_empty() {
            continue;
        }
        let key = entry.identity.key.clone();
        if !grouped.contains_key(&key) {
            order.push(key.clone());
        }
        grouped.entry(key).or_default().push(entry.index);
    }

    order
        .into_iter()
        .filter_map(|key| {
            let entry_indices = grouped.remove(&key)?;
            let first = entries
                .iter()
                .find(|entry| entry.index == entry_indices[0])?;
            let confidence = entry_indices
                .iter()
                .filter_map(|index| {
                    entries
                        .iter()
                        .find(|entry| entry.index == *index)
                        .and_then(PlannedEntry::confidence)
                })
                .min_by_key(|confidence| match confidence {
                    DuplicateConfidence::ExactSourceId => 0,
                    DuplicateConfidence::ExactFingerprint => 1,
                    DuplicateConfidence::Suspect => 2,
                })?;
            let mut existing_ids = Vec::new();
            for index in &entry_indices {
                if let Some(entry) = entries.iter().find(|entry| entry.index == *index) {
                    for candidate in &entry.candidates {
                        if !existing_ids.contains(&candidate.existing_id) {
                            existing_ids.push(candidate.existing_id.clone());
                        }
                    }
                }
            }
            Some(DuplicateCluster {
                identity: first.identity.clone(),
                entry_indices,
                existing_ids,
                confidence,
                default_action: default_action(Some(confidence)),
            })
        })
        .collect()
}

fn fold_name(name: &str) -> String {
    name.trim().to_lowercase()
}

fn build_group_path_map(groups: &[Group]) -> HashMap<String, Vec<String>> {
    groups
        .iter()
        .map(|group| (group.id.clone(), group_path(groups, &group.id)))
        .collect()
}

fn group_path(groups: &[Group], id: &str) -> Vec<String> {
    let mut segments = Vec::new();
    let mut visited = std::collections::HashSet::new();
    let mut current = id;
    loop {
        if !visited.insert(current.to_string()) {
            break;
        }
        let Some(group) = groups.iter().find(|group| group.id == current) else {
            break;
        };
        segments.push(group.name.clone());
        let Some(parent) = group.parent_id.as_deref() else {
            break;
        };
        current = parent;
    }
    segments.reverse();
    segments
}

fn normalize_host(host: &str) -> String {
    host.trim()
        .trim_end_matches(['.', ' '])
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase()
}

fn normalize_optional(value: &str) -> String {
    value.trim().to_string()
}

fn normalize_path(value: &str) -> String {
    value.trim().trim_end_matches(['/', '\\']).to_string()
}

fn normalize_url(raw: &str) -> String {
    let raw = raw.trim();
    let (scheme, rest) = match raw.split_once("://") {
        Some((scheme, rest)) => (scheme.to_ascii_lowercase(), rest),
        None => (String::new(), raw),
    };
    let (authority, path) = match rest.find('/') {
        Some(position) => (&rest[..position], &rest[position..]),
        None => (rest, ""),
    };
    // Drop credentials so a `user:pass@host` URL is identified by its host.
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let authority = strip_default_port(&authority.to_ascii_lowercase(), &scheme);
    let mut path = path.to_string();
    if let Some(position) = path.find(['?', '#']) {
        path.truncate(position);
    }
    while path.ends_with('/') {
        path.pop();
    }
    format!("{scheme}://{authority}{path}")
}

fn strip_default_port(authority: &str, scheme: &str) -> String {
    let default_port = match scheme {
        "http" | "ws" => 80,
        "https" | "wss" => 443,
        _ => return authority.to_string(),
    };
    match authority.rsplit_once(':') {
        Some((host, port)) if port.parse::<u16>() == Ok(default_port) => host.to_string(),
        _ => authority.to_string(),
    }
}

fn endpoint(user: &str, host: &str, port: u16) -> String {
    let user = user.trim();
    if user.is_empty() {
        format!("{host}:{port}")
    } else {
        format!("{user}@{host}:{port}")
    }
}

fn identity(kind: &'static str, endpoint: String, key: String) -> SessionIdentity {
    SessionIdentity {
        kind,
        endpoint,
        key: format!("{kind}\u{1f}{key}"),
    }
}

/// Normalized identity of a connection endpoint.
///
/// Only endpoint fields participate. Credentials, protocol tuning and display
/// names never do, so renaming a stored connection does not hide it from the
/// exact-fingerprint match.
pub fn identity_of(config: &ConnectionType) -> SessionIdentity {
    match config {
        ConnectionType::Ssh {
            host,
            port,
            username,
            ..
        } => {
            let host = normalize_host(host);
            let username = normalize_optional(username);
            identity(
                "ssh",
                endpoint(&username, &host, *port),
                format!("{host}\u{1f}{port}\u{1f}{username}"),
            )
        }
        ConnectionType::Et {
            host,
            port,
            username,
            ..
        } => {
            let host = normalize_host(host);
            let username = normalize_optional(username);
            identity(
                "et",
                endpoint(&username, &host, *port),
                format!("{host}\u{1f}{port}\u{1f}{username}"),
            )
        }
        ConnectionType::Mosh {
            host,
            port,
            username,
            ..
        } => {
            let host = normalize_host(host);
            let username = normalize_optional(username);
            identity(
                "mosh",
                endpoint(&username, &host, *port),
                format!("{host}\u{1f}{port}\u{1f}{username}"),
            )
        }
        ConnectionType::Telnet {
            host,
            port,
            username,
            ..
        } => {
            let host = normalize_host(host);
            let username = normalize_optional(username);
            identity(
                "telnet",
                endpoint(&username, &host, *port),
                format!("{host}\u{1f}{port}\u{1f}{username}"),
            )
        }
        ConnectionType::Rdp {
            host,
            port,
            username,
            domain,
            ..
        } => {
            let host = normalize_host(host);
            let username = normalize_optional(username);
            let domain = normalize_host(domain);
            identity(
                "rdp",
                endpoint(&username, &host, *port),
                format!("{host}\u{1f}{port}\u{1f}{username}\u{1f}{domain}"),
            )
        }
        ConnectionType::Vnc {
            host,
            port,
            username,
            ..
        } => {
            let host = normalize_host(host);
            identity(
                "vnc",
                endpoint(username, &host, *port),
                format!("{host}\u{1f}{port}"),
            )
        }
        ConnectionType::Ftp {
            host,
            port,
            username,
            initial_directory,
            ..
        } => {
            let host = normalize_host(host);
            let username = normalize_optional(username);
            let directory = normalize_path(initial_directory);
            identity(
                "ftp",
                endpoint(&username, &host, *port),
                format!("{host}\u{1f}{port}\u{1f}{username}\u{1f}{directory}"),
            )
        }
        ConnectionType::Sftp {
            host,
            port,
            username,
            initial_directory,
            ..
        } => {
            // An SFTP record is an SSH endpoint that never opens a shell, so it
            // keeps its own kind: importing an SSH session must not be treated
            // as a duplicate of a stored file-browser entry.
            let host = normalize_host(host);
            let username = normalize_optional(username);
            let directory = normalize_path(initial_directory);
            identity(
                "sftp",
                endpoint(&username, &host, *port),
                format!("{host}\u{1f}{port}\u{1f}{username}\u{1f}{directory}"),
            )
        }
        ConnectionType::Browser { url, username, .. } => {
            let url = normalize_url(url);
            identity(
                "browser",
                url.clone(),
                format!("{url}\u{1f}{}", normalize_optional(username)),
            )
        }
        ConnectionType::Serial {
            port_name,
            baud_rate,
            data_bits,
            parity,
            stop_bits,
            ..
        } => {
            // Windows reports COM ports in any case; treat them as the same device.
            let port_name = port_name.trim().to_ascii_uppercase();
            identity(
                "serial",
                format!("{port_name} {baud_rate} {data_bits}{parity}{stop_bits}"),
                format!(
                    "{port_name}\u{1f}{baud_rate}\u{1f}{data_bits}\u{1f}{parity}\u{1f}{stop_bits}"
                ),
            )
        }
        ConnectionType::LocalTerminal {
            shell_path,
            shell_args,
            working_dir,
            ..
        } => {
            let shell_path = normalize_path(shell_path);
            let shell_args = shell_args.trim().to_string();
            let working_dir = working_dir
                .as_deref()
                .map(normalize_path)
                .unwrap_or_default();
            identity(
                "local_terminal",
                format!("{shell_path} {shell_args}").trim().to_string(),
                format!("{shell_path}\u{1f}{shell_args}\u{1f}{working_dir}"),
            )
        }
        ConnectionType::Adb { device, .. } => {
            let key = match device {
                crate::models::android::AdbDeviceSelector::Usb { serial } => {
                    format!("usb\u{1f}{}", serial.trim())
                }
                crate::models::android::AdbDeviceSelector::Tcp { host, port } => {
                    format!("tcp\u{1f}{}\u{1f}{port}", normalize_host(host))
                }
                crate::models::android::AdbDeviceSelector::Mtp { id } => {
                    format!("mtp\u{1f}{}", id.trim())
                }
                crate::models::android::AdbDeviceSelector::Unsupported(raw) => {
                    format!("unsupported\u{1f}{raw}")
                }
            };
            identity("adb", device.serial(), key)
        }
        ConnectionType::Spice {
            endpoint: spice, ..
        } => {
            let host = normalize_host(spice.host.expose_secret());
            let port = spice.port.unwrap_or(0);
            identity(
                "spice",
                endpoint("", &host, port),
                format!("{host}\u{1f}{port}"),
            )
        }
    }
}

/// Keep the stored connection and fill only fields it left empty.
///
/// Protocol tuning (timeouts, encodings, security flags) is deliberately kept
/// from the stored record; a user who wants the imported settings should choose
/// Replace instead.
pub fn merge_connection(existing: &SavedConnection, imported: &SavedConnection) -> SavedConnection {
    let mut merged = existing.clone();
    if merged.name.trim().is_empty() {
        merged.name = imported.name.clone();
    }
    if merged.description.is_none() {
        merged.description = imported.description.clone();
    }
    if merged.icon.is_none() {
        merged.icon = imported.icon.clone();
    }
    for tag in &imported.tags {
        if !merged.tags.contains(tag) {
            merged.tags.push(tag.clone());
        }
    }
    merged.config = merge_config(&existing.config, &imported.config);
    merged.auth = merge_auth(existing.auth.as_ref(), imported.auth.as_ref());
    if merged.network.is_none() {
        merged.network = imported.network.clone();
    }
    if merged.post_login.is_none() {
        merged.post_login = imported.post_login.clone();
    }
    if merged.recording.is_none() {
        merged.recording = imported.recording.clone();
    }
    if merged.ssh_algorithms.is_none() {
        merged.ssh_algorithms = imported.ssh_algorithms.clone();
    }
    if merged.terminal_type.is_none() {
        merged.terminal_type = imported.terminal_type;
    }
    if merged.asset.is_none() {
        merged.asset = imported.asset.clone();
    }
    merged.extensions.merge_missing_from(&imported.extensions);
    if imported.updated_at_ms > merged.updated_at_ms {
        merged.updated_at_ms = imported.updated_at_ms;
    }
    merged
}

fn fill_string(target: &mut String, source: &str) {
    if target.trim().is_empty() && !source.trim().is_empty() {
        *target = source.to_string();
    }
}

fn fill_option<T: Clone>(target: &mut Option<T>, source: &Option<T>) {
    if target.is_none() {
        target.clone_from(source);
    }
}

fn merge_config(existing: &ConnectionType, imported: &ConnectionType) -> ConnectionType {
    let mut merged = existing.clone();
    match (&mut merged, imported) {
        (
            ConnectionType::Ssh {
                username,
                encoding,
                auth_agent_endpoint,
                agent_forwarding_config,
                ..
            },
            ConnectionType::Ssh {
                username: imported_username,
                encoding: imported_encoding,
                auth_agent_endpoint: imported_endpoint,
                agent_forwarding_config: imported_forwarding,
                ..
            },
        ) => {
            fill_string(username, imported_username);
            fill_string(encoding, imported_encoding);
            fill_option(auth_agent_endpoint, imported_endpoint);
            fill_option(agent_forwarding_config, imported_forwarding);
        }
        (
            ConnectionType::Et {
                username,
                encoding,
                auth_agent_endpoint,
                ..
            },
            ConnectionType::Et {
                username: imported_username,
                encoding: imported_encoding,
                auth_agent_endpoint: imported_endpoint,
                ..
            },
        ) => {
            fill_string(username, imported_username);
            fill_string(encoding, imported_encoding);
            fill_option(auth_agent_endpoint, imported_endpoint);
        }
        (
            ConnectionType::Mosh {
                username,
                auth_agent_endpoint,
                ..
            },
            ConnectionType::Mosh {
                username: imported_username,
                auth_agent_endpoint: imported_endpoint,
                ..
            },
        ) => {
            fill_string(username, imported_username);
            fill_option(auth_agent_endpoint, imported_endpoint);
        }
        (
            ConnectionType::Telnet {
                username,
                encoding,
                enter_mode,
                ..
            },
            ConnectionType::Telnet {
                username: imported_username,
                encoding: imported_encoding,
                enter_mode: imported_enter_mode,
                ..
            },
        ) => {
            fill_string(username, imported_username);
            fill_string(encoding, imported_encoding);
            fill_string(enter_mode, imported_enter_mode);
        }
        (
            ConnectionType::Rdp {
                username,
                domain,
                backend,
                ..
            },
            ConnectionType::Rdp {
                username: imported_username,
                domain: imported_domain,
                backend: imported_backend,
                ..
            },
        ) => {
            fill_string(username, imported_username);
            fill_string(domain, imported_domain);
            fill_string(backend, imported_backend);
        }
        (
            ConnectionType::Vnc { username, .. },
            ConnectionType::Vnc {
                username: imported_username,
                ..
            },
        ) => fill_string(username, imported_username),
        (
            ConnectionType::Ftp {
                username,
                initial_directory,
                local_initial_directory,
                ftp_filename_encoding_mode,
                ftp_filename_encoding,
                ..
            },
            ConnectionType::Ftp {
                username: imported_username,
                initial_directory: imported_directory,
                local_initial_directory: imported_local_directory,
                ftp_filename_encoding_mode: imported_mode,
                ftp_filename_encoding: imported_encoding,
                ..
            },
        ) => {
            fill_string(username, imported_username);
            fill_string(initial_directory, imported_directory);
            fill_string(local_initial_directory, imported_local_directory);
            fill_string(ftp_filename_encoding_mode, imported_mode);
            fill_string(ftp_filename_encoding, imported_encoding);
        }
        (
            ConnectionType::Browser {
                url,
                open_mode,
                username,
                ..
            },
            ConnectionType::Browser {
                url: imported_url,
                open_mode: imported_mode,
                username: imported_username,
                ..
            },
        ) => {
            fill_string(url, imported_url);
            fill_string(open_mode, imported_mode);
            fill_string(username, imported_username);
        }
        (
            ConnectionType::LocalTerminal {
                shell_path,
                shell_args,
                working_dir,
                ..
            },
            ConnectionType::LocalTerminal {
                shell_path: imported_path,
                shell_args: imported_args,
                working_dir: imported_working_dir,
                ..
            },
        ) => {
            fill_string(shell_path, imported_path);
            fill_string(shell_args, imported_args);
            fill_option(working_dir, imported_working_dir);
        }
        (
            ConnectionType::Serial {
                port_name,
                encoding,
                ..
            },
            ConnectionType::Serial {
                port_name: imported_port,
                encoding: imported_encoding,
                ..
            },
        ) => {
            fill_string(port_name, imported_port);
            fill_string(encoding, imported_encoding);
        }
        (
            ConnectionType::Spice { username, .. },
            ConnectionType::Spice {
                username: imported_username,
                ..
            },
        ) => fill_string(username, imported_username),
        (
            ConnectionType::Adb { directory, .. },
            ConnectionType::Adb {
                directory: imported_directory,
                ..
            },
        ) => fill_string(directory, imported_directory),
        (
            ConnectionType::Sftp {
                username,
                encoding,
                initial_directory,
                local_initial_directory,
                auth_agent_endpoint,
                ..
            },
            ConnectionType::Sftp {
                username: imported_username,
                encoding: imported_encoding,
                initial_directory: imported_directory,
                local_initial_directory: imported_local_directory,
                auth_agent_endpoint: imported_endpoint,
                ..
            },
        ) => {
            fill_string(username, imported_username);
            fill_string(encoding, imported_encoding);
            fill_string(initial_directory, imported_directory);
            fill_string(local_initial_directory, imported_local_directory);
            fill_option(auth_agent_endpoint, imported_endpoint);
        }
        _ => {}
    }
    merged
}

fn merge_auth(
    existing: Option<&ConnectionAuth>,
    imported: Option<&ConnectionAuth>,
) -> Option<ConnectionAuth> {
    match (existing, imported) {
        (None, imported) => imported.cloned(),
        (Some(existing), None) => Some(existing.clone()),
        (Some(existing), Some(imported)) => {
            let mut merged = existing.clone();
            if !has_auth_mode(&merged) && has_auth_mode(imported) {
                merged.mode = imported.mode.clone();
            }
            // Only adopt imported credential references when the stored record
            // has none of its own, so a working login is never replaced.
            let stored_has_reference = merged.saved_account_id().is_some()
                || merged
                    .key_id
                    .as_deref()
                    .map(str::trim)
                    .is_some_and(|id| !id.is_empty())
                || merged
                    .password
                    .as_ref()
                    .is_some_and(|password| !password.is_empty());
            if !stored_has_reference {
                merged.account_id = imported.account_id.clone();
                merged.password_id = imported.password_id.clone();
                merged.key_id = imported.key_id.clone();
                merged.password_source = imported.password_source;
                merged.username_source = imported.username_source;
            }
            Some(merged)
        }
    }
}

fn has_auth_mode(auth: &ConnectionAuth) -> bool {
    let mode = auth.mode.trim();
    !mode.is_empty() && !mode.eq_ignore_ascii_case("none")
}

/// Overwrite the stored record with the imported one while keeping its identity
/// and local usage statistics.
pub fn replace_connection(
    existing: &SavedConnection,
    imported: &SavedConnection,
) -> SavedConnection {
    let mut replaced = imported.clone();
    replaced.id = existing.id.clone();
    replaced.created_at_ms = existing.created_at_ms;
    replaced.last_used_at_ms = existing.last_used_at_ms;
    replaced.updated_at_ms = imported.updated_at_ms;
    replaced.tree_order = if existing.group_id == imported.group_id {
        existing.tree_order
    } else {
        None
    };
    replaced
}

#[cfg(test)]
mod tests {
    use super::{
        DuplicateConfidence, ImportAction, ImportCatalog, identity_of, merge_connection,
        normalize_url, plan_import, replace_connection,
    };
    use crate::{
        AiExecutionProfile, ConnectionType, PreparedSessionConnection, PreparedSessionImport,
        SavedConnection,
    };

    fn ssh(host: &str, port: u16, username: &str) -> ConnectionType {
        ConnectionType::Ssh {
            host: host.to_string(),
            port,
            username: username.to_string(),
            backspace_mode: "del".to_string(),
            ai_execution_profile: AiExecutionProfile::Auto,
            x11_forwarding: false,
            auth_agent_endpoint: None,
            auth_agent_policy: Default::default(),
            agent_forwarding_config: None,
            legacy_agent_forwarding: None,
            encoding: String::new(),
            dynamic_tab_title: false,
        }
    }

    fn stored(id: &str, name: &str, config: ConnectionType) -> SavedConnection {
        SavedConnection {
            id: id.to_string(),
            name: name.to_string(),
            config,
            group_id: None,
            description: None,
            tags: Vec::new(),
            sort_order: 0,
            tree_order: None,
            icon: None,
            icon_auto_detect: None,
            auth: None,
            network: None,
            post_login: None,
            recording: None,
            ssh_algorithms: None,
            allow_short_rsa_host_keys: false,
            ssh_compatibility_mode: false,
            ssh_profile: Default::default(),
            terminal_type: None,
            sftp: Default::default(),
            asset: None,
            created_at_ms: Some(10),
            updated_at_ms: Some(20),
            last_used_at_ms: Some(30),
            extensions: Default::default(),
        }
    }

    fn prepared(name: &str, config: ConnectionType) -> PreparedSessionConnection {
        PreparedSessionConnection {
            saved: None,
            name: name.to_string(),
            config,
            group_path: None,
            description: None,
            sort_order: 0,
            icon: None,
            auth: None,
        }
    }

    fn import_of(connections: Vec<PreparedSessionConnection>) -> PreparedSessionImport {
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

    fn catalog(connections: Vec<SavedConnection>) -> ImportCatalog {
        ImportCatalog {
            connections,
            ..ImportCatalog::empty()
        }
    }

    #[test]
    fn host_case_trailing_dot_and_brackets_normalize_to_one_identity() {
        let a = identity_of(&ssh("Example.COM.", 22, " root "));
        let b = identity_of(&ssh("example.com", 22, "root"));
        assert_eq!(a.key, b.key);
        assert_eq!(a.endpoint, "root@example.com:22");
    }

    #[test]
    fn empty_username_is_not_the_default_user() {
        let blank = identity_of(&ssh("host.test", 22, ""));
        let root = identity_of(&ssh("host.test", 22, "root"));
        assert_ne!(blank.key, root.key);
    }

    #[test]
    fn urls_drop_default_ports_trailing_slashes_and_credentials() {
        assert_eq!(
            normalize_url("https://user:secret@Example.COM:443/console/"),
            "https://example.com/console"
        );
        assert_eq!(
            normalize_url("http://example.com:8080/app/?x=1"),
            "http://example.com:8080/app"
        );
        assert_eq!(
            normalize_url("https://example.com"),
            normalize_url("https://example.com:443/")
        );
    }

    #[test]
    fn exact_fingerprint_match_defaults_to_merge_and_clusters_entries() {
        let existing = stored("existing-1", "Web", ssh("web.test", 22, "deploy"));
        let import = import_of(vec![
            prepared("Web", ssh("WEB.test.", 22, "deploy")),
            prepared("Web copy", ssh("web.test", 22, "deploy")),
            prepared("Other", ssh("other.test", 22, "deploy")),
        ]);
        let plan = plan_import(&import, &catalog(vec![existing]));
        assert!(plan.has_duplicates());
        assert_eq!(plan.clusters.len(), 1);
        assert_eq!(plan.clusters[0].entry_indices, vec![0, 1]);
        assert_eq!(plan.entries[0].action, ImportAction::Merge);
        assert_eq!(plan.entries[1].action, ImportAction::Merge);
        assert_eq!(plan.entries[2].action, ImportAction::Create);
        assert_eq!(
            plan.entries[0].confidence(),
            Some(DuplicateConfidence::ExactFingerprint)
        );
    }

    #[test]
    fn same_name_with_different_endpoint_is_only_a_suspect() {
        let existing = stored("existing-1", "Jump", ssh("old.test", 22, "root"));
        let import = import_of(vec![prepared("jump", ssh("new.test", 22, "root"))]);
        let plan = plan_import(&import, &catalog(vec![existing]));
        assert_eq!(plan.entries[0].action, ImportAction::Skip);
        assert_eq!(
            plan.entries[0].confidence(),
            Some(DuplicateConfidence::Suspect)
        );
        assert!(
            plan.entries[0].candidates[0]
                .differing_fields
                .contains(&"endpoint")
        );
    }

    #[test]
    fn source_id_match_wins_over_fingerprint_and_reports_other_copies() {
        let mut saved = stored("source-1", "Renamed", ssh("moved.test", 22, "root"));
        saved.updated_at_ms = Some(99);
        let duplicate = stored("other-copy", "Copy", ssh("moved.test", 22, "root"));
        let import = import_of(vec![PreparedSessionConnection {
            saved: Some(saved.clone()),
            ..prepared("Renamed", ssh("moved.test", 22, "root"))
        }]);
        let plan = plan_import(&import, &catalog(vec![saved, duplicate]));
        let entry = &plan.entries[0];
        assert_eq!(entry.confidence(), Some(DuplicateConfidence::ExactSourceId));
        assert_eq!(entry.candidates.len(), 2);
        assert_eq!(entry.candidates[0].existing_id, "source-1");
        assert_eq!(plan.clusters[0].existing_ids.len(), 2);
    }

    #[test]
    fn presets_reach_every_cluster_but_leave_new_entries_alone() {
        let existing = stored("existing-1", "Web", ssh("web.test", 22, "deploy"));
        let import = import_of(vec![
            prepared("Web", ssh("web.test", 22, "deploy")),
            prepared("New", ssh("new.test", 22, "deploy")),
        ]);
        let mut plan = plan_import(&import, &catalog(vec![existing]));
        plan.set_all(ImportAction::Replace);
        assert_eq!(plan.entries[0].action, ImportAction::Replace);
        assert_eq!(plan.entries[1].action, ImportAction::Create);
        plan.set_cluster(0, ImportAction::Skip);
        assert_eq!(plan.entries[0].action, ImportAction::Skip);
        assert_eq!(plan.cluster_action(0), Some(ImportAction::Skip));
    }

    #[test]
    fn a_new_entry_can_be_skipped_but_not_merged() {
        let import = import_of(vec![prepared("New", ssh("new.test", 22, "deploy"))]);
        let mut plan = plan_import(&import, &catalog(Vec::new()));
        assert!(!plan.set_entry(0, ImportAction::Merge));
        assert!(plan.set_entry(0, ImportAction::Skip));
        assert_eq!(plan.entries[0].action, ImportAction::Skip);
        assert!(plan.set_entry(0, ImportAction::Create));

        plan.set_all(ImportAction::Skip);
        assert_eq!(plan.entries[0].action, ImportAction::Skip);
        plan.set_all(ImportAction::Replace);
        assert_eq!(plan.entries[0].action, ImportAction::Create);
    }

    #[test]
    fn a_skipped_new_entry_is_not_a_duplicate() {
        let existing = stored("existing-1", "Web", ssh("web.test", 22, "deploy"));
        let import = import_of(vec![
            prepared("Web", ssh("web.test", 22, "deploy")),
            prepared("New", ssh("new.test", 22, "deploy")),
        ]);
        let mut plan = plan_import(&import, &catalog(vec![existing]));
        assert_eq!(plan.duplicate_entry_count(), 1);
        plan.set_all(ImportAction::Skip);
        assert_eq!(plan.entries[1].action, ImportAction::Skip);
        assert_eq!(
            plan.duplicate_entry_count(),
            1,
            "skipping an entry nobody matched must not turn it into a duplicate"
        );
    }

    #[test]
    fn merge_fills_empty_fields_and_keeps_local_values() {
        let mut existing = stored("existing-1", "", ssh("web.test", 22, ""));
        existing.description = None;
        let mut imported = stored("import-1", "Imported", ssh("web.test", 22, "deploy"));
        imported.description = Some("prod".to_string());
        imported.icon = Some("globe".to_string());
        imported.tags = vec!["blue".to_string()];
        imported.last_used_at_ms = Some(999);

        let merged = merge_connection(&existing, &imported);
        assert_eq!(merged.id, "existing-1");
        assert_eq!(merged.name, "Imported");
        assert_eq!(merged.description.as_deref(), Some("prod"));
        assert_eq!(merged.icon.as_deref(), Some("globe"));
        assert_eq!(merged.tags, vec!["blue".to_string()]);
        assert_eq!(merged.last_used_at_ms, Some(30));
        assert_eq!(merged.created_at_ms, Some(10));
        match &merged.config {
            ConnectionType::Ssh { username, .. } => assert_eq!(username, "deploy"),
            other => panic!("unexpected config {other:?}"),
        }
    }

    #[test]
    fn replace_keeps_identity_and_usage_but_takes_imported_fields() {
        let existing = stored("existing-1", "Old", ssh("web.test", 22, "root"));
        let mut imported = stored("import-1", "New", ssh("web.test", 22, "deploy"));
        imported.created_at_ms = Some(500);
        imported.updated_at_ms = Some(600);
        imported.last_used_at_ms = None;

        let replaced = replace_connection(&existing, &imported);
        assert_eq!(replaced.id, "existing-1");
        assert_eq!(replaced.name, "New");
        assert_eq!(replaced.created_at_ms, Some(10));
        assert_eq!(replaced.last_used_at_ms, Some(30));
        assert_eq!(replaced.updated_at_ms, Some(600));
    }

    #[test]
    fn merge_never_replaces_an_existing_login() {
        use crate::ConnectionAuth;
        let mut existing = stored("existing-1", "Web", ssh("web.test", 22, "root"));
        existing.auth = Some(ConnectionAuth {
            mode: "key".to_string(),
            key_id: Some("key-1".to_string()),
            ..ConnectionAuth::default()
        });
        let mut imported = stored("import-1", "Web", ssh("web.test", 22, "root"));
        imported.auth = Some(ConnectionAuth {
            mode: "password".to_string(),
            account_id: Some("account-1".to_string()),
            ..ConnectionAuth::default()
        });

        let merged = merge_connection(&existing, &imported);
        let auth = merged.auth.expect("auth");
        assert_eq!(auth.mode, "key");
        assert_eq!(auth.key_id.as_deref(), Some("key-1"));
        assert!(auth.account_id.is_none());
    }
}
