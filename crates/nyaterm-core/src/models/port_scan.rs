//! Port catalogue and saved settings for the standalone port scan tool.
//!
//! The host scan in [`super::host_scan`] probes one port per connection type
//! across a whole address range; this tool scans one host against a catalogue
//! the user can edit. The two never share a port list, so a preset added here
//! cannot silently become a host scan column.
//!
//! Only the four protocol-family presets are editable. "All ports" is the fixed
//! `1..=65535` range and "custom" is an expression typed for one scan, so
//! neither can be turned into a stored preset.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use super::networktools::NetworkToolsSettingsError;

pub const MIN_CONNECT_TIMEOUT_MS: u64 = 50;
pub const MAX_CONNECT_TIMEOUT_MS: u64 = 5_000;
pub const DEFAULT_CONNECT_TIMEOUT_MS: u64 = 500;
pub const MIN_CONCURRENCY: u32 = 1;
pub const MAX_CONCURRENCY: u32 = 256;
/// Concurrency is deliberately absent from this crate: the worker count comes
/// from the scan runtime's recommendation, and `0` means "not chosen yet".

/// Common ports. Sorted ascending, because the table renders them in order.
const COMMON_PORTS: &[u16] = &[
    21, 22, 23, 25, 53, 80, 110, 143, 443, 445, 993, 995, 1433, 1521, 3306, 3389, 5432, 5900, 6379,
    8080, 8443, 9200, 11211, 27017,
];

const WEB_PORTS: &[u16] = &[
    80, 443, 3000, 5000, 8000, 8008, 8080, 8081, 8088, 8090, 8443, 8888, 9000, 9090,
];

const DATABASE_PORTS: &[u16] = &[
    1433, 1521, 3306, 5432, 6379, 9042, 9200, 9300, 11211, 27017, 27018, 50000,
];

const REMOTE_ADMIN_PORTS: &[u16] = &[22, 23, 623, 3389, 5900, 5901, 5985, 5986, 8006, 8291, 10000];

/// Display names for the ports the presets offer. Sorted ascending so the
/// lookup can binary search, and kept in one table so a preset port can never
/// appear in a scan result without a label.
const SERVICE_NAMES: &[(u16, &str)] = &[
    (21, "ftp"),
    (22, "ssh"),
    (23, "telnet"),
    (25, "smtp"),
    (53, "dns"),
    (80, "http"),
    (110, "pop3"),
    (143, "imap"),
    (443, "https"),
    (445, "smb"),
    (623, "ipmi"),
    (993, "imaps"),
    (995, "pop3s"),
    (1433, "mssql"),
    (1521, "oracle"),
    (3000, "dev-http"),
    (3306, "mysql"),
    (3389, "rdp"),
    (5000, "dev-http"),
    (5432, "postgresql"),
    (5433, "postgresql"),
    (5900, "vnc"),
    (5901, "spice"),
    (5985, "winrm"),
    (5986, "winrm-tls"),
    (6379, "redis"),
    (8000, "http-alt"),
    (8006, "proxmox"),
    (8008, "http-alt"),
    (8080, "http-alt"),
    (8081, "http-alt"),
    (8088, "http-alt"),
    (8090, "http-alt"),
    (8291, "mikrotik"),
    (8443, "https-alt"),
    (8888, "http-alt"),
    (9000, "http-alt"),
    (9042, "cassandra"),
    (9090, "http-alt"),
    (9200, "elasticsearch"),
    (9300, "elasticsearch"),
    (10000, "webmin"),
    (11211, "memcached"),
    (27017, "mongodb"),
    (27018, "mongodb"),
    (50000, "db2"),
];

/// The catalogue a port scan can be started from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PortScanGroupKind {
    Common,
    Web,
    Database,
    RemoteAdmin,
    All,
    Custom,
}

impl PortScanGroupKind {
    /// Every group, in selector order.
    pub const ALL: [Self; 6] = [
        Self::Common,
        Self::Web,
        Self::Database,
        Self::RemoteAdmin,
        Self::All,
        Self::Custom,
    ];

