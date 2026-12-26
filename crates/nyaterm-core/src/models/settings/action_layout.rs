//! Presentation preferences only; hiding an action never revokes its capability.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionLayout {
    #[serde(default)]
    pub order: Vec<String>,
    /// Actions assigned to the side-panel title bar.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub header: Vec<String>,
    #[serde(default)]
    pub hidden: Vec<String>,
    /// Retain extensions written by versions with additional presentation options.
    #[serde(flatten)]
    pub extensions: BTreeMap<String, serde_json::Value>,
}

impl ActionLayout {
    /// The caller supplies its supported catalog in default order. Newly supported
    /// types append to the saved order; unavailable IDs survive in storage only.
    pub fn ordered<'a>(&self, catalog: &'a [&'a str]) -> Vec<&'a str> {
        let mut result = Vec::with_capacity(catalog.len());
        for id in self
            .order
            .iter()
            .map(String::as_str)
            .chain(catalog.iter().copied())
        {
            if let Some(known) = catalog.iter().copied().find(|known| *known == id)
                && !result.contains(&known)
            {
                result.push(known);
            }
        }
        result
    }

    pub fn visible<'a>(&self, catalog: &'a [&'a str]) -> Vec<&'a str> {
        self.ordered(catalog)
            .into_iter()
            .filter(|id| self.is_visible(id))
            .collect()
    }

    pub fn header_ordered<'a>(&self, catalog: &'a [&'a str]) -> Vec<&'a str> {
        self.ordered_from(&self.header, catalog)
    }

    /// Actions assigned to the lower toolbar. A malformed setting that lists an
    /// action in both regions gives the title bar precedence.
    pub fn toolbar_ordered<'a>(&self, catalog: &'a [&'a str]) -> Vec<&'a str> {
        self.ordered(catalog)
            .into_iter()
            .filter(|id| !self.header.iter().any(|header| header == *id))
            .collect()
    }

    fn ordered_from<'a>(&self, source: &[String], catalog: &'a [&'a str]) -> Vec<&'a str> {
        let mut result = Vec::with_capacity(catalog.len());
        for id in source.iter().map(String::as_str) {
            if let Some(known) = catalog.iter().copied().find(|known| *known == id)
                && !result.contains(&known)
            {
                result.push(known);
            }
        }
        result
    }

    pub fn is_visible(&self, id: &str) -> bool {
        !self.hidden.iter().any(|hidden| hidden == id)
    }

    pub fn set_visible(&mut self, catalog: &[&str], id: &str, visible: bool) -> bool {
        if !catalog.contains(&id) || self.is_visible(id) == visible {
            return false;
        }
        self.hidden.retain(|hidden| hidden != id);
        if !visible {
            self.hidden.push(id.to_owned());
        }
        true
    }

    /// Split applicable actions into pinned buttons and overflow without changing preferences.
    pub fn toolbar<'a>(
        &self,
        catalog: &'a [&'a str],
        capacity: usize,
    ) -> (Vec<&'a str>, Vec<&'a str>) {
        let ordered = self.toolbar_ordered(catalog);
        let pinned: Vec<_> = ordered
            .iter()
            .copied()
            .filter(|id| self.is_visible(id))
            .take(capacity)
            .collect();
        let overflow = ordered
            .into_iter()
            .filter(|id| !pinned.contains(id))
            .collect();
        (pinned, overflow)
    }

    /// Split title-bar actions into direct buttons and its overflow menu.
    /// Hidden actions remain available through overflow, matching the existing
    /// toolbar behavior.
    pub fn header_toolbar<'a>(
        &self,
        catalog: &'a [&'a str],
        capacity: usize,
    ) -> (Vec<&'a str>, Vec<&'a str>) {
        let ordered = self.header_ordered(catalog);
        let pinned: Vec<_> = ordered
            .iter()
            .copied()
            .filter(|id| self.is_visible(id))
            .take(capacity)
            .collect();
        let overflow = ordered
            .into_iter()
            .filter(|id| !pinned.contains(id))
            .collect();
        (pinned, overflow)
    }

    pub fn is_default_for(&self, catalog: &[&str]) -> bool {
        self.ordered(catalog) == catalog
            && self.header_ordered(catalog).is_empty()
            && !catalog
                .iter()
                .any(|id| self.hidden.iter().any(|hidden| hidden == id))
    }

    pub fn move_to(&mut self, catalog: &[&str], id: &str, target_index: usize) -> bool {
        self.move_to_region(catalog, id, target_index, ActionRegion::Toolbar)
    }

    pub fn move_to_region(
        &mut self,
        catalog: &[&str],
        id: &str,
        target_index: usize,
        region: ActionRegion,
    ) -> bool {
        if !catalog.contains(&id) {
            return false;
        }
        let (target, other) = match region {
            ActionRegion::Toolbar => (&mut self.order, &mut self.header),
            ActionRegion::Header => (&mut self.header, &mut self.order),
        };
        if region == ActionRegion::Toolbar {
            for known in catalog {
                if !target.iter().any(|item| item == known)
                    && !other.iter().any(|item| item == known)
                {
                    target.push((*known).to_owned());
                }
            }
        }
        let was_in_target = target.iter().any(|item| item == id);
        let was_in_other = other.iter().any(|item| item == id);
        let moved_regions = !was_in_target || was_in_other;
        if !was_in_target && !was_in_other {
            target.push(id.to_owned());
        } else if was_in_other {
            other.retain(|item| item != id);
            target.push(id.to_owned());
        }
        reorder_known(target, catalog, id, target_index) || moved_regions
    }

    pub fn move_relative(&mut self, catalog: &[&str], id: &str, down: bool) -> bool {
        let ordered = self.ordered(catalog);
        let Some(index) = ordered.iter().position(|known| *known == id) else {
            return false;
        };
        let neighbor = if down {
            index.checked_add(1)
        } else {
            index.checked_sub(1)
        };
        let Some(other) = neighbor.and_then(|index| ordered.get(index)).copied() else {
            return false;
        };
        for known in catalog {
            if !self.order.iter().any(|item| item == known) {
                self.order.push((*known).into());
            }
        }
        // Swap all occurrences so duplicate IDs cannot undo the effective move.
        for item in &mut self.order {
            if item == id {
                *item = other.into();
            } else if item == other {
                *item = id.into();
            }
        }
        true
    }

    pub fn reset_known(&mut self, catalog: &[&str]) {
        self.order.retain(|id| !catalog.contains(&id.as_str()));
        self.header.retain(|id| !catalog.contains(&id.as_str()));
        self.hidden.retain(|id| !catalog.contains(&id.as_str()));
    }
}

fn reorder_known(list: &mut Vec<String>, catalog: &[&str], id: &str, target_index: usize) -> bool {
    let mut seen = Vec::new();
    list.retain(|item| {
        if catalog.contains(&item.as_str()) {
            if seen.contains(item) {
                false
            } else {
                seen.push(item.clone());
                true
            }
        } else {
            true
        }
    });
    let mut ordered = Vec::new();
    for item in list.iter() {
        if catalog.contains(&item.as_str()) && !ordered.contains(item) {
            ordered.push(item.clone());
        }
    }
    let Some(from_index) = ordered.iter().position(|item| item == id) else {
        return false;
    };
    let to_index = target_index.min(ordered.len().saturating_sub(1));
    if from_index == to_index {
        return false;
    }
    let moved = ordered.remove(from_index);
    ordered.insert(to_index, moved);
    let mut ordered_iter = ordered.into_iter();
    for item in list {
        if catalog.contains(&item.as_str()) {
            *item = ordered_iter
                .next()
                .expect("known action order length matches");
        }
    }
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionRegion {
    Toolbar,
    Header,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionSurface {
    TerminalMenu,
    FileBrowserToolbar,
    ConnectionsToolbar,
}

impl ActionSurface {
    pub const ALL: [Self; 3] = [
        Self::TerminalMenu,
        Self::FileBrowserToolbar,
        Self::ConnectionsToolbar,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::TerminalMenu => "terminal_menu",
            Self::FileBrowserToolbar => "file_browser_toolbar",
            Self::ConnectionsToolbar => "connections_toolbar",
        }
    }

    pub fn settings_key(self) -> &'static str {
        match self {
            Self::TerminalMenu => "settings.terminalMenuLayout",
            Self::FileBrowserToolbar => "settings.fileBrowserToolbarLayout",
            Self::ConnectionsToolbar => "settings.connectionsToolbarLayout",
        }
    }

    pub fn catalog(self) -> &'static [&'static str] {
        match self {
            Self::TerminalMenu => &[
                "quick_command",
                "online_search",
                "ai",
                "translate",
                "serial_upload",
                "clear",
                "automation",
                "recording",
                "highlight",
                "local_mode",
                "encoding",
                "extensions",
            ],
            Self::FileBrowserToolbar => &[
                "new_file",
                "new_folder",
                "upload",
                "download",
                "delete",
                "go_up",
                "refresh",
                "reveal",
                "view",
                "search",
                "hidden_files",
            ],
            Self::ConnectionsToolbar => &["sort", "temporary_ssh", "new_folder", "new_connection"],
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionLayouts {
    #[serde(default)]
    pub terminal_menu: ActionLayout,
    #[serde(default)]
    pub file_browser_toolbar: ActionLayout,
    #[serde(default)]
    pub connections_toolbar: ActionLayout,
    #[serde(flatten)]
    pub extensions: BTreeMap<String, serde_json::Value>,
}

impl ActionLayouts {
    pub fn get(&self, surface: ActionSurface) -> &ActionLayout {
        match surface {
            ActionSurface::TerminalMenu => &self.terminal_menu,
            ActionSurface::FileBrowserToolbar => &self.file_browser_toolbar,
            ActionSurface::ConnectionsToolbar => &self.connections_toolbar,
        }
    }
    pub fn get_mut(&mut self, surface: ActionSurface) -> &mut ActionLayout {
        match surface {
            ActionSurface::TerminalMenu => &mut self.terminal_menu,
            ActionSurface::FileBrowserToolbar => &mut self.file_browser_toolbar,
            ActionSurface::ConnectionsToolbar => &mut self.connections_toolbar,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ActionLayout, ActionLayouts, ActionRegion, ActionSurface};
    use serde_json::json;

    #[test]
    fn layout_preserves_unknown_preferences_and_appends_new_actions() {
        let raw = json!({"terminal_menu":{"order":["ai","future","ai"],"hidden":["future"],"future_option":true},"future_surface":{"version":2}});
        let mut layouts: ActionLayouts = serde_json::from_value(raw).unwrap();
        let layout = &mut layouts.terminal_menu;
        assert_eq!(
            layout.ordered(&["copy", "ai", "translate"]),
            ["ai", "copy", "translate"]
        );
        assert!(layout.move_to(&["copy", "ai", "translate"], "translate", 0));
        assert_eq!(
            layout.ordered(&["copy", "ai", "translate"]),
            ["translate", "ai", "copy"]
        );
        layout.reset_known(&["copy", "ai", "translate"]);
        assert_eq!(layout.order, ["future"]);
        assert_eq!(layout.hidden, ["future"]);
        assert_eq!(layout.extensions["future_option"], true);
        assert_eq!(
            serde_json::to_value(&layouts).unwrap()["future_surface"],
            json!({"version":2})
        );
    }

    #[test]
    fn toolbar_overflow_keeps_all_applicable_actions_once_in_user_order() {
        let mut layout = ActionLayout::default();
        let catalog = ["new", "upload", "refresh"];
        layout.set_visible(&catalog, "upload", false);
        assert_eq!(
            layout.toolbar(&catalog, 1),
            (vec!["new"], vec!["upload", "refresh"])
        );
        assert_eq!(layout.toolbar(&catalog, 0), (vec![], catalog.to_vec()));
        assert_eq!(
            layout.toolbar(&["new", "refresh"], 10),
            (vec!["new", "refresh"], vec![])
        );
        layout.set_visible(&catalog, "new", false);
        layout.set_visible(&catalog, "refresh", false);
        assert!(layout.visible(&catalog).is_empty());
        assert_eq!(layout.toolbar(&catalog, 10), (vec![], catalog.to_vec()));
    }

    #[test]
    fn header_actions_are_separate_from_the_lower_toolbar() {
        let mut layout = ActionLayout::default();
        let catalog = ["new", "upload", "refresh"];
        assert!(layout.move_to_region(&catalog, "upload", 0, ActionRegion::Header));
        assert_eq!(layout.header_toolbar(&catalog, 1), (vec!["upload"], vec![]));
        assert_eq!(
            layout.toolbar(&catalog, 10),
            (vec!["new", "refresh"], vec![])
        );
        assert!(layout.move_to_region(&catalog, "upload", 1, ActionRegion::Toolbar));
        assert!(layout.header_ordered(&catalog).is_empty());
        assert_eq!(
            layout.toolbar_ordered(&catalog),
            ["new", "upload", "refresh"]
        );
    }

    #[test]
    fn header_preferences_preserve_unknown_ids() {
        let raw = json!({
            "connections_toolbar": {
                "order": ["sort", "future"],
                "hidden": ["future"],
                "header": ["temporary_ssh", "future_header"]
            }
        });
        let layouts: ActionLayouts = serde_json::from_value(raw).unwrap();
        let layout = &layouts.connections_toolbar;
        assert_eq!(
            layout.header_ordered(ActionSurface::ConnectionsToolbar.catalog()),
            ["temporary_ssh"]
        );
        assert_eq!(layout.header, ["temporary_ssh", "future_header"]);
    }

    #[test]
    fn saved_terminal_layouts_gain_encoding_without_rewriting_unknown_preferences() {
        let raw = json!({"terminal_menu":{"order":["local_mode","future"],"hidden":["ai","future"],"future_option":true}});
        let layouts: ActionLayouts = serde_json::from_value(raw.clone()).unwrap();
        let visible = layouts
            .terminal_menu
            .visible(ActionSurface::TerminalMenu.catalog());
        assert_eq!(visible.iter().filter(|id| **id == "encoding").count(), 1);
        assert_eq!(visible[0], "local_mode");
        assert!(!visible.contains(&"ai"));
        assert_eq!(
            serde_json::to_value(layouts).unwrap()["terminal_menu"],
            raw["terminal_menu"]
        );
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayoutEdit {
    Visibility {
        id: String,
        visible: bool,
    },
    Move {
        id: String,
        index: usize,
    },
    MoveTo {
        id: String,
        index: usize,
        region: ActionRegion,
    },
    Reset,
}

impl ActionLayouts {
    pub fn edit(&mut self, surface: ActionSurface, edit: LayoutEdit) -> bool {
        let layout = self.get_mut(surface);
        match edit {
            LayoutEdit::Visibility { id, visible } => {
                layout.set_visible(surface.catalog(), &id, visible)
            }
            LayoutEdit::Move { id, index } => layout.move_to(surface.catalog(), &id, index),
            LayoutEdit::MoveTo { id, index, region } => {
                layout.move_to_region(surface.catalog(), &id, index, region)
            }
            LayoutEdit::Reset => {
                if layout.is_default_for(surface.catalog()) {
                    return false;
                }
                layout.reset_known(surface.catalog());
                true
            }
        }
    }
}
