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

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SecurityKeyEditorState {
    pub(crate) id: Option<String>,
    pub(crate) name: String,
    pub(crate) key_file_path: String,
    pub(crate) key_data: nyaterm_core::SecretString,
    pub(crate) cert_file_path: String,
    pub(crate) cert_data: nyaterm_core::SecretString,
    pub(crate) passphrase: nyaterm_core::SecretString,
    pub(crate) key_content_mode: bool,
    pub(crate) cert_content_mode: bool,
    pub(crate) cert_expanded: bool,
    pub(crate) has_key_data: bool,
    pub(crate) has_cert_data: bool,
    pub(crate) error: Option<String>,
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