    /// Stable identifier used in saved settings and override keys.
    pub fn id(self) -> &'static str {
        match self {
            Self::Common => "common",
            Self::Web => "web",
            Self::Database => "database",
            Self::RemoteAdmin => "remote_admin",
            Self::All => "all",
            Self::Custom => "custom",
        }
    }

    /// Translation key of the group's label.
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Common => "networktools.portScan.group.common",
            Self::Web => "networktools.portScan.group.web",
            Self::Database => "networktools.portScan.group.database",
            Self::RemoteAdmin => "networktools.portScan.group.remoteAdmin",
            Self::All => "networktools.portScan.group.all",
            Self::Custom => "networktools.portScan.group.custom",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.id() == id)
    }

    /// Whether the user may add or remove ports in this group. "All ports" is a
    /// fixed range and "custom" is typed per scan, so both are read-only.
    pub fn is_editable(self) -> bool {
        matches!(
            self,
            Self::Common | Self::Web | Self::Database | Self::RemoteAdmin
        )
    }

    /// Ships-with-the-app port list. Empty for the groups whose ports are not
    /// stored: the fixed range and the typed expression.
    pub fn default_ports(self) -> &'static [u16] {
        match self {
            Self::Common => COMMON_PORTS,
            Self::Web => WEB_PORTS,
            Self::Database => DATABASE_PORTS,
            Self::RemoteAdmin => REMOTE_ADMIN_PORTS,
            Self::All | Self::Custom => &[],
        }
    }

    /// Ports this group scans, with the user's override applied.
    pub fn ports(self, overrides: &BTreeMap<String, Vec<u16>>) -> Vec<u16> {
        match self {
            Self::All => (1..=u16::MAX).collect(),
            Self::Custom => Vec::new(),
            _ => {
                let stored = overrides
                    .get(self.id())
                    .filter(|ports| !ports.is_empty())
                    .map(Vec::as_slice)
                    .unwrap_or_else(|| self.default_ports());
                normalize_ports(stored)
            }
        }
    }
}

/// A group the user created. Its ports are stored as written (they are the
/// group), unlike a preset whose override only exists while it differs from the
/// shipped defaults.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortScanUserGroup {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub ports: Vec<u16>,
}

/// A resolved group: one of the built-in presets or a group the user created.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PortScanGroup {
    Builtin(PortScanGroupKind),
    User(PortScanUserGroup),
}

impl PortScanGroup {
    pub fn id(&self) -> &str {
        match self {
            Self::Builtin(kind) => kind.id(),
            Self::User(group) => &group.id,
        }
    }

    pub fn builtin(&self) -> Option<PortScanGroupKind> {
        match self {
            Self::Builtin(kind) => Some(*kind),
            Self::User(_) => None,
        }
    }

    /// Name of a user group. Presets are labelled by translation key instead.
    pub fn user_name(&self) -> Option<&str> {
        match self {
            Self::Builtin(_) => None,
            Self::User(group) => Some(&group.name),
        }
    }

    /// Whether the group's ports can be edited. The fixed range and the
    /// per-scan expression cannot, and neither can a group the user created
    /// without ports — but those are always editable.
    pub fn is_editable(&self) -> bool {
        match self {
            Self::Builtin(kind) => kind.is_editable(),
            Self::User(_) => true,
        }
    }

    /// Only user groups can be removed; the six presets are part of the tool.
    pub fn is_deletable(&self) -> bool {
        matches!(self, Self::User(_))
    }

    /// Ports the group scans with no saved override applied. A user group owns
    /// its list; the custom group owns none.
    pub fn ports(&self) -> Vec<u16> {
        match self {
            Self::Builtin(kind) => kind.ports(&BTreeMap::new()),
            Self::User(group) => normalize_ports(&group.ports),
        }
    }
}

/// Why a user group could not be created.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PortScanGroupError {
    NameRequired,
    NameTaken,
    PortsRequired,
}

