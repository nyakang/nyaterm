use nyaterm_i18n::t;
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConnectionKindTab {
    Et,
    Mosh,
    Ssh,
    Local,
    Telnet,
    Serial,
    Rdp,
    Vnc,
    Spice,
    Adb,
    Ftp,
    Sftp,
    Browser,
}

impl ConnectionKindTab {
    pub fn is_ssh_backed(self) -> bool {
        matches!(self, Self::Ssh | Self::Mosh | Self::Et | Self::Sftp)
    }

    /// Protocols whose saved-account link supplies both the identity (username)
    /// and the password, so their form draws the account picker and keeps every
    /// account reference in `account_id`.
    ///
    /// The desktop editor must ask this instead of repeating a kind list: FTP
    /// was added to the save and start paths but missed by several hand-written
    /// `matches!` lists, which made a selected account unreadable in its form.
    pub fn uses_account_identity(self) -> bool {
        matches!(
            self,
            Self::Et | Self::Mosh | Self::Ssh | Self::Telnet | Self::Ftp | Self::Sftp
        )
    }

    /// Protocols whose saved-password link supplies only the secret; the
    /// identity stays on the connection and `password_id` holds the reference.
    pub fn uses_saved_password_only(self) -> bool {
        matches!(self, Self::Rdp | Self::Vnc | Self::Spice | Self::Browser)
    }
    pub const ALL: [Self; 13] = [
        Self::Ssh,
        Self::Sftp,
        Self::Mosh,
        Self::Et,
        Self::Local,
        Self::Telnet,
        Self::Serial,
        Self::Rdp,
        Self::Vnc,
        Self::Spice,
        Self::Adb,
        Self::Ftp,
        Self::Browser,
    ];

