//! Explicit export allowlist. Persisted connection records contain credentials,
//! scripts and opaque extensions and must never be handed to a workbook writer.
use crate::assets::{
    AssetDisplayLabels, collect_descendant_group_ids, format_asset_address, get_asset_port,
};
use crate::models::{
    ConnectionType, Group, SavedConnection, SshProfile, android::AdbDeviceSelector,
};
use crate::mosh::MoshPrediction;
use std::collections::{BTreeMap, HashSet};

#[derive(Clone)]
pub enum SessionExportScope {
    All,
    Group(String),
    Selected(Vec<String>),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct SessionExportSecretOptions {
    pub passwords: bool,
    pub keys: bool,
    pub passphrases: bool,
}

impl SessionExportSecretOptions {
    pub fn any(self) -> bool {
        self.passwords || self.keys || self.passphrases
    }

    pub fn sheet_count(self) -> usize {
        usize::from(self.any()) + usize::from(self.keys || self.passphrases)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SessionExportOptions {
    pub details: bool,
    pub notes: bool,
    pub secrets: SessionExportSecretOptions,
}

impl Default for SessionExportOptions {
    fn default() -> Self {
        Self {
            details: true,
            notes: true,
            secrets: Default::default(),
        }
    }
}

/// Counts refer to the whole scope, even while individual protocols are hidden.
#[derive(Default)]
pub struct SessionExportPreview {
    pub protocols: BTreeMap<&'static str, usize>,
    pub ids: Vec<String>,
    pub sheets: usize,
}

impl SessionExportScope {
    pub fn preview(
        &self,
        connections: &[SavedConnection],
        groups: &[Group],
        recursive: bool,
        excluded: &HashSet<&'static str>,
        options: SessionExportOptions,
    ) -> SessionExportPreview {
        let selected = match self {
            Self::Selected(ids) => ids.iter().map(String::as_str).collect::<HashSet<_>>(),
            _ => HashSet::new(),
        };
        let descendants = match self {
            Self::Group(id) if recursive => collect_descendant_group_ids(groups, Some(id)),
            _ => HashSet::new(),
        };
        let mut preview = SessionExportPreview::default();
        for c in connections {
            let included = match self {
                Self::All => true,
                Self::Group(id) => c
                    .group_id
                    .as_ref()
                    .is_some_and(|g| g == id || descendants.contains(g)),
                Self::Selected(_) => selected.contains(c.id.as_str()),
            };
            if included {
                let protocol = c.protocol_id();
                *preview.protocols.entry(protocol).or_default() += 1;
                if !excluded.contains(protocol) {
                    preview.ids.push(c.id.clone());
                }
            }
        }
        if !preview.ids.is_empty() {
            preview.sheets = 1 + options.secrets.sheet_count();
            if options.details {
                preview.sheets += preview
                    .protocols
                    .keys()
                    .filter(|p| !excluded.contains(**p))
                    .count();
            }
        }
        preview
    }
}

pub enum FieldValue {
    Text(String),
    Number(u32),
    Flag(bool),
    Empty,
}

pub type SessionExportProtocolDetails = Vec<(&'static str, FieldValue)>;

pub struct SessionExportRow {
    pub name: String,
    pub group: String,
    pub protocol: &'static str,
    pub address: String,
    pub port: Option<u16>,
    pub username: String,
    pub auth: String,
    pub tags: String,
    pub notes: String,
    pub timestamps: [Option<u64>; 3],
    pub details: SessionExportProtocolDetails,
}

#[derive(Default)]
pub struct ExportReferences<'a> {
    pub account_username: Option<&'a str>,
    pub key_name: &'a str,
    pub jump_name: &'a str,
    pub proxy_name: &'a str,
}

pub fn active_key_id(c: &SavedConnection) -> Option<&str> {
    let auth = c.auth.as_ref()?;
    if !c.config.is_ssh_backed() || auth.mode != "key" {
        return None;
    }
    auth.key_id.as_deref().filter(|id| !id.trim().is_empty())
}

fn username(config: &ConnectionType) -> Option<&str> {
    match config {
        ConnectionType::Ssh { username, .. }
        | ConnectionType::Et { username, .. }
        | ConnectionType::Mosh { username, .. }
        | ConnectionType::Sftp { username, .. }
        | ConnectionType::Ftp { username, .. }
        | ConnectionType::Browser { username, .. }
        | ConnectionType::Telnet { username, .. }
        | ConnectionType::Rdp { username, .. }
        | ConnectionType::Vnc { username, .. }
        | ConnectionType::Spice { username, .. } => Some(username),
        ConnectionType::Serial { .. }
        | ConnectionType::LocalTerminal { .. }
        | ConnectionType::Adb { .. } => None,
    }
}

pub fn uses_login_password(c: &SavedConnection) -> bool {
    username(&c.config).is_some() && c.auth.as_ref().is_some_and(|a| a.mode == "password")
}

impl SessionExportRow {
    pub fn project(
        c: &SavedConnection,
        group: String,
        refs: ExportReferences<'_>,
        options: SessionExportOptions,
    ) -> Self {
        let identity = username(&c.config);
        let auth = c.auth.as_ref().filter(|_| identity.is_some());
        let follows = auth.is_some_and(|a| a.follows_account_username())
            && (c.config.is_ssh_backed()
                || matches!(
                    c.config,
                    ConnectionType::Telnet { .. }
                        | ConnectionType::Browser { .. }
                        | ConnectionType::Ftp { .. }
                ));
        let mut username = identity.unwrap_or_default();
        if follows
            && let Some(name) = refs
                .account_username
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            username = name;
        }
        let (address, port, scheme) = match &c.config {
            // Never fall back to a raw URL, even for malformed historical data.
            ConnectionType::Browser { url, .. } => crate::browser::normalize_browser_url(url)
                .ok()
                .and_then(|url| url::Url::parse(&url).ok())
                .map(|url| {
                    (
                        url.host_str().unwrap_or_default().to_string(),
                        url.port_or_known_default(),
                        url.scheme().to_string(),
                    )
                })
                .unwrap_or_default(),
            _ => (
                format_asset_address(
                    c,
                    &AssetDisplayLabels {
                        not_applicable: String::new(),
                        ..Default::default()
                    },
                ),
                get_asset_port(c),
                String::new(),
            ),
        };
        Self {
            name: c.name.clone(),
            group,
            protocol: c.protocol_id(),
            address,
            port,
            username: username.to_owned(),
            auth: auth.map(|a| a.mode.clone()).unwrap_or_default(),
            tags: if options.notes {
                c.tags.join(", ")
            } else {
                String::new()
            },
            notes: if options.notes {
                c.description.clone().unwrap_or_default()
            } else {
                String::new()
            },
            timestamps: [c.created_at_ms, c.updated_at_ms, c.last_used_at_ms],
            details: if options.details {
                details(c, refs, scheme)
            } else {
                Vec::new()
            },
        }
    }
}

fn details(
    c: &SavedConnection,
    refs: ExportReferences<'_>,
    scheme: String,
) -> SessionExportProtocolDetails {
    use FieldValue::{Empty, Flag, Number, Text};
    let mut fields = Vec::new();
    if c.config.is_ssh_backed() {
        fields.push(("keyName", Text(refs.key_name.into())));
    }
    let port = |p: Option<u16>| p.map_or(Empty, |n| Number(n.into()));
    fields.extend(match &c.config {
        ConnectionType::Ssh {
            encoding,
            x11_forwarding,
            agent_forwarding_config,
            ..
        } => vec![
            ("encoding", Text(encoding.clone())),
            (
                "terminalType",
                Text(
                    crate::resolve_ssh_terminal_type(c.ssh_profile, c.terminal_type)
                        .as_str()
                        .into(),
                ),
            ),
            (
                "profile",
                Text(
                    match c.ssh_profile {
                        SshProfile::NetworkDevice => "network_device",
                        SshProfile::Standard => "standard",
                    }
                    .into(),
                ),
            ),
            ("x11", Flag(*x11_forwarding)),
            (
                "agent",
                Flag(agent_forwarding_config.as_ref().is_some_and(|a| a.enabled)),
            ),
            ("sftp", Flag(c.sftp.enabled)),
            ("jump", Text(refs.jump_name.into())),
            ("proxy", Text(refs.proxy_name.into())),
        ],
        ConnectionType::Mosh { mosh, .. } => vec![
            ("udpHost", Text(mosh.udp_host.clone())),
            ("udpStart", Number(mosh.udp_port_start.into())),
            ("udpEnd", Number(mosh.udp_port_end.into())),
            ("server", Text(mosh.server_path.clone())),
            (
                "prediction",
                Text(
                    match mosh.prediction {
                        MoshPrediction::Adaptive => "adaptive",
                        MoshPrediction::Always => "always",
                        MoshPrediction::Never => "never",
                    }
                    .into(),
                ),
            ),
        ],
        ConnectionType::Et { et, encoding, .. } => vec![
            ("tcpHost", Text(et.tcp_host.clone())),
            ("tcpPort", Number(et.tcp_port.into())),
            ("server", Text(et.server_path.clone())),
            ("encoding", Text(encoding.clone())),
        ],
        ConnectionType::Telnet {
            encoding,
            backspace_mode,
            enter_mode,
            local_echo,
            keep_alive_interval_secs,
            raw_tcp_cli,
            ..
        } => vec![
            ("encoding", Text(encoding.clone())),
            ("backspace", Text(backspace_mode.clone())),
            ("enter", Text(enter_mode.clone())),
            ("echo", Flag(*local_echo)),
            ("keepAlive", Number(*keep_alive_interval_secs)),
            ("raw", Flag(*raw_tcp_cli)),
        ],
        ConnectionType::Serial {
            port_name,
            baud_rate,
            data_bits,
            stop_bits,
            parity,
            flow_control,
            encoding,
            ..
        } => vec![
            ("serial", Text(port_name.clone())),
            ("baud", Number(*baud_rate)),
            ("dataBits", Number((*data_bits).into())),
            ("stopBits", Text(stop_bits.clone())),
            ("parity", Text(parity.clone())),
            ("flow", Text(flow_control.as_str().into())),
            ("encoding", Text(encoding.clone())),
        ],
        ConnectionType::LocalTerminal {
            shell_path,
            working_dir,
            encoding,
            ..
        } => vec![
            ("shell", Text(shell_path.clone())),
            ("workDir", Text(working_dir.clone().unwrap_or_default())),
            ("encoding", Text(encoding.clone())),
        ],
        ConnectionType::Rdp {
            domain,
            backend,
            display,
            clipboard,
            ..
        } => vec![
            ("domain", Text(domain.clone())),
            ("backend", Text(backend.clone())),
            ("display", Text(display.mode.clone())),
            (
                "resolution",
                Text(format!("{}x{}", display.width, display.height)),
            ),
            ("depth", Number(display.color_depth.into())),
            ("clipboard", Text(clipboard.mode.clone())),
        ],
        ConnectionType::Vnc {
            display,
            shared,
            view_only,
            clipboard,
            ..
        } => vec![
            ("scale", Text(display.scale_mode.clone())),
            ("shared", Flag(*shared)),
            ("viewOnly", Flag(*view_only)),
            ("clipboard", Flag(clipboard.enabled)),
        ],
        ConnectionType::Spice { endpoint, .. } => vec![
            ("tcpPort", port(endpoint.port)),
            ("tlsPort", port(endpoint.tls_port)),
        ],
        ConnectionType::Ftp {
            ftp_security_mode,
            ftp_tls_version,
            passive_mode,
            ftp_filename_encoding_mode,
            ftp_filename_encoding,
            initial_directory,
            local_initial_directory,
            ..
        } => vec![
            ("security", Text(ftp_security_mode.clone())),
            ("tls", Text(ftp_tls_version.clone())),
            ("passive", Text(passive_mode.clone())),
            (
                "filename",
                Text(if ftp_filename_encoding.is_empty() {
                    ftp_filename_encoding_mode.clone()
                } else {
                    ftp_filename_encoding.clone()
                }),
            ),
            ("localDir", Text(local_initial_directory.clone())),
            ("remoteDir", Text(initial_directory.clone())),
        ],
        ConnectionType::Sftp {
            encoding,
            initial_directory,
            local_initial_directory,
            ..
        } => vec![
            ("encoding", Text(encoding.clone())),
            ("localDir", Text(local_initial_directory.clone())),
            ("remoteDir", Text(initial_directory.clone())),
        ],
        ConnectionType::Adb {
            device, directory, ..
        } => vec![
            (
                "device",
                Text(
                    match device {
                        AdbDeviceSelector::Tcp { .. } => "TCP",
                        AdbDeviceSelector::Usb { .. } => "USB",
                        AdbDeviceSelector::Mtp { .. } => "MTP",
                        AdbDeviceSelector::Unsupported(_) => "",
                    }
                    .into(),
                ),
            ),
            (
                "deviceId",
                Text(match device {
                    AdbDeviceSelector::Usb { serial } => serial.clone(),
                    AdbDeviceSelector::Mtp { id } => id.clone(),
                    _ => String::new(),
                }),
            ),
            ("remoteDir", Text(directory.clone())),
        ],
        ConnectionType::Browser {
            open_mode,
            allow_invalid_certificates,
            ..
        } => vec![
            ("scheme", Text(scheme)),
            ("openMode", Text(open_mode.clone())),
            ("verify", Flag(!*allow_invalid_certificates)),
        ],
    });
    fields
}

pub fn protocol_name(id: &str) -> &'static str {
    match id {
        "ssh" => "SSH",
        "rdp" => "RDP",
        "vnc" => "VNC",
        "ftp" => "FTP",
        "sftp" => "SFTP",
        "et" => "ET",
        "mosh" => "Mosh",
        "telnet" => "Telnet",
        "local" => "Local",
        "serial" => "Serial",
        "browser" => "Browser",
        "adb" => "Android",
        "spice" => "SPICE",
        _ => "Unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ExportReferences, FieldValue, SessionExportOptions, SessionExportRow, SessionExportScope,
        protocol_name,
    };
    use crate::{Group, SavedConnection};
    use std::collections::HashSet;