impl fmt::Display for PortScanGroupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NameRequired => f.write_str("a group needs a name"),
            Self::NameTaken => f.write_str("another group already uses that name"),
            Self::PortsRequired => f.write_str("a group needs at least one port"),
        }
    }
}

impl std::error::Error for PortScanGroupError {}

/// The service a port usually belongs to, for the results table.
pub fn port_service_name(port: u16) -> Option<&'static str> {
    SERVICE_NAMES
        .binary_search_by_key(&port, |(known, _)| *known)
        .ok()
        .map(|index| SERVICE_NAMES[index].1)
}

fn normalize_ports(ports: &[u16]) -> Vec<u16> {
    let mut normalized = ports.to_vec();
    normalized.retain(|port| *port != 0);
    normalized.sort_unstable();
    normalized.dedup();
    normalized
}

/// Why an expression the user typed cannot become a port list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PortSpecError {
    /// Nothing usable was typed.
    Empty,
    NotANumber(String),
    OutOfRange(String),
    /// `a-b` with the end below the start.
    Reversed {
        start: u16,
        end: u16,
    },
}

impl fmt::Display for PortSpecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("no port entered"),
            Self::NotANumber(token) => write!(f, "not a port number: {token}"),
            Self::OutOfRange(token) => write!(f, "port must be between 1 and 65535: {token}"),
            Self::Reversed { start, end } => {
                write!(f, "port range {start}-{end} ends below its start")
            }
        }
    }
}

impl std::error::Error for PortSpecError {}

/// Parse `"80, 443, 8000-8100"` into an ascending, duplicate-free list.
///
/// Commas, semicolons and whitespace all separate ports so a pasted list from
/// either convention works.
pub fn parse_port_spec(text: &str) -> Result<Vec<u16>, PortSpecError> {
    let mut ports = Vec::new();
    for token in text.split([',', ';']).flat_map(str::split_whitespace) {
        let token = token.trim();
        if token.is_empty() {
            continue;
        }
        match token.split_once('-') {
            Some((start, end)) => {
                let start = parse_port_token(start)?;
                let end = parse_port_token(end)?;
                if end < start {
                    return Err(PortSpecError::Reversed { start, end });
                }
                ports.extend(start..=end);
            }
            None => ports.push(parse_port_token(token)?),
        }
    }
    if ports.is_empty() {
        return Err(PortSpecError::Empty);
    }
    ports.sort_unstable();
    ports.dedup();
    Ok(ports)
}

fn parse_port_token(token: &str) -> Result<u16, PortSpecError> {
    let token = token.trim();
    let Ok(value) = token.parse::<u32>() else {
        return Err(PortSpecError::NotANumber(token.to_string()));
    };
    if value == 0 || value > u32::from(u16::MAX) {
        return Err(PortSpecError::OutOfRange(token.to_string()));
    }
    Ok(value as u16)
}

/// Saved state of the port scan tool.
///
/// Only the user's deviations are stored: the presets come from this module, so
/// a new default port reaches every user who never edited that group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PortScanSettings {
    /// Selected group id. An unknown id is kept as written (a newer build may
    /// own it) and only falls back to the common group when used.
    pub group: String,
    /// The expression last typed for the custom group, kept verbatim so a
    /// half-finished list survives a restart.
    pub custom_input: String,
    /// Editable group id to its port list. Unknown ids are preserved.
    pub group_overrides: BTreeMap<String, Vec<u16>>,
    /// Groups the user created, in the order they were added.
    #[serde(default)]
    pub custom_groups: Vec<PortScanUserGroup>,
    pub connect_timeout_ms: u64,
    /// `0` means "not chosen yet"; [`Self::sanitized`] fills in a default.
    pub concurrency: u32,
    /// Whether the results table also lists closed and filtered ports.
    pub show_closed: bool,
    pub last_host: String,
}

impl Default for PortScanSettings {
    fn default() -> Self {
        Self {
            group: PortScanGroupKind::Common.id().to_string(),
            custom_input: String::new(),
            group_overrides: BTreeMap::new(),
            custom_groups: Vec::new(),
            connect_timeout_ms: DEFAULT_CONNECT_TIMEOUT_MS,
            concurrency: 0,
            show_closed: false,
            last_host: String::new(),
        }
    }
}

