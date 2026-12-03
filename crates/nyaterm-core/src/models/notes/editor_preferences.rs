//! Device-local editor defaults, independent of note content and revisions.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum NoteViewMode {
    Source,
    #[default]
    Split,
    Preview,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotesEditorPreferences {
    pub mode: NoteViewMode,
    pub split_percent: u8,
    pub outline_visible: bool,
    pub sync_scroll: bool,
}

impl Default for NotesEditorPreferences {
    fn default() -> Self {
        Self {
            mode: NoteViewMode::Split,
            split_percent: 50,
            outline_visible: false,
            sync_scroll: true,
        }
    }
}

/// A changed field is saved independently, so an older open editor cannot
/// overwrite the defaults most recently chosen in another window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotesEditorPreferenceChange {
    Mode(NoteViewMode),
    SplitPercent(u8),
    OutlineVisible(bool),
    SyncScroll(bool),
}

impl NotesEditorPreferences {
    pub fn from_value(value: &serde_json::Value) -> Self {
        let defaults = Self::default();
        Self {
            mode: value
                .get("mode")
                .cloned()
                .and_then(|value| serde_json::from_value(value).ok())
                .unwrap_or(defaults.mode),
            split_percent: value
                .get("split_percent")
                .and_then(serde_json::Value::as_i64)
                .map(|percent| percent.clamp(20, 80) as u8)
                .unwrap_or(defaults.split_percent),
            outline_visible: value
                .get("outline_visible")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(defaults.outline_visible),
            sync_scroll: value
                .get("sync_scroll")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(defaults.sync_scroll),
        }
    }

    pub fn apply(&mut self, change: NotesEditorPreferenceChange) {
        match change {
            NotesEditorPreferenceChange::Mode(mode) => self.mode = mode,
            NotesEditorPreferenceChange::SplitPercent(percent) => {
                self.split_percent = percent.clamp(20, 80)
            }
            NotesEditorPreferenceChange::OutlineVisible(visible) => self.outline_visible = visible,
            NotesEditorPreferenceChange::SyncScroll(enabled) => self.sync_scroll = enabled,
        }
    }
}

impl NotesEditorPreferenceChange {
    pub fn field_value(self) -> (&'static str, serde_json::Value) {
        match self {
            Self::Mode(mode) => (
                "mode",
                serde_json::to_value(mode).expect("mode is a string enum"),
            ),
            Self::SplitPercent(percent) => ("split_percent", percent.clamp(20, 80).into()),
            Self::OutlineVisible(visible) => ("outline_visible", visible.into()),
            Self::SyncScroll(enabled) => ("sync_scroll", enabled.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{NoteViewMode, NotesEditorPreferenceChange, NotesEditorPreferences};
    use serde_json::json;

    #[test]
    fn missing_and_future_preferences_have_safe_effective_defaults() {
        assert_eq!(
            NotesEditorPreferences::from_value(&json!({})),
            NotesEditorPreferences::default()
        );
        let preferences = NotesEditorPreferences::from_value(&json!({
            "mode": "future", "split_percent": -10, "outline_visible": true, "sync_scroll": false,
        }));
        assert_eq!(preferences.mode, NoteViewMode::Split);
        assert_eq!(preferences.split_percent, 20);
        assert!(preferences.outline_visible);
        assert!(!preferences.sync_scroll);
    }

    #[test]
    fn changes_update_only_the_explicit_field() {
        let mut preferences = NotesEditorPreferences::default();
        preferences.apply(NotesEditorPreferenceChange::SplitPercent(90));
        preferences.apply(NotesEditorPreferenceChange::Mode(NoteViewMode::Preview));
        assert_eq!(preferences.split_percent, 80);
        assert_eq!(preferences.mode, NoteViewMode::Preview);
        assert!(preferences.sync_scroll);
    }
}