    fn fixture(kind: &str, id: &str, group: &str) -> SavedConnection {
        serde_json::from_value(serde_json::json!({"type":kind,"id":id,"name":"node","group_id":group,
            "host":"2001:db8::1","username":"0007","auth":{"mode":"password","password":"omit-me"},
            "shell_args":"omit-me","tags":["visible"],"description":"memo",
            "url":"https://console.example:8443/login?token=omit-me#omit-me",
            "endpoint":{"host":"spice.example","port":5900,"tls_port":5901},
            "device":{"kind":"usb","serial":"00123"},"future":"omit-me"
        })).unwrap()
    }

    #[test]
    fn protocol_projections_are_explicit_and_exclude_untrusted_fields() {
        let mut labels = HashSet::new();
        for kind in [
            "ssh",
            "rdp",
            "vnc",
            "spice",
            "sftp",
            "ftp",
            "mosh",
            "et",
            "telnet",
            "serial",
            "local_terminal",
            "adb",
            "browser",
        ] {
            let row = SessionExportRow::project(
                &fixture(kind, "1", ""),
                String::new(),
                ExportReferences::default(),
                SessionExportOptions {
                    notes: false,
                    ..Default::default()
                },
            );
            assert!(labels.insert(protocol_name(row.protocol)));
            assert!(!row.details.is_empty());
            assert!(row.tags.is_empty() && row.notes.is_empty());
            assert!(!row.address.contains("omit-me"));
            assert!(
                row.details
                    .iter()
                    .all(|(_, v)| !matches!(v,FieldValue::Text(s) if s.contains("omit-me")))
            );
            match kind {
                "browser" => {
                    assert_eq!(row.address, "console.example");
                    assert_eq!(row.port, Some(8443));
                }
                "adb" => {
                    assert_eq!(row.address, "00123");
                    assert_eq!(row.port, None);
                }
                "ssh" => {
                    assert_eq!(row.address, "2001:db8::1");
                    assert_eq!(row.username, "0007");
                }
                "spice" => assert_eq!(row.port, Some(5901)),
                _ => {}
            }
        }
    }