    pub const fn persistence_id(self) -> &'static str {
        match self {
            Self::Et => "et",
            Self::Mosh => "mosh",
            Self::Ssh => "ssh",
            Self::Local => "local",
            Self::Telnet => "telnet",
            Self::Serial => "serial",
            Self::Rdp => "rdp",
            Self::Vnc => "vnc",
            Self::Spice => "spice",
            Self::Adb => "adb",
            Self::Ftp => "ftp",
            Self::Sftp => "sftp",
            Self::Browser => "browser",
        }
    }

    pub fn display_label(self) -> std::borrow::Cow<'static, str> {
        match self {
            Self::Local => t!("dialog.localTerminal"),
            Self::Serial => t!("dialog.serial"),
            _ => std::borrow::Cow::Borrowed(self.label()),
        }
    }

    pub fn catalog_ids() -> Vec<&'static str> {
        Self::ALL.into_iter().map(Self::persistence_id).collect()
    }

    /// Retain the saved connection's type and the active draft even when hidden.
    pub fn editor_types(
        layout: &nyaterm_core::models::settings::connection_type_layout::ConnectionTypeLayout,
        defaults_mode: bool,
        retained: &[Self],
    ) -> Vec<Self> {
        let catalog = Self::catalog_ids();
        let visible = layout.visible(&catalog);
        layout
            .ordered(&catalog)
            .into_iter()
            .filter_map(|id| {
                Self::ALL
                    .into_iter()
                    .find(|kind| kind.persistence_id() == id)
            })
            .filter(|kind| {
                // Default session settings are per-protocol parameters other
                // connections inherit. A browser connection has none, and its
                // single tab is the connection itself, so it is not offered
                // there.
                if defaults_mode && *kind == Self::Browser {
                    return false;
                }
                defaults_mode || visible.contains(&kind.persistence_id()) || retained.contains(kind)
            })
            .collect()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Et => "ET",
            Self::Mosh => "Mosh",
            Self::Ssh => "SSH",
            Self::Local => "Local",
            Self::Telnet => "Telnet",
            Self::Serial => "Serial",
            Self::Rdp => "RDP",
            Self::Vnc => "VNC",
            Self::Spice => "SPICE",
            Self::Adb => "ADB",
            Self::Ftp => "FTP",
            Self::Sftp => "SFTP",
            Self::Browser => "Browser",
        }
    }

    pub fn position_in_all(self) -> Option<usize> {
        Self::ALL.iter().position(|tab| *tab == self)
    }

    pub fn from_connection_type(config: &nyaterm_core::ConnectionType) -> Self {
        match config {
            nyaterm_core::ConnectionType::Et { .. } => Self::Et,
            nyaterm_core::ConnectionType::Mosh { .. } => Self::Mosh,
            nyaterm_core::ConnectionType::Ssh { .. } => Self::Ssh,
            nyaterm_core::ConnectionType::LocalTerminal { .. } => Self::Local,
            nyaterm_core::ConnectionType::Telnet { .. } => Self::Telnet,
            nyaterm_core::ConnectionType::Serial { .. } => Self::Serial,
            nyaterm_core::ConnectionType::Rdp { .. } => Self::Rdp,
            nyaterm_core::ConnectionType::Vnc { .. } => Self::Vnc,
            nyaterm_core::ConnectionType::Spice { .. } => Self::Spice,
            nyaterm_core::ConnectionType::Adb { .. } => Self::Adb,
            nyaterm_core::ConnectionType::Ftp { .. } => Self::Ftp,
            nyaterm_core::ConnectionType::Sftp { .. } => Self::Sftp,
            nyaterm_core::ConnectionType::Browser { .. } => Self::Browser,
        }
    }

    pub fn batch_kind(self) -> nyaterm_core::models::connection_batch::ConnectionBatchKind {
        use nyaterm_core::models::connection_batch::ConnectionBatchKind;
        match self {
            Self::Et => ConnectionBatchKind::Et,
            Self::Mosh => ConnectionBatchKind::Mosh,
            Self::Ssh => ConnectionBatchKind::Ssh,
            Self::Local => ConnectionBatchKind::LocalTerminal,
            Self::Telnet => ConnectionBatchKind::Telnet,
            Self::Serial => ConnectionBatchKind::Serial,
            Self::Rdp => ConnectionBatchKind::Rdp,
            Self::Vnc => ConnectionBatchKind::Vnc,
            Self::Spice => ConnectionBatchKind::Spice,
            Self::Adb => ConnectionBatchKind::Adb,
            Self::Ftp => ConnectionBatchKind::Ftp,
            Self::Sftp => ConnectionBatchKind::Sftp,
            Self::Browser => ConnectionBatchKind::Browser,
        }
    }

    pub fn from_batch_kind(
        kind: nyaterm_core::models::connection_batch::ConnectionBatchKind,
    ) -> Self {
        use nyaterm_core::models::connection_batch::ConnectionBatchKind;
        match kind {
            ConnectionBatchKind::Et => Self::Et,
            ConnectionBatchKind::Mosh => Self::Mosh,
            ConnectionBatchKind::Ssh => Self::Ssh,
            ConnectionBatchKind::LocalTerminal => Self::Local,
            ConnectionBatchKind::Telnet => Self::Telnet,
            ConnectionBatchKind::Serial => Self::Serial,
            ConnectionBatchKind::Rdp => Self::Rdp,
            ConnectionBatchKind::Vnc => Self::Vnc,
            ConnectionBatchKind::Spice => Self::Spice,
            ConnectionBatchKind::Adb => Self::Adb,
            ConnectionBatchKind::Ftp => Self::Ftp,
            ConnectionBatchKind::Sftp => Self::Sftp,
            ConnectionBatchKind::Browser => Self::Browser,
        }
    }
}

#[cfg(test)]
mod connection_type_layout_tests {
    use super::ConnectionKindTab;
    use nyaterm_core::models::settings::connection_type_layout::ConnectionTypeLayout;

    #[test]
    fn connection_type_layout_retains_original_and_active_types_without_exposing_other_hidden_types()
     {
        let layout: ConnectionTypeLayout = serde_json::from_value(serde_json::json!({
            "order": ["ftp", "vnc", "ssh", "local"],
            "hidden": ["ssh", "telnet", "vnc", "adb", "serial"]
        }))
        .unwrap();
        assert_eq!(
            ConnectionKindTab::editor_types(&layout, false, &[]),
            [
                ConnectionKindTab::Ftp,
                ConnectionKindTab::Local,
                // A type the stored layout never named keeps catalog order and
                // lands after every named type.
                ConnectionKindTab::Sftp,
                ConnectionKindTab::Mosh,
                ConnectionKindTab::Et,
                ConnectionKindTab::Rdp,
                ConnectionKindTab::Spice,
                ConnectionKindTab::Browser
            ]
        );
        assert_eq!(
            ConnectionKindTab::editor_types(
                &layout,
                false,
                &[ConnectionKindTab::Vnc, ConnectionKindTab::Ssh]
            ),
            [
                ConnectionKindTab::Ftp,
                ConnectionKindTab::Vnc,
                ConnectionKindTab::Ssh,
                ConnectionKindTab::Local,
                ConnectionKindTab::Sftp,
                ConnectionKindTab::Mosh,
                ConnectionKindTab::Et,
                ConnectionKindTab::Rdp,
                ConnectionKindTab::Spice,
                ConnectionKindTab::Browser
            ]
        );
        let defaults = ConnectionKindTab::editor_types(&layout, true, &[]);
        // Every protocol but Browser offers reusable defaults; a browser
        // connection has nothing to share.
        assert_eq!(defaults.len(), ConnectionKindTab::ALL.len() - 1);
        assert!(!defaults.contains(&ConnectionKindTab::Browser));
        assert_eq!(defaults[0], ConnectionKindTab::Ftp);
    }

