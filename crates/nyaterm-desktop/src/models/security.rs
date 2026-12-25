#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SecurityAuthTab {
    Keys,
    Passwords,
    Credentials,
    Otp,
    KnownHosts,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SecurityUnlockAction {
    SavePasswordEditor(u64),
    RevealConnectionPassword {
        editor_generation: u64,
        revision: u64,
    },
    ViewPrivateKey(String),
    OpenKeyEditor(String),
    CopyPublicKey(String),
    ExportKey(String),
    RevealPassword(String),
    RevealAccountPassword {
        editor_generation: u64,
        revision: u64,
    },
    CopyPassword(String),
    SendPassword(SecurityPasswordSendRequest),
    DeletePassword(String),
    OpenCredentialEditor(Option<String>),
    CreateAccountCredential(String),
    ToggleCredentialEnabled(String),
    RevealCredential(nyaterm_core::models::credentials::CredentialCandidateKey),
    CopyCredentialPassword(nyaterm_core::models::credentials::CredentialCandidateKey),
    DeleteCredential(String),
}

impl SecurityAuthTab {
    pub(crate) fn i18n_key(self) -> &'static str {
        match self {
            Self::Keys => "securityAuth.keys",
            Self::Passwords => "securityAuth.passwords",
            Self::Credentials => "securityAuth.credentials",
            Self::Otp => "securityAuth.otp",
            Self::KnownHosts => "securityAuth.knownHosts",
        }
    }

    /// Tintable icon used when the tab bar is too narrow for labels. Every
    /// security page repeats its title below the bar, so an icon-only bar
    /// never hides which page is open.
    pub(crate) const fn icon_path(self) -> &'static str {
        match self {
            Self::Keys => "icons/key-round.svg",
            Self::Passwords => "icons/lock-keyhole.svg",
            Self::Credentials => "icons/id-card.svg",
            Self::Otp => "icons/clock.svg",
            Self::KnownHosts => "icons/shield-check.svg",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Keys => "Keys",
            Self::Passwords => "Pwd",
            Self::Credentials => "Cred",
            Self::Otp => "OTP",
            Self::KnownHosts => "Hosts",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SecurityKeySourceMode {
    #[default]
    Content,
    File,
    Generate,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SecurityKeyGeneratedSummary {
    pub(crate) key_id: String,
    pub(crate) name: String,
    pub(crate) public_key: String,
    pub(crate) fingerprint: String,
    pub(crate) snapshot: Option<nyaterm_core::SshKey>,
    pub(crate) exported: bool,
    pub(crate) retry: Option<(bool, std::path::PathBuf)>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SecurityKeyEditorState {
    pub(crate) id: Option<String>,
    pub(crate) connection_origin: Option<u64>,
    pub(crate) name: String,
    pub(crate) source_mode: SecurityKeySourceMode,
    pub(crate) key_file_path: String,
    pub(crate) key_data: nyaterm_core::SecretString,
    pub(crate) cert_file_path: String,
    pub(crate) cert_data: nyaterm_core::SecretString,
    pub(crate) passphrase: nyaterm_core::SecretString,
    pub(crate) cert_content_mode: bool,
    pub(crate) cert_expanded: bool,
    pub(crate) has_key_data: bool,
    pub(crate) has_cert_data: bool,
    pub(crate) algorithm: nyaterm_transport::ssh_keys::SshKeyAlgorithm,
    pub(crate) comment: String,
    pub(crate) generate_passphrase: nyaterm_core::SecretString,
    pub(crate) confirm_passphrase: nyaterm_core::SecretString,
    pub(crate) remember_passphrase: bool,
    pub(crate) save_file: bool,
    pub(crate) export_format: nyaterm_transport::ssh_keys::SshPrivateKeyFormat,
    pub(crate) generated: Option<SecurityKeyGeneratedSummary>,
    pub(crate) error: Option<String>,
}

impl SecurityKeyEditorState {
    pub(crate) fn new_draft() -> Self {
        Self {
            id: None,
            connection_origin: None,
            name: String::new(),
            source_mode: SecurityKeySourceMode::Content,
            key_file_path: String::new(),
            key_data: nyaterm_core::SecretString::default(),
            cert_file_path: String::new(),
            cert_data: nyaterm_core::SecretString::default(),
            passphrase: nyaterm_core::SecretString::default(),
            cert_content_mode: false,
            cert_expanded: false,
            has_key_data: false,
            has_cert_data: false,
            algorithm: nyaterm_transport::ssh_keys::SshKeyAlgorithm::default(),
            comment: String::new(),
            generate_passphrase: nyaterm_core::SecretString::default(),
            confirm_passphrase: nyaterm_core::SecretString::default(),
            remember_passphrase: false,
            save_file: false,
            export_format: nyaterm_transport::ssh_keys::SshPrivateKeyFormat::OpenSsh,
            generated: None,
            error: None,
        }
    }

    pub(crate) fn from_saved(key: nyaterm_core::SshKey) -> Self {
        Self {
            id: Some(key.id),
            name: key.name,
            source_mode: SecurityKeySourceMode::Content,
            cert_content_mode: true,
            cert_expanded: key.has_cert_data,
            has_key_data: key.has_key_data,
            has_cert_data: key.has_cert_data,
            ..Self::new_draft()
        }
    }

    pub(crate) fn key_content_mode(&self) -> bool {
        self.source_mode == SecurityKeySourceMode::Content
    }

    pub(crate) fn is_generating(&self) -> bool {
        self.id.is_none()
            && self.source_mode == SecurityKeySourceMode::Generate
            && self.generated.is_none()
    }

    pub(crate) fn file_name(&self, public: bool) -> String {
        let stem = if self.algorithm == nyaterm_transport::ssh_keys::SshKeyAlgorithm::Ed25519 {
            "id_ed25519"
        } else {
            "id_rsa"
        };
        let ext = if public {
            ".pub"
        } else if self.export_format == nyaterm_transport::ssh_keys::SshPrivateKeyFormat::Pkcs8Pem {
            ".pem"
        } else {
            ""
        };
        format!("{stem}{ext}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SecurityDropTarget {
    pub(crate) tab: SecurityAuthTab,
    pub(crate) id: String,
    pub(crate) after: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SecurityOtpEditorState {
    pub(crate) id: Option<String>,
    pub(crate) otp_type: String,
    pub(crate) issuer: String,
    pub(crate) username: String,
    pub(crate) prompt_regex: String,
    pub(crate) secret: nyaterm_core::SecretString,
    pub(crate) algorithm: String,
    pub(crate) digits: String,
    pub(crate) period: String,
    pub(crate) counter: String,
    pub(crate) has_secret: bool,
    pub(crate) error: Option<String>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SecurityPasswordEditorState {
    pub(crate) id: Option<String>,
    pub(crate) name: String,
    pub(crate) username: String,
    pub(crate) password_update: nyaterm_core::models::credentials::PasswordUpdate,
    pub(crate) connection_origin: Option<u64>,
    pub(crate) error_field: Option<&'static str>,
    pub(crate) has_password: bool,
    pub(crate) error: Option<String>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SecurityCredentialEditorState {
    pub(crate) id: Option<String>,
    pub(crate) name: String,
    pub(crate) username: String,
    pub(crate) auth_source: nyaterm_core::models::credentials::CredentialAuthSource,
    pub(crate) account_ids: Vec<String>,
    pub(crate) account_search: String,
    pub(crate) account_picker_open: bool,
    pub(crate) password: nyaterm_core::SecretString,
    pub(crate) username_prompt_regex: String,
    pub(crate) password_prompt_regex: String,
    pub(crate) enabled: bool,
    pub(crate) has_password: bool,
    pub(crate) error: Option<String>,
}

/// Immutable authorization captured by an explicit password-send click. No secret is stored here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SecurityPasswordSendRequest {
    pub request_id: u64,
    pub password_id: String,
    pub session_id: String,
    pub input_instance: u64,
    pub selection_generation: u64,
    pub access_stamp: (u64, u64),
}
