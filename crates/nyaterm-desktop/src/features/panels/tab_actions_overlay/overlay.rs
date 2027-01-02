use gpui::{Context, Window, div, prelude::*};

use super::super::terminal_action_prompt_text;
use super::{
    CompactTabActionsMenuState, TabActionPolicy, TabActionPolicyInput, TabSessionCapability,
};
use crate::features::NyaTermApp;
use crate::features::formatting::recent_terminal_output;

impl NyaTermApp {
    fn tab_action_session_capability(&self, session_id: &str) -> Option<TabSessionCapability> {
        self.session
            .metadata(session_id)
            .map(|metadata| TabSessionCapability::from_launch_config(&metadata.launch_config))
    }

    pub(in crate::features) fn tab_action_can_spawn_session(&self, session_id: &str) -> bool {
        self.tab_action_session_capability(session_id)
            .is_some_and(TabSessionCapability::supports_terminal_actions)
    }

    pub(super) fn tab_action_source_connection_id(&self, session_id: &str) -> Option<&str> {
        self.session
            .metadata(session_id)
            .and_then(|metadata| metadata.source_connection_id.as_deref())
            .map(str::trim)
            .filter(|id| !id.is_empty())
    }

    pub(super) fn tab_action_can_show_session_info(&self, session_id: &str) -> bool {
        self.tab_action_source_connection_id(session_id).is_some()
    }

    pub(in crate::features) fn tab_action_policy_for(
        &self,
        session_id: &str,
        tab_root_id: &str,
    ) -> Option<TabActionPolicy> {
        let session = self.tab_action_session_capability(session_id)?;
        let is_busy = self.session.session_is_busy(session_id);
        let is_disconnected = self.session.is_disconnected(session_id);
        let pending = self.session.start_reconnect_is_pending(session_id)
            || self.remote_desktop.start_is_pending(session_id);
        let rdp_actions = self
            .workspace_title_tabs_integrated()
            .then(|| self.rdp_session_actions(session_id, pending))
            .flatten();
        // A failed or pending connection attempt occupies a real slot in the tab
        // strip, so batch-close enablement must follow strip positions rather
        // than the real-session list alone (#1622). The strip the user sees is
        // the tab's own terminal group, so resolve that group first (R1).
        let group = self.shell.terminal_group_for_tab(tab_root_id);
        let strip = self.session_strip_tabs(&group);
        let tab_index = strip.iter().position(|tab| {
            matches!(
                &tab.id,
                crate::features::shell::session_tabs::SessionStripTabId::Workspace(id)
                    if id.layout_key() == tab_root_id
            )
        });
        let terminal_available = session.supports_terminal_actions()
            && self.terminal.session_output(session_id).is_some();

        let mut policy = TabActionPolicy::from_input(TabActionPolicyInput {
            session,
            has_copyable_ssh_host: self.session.ssh_host(session_id).is_some(),
            has_source_connection: self.tab_action_can_show_session_info(session_id),
            is_busy,
            is_disconnected,
            reconnect_pending: pending,
            // Session registration creates a terminal frame for launch configs with an
            // encoding. Check the in-memory view so a transiently unavailable terminal keeps
            // the AI submenu visible while its actions remain disabled.
            terminal_available,
            locked: self.tab_tree_is_locked(tab_root_id),
            tab_count: strip.len(),
            tab_index,
            // The unified interrupted-sessions entry is a global condition,
            // independent of the anchored tab's strip position (#1622 B2).
            has_interrupted_sessions: self.has_interrupted_sessions(),
            rdp_fullscreen: rdp_actions.and_then(|actions| actions.fullscreen),
            rdp_refit: rdp_actions.and_then(|actions| actions.refit),
        });
        policy.availability.android_screen &= self
            .android_config_for_session(session_id)
            .is_some_and(|config| {
                !self.android.pending.contains_key(&config.device_key)
                    && self
                        .android
                        .file_service(&config.device_key)
                        .is_ok_and(|files| files.control.check_cancelled().is_ok())
            });
        Some(policy)
    }

    pub(in crate::features) fn tab_actions_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        if let Some(target @ crate::features::shell::tab_mouse::TabActionTarget::Start { .. }) =
            self.session.dialog_tab_actions_target().cloned()
        {
            return self.start_tab_actions_menu(target, window, cx);
        }
        let palette = self.theme_palette();
        let Some(tab_root_id) = self
            .session
            .dialog_tab_actions_session_id()
            .map(str::to_string)
        else {
            return div().into_any_element();
        };
        let sessions = self.session.ordered_sessions();
        if !sessions.iter().any(|session| session.id == tab_root_id) {
            self.session.dialog_close_tab_actions();
            return div().into_any_element();
        }

        let session_id = self.active_pane_for_tab_root(&tab_root_id);
        if !sessions.iter().any(|session| session.id == session_id) {
            self.session.dialog_close_tab_actions();
            return div().into_any_element();
        }
        let Some(policy) = self.tab_action_policy_for(&session_id, &tab_root_id) else {
            self.session.dialog_close_tab_actions();
            return div().into_any_element();
        };
        let active_color = self.session.tab_color(&tab_root_id);
        let locked = self.tab_tree_is_locked(&tab_root_id);
        let rdp_fullscreen_active = self.is_remote_desktop_fullscreen(&session_id);

        let (visible_for_ai, buffer_for_ai) = if policy.availability.use_ai {
            let scroll_offset = self.terminal.session_scroll_offset(&session_id);
            let visible = terminal_action_prompt_text(
                &self
                    .terminal_snapshot_for_session(Some(session_id.as_str()), scroll_offset)
                    .rows()
                    .iter()
                    .map(|row| row.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
                2_800,
            );
            let buffer = terminal_action_prompt_text(
                &recent_terminal_output(
                    self.terminal_buffer_tail_for_session(&session_id),
                    usize::MAX,
                ),
                4_000,
            );
            (visible, buffer)
        } else {
            (String::new(), String::new())
        };

        self.compact_tab_actions_menu(
            palette,
            CompactTabActionsMenuState {
                session_id,
                tab_root_id,
                active_color,
                locked,
                policy,
                rdp_fullscreen_active,
                visible_for_ai,
                buffer_for_ai,
            },
            window,
            cx,
        )
    }
}