    #[test]
    fn browser_connections_get_a_network_page_for_the_shared_proxy() {
        use super::ConnectionEditorSection;

        assert_eq!(
            ConnectionEditorSection::for_kind(ConnectionKindTab::Browser, false),
            &[
                ConnectionEditorSection::Basic,
                ConnectionEditorSection::Network,
            ]
        );
        // Default session settings still have nothing a browser connection can
        // share between records.
        assert_eq!(
            ConnectionEditorSection::for_kind(ConnectionKindTab::Browser, true),
            &[ConnectionEditorSection::Basic]
        );
    }
}

#[cfg(test)]
mod account_identity_tests {
    use super::ConnectionKindTab;

    #[test]
    fn account_identity_covers_every_protocol_whose_account_supplies_the_password() {
        for kind in [
            ConnectionKindTab::Et,
            ConnectionKindTab::Mosh,
            ConnectionKindTab::Ssh,
            ConnectionKindTab::Telnet,
            ConnectionKindTab::Ftp,
        ] {
            assert!(kind.uses_account_identity(), "{kind:?}");
            assert!(!kind.uses_saved_password_only(), "{kind:?}");
        }
        for kind in [
            ConnectionKindTab::Rdp,
            ConnectionKindTab::Vnc,
            ConnectionKindTab::Spice,
            ConnectionKindTab::Browser,
        ] {
            assert!(kind.uses_saved_password_only(), "{kind:?}");
            assert!(!kind.uses_account_identity(), "{kind:?}");
        }
        // Local, Serial and ADB have neither identity nor saved-password links.
        for kind in [
            ConnectionKindTab::Local,
            ConnectionKindTab::Serial,
            ConnectionKindTab::Adb,
        ] {
            assert!(!kind.uses_account_identity(), "{kind:?}");
            assert!(!kind.uses_saved_password_only(), "{kind:?}");
        }
    }
}

/// Navigation state belongs only to the editor draft, never to saved connections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConnectionEditorSection {
    Basic,
    AndroidScreen,
    Network,
    Terminal,
    Sftp,
    Forwarding,
    PostLogin,
    Algorithms,
    AutoLogin,
    Compatibility,
    Security,
    Display,
    Session,
    Serial,
    Charset,
    Advanced,
}

