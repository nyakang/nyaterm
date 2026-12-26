//! Application tab routing over shared workspace tree contracts.
pub(crate) use nyaterm_core::workspace_layout::tabs::{
    TabDockEdge, TabDockZone, TerminalWindowNode,
};

/// Typed routing at the boundary of the existing string-keyed layout algorithms.
/// Editor and file-manager keys never enter session/protocol APIs or persisted
/// workspace data.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum WorkspaceTabId {
    Session(String),
    Editor(String),
    Note(String),
    FileManager(String),
    /// An embedded browser page. Keyed by connection id, so opening the same
    /// saved connection twice focuses its existing tab instead of stacking two
    /// webviews of the same management page.
    Browser(String),
    /// The single settings surface. It is a transient tab: it is opened by
    /// `open settings`, closed when the draft ends, and never persisted in a
    /// restored workspace layout.
    Settings,
    /// The asset monitoring surface. It is a transient tab and is never
    /// persisted in a restored workspace layout.
    Assets,
    /// The explicit resource monitoring dashboard. It is transient like Assets.
    Monitoring,
    Plugin(nyaterm_core::plugins::management::PluginKey),
}

impl WorkspaceTabId {
    const NOTE_PREFIX: &str = "\0note:";
    const EDITOR_PREFIX: &str = "\0editor:";
    const FILE_MANAGER_PREFIX: &str = "\0filemgr:";
    const BROWSER_PREFIX: &str = "\0browser:";
    const PLUGIN_PREFIX: &str = "\0plugin:";
    const SETTINGS_KEY: &str = "\0settings:";
    const ASSETS_KEY: &str = "\0assets:";
    const MONITORING_KEY: &str = "\0monitoring:";

    pub(crate) fn browser_id(key: &str) -> Option<&str> {
        key.strip_prefix(Self::BROWSER_PREFIX)
    }

    pub(crate) fn from_layout_key(key: &str) -> Self {
        if let Some(id) = key.strip_prefix(Self::NOTE_PREFIX) {
            return Self::Note(id.to_string());
        }
        if let Some(id) = key.strip_prefix(Self::EDITOR_PREFIX) {
            return Self::Editor(id.to_string());
        }
        if let Some(id) = key.strip_prefix(Self::FILE_MANAGER_PREFIX) {
            return Self::FileManager(id.to_string());
        }
        if let Some(id) = Self::browser_id(key) {
            return Self::Browser(id.to_string());
        }
        if let Some(id) = key.strip_prefix(Self::PLUGIN_PREFIX) {
            return Self::Plugin(nyaterm_core::plugins::management::PluginKey::from_id(id));
        }
        if key == Self::SETTINGS_KEY {
            return Self::Settings;
        }
        if key == Self::ASSETS_KEY {
            return Self::Assets;
        }
        if key == Self::MONITORING_KEY {
            return Self::Monitoring;
        }
        Self::Session(key.to_string())
    }

    pub(crate) fn settings_key() -> String {
        Self::SETTINGS_KEY.to_string()
    }

    pub(crate) fn assets_key() -> String {
        Self::ASSETS_KEY.to_string()
    }

    pub(crate) fn monitoring_key() -> String {
        Self::MONITORING_KEY.to_string()
    }

    pub(crate) fn layout_key(&self) -> String {
        match self {
            Self::Session(id) => id.clone(),
            Self::Note(id) => format!("{}{id}", Self::NOTE_PREFIX),
            Self::Editor(id) => format!("{}{id}", Self::EDITOR_PREFIX),
            Self::FileManager(id) => format!("{}{id}", Self::FILE_MANAGER_PREFIX),
            Self::Browser(id) => format!("{}{id}", Self::BROWSER_PREFIX),
            Self::Settings => Self::SETTINGS_KEY.to_string(),
            Self::Assets => Self::ASSETS_KEY.to_string(),
            Self::Monitoring => Self::MONITORING_KEY.to_string(),
            Self::Plugin(key) => format!("{}{}", Self::PLUGIN_PREFIX, key.id()),
        }
    }

    pub(crate) fn is_session(&self) -> bool {
        matches!(self, Self::Session(_))
    }

    pub(crate) fn is_settings(&self) -> bool {
        matches!(self, Self::Settings)
    }

    pub(crate) fn is_assets(&self) -> bool {
        matches!(self, Self::Assets)
    }

    pub(crate) fn is_monitoring(&self) -> bool {
        matches!(self, Self::Monitoring)
    }

    pub(crate) fn is_terminal_session(&self) -> bool {
        self.is_session()
    }

    /// True for any layout key that names a terminal/remote-desktop session tab.
    pub(crate) fn key_is_session(key: &str) -> bool {
        Self::from_layout_key(key).is_session()
    }
}
