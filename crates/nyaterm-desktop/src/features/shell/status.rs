use nyaterm_i18n::t;
use std::borrow::Cow;

/// Keep operation arguments until display so language changes also update pending work.
pub(in crate::features) enum ShellStatus {
    Text(String),
    SavingConnection,
    SavingDefaults,
    RestoringTabs(usize),
    RestoredWindows,
    RestoredPanes,
    RestoredTabs,
    MissingConnection(String),
    UnsupportedTab {
        title: String,
        kind: String,
    },
    RestoredOpenTabs,
    RestoredWorkspace,
    RestoreFailed(String),
    RemoteFailed(String),
    ViewOnly,
    RdpReconnecting,
    VncReconnecting,
    PasswordFailed(String),
    RdpRetry {
        delay: std::time::Duration,
        attempt: u32,
        max: u32,
    },
    Resuming,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum StatusKind {
    Ready,
    Running,
    Attention,
}

impl StatusKind {
    pub(super) fn label(self) -> String {
        match self {
            Self::Ready => t!("appShell.sessionReady"),
            Self::Running => t!("appShell.sessionRunning"),
            Self::Attention => t!("appShell.sessionAttention"),
        }
        .into_owned()
    }
}

impl ShellStatus {
    pub(super) fn kind(&self) -> StatusKind {
        match self {
            // Preserve the existing classification only for legacy free-form callers.
            Self::Text(text) if text.starts_with("running") => StatusKind::Running,
            Self::Text(text) if text.contains("failed") || text.contains("error") => {
                StatusKind::Attention
            }
            Self::RestoreFailed(_)
            | Self::RemoteFailed(_)
            | Self::PasswordFailed(_)
            | Self::MissingConnection(_)
            | Self::UnsupportedTab { .. }
            | Self::ViewOnly => StatusKind::Attention,
            Self::SavingConnection
            | Self::SavingDefaults
            | Self::RestoringTabs(_)
            | Self::RdpReconnecting
            | Self::VncReconnecting
            | Self::RdpRetry { .. }
            | Self::Resuming => StatusKind::Running,
            Self::Text(_)
            | Self::RestoredWindows
            | Self::RestoredPanes
            | Self::RestoredTabs
            | Self::RestoredOpenTabs
            | Self::RestoredWorkspace => StatusKind::Ready,
        }
    }

    pub(super) fn message(&self, locale: &str) -> Cow<'_, str> {
        match self {
            Self::Text(text) => Cow::Borrowed(text),
            Self::SavingConnection => t!("dialog.savingConnection", locale = locale),
            Self::SavingDefaults => t!("dialog.savingDefaultSessionSettings", locale = locale),
            Self::RestoringTabs(count) => t!(
                "settings.restoringWorkspaceTabs",
                locale = locale,
                count = count
            ),
            Self::RestoredWindows => t!("settings.restoredWindowLayout", locale = locale),
            Self::RestoredPanes => t!("settings.restoredPaneLayout", locale = locale),
            Self::RestoredTabs => t!("settings.restoredTabs", locale = locale),
            Self::MissingConnection(id) => t!(
                "settings.restoreSkippedMissingConnection",
                locale = locale,
                id = id
            ),
            Self::UnsupportedTab { title, kind } => t!(
                "settings.restoreSkippedUnsupportedTab",
                locale = locale,
                title = title,
                kind = kind
            ),
            Self::RestoredOpenTabs => {
                t!("settings.restoredPaneLayoutFromOpenTabs", locale = locale)
            }
            Self::RestoredWorkspace => t!("settings.restoredWorkspacePaneLayout", locale = locale),
            Self::RestoreFailed(error) => t!(
                "settings.restorePaneLayoutFailed",
                locale = locale,
                error = error
            ),
            Self::RemoteFailed(error) => t!(
                "remoteDesktop.connectionFailedDetail",
                locale = locale,
                error = error
            ),
            Self::ViewOnly => t!("remoteDesktop.viewOnlyNoInput", locale = locale),
            Self::RdpReconnecting => t!("remoteDesktop.rdpReconnecting", locale = locale),
            Self::VncReconnecting => t!("remoteDesktop.vncReconnecting", locale = locale),
            Self::PasswordFailed(error) => t!(
                "remoteDesktop.reconnectPasswordFailed",
                locale = locale,
                error = error
            ),
            Self::RdpRetry {
                delay,
                attempt,
                max,
            } => t!(
                "remoteDesktop.rdpReconnectingIn",
                locale = locale,
                seconds = format!("{:.1}", delay.as_secs_f32()),
                attempt = attempt,
                max = max
            ),
            Self::Resuming => t!("remoteDesktop.reconnectingAfterSleep", locale = locale),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ShellStatus, StatusKind};

    #[test]
    fn localized_status_preserves_severity_and_arguments_across_languages() {
        crate::preload_i18n().unwrap();
        let status = ShellStatus::RemoteFailed("timeout".into());
        assert_eq!(status.kind(), StatusKind::Attention);
        assert_eq!(
            status.message("en"),
            "Remote Desktop connection failed: timeout"
        );
        assert_eq!(status.message("zh-CN"), "远程桌面连接失败：timeout");
        assert_eq!(
            ShellStatus::RestoreFailed("timeout".into()).kind(),
            StatusKind::Attention
        );
        let retry = ShellStatus::RdpRetry {
            delay: std::time::Duration::from_millis(1500),
            attempt: 2,
            max: 5,
        };
        assert_eq!(retry.kind(), StatusKind::Running);
        assert_eq!(
            retry.message("en"),
            "RDP reconnecting in 1.5s (attempt 2/5)"
        );
        assert_eq!(ShellStatus::RestoredTabs.kind(), StatusKind::Ready);
    }
}