impl ConnectionEditorSection {
    /// Sections offered by the editor. "Default session settings" reuses the
    /// same surface without the basic-info tab, because identity fields never
    /// carry over between connections.
    pub fn for_kind(kind: ConnectionKindTab, defaults_mode: bool) -> &'static [Self] {
        let sections = Self::for_kind_all_tabs(kind);
        if defaults_mode {
            match kind {
                ConnectionKindTab::Serial => &[Self::Serial, Self::Terminal],
                // Nothing in a browser connection carries over between
                // connections — the address is the connection. `editor_types`
                // keeps the kind out of the defaults editor; this arm only
                // keeps the slice non-empty for a direct call.
                ConnectionKindTab::Browser => &[Self::Basic],
                _ => &sections[1..],
            }
        } else {
            sections
        }
    }

    fn for_kind_all_tabs(kind: ConnectionKindTab) -> &'static [Self] {
        match kind {
            ConnectionKindTab::Adb => &[Self::Basic, Self::AndroidScreen],
            ConnectionKindTab::Et | ConnectionKindTab::Mosh => &[
                Self::Basic,
                Self::Network,
                Self::Terminal,
                Self::Sftp,
                Self::PostLogin,
                Self::Algorithms,
            ],
            ConnectionKindTab::Ssh => &[
                Self::Basic,
                Self::Network,
                Self::Terminal,
                Self::Sftp,
                Self::Forwarding,
                Self::PostLogin,
                Self::Algorithms,
            ],
            ConnectionKindTab::Telnet => &[
                Self::Basic,
                Self::Network,
                Self::AutoLogin,
                Self::Terminal,
                Self::Compatibility,
            ],
            ConnectionKindTab::Rdp | ConnectionKindTab::Vnc | ConnectionKindTab::Spice => &[
                Self::Basic,
                Self::Network,
                Self::Security,
                Self::Display,
                Self::Session,
            ],
            ConnectionKindTab::Serial => &[Self::Basic, Self::Terminal],
            ConnectionKindTab::Local => &[Self::Basic, Self::Terminal, Self::PostLogin],
            ConnectionKindTab::Ftp => &[Self::Basic, Self::Charset, Self::Advanced],
            // An SFTP connection is an SSH file session: identity and routing
            // on the basic/network pages, transfer tuning on its own page, and
            // the shared algorithm policy. There is no terminal, forwarding or
            // post-login surface because the start path never opens a shell.
            ConnectionKindTab::Sftp => &[Self::Basic, Self::Network, Self::Sftp, Self::Algorithms],
            // A browser connection is an address, an optional account and the
            // choice of where it opens. The network page holds the one routing
            // decision it shares with the other connection types: which proxy
            // from the shared catalog the page should go through.
            ConnectionKindTab::Browser => &[Self::Basic, Self::Network],
        }
    }

    pub fn initial_for_kind(kind: ConnectionKindTab, defaults_mode: bool) -> Self {
        if defaults_mode {
            Self::for_kind(kind, true)
                .first()
                .copied()
                .unwrap_or(Self::Basic)
        } else {
            Self::Basic
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Basic => "basic",
            Self::AndroidScreen => "androidScreen",
            Self::Network => "network",
            Self::Terminal => "terminal",
            Self::Sftp => "sftp",
            Self::Forwarding => "forwarding",
            Self::PostLogin => "postLogin",
            Self::Algorithms => "algorithms",
            Self::AutoLogin => "autoLogin",
            Self::Compatibility => "compatibility",
            Self::Security => "security",
            Self::Display => "display",
            Self::Session => "session",
            Self::Serial => "serial",
            Self::Charset => "charset",
            Self::Advanced => "advanced",
        }
    }

    pub const fn icon_path(self) -> &'static str {
        match self {
            Self::Basic => "icons/id-card.svg",
            Self::AndroidScreen => "icons/android/fit.svg",
            Self::Network => "icons/network.svg",
            Self::Terminal => "icons/conn/terminal.svg",
            Self::Sftp => "icons/conn/sftp.svg",
            Self::Forwarding => "icons/swap-horiz.svg",
            Self::PostLogin => "icons/play.svg",
            Self::Algorithms => "icons/key-round.svg",
            Self::AutoLogin => "icons/settings/login.svg",
            Self::Compatibility => "icons/settings/rules.svg",
            Self::Security => "icons/shield-check.svg",
            Self::Display => "icons/conn/rdp.svg",
            Self::Session => "icons/sessions.svg",
            Self::Serial => "icons/conn/serial.svg",
            Self::Charset => "icons/translation.svg",
            Self::Advanced => "icons/settings.svg",
        }
    }

    pub fn label(self) -> std::borrow::Cow<'static, str> {
        match self {
            Self::Basic => t!("dialog.editorSections.basic"),
            Self::AndroidScreen => t!("android.screenSettings"),
            Self::Network => t!("dialog.editorSections.network"),
            Self::Terminal => t!("dialog.editorSections.terminal"),
            Self::Sftp => t!("dialog.editorSections.sftp"),
            Self::Forwarding => t!("dialog.editorSections.forwarding"),
            Self::PostLogin => t!("dialog.editorSections.postLogin"),
            Self::Algorithms => t!("dialog.editorSections.algorithms"),
            Self::AutoLogin => t!("dialog.editorSections.autoLogin"),
            Self::Compatibility => t!("dialog.editorSections.compatibility"),
            Self::Security => t!("dialog.editorSections.security"),
            Self::Display => t!("dialog.editorSections.display"),
            Self::Session => t!("dialog.editorSections.session"),
            Self::Serial => t!("dialog.editorSections.serial"),
            Self::Charset => t!("dialog.editorSections.charset"),
            Self::Advanced => t!("dialog.editorSections.advanced"),
        }
    }
}