impl PortScanSettings {
    /// Clamp the numeric fields into what the worker pool honours. `0` means
    /// "unset" for both, which is what a document written before the field
    /// existed decodes to.
    pub fn sanitized(mut self) -> Self {
        if self.connect_timeout_ms == 0 {
            self.connect_timeout_ms = DEFAULT_CONNECT_TIMEOUT_MS;
        }
        self.connect_timeout_ms = self
            .connect_timeout_ms
            .clamp(MIN_CONNECT_TIMEOUT_MS, MAX_CONNECT_TIMEOUT_MS);
        if self.concurrency != 0 {
            self.concurrency = self.concurrency.clamp(MIN_CONCURRENCY, MAX_CONCURRENCY);
        }
        self
    }

    /// The selected group, falling back to the common preset for an id this
    /// build does not know or for a group that has since been deleted.
    pub fn selected(&self) -> PortScanGroup {
        self.group(&self.group)
            .unwrap_or(PortScanGroup::Builtin(PortScanGroupKind::Common))
    }

    /// Every selectable group: the six presets, then the user's own groups.
    pub fn groups(&self) -> Vec<PortScanGroup> {
        PortScanGroupKind::ALL
            .into_iter()
            .map(PortScanGroup::Builtin)
            .chain(self.custom_groups.iter().cloned().map(PortScanGroup::User))
            .collect()
    }

    /// Resolve one group id.
    pub fn group(&self, id: &str) -> Option<PortScanGroup> {
        if let Some(kind) = PortScanGroupKind::from_id(id) {
            return Some(PortScanGroup::Builtin(kind));
        }
        self.custom_groups
            .iter()
            .find(|group| group.id == id)
            .cloned()
            .map(PortScanGroup::User)
    }

    /// Select a group; the choice is persisted with the next save.
    pub fn select(&mut self, id: &str) {
        self.group = id.to_string();
    }

    /// Ports one group scans, with the saved override applied. The custom group
    /// returns nothing because its ports come from [`Self::custom_input`].
    pub fn group_ports(&self, id: &str) -> Vec<u16> {
        match self.group(id) {
            Some(PortScanGroup::Builtin(kind)) => kind.ports(&self.group_overrides),
            Some(PortScanGroup::User(group)) => normalize_ports(&group.ports),
            None => Vec::new(),
        }
    }

    /// Replace one group's ports. A preset keeps the override model (an edited
    /// list equal to the defaults drops the override); a user group stores the
    /// list. Returns whether the group could be edited.
    pub fn set_group_ports(&mut self, id: &str, ports: Vec<u16>) -> bool {
        let ports = normalize_ports(&ports);
        if let Some(kind) = PortScanGroupKind::from_id(id) {
            if !kind.is_editable() {
                return false;
            }
            if ports == kind.default_ports() {
                self.group_overrides.remove(id);
            } else {
                self.group_overrides.insert(id.to_string(), ports);
            }
            return true;
        }
        match self.custom_groups.iter_mut().find(|group| group.id == id) {
            Some(group) => {
                group.ports = ports;
                true
            }
            None => false,
        }
    }

