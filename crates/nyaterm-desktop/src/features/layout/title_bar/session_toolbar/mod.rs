mod policy;
mod view;

#[cfg(test)]
mod tests;

use gpui::{Context, Window};
use nyaterm_core::models::ssh_runtime::SshRuntimeMode;
use nyaterm_remote_desktop::{RdpDisplayMode, RemoteDesktopViewState};

use crate::features::NyaTermApp;
use crate::models::{HeaderStatusMode, SessionLaunchConfig, WorkspaceTabId};

pub(crate) use policy::SessionToolbarAction;
use policy::{RdpSessionActions, SessionToolbarContext, ToolbarCapabilities};

impl NyaTermApp {
    pub(in crate::features) fn rdp_session_actions(
        &self,
        session_id: &str,
        pending: bool,
    ) -> Option<RdpSessionActions> {
        let metadata = self.session.metadata(session_id)?;
        let SessionLaunchConfig::Rdp(config) = &metadata.launch_config else {
            return None;
        };
        let state = self.remote_desktop.session_view_state(session_id);
        let fullscreen_active = self.is_remote_desktop_fullscreen(session_id);
        let fullscreen = Some(
            fullscreen_active
                || (self.remote_desktop_fullscreen_supported(session_id)
                    && state == Some(RemoteDesktopViewState::Connected)
                    && !pending),
        );
        let refit = matches!(config.session.display.mode, RdpDisplayMode::FitWindow)
            .then(|| state == Some(RemoteDesktopViewState::Connected) && !pending);
        Some(RdpSessionActions {
            fullscreen,
            fullscreen_active,
            refit,
        })
    }

    /// Derive from the focused pane, never from the tab root or a cached toolbar owner.
    pub(in crate::features) fn session_toolbar_context(&self) -> SessionToolbarContext {
        let mut context = SessionToolbarContext {
            session_id: None,
            capabilities: ToolbarCapabilities::default(),
            preferred_mode: HeaderStatusMode::from_setting(
                &self.settings.summary().ui_header_status_mode,
            ),
            visible: self.settings.summary().ui_header_status_visible,
            fullscreen_active: false,
        };
        if self.session.start_has_active_pending()
            || self.session.start_has_active_failed()
            || self
                .active_workspace_tab()
                .is_some_and(|tab| !WorkspaceTabId::from_layout_key(&tab).is_session())
        {
            return context;
        }
        let Some(id) = self.session.active_id() else {
            return context;
        };
        let Some(metadata) = self.session.metadata(id) else {
            return context;
        };
        context.session_id = Some(id.to_string());
        let pending = self.session.session_is_busy(id)
            || self.session.start_reconnect_is_pending(id)
            || self.remote_desktop.start_is_pending(id);
        let local = matches!(metadata.launch_config, SessionLaunchConfig::Local(_));
        let host = local
            || (matches!(
                metadata.launch_config,
                SessionLaunchConfig::Ssh(_)
                    | SessionLaunchConfig::Mosh(_)
                    | SessionLaunchConfig::Et(_)
            ) && metadata.ssh_runtime_mode() == Some(SshRuntimeMode::Standard)
                && metadata
                    .ssh_config
                    .as_ref()
                    .is_some_and(|config| config.remote_stats_enabled()));
        context.capabilities.host = host;
        context.capabilities.accelerators = host && !(local && cfg!(windows));
        context.capabilities.host_available = host && !metadata.disconnected && !pending;
        if matches!(metadata.launch_config, SessionLaunchConfig::Rdp(_)) {
            if let Some(actions) = self.rdp_session_actions(id, pending) {
                context.fullscreen_active = actions.fullscreen_active;
                context.capabilities.fullscreen = actions.fullscreen;
                context.capabilities.refit = actions.refit;
            }
        }
        context
    }

    pub(in crate::features) fn execute_session_toolbar_action(
        &mut self,
        session_id: &str,
        action: SessionToolbarAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.security.screen_locked()
            || !self
                .session_toolbar_context()
                .accepts_action(session_id, action)
            || self
                .shell
                .main_window()
                .is_some_and(|main| main.window_id() != window.window_handle().window_id())
        {
            return;
        }
        match action {
            SessionToolbarAction::Fullscreen => {
                self.toggle_remote_desktop_fullscreen(session_id, window, cx);
            }
            SessionToolbarAction::RefitWindow => {
                self.refit_remote_desktop_window(session_id, cx);
            }
        }
    }
}
