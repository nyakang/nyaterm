use super::ShellFeatureState;
use crate::models::{WorkspacePaneNode, WorkspaceSplitResizeState, WorkspaceSplitState};
use gpui::AnyView;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Instant;

/// Global and per-tab pane trees for the workspace surface.
pub(in crate::features) struct ShellWorkspaceState {
    pub(in crate::features::shell) windows:
        crate::features::shell::window_state::TerminalWindowState,
    pub(in crate::features) focused_group: Option<String>,
    pub(in crate::features) hidden_sessions: HashSet<String>,
    pub(in crate::features) editor_exit_approvals:
        std::collections::HashMap<String, crate::features::shell::editor_tabs::EditorCloseApproval>,
    pub(in crate::features) editor_close:
        Option<crate::features::shell::editor_tabs::PendingWorkspaceClose>,
    pub(in crate::features::shell) pane_focus_mode: bool,
    pub(in crate::features::shell) split: Option<WorkspaceSplitState>,
    pub(in crate::features::shell) split_resize: Option<WorkspaceSplitResizeState>,
    pub(in crate::features::shell) pane_roots: HashMap<String, WorkspacePaneNode>,
    pub(in crate::features::shell) tab_owner: HashMap<String, String>,
    pub(in crate::features::shell) pane_layout_restored: bool,
    pub(in crate::features::shell) pane_layout_loading: bool,
}
impl ShellWorkspaceState {
    pub(in crate::features) fn rebuild_tab_owners(&mut self) {
        let mut owners = HashMap::new();
        for (tab_root, tree) in &self.pane_roots {
            for leaf in tree.session_ids() {
                owners.insert(leaf, tab_root.clone());
            }
        }
        self.tab_owner = owners;
    }

    pub(in crate::features) fn replace_session_id(&mut self, old_id: &str, new_id: &str) {
        if self.hidden_sessions.remove(old_id) {
            self.hidden_sessions.insert(new_id.to_string());
        }
        for root in self.pane_roots.values_mut() {
            root.replace_session_id(old_id, new_id);
        }
        if let Some(root) = self.pane_roots.remove(old_id) {
            self.pane_roots.insert(new_id.to_string(), root);
        }
        if let Some(root) = self.split.as_mut() {
            root.replace_session_id(old_id, new_id);
        }
        self.rebuild_tab_owners();
    }

    pub(in crate::features) fn remove_session(&mut self, session_id: &str) {
        self.tab_owner.remove(session_id);
        self.pane_roots.remove(session_id);
    }

    pub(in crate::features) fn rekey_pane_root(
        &mut self,
        old_root: &str,
        new_root: String,
    ) -> bool {
        if old_root == new_root || self.pane_roots.contains_key(&new_root) {
            return false;
        }
        let Some(root) = self.pane_roots.remove(old_root) else {
            return false;
        };
        self.pane_roots.insert(new_root, root);
        self.rebuild_tab_owners();
        true
    }
}
impl ShellFeatureState {
    pub(in crate::features) fn session_tab_is_hidden(&self, id: &str) -> bool {
        self.workspace.hidden_sessions.contains(id)
    }

    pub(in crate::features) fn prune_tab_strips(&mut self, groups: &[String]) {
        self.tab_strip_views
            .retain(|group, _| group.as_ref().is_none_or(|id| groups.contains(id)));
        self.tab_strip_motion
            .retain(|group, _| group.as_ref().is_none_or(|id| groups.contains(id)));
    }

    pub(in crate::features) fn tab_strip_view(&self, group: &Option<String>) -> Option<AnyView> {
        self.tab_strip_views.get(group).cloned()
    }

    pub(in crate::features) fn set_tab_strip_view(&mut self, group: Option<String>, view: AnyView) {
        self.tab_strip_views.insert(group, view);
    }

    pub(in crate::features) fn tab_strip_motion(
        &mut self,
        group: Option<String>,
    ) -> Rc<RefCell<crate::features::shell::tab_reorder::TabReorderMotion>> {
        self.tab_strip_motion.entry(group).or_default().clone()
    }

    pub(in crate::features) fn finish_tab_strip_motion(&mut self) {
        for motion in self.tab_strip_motion.values() {
            motion.borrow_mut().finish(Instant::now());
        }
    }

    pub(in crate::features) fn workspace_layout_restore_is_settled(&self) -> bool {
        self.workspace.pane_layout_restored && !self.workspace.pane_layout_loading
    }

    pub(in crate::features) fn pane_focus_mode(&self) -> bool {
        self.workspace.pane_focus_mode
    }

    pub(in crate::features) fn set_pane_focus_mode(&mut self, enabled: bool) {
        self.workspace.pane_focus_mode = enabled;
    }

    pub(in crate::features) fn workspace_split(&self) -> Option<&WorkspaceSplitState> {
        self.workspace.split.as_ref()
    }

    pub(in crate::features) fn workspace_pane_root(
        &self,
        tab_root: &str,
    ) -> Option<&WorkspacePaneNode> {
        self.workspace.pane_roots.get(tab_root)
    }

    pub(in crate::features) fn workspace_pane_roots(&self) -> &HashMap<String, WorkspacePaneNode> {
        &self.workspace.pane_roots
    }

    pub(in crate::features) fn take_workspace_pane_root(
        &mut self,
        tab_root: &str,
    ) -> Option<WorkspacePaneNode> {
        let removed = self.workspace.pane_roots.remove(tab_root);
        // Dropping a root orphans every leaf it owned; without a rebuild the
        // stale owner keeps former leaves resolving to this tab root.
        if removed.is_some() {
            self.workspace.rebuild_tab_owners();
        }
        removed
    }

    pub(in crate::features) fn insert_workspace_pane_root(
        &mut self,
        tab_root: String,
        root: WorkspacePaneNode,
    ) {
        self.workspace.pane_roots.insert(tab_root, root);
        self.workspace.rebuild_tab_owners();
    }

    pub(in crate::features) fn workspace_tab_owner(&self, session_id: &str) -> Option<&str> {
        self.workspace.tab_owner.get(session_id).map(String::as_str)
    }

    pub(in crate::features) fn set_workspace_pane_layout_restored(&mut self, restored: bool) {
        self.workspace.pane_layout_restored = restored;
    }

    pub(in crate::features) fn replace_workspace_session_id(&mut self, old_id: &str, new_id: &str) {
        self.workspace.replace_session_id(old_id, new_id);
    }

    pub(in crate::features) fn hide_workspace_session(&mut self, session_id: &str) {
        self.workspace
            .hidden_sessions
            .insert(session_id.to_string());
    }

    pub(in crate::features) fn reveal_workspace_session(&mut self, session_id: &str) -> bool {
        self.workspace.hidden_sessions.remove(session_id)
    }

    pub(in crate::features) fn remove_workspace_session(&mut self, session_id: &str) {
        self.workspace.remove_session(session_id);
    }

    pub(in crate::features) fn rekey_workspace_pane_root(
        &mut self,
        old_root: &str,
        new_root: String,
    ) -> bool {
        self.workspace.rekey_pane_root(old_root, new_root)
    }
}