    /// Create a user group and return the id it was stored under.
    pub fn add_group(&mut self, name: &str, ports: Vec<u16>) -> Result<String, PortScanGroupError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(PortScanGroupError::NameRequired);
        }
        if self
            .custom_groups
            .iter()
            .any(|group| group.name.trim().eq_ignore_ascii_case(name))
        {
            return Err(PortScanGroupError::NameTaken);
        }
        let ports = normalize_ports(&ports);
        if ports.is_empty() {
            return Err(PortScanGroupError::PortsRequired);
        }
        let mut index = 1;
        let id = loop {
            let candidate = format!("user_{index}");
            if self.group(&candidate).is_none() {
                break candidate;
            }
            index += 1;
        };
        self.custom_groups.push(PortScanUserGroup {
            id: id.clone(),
            name: name.to_string(),
            ports,
        });
        Ok(id)
    }

    /// Remove a user group. The six presets are part of the tool and cannot be
    /// deleted. Returns whether anything was removed.
    pub fn remove_group(&mut self, id: &str) -> bool {
        let before = self.custom_groups.len();
        self.custom_groups.retain(|group| group.id != id);
        let removed = self.custom_groups.len() != before;
        if removed && self.group == id {
            self.group = PortScanGroupKind::Common.id().to_string();
        }
        removed
    }

    /// The ports a scan started now would probe.
    pub fn scan_ports(&self) -> Result<Vec<u16>, PortSpecError> {
        match self.selected() {
            PortScanGroup::Builtin(PortScanGroupKind::Custom) => {
                parse_port_spec(&self.custom_input)
            }
            group => {
                let ports = self.group_ports(group.id());
                if ports.is_empty() {
                    Err(PortSpecError::Empty)
                } else {
                    Ok(ports)
                }
            }
        }
    }

    pub fn validate(&self) -> Result<(), NetworkToolsSettingsError> {
        if self.connect_timeout_ms != 0
            && !(MIN_CONNECT_TIMEOUT_MS..=MAX_CONNECT_TIMEOUT_MS).contains(&self.connect_timeout_ms)
        {
            return Err(NetworkToolsSettingsError::InvalidPortScanTimeout);
        }
        if self.concurrency > MAX_CONCURRENCY {
            return Err(NetworkToolsSettingsError::InvalidPortScanConcurrency);
        }
        let zero_port = self
            .group_overrides
            .values()
            .flatten()
            .any(|port| *port == 0)
            || self
                .custom_groups
                .iter()
                .flat_map(|group| group.ports.iter())
                .any(|port| *port == 0);
        if zero_port {
            return Err(NetworkToolsSettingsError::InvalidPortScanPorts);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        PortScanGroupError, PortScanGroupKind, PortScanSettings, PortSpecError, parse_port_spec,
        port_service_name,
    };

    #[test]
    fn presets_are_sorted_unique_and_named() {
        for kind in PortScanGroupKind::ALL {
            let ports = kind.default_ports();
            if !kind.is_editable() {
                assert!(ports.is_empty(), "{kind:?} stores no ports");
                continue;
            }
            assert!(!ports.is_empty(), "{kind:?} must ship a preset");
            assert!(
                ports.windows(2).all(|pair| pair[0] < pair[1]),
                "{kind:?} must be ascending and duplicate free"
            );
            for port in ports {
                assert_ne!(*port, 0);
                assert!(
                    port_service_name(*port).is_some(),
                    "{port} from {kind:?} has no service name"
                );
            }
        }
    }

    #[test]
    fn only_the_protocol_family_presets_are_editable() {
        for kind in PortScanGroupKind::ALL {
            let expected = !matches!(kind, PortScanGroupKind::All | PortScanGroupKind::Custom);
            assert_eq!(kind.is_editable(), expected, "{kind:?}");
        }
    }

    #[test]
    fn every_group_round_trips_through_its_id() {
        for kind in PortScanGroupKind::ALL {
            assert_eq!(PortScanGroupKind::from_id(kind.id()), Some(kind));
        }
        assert_eq!(PortScanGroupKind::from_id("future"), None);
    }

    #[test]
    fn all_ports_is_the_whole_range_and_custom_owns_none() {
        let empty = Default::default();
        let ports = PortScanGroupKind::All.ports(&empty);
        assert_eq!(ports.len(), usize::from(u16::MAX));
        assert_eq!(ports.first(), Some(&1));
        assert_eq!(ports.last(), Some(&u16::MAX));
        assert!(PortScanGroupKind::Custom.ports(&empty).is_empty());
    }

    #[test]
    fn overrides_win_over_defaults_and_fall_back_when_empty() {
        let mut settings = PortScanSettings::default();
        settings.group = PortScanGroupKind::Web.id().to_string();
        let mut overrides = std::collections::BTreeMap::new();
        overrides.insert("web".to_string(), vec![8443, 443, 443, 0]);
        settings.group_overrides = overrides;
        assert_eq!(settings.group_ports("web"), vec![443, 8443]);

        settings.group_overrides.get_mut("web").unwrap().clear();
        assert_eq!(
            settings.group_ports("web"),
            PortScanGroupKind::Web.default_ports()
        );
    }

    #[test]
    fn an_unknown_group_id_falls_back_to_common_without_rewriting_the_setting() {
        let mut settings = PortScanSettings::default();
        settings.group = "future".to_string();
        assert_eq!(settings.selected().id(), PortScanGroupKind::Common.id());
        assert_eq!(settings.group, "future", "a newer group id survives a load");
        let encoded = serde_json::to_string(&settings).unwrap();
        assert!(encoded.contains("future"));
    }

    #[test]
    fn unknown_override_keys_survive_a_round_trip() {
        let settings: PortScanSettings = serde_json::from_str(
            r#"{"group":"web","group_overrides":{"future":[1234],"web":[8080]}}"#,
        )
        .unwrap();
        assert_eq!(settings.group_ports("web"), vec![8080]);
        let encoded = serde_json::to_string(&settings).unwrap();
        let decoded: PortScanSettings = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, settings);
        assert!(decoded.group_overrides.contains_key("future"));
    }

    #[test]
    fn user_groups_can_be_added_selected_and_removed() {
        let mut settings = PortScanSettings::default();
        let id = settings
            .add_group(" Lab ", vec![9000, 8000, 8000, 0])
            .expect("the group is valid");
        assert_eq!(id, "user_1");
        settings.select(&id);
        assert_eq!(settings.selected().user_name(), Some("Lab"));
        assert_eq!(settings.selected().ports(), vec![8000, 9000]);
        assert_eq!(settings.scan_ports(), Ok(vec![8000, 9000]));
        assert_eq!(settings.groups().len(), PortScanGroupKind::ALL.len() + 1);

        assert!(settings.remove_group(&id));
        assert_eq!(
            settings.selected().id(),
            PortScanGroupKind::Common.id(),
            "removing the selected group falls back to the common preset"
        );
        assert_eq!(settings.groups().len(), PortScanGroupKind::ALL.len());
        assert!(
            !settings.remove_group(PortScanGroupKind::Web.id()),
            "presets are part of the tool"
        );
    }

    #[test]
    fn user_group_names_and_ports_are_validated() {
        let mut settings = PortScanSettings::default();
        assert_eq!(
            settings.add_group("  ", vec![80]),
            Err(PortScanGroupError::NameRequired)
        );
        assert_eq!(
            settings.add_group("lab", Vec::new()),
            Err(PortScanGroupError::PortsRequired)
        );
        settings.add_group("lab", vec![80]).expect("valid group");
        assert_eq!(
            settings.add_group(" LAB ", vec![81]),
            Err(PortScanGroupError::NameTaken)
        );
    }

    #[test]
    fn user_group_ids_reuse_the_smallest_free_number() {
        let mut settings = PortScanSettings::default();
        assert_eq!(settings.add_group("one", vec![80]).unwrap(), "user_1");
        assert_eq!(settings.add_group("two", vec![81]).unwrap(), "user_2");
        settings.remove_group("user_1");
        assert_eq!(settings.add_group("three", vec![82]).unwrap(), "user_1");
        assert_eq!(
            settings
                .groups()
                .iter()
                .filter(|group| group.is_deletable())
                .count(),
            2
        );
    }

    #[test]
    fn editing_a_user_group_replaces_its_ports_and_round_trips() {
        let mut settings = PortScanSettings::default();
        let id = settings.add_group("db", vec![3306]).expect("valid group");
        assert!(settings.set_group_ports(&id, vec![6379, 5432, 6379]));
        assert_eq!(settings.group_ports(&id), vec![5432, 6379]);
        let encoded = serde_json::to_string(&settings).unwrap();
        let decoded: PortScanSettings = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, settings);
        assert!(
            !settings.set_group_ports(PortScanGroupKind::All.id(), vec![80]),
            "the fixed range stays fixed"
        );
    }

    #[test]
    fn port_specs_accept_lists_and_ranges() {
        assert_eq!(parse_port_spec("80, 443"), Ok(vec![80, 443]));
        assert_eq!(parse_port_spec("443;80\n22"), Ok(vec![22, 80, 443]));
        assert_eq!(
            parse_port_spec("8000-8003"),
            Ok(vec![8000, 8001, 8002, 8003])
        );
        assert_eq!(
            parse_port_spec("8000-8002, 8001, 22"),
            Ok(vec![22, 8000, 8001, 8002])
        );
    }

    #[test]
    fn port_specs_reject_empty_nonsense_and_reversed_ranges() {
        assert_eq!(parse_port_spec("   "), Err(PortSpecError::Empty));
        assert_eq!(
            parse_port_spec("http"),
            Err(PortSpecError::NotANumber("http".into()))
        );
        assert_eq!(
            parse_port_spec("0"),
            Err(PortSpecError::OutOfRange("0".into()))
        );
        assert_eq!(
            parse_port_spec("65536"),
            Err(PortSpecError::OutOfRange("65536".into()))
        );
        assert_eq!(
            parse_port_spec("9000-8000"),
            Err(PortSpecError::Reversed {
                start: 9000,
                end: 8000
            })
        );
    }

    #[test]
    fn scan_ports_uses_the_selected_group_and_reports_empty_custom_input() {
        let mut settings = PortScanSettings::default();
        settings.group = PortScanGroupKind::Common.id().to_string();
        assert_eq!(
            settings.scan_ports(),
            Ok(PortScanGroupKind::Common.default_ports().to_vec())
        );

        settings.group = PortScanGroupKind::Custom.id().to_string();
        assert_eq!(settings.scan_ports(), Err(PortSpecError::Empty));
        settings.custom_input = "8080, 1024-1026".to_string();
        assert_eq!(settings.scan_ports(), Ok(vec![1024, 1025, 1026, 8080]));
    }

    #[test]
    fn a_blank_document_loads_as_the_defaults_and_sanitizes_to_supported_ranges() {
        let settings: PortScanSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(settings, PortScanSettings::default());
        assert_eq!(settings.group, "common");
        assert!(!settings.show_closed);

        let clamped = PortScanSettings {
            connect_timeout_ms: 0,
            concurrency: 0,
            ..PortScanSettings::default()
        }
        .sanitized();
        assert_eq!(
            clamped.connect_timeout_ms,
            super::DEFAULT_CONNECT_TIMEOUT_MS
        );
        assert_eq!(
            clamped.concurrency, 0,
            "an unset worker count stays unset for the scan runtime to resolve"
        );

        let clamped = PortScanSettings {
            connect_timeout_ms: 99_999,
            concurrency: 9_999,
            ..PortScanSettings::default()
        }
        .sanitized();
        assert_eq!(clamped.connect_timeout_ms, super::MAX_CONNECT_TIMEOUT_MS);
        assert_eq!(clamped.concurrency, super::MAX_CONCURRENCY);
    }

    #[test]
    fn validation_rejects_only_values_the_worker_cannot_honour() {
        PortScanSettings::default().validate().unwrap();
        assert!(
            PortScanSettings {
                connect_timeout_ms: 0,
                ..PortScanSettings::default()
            }
            .validate()
            .is_ok()
        );
        assert!(
            PortScanSettings {
                connect_timeout_ms: super::MAX_CONNECT_TIMEOUT_MS + 1,
                ..PortScanSettings::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            PortScanSettings {
                concurrency: super::MAX_CONCURRENCY + 1,
                ..PortScanSettings::default()
            }
            .validate()
            .is_err()
        );
        let mut zero = PortScanSettings::default();
        zero.group_overrides.insert("web".to_string(), vec![0, 80]);
        assert!(zero.validate().is_err());
    }
}
