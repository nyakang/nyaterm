use super::ShellFeatureState;
use crate::models::{NavItem, SettingsTab};
use std::collections::HashSet;

/// Top-level page navigation and the settings-page/window lifecycle.
pub(in crate::features) struct ShellNavigationState {
    pub(in crate::features) selected_nav: NavItem,
    pub(in crate::features::shell) settings: ShellSettingsNavigationState,
}

pub(in crate::features::shell) struct ShellSettingsNavigationState {
    pub(in crate::features::shell) active_tab: SettingsTab,
    pub(in crate::features::shell) expanded_groups: HashSet<String>,
}
impl ShellFeatureState {
    pub(in crate::features) fn selected_nav(&self) -> NavItem {
        self.navigation.selected_nav
    }

    pub(in crate::features) fn select_nav(&mut self, nav: NavItem) {
        self.navigation.selected_nav = nav;
    }

    pub(in crate::features) fn show_workspace(&mut self) {
        self.navigation.selected_nav = NavItem::Workspace;
    }

    pub(in crate::features) fn settings_active_tab(&self) -> SettingsTab {
        self.navigation.settings.active_tab
    }

    pub(in crate::features) fn set_settings_active_tab(&mut self, tab: SettingsTab) {
        self.navigation.settings.active_tab = tab;
    }

    pub(in crate::features) fn settings_group_is_expanded(&self, group: &str) -> bool {
        self.navigation.settings.expanded_groups.contains(group)
    }

    pub(in crate::features) fn toggle_settings_group(&mut self, group: String) -> bool {
        if !self
            .navigation
            .settings
            .expanded_groups
            .insert(group.clone())
        {
            self.navigation.settings.expanded_groups.remove(&group);
            false
        } else {
            true
        }
    }
}
