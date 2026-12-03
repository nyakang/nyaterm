//! Process-wide defaults; open note editors retain their own layout.
use nyaterm_core::models::notes::editor_preferences::{
    NotesEditorPreferenceChange, NotesEditorPreferences,
};
use nyaterm_store::{StoreDomain, StoreSubmitError, StoreTask, store_request};

use super::DesktopController;

#[derive(Default)]
pub(super) struct NotesEditorDefaults {
    value: NotesEditorPreferences,
    initialized: bool,
    generation: u64,
    before_bootstrap: [Option<NotesEditorPreferenceChange>; 4],
}

impl NotesEditorDefaults {
    pub(super) fn initialize(&mut self, mut value: NotesEditorPreferences) {
        if !self.initialized {
            // A user action can precede bootstrap delivery. Preserve that field
            // while still loading the other persisted defaults.
            for change in self.before_bootstrap.iter_mut().filter_map(Option::take) {
                value.apply(change);
            }
            self.value = value;
            self.initialized = true;
        }
    }

    fn apply(&mut self, change: NotesEditorPreferenceChange) {
        if !self.initialized {
            let slot = match change {
                NotesEditorPreferenceChange::Mode(_) => 0,
                NotesEditorPreferenceChange::SplitPercent(_) => 1,
                NotesEditorPreferenceChange::OutlineVisible(_) => 2,
                NotesEditorPreferenceChange::SyncScroll(_) => 3,
            };
            self.before_bootstrap[slot] = Some(change);
        }
        self.value.apply(change);
        self.generation = self.generation.wrapping_add(1);
    }
}

impl DesktopController {
    pub(crate) fn notes_editor_preferences(&self) -> NotesEditorPreferences {
        self.notes_editor_preferences.value
    }

    pub(crate) fn submit_notes_editor_preference(
        &mut self,
        change: NotesEditorPreferenceChange,
    ) -> Result<StoreTask<()>, StoreSubmitError> {
        let state = &mut self.notes_editor_preferences;
        state.apply(change);
        let store = self
            .startup
            .shared_store_runtime()
            .ok_or(StoreSubmitError::Disconnected)?;
        // This is a local UI write, not a sync mutation. Enqueue immediately so
        // the ordinary shutdown barrier includes the latest explicit operation.
        store.ui_client().try_submit(
            state.generation,
            store_request(StoreDomain::WindowState, move |store| {
                store.save_notes_editor_preference(change)
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::NotesEditorDefaults;
    use nyaterm_core::models::notes::editor_preferences::{
        NoteViewMode, NotesEditorPreferenceChange, NotesEditorPreferences,
    };

    #[test]
    fn early_layout_change_preserves_other_persisted_defaults() {
        let mut state = NotesEditorDefaults::default();
        state.apply(NotesEditorPreferenceChange::Mode(NoteViewMode::Source));
        state.apply(NotesEditorPreferenceChange::Mode(NoteViewMode::Preview));
        state.initialize(NotesEditorPreferences {
            split_percent: 35,
            outline_visible: true,
            sync_scroll: false,
            ..Default::default()
        });
        assert_eq!(state.value.mode, NoteViewMode::Preview);
        assert_eq!(state.value.split_percent, 35);
        assert!(state.value.outline_visible);
        assert!(!state.value.sync_scroll);
    }

    #[test]
    fn later_bootstrap_does_not_reset_the_most_recent_layout_choice() {
        let mut state = NotesEditorDefaults::default();
        state.initialize(NotesEditorPreferences::default());
        state.apply(NotesEditorPreferenceChange::SplitPercent(65));
        state.initialize(NotesEditorPreferences::default());
        assert_eq!(state.value.split_percent, 65);
    }
}