    #[test]
    fn preview_combines_frozen_targets_descendants_and_protocol_filter() {
        let groups:Vec<Group>=serde_json::from_value(serde_json::json!([{"id":"a","name":"test"},{"id":"b","name":"nested","parent_id":"a"}])).unwrap();
        let rows = [
            fixture("ssh", "01", "a"),
            fixture("rdp", "02", "b"),
            fixture("ssh", "03", "c"),
        ];
        let mut options = SessionExportOptions::default();
        let group = SessionExportScope::Group("a".into());
        let preview =
            |s: &SessionExportScope, recursive, excluded: &HashSet<&'static str>, options| {
                s.preview(&rows, &groups, recursive, excluded, options)
            };
        assert_eq!(preview(&group, false, &HashSet::new(), options).ids, ["01"]);
        let selected = preview(&group, true, &HashSet::from(["ssh"]), options);
        assert_eq!(selected.ids, ["02"]);
        assert_eq!(selected.sheets, 2);
        assert_eq!(selected.protocols.len(), 2);
        options.secrets.keys = true;
        assert_eq!(
            preview(&SessionExportScope::All, true, &HashSet::new(), options).sheets,
            5
        );
        let scope = SessionExportScope::Selected(vec!["03".into(), "01".into(), "01".into()]);
        assert_eq!(
            preview(&scope, false, &HashSet::new(), options).ids,
            ["01", "03"]
        );
        assert_eq!(
            preview(&scope, false, &HashSet::from(["ssh"]), options).sheets,
            0
        );
    }
}
