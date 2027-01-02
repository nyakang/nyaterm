//! Window-local layout preferences staged independently from shared app settings.

use nyaterm_core::models::workspace_layout::{
    BaseLayoutMode, WorkspaceLayoutOverrides, WorkspaceLayoutProfile,
};

use super::SettingsFeatureState;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::features) struct WorkspaceLayoutPreferenceDraft {
    pub overrides: WorkspaceLayoutOverrides,
    pub panel_open_mode: String,
}

impl WorkspaceLayoutPreferenceDraft {
    pub(in crate::features) fn from_profile(profile: WorkspaceLayoutProfile) -> Self {
        Self {
            overrides: profile.overrides,
            panel_open_mode: profile.panels.panel_open_mode,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::features) struct SettingsWorkspaceLayoutDraft {
    pub standard: WorkspaceLayoutPreferenceDraft,
    pub compact: WorkspaceLayoutPreferenceDraft,
    pub modern: WorkspaceLayoutPreferenceDraft,
}

impl SettingsWorkspaceLayoutDraft {
    /// Merge only edited preferences, preserving unrelated changes made while Settings is open.
    pub(in crate::features) fn reconcile(&self, base: &Self, live: &Self) -> Option<Self> {
        Some(Self {
            standard: self.standard.reconcile(&base.standard, &live.standard)?,
            compact: self.compact.reconcile(&base.compact, &live.compact)?,
            modern: self.modern.reconcile(&base.modern, &live.modern)?,
        })
    }

    pub(in crate::features) fn profile(
        &self,
        mode: &BaseLayoutMode,
    ) -> &WorkspaceLayoutPreferenceDraft {
        match mode {
            BaseLayoutMode::Compact => &self.compact,
            BaseLayoutMode::Modern => &self.modern,
            BaseLayoutMode::Standard | BaseLayoutMode::Unknown(_) => &self.standard,
        }
    }

    pub(in crate::features) fn profile_mut(
        &mut self,
        mode: &BaseLayoutMode,
    ) -> &mut WorkspaceLayoutPreferenceDraft {
        match mode {
            BaseLayoutMode::Compact => &mut self.compact,
            BaseLayoutMode::Modern => &mut self.modern,
            BaseLayoutMode::Standard | BaseLayoutMode::Unknown(_) => &mut self.standard,
        }
    }
}

impl SettingsFeatureState {
    pub(in crate::features) fn workspace_layout_draft(
        &self,
    ) -> Option<&SettingsWorkspaceLayoutDraft> {
        self.draft.workspace_layout.as_ref()
    }

    pub(in crate::features) fn edit_workspace_layout_draft(
        &mut self,
        edit: impl FnOnce(&mut SettingsWorkspaceLayoutDraft),
    ) -> bool {
        let Some(draft) = self.draft.workspace_layout.as_mut() else {
            return false;
        };
        let before = draft.clone();
        edit(draft);
        *draft != before
    }
}

impl WorkspaceLayoutPreferenceDraft {
    fn reconcile(&self, base: &Self, live: &Self) -> Option<Self> {
        Some(Self {
            overrides: WorkspaceLayoutOverrides {
                title_bar: merge_field(
                    &base.overrides.title_bar,
                    &self.overrides.title_bar,
                    &live.overrides.title_bar,
                )?,
                activity_bars: merge_field(
                    &base.overrides.activity_bars,
                    &self.overrides.activity_bars,
                    &live.overrides.activity_bars,
                )?,
                bottom_panel: merge_field(
                    &base.overrides.bottom_panel,
                    &self.overrides.bottom_panel,
                    &live.overrides.bottom_panel,
                )?,
                extra: live.overrides.extra.clone(),
            },
            panel_open_mode: merge_field(
                &base.panel_open_mode,
                &self.panel_open_mode,
                &live.panel_open_mode,
            )?,
        })
    }
}

fn merge_field<T: Clone + PartialEq>(base: &T, edited: &T, live: &T) -> Option<T> {
    if edited == base || edited == live {
        Some(live.clone())
    } else if live == base {
        Some(edited.clone())
    } else {
        None
    }
}
