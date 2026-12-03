//! Local editor preferences are not included in portable or sync snapshots.
use nyaterm_core::models::notes::editor_preferences::{
    NotesEditorPreferenceChange, NotesEditorPreferences,
};
use redb::ReadableTable as _;
use serde_json::{Value, json};

use super::{ConnectionStore, SETTINGS_TABLE, StorageError, deserialize_json, write_json_in_txn};

const SETTINGS_NOTES_EDITOR: &str = "settings/notes_editor_ui";

impl ConnectionStore {
    pub fn load_notes_editor_preferences(&self) -> Result<NotesEditorPreferences, StorageError> {
        let value = self.load_settings_doc_value(SETTINGS_NOTES_EDITOR, json!({}))?;
        Ok(NotesEditorPreferences::from_value(&value))
    }

    pub fn save_notes_editor_preference(
        &self,
        change: NotesEditorPreferenceChange,
    ) -> Result<(), StorageError> {
        // Read and merge inside one transaction, preserving future fields and
        // settings changed by another window without rewriting note content.
        let txn = self.db.begin_write()?;
        let mut value: Value = {
            let table = txn.open_table(SETTINGS_TABLE)?;
            match table.get(SETTINGS_NOTES_EDITOR)? {
                Some(raw) => deserialize_json(raw.value())?,
                None => json!({}),
            }
        };
        let object = value
            .as_object_mut()
            .ok_or_else(|| StorageError::InvalidData("invalid notes editor preferences".into()))?;
        let (field, value_to_save) = change.field_value();
        object.insert(field.to_string(), value_to_save);
        write_json_in_txn(&txn, SETTINGS_TABLE, SETTINGS_NOTES_EDITOR, &value)?;
        txn.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use nyaterm_core::PortableSnapshotKind;
    use nyaterm_core::models::notes::editor_preferences::{
        NoteViewMode, NotesEditorPreferenceChange, NotesEditorPreferences,
    };
    use nyaterm_core::test_support::TestTempDir;
    use serde_json::json;

    use super::SETTINGS_NOTES_EDITOR;
    use crate::storage::ConnectionStore;

    #[test]
    fn preferences_round_trip_without_changing_note_revision_or_future_fields() {
        let dir = TestTempDir::new("nyaterm-notes-editor-preferences");
        let store = ConnectionStore::open(&dir).unwrap();
        assert_eq!(
            store.load_notes_editor_preferences().unwrap(),
            NotesEditorPreferences::default()
        );
        let note = store
            .create_note(None, Some("Note".into()), Some("# Note".into()))
            .unwrap();
        store
            .save_settings_doc_value(
                SETTINGS_NOTES_EDITOR,
                &json!({
                    "mode": "future-mode", "future": {"keep": true}, "split_percent": 32,
                }),
            )
            .unwrap();
        store
            .save_notes_editor_preference(NotesEditorPreferenceChange::SyncScroll(false))
            .unwrap();
        let raw = store
            .load_settings_doc_value(SETTINGS_NOTES_EDITOR, json!({}))
            .unwrap();
        assert_eq!(raw["mode"], "future-mode");
        assert_eq!(raw["future"], json!({"keep": true}));
        assert_eq!(
            store.get_note(&note.id).unwrap().unwrap().revision,
            note.revision
        );
        store
            .save_notes_editor_preference(NotesEditorPreferenceChange::Mode(NoteViewMode::Preview))
            .unwrap();
        let loaded = store.load_notes_editor_preferences().unwrap();
        assert_eq!(loaded.mode, NoteViewMode::Preview);
        assert_eq!(loaded.split_percent, 32);
        assert!(!loaded.sync_scroll);
    }

    #[test]
    fn portable_and_sync_snapshots_exclude_and_preserve_local_editor_preferences() {
        let source_dir = TestTempDir::new("nyaterm-notes-editor-source");
        let target_dir = TestTempDir::new("nyaterm-notes-editor-target");
        let source = ConnectionStore::open(&source_dir).unwrap();
        let target = ConnectionStore::open(&target_dir).unwrap();
        source
            .save_notes_editor_preference(NotesEditorPreferenceChange::SplitPercent(70))
            .unwrap();
        target
            .save_notes_editor_preference(NotesEditorPreferenceChange::SplitPercent(35))
            .unwrap();
        for kind in [PortableSnapshotKind::Backup, PortableSnapshotKind::Sync] {
            let mut snapshot = source
                .build_raw_portable_snapshot(kind, "source-device", "test")
                .unwrap();
            snapshot.recalculate_hash().unwrap();
            assert!(
                !serde_json::to_string(&snapshot)
                    .unwrap()
                    .contains("notes_editor_ui")
            );
            target.apply_raw_portable_snapshot(&snapshot).unwrap();
            assert_eq!(
                target
                    .load_notes_editor_preferences()
                    .unwrap()
                    .split_percent,
                35
            );
        }
    }

    #[test]
    fn invalid_document_is_not_overwritten_by_preference_changes() {
        let dir = TestTempDir::new("nyaterm-notes-editor-invalid");
        let store = ConnectionStore::open(&dir).unwrap();
        store
            .save_settings_doc_value(SETTINGS_NOTES_EDITOR, &json!(["future"]))
            .unwrap();
        assert!(
            store
                .save_notes_editor_preference(NotesEditorPreferenceChange::SplitPercent(40))
                .is_err()
        );
        assert_eq!(
            store
                .load_settings_doc_value(SETTINGS_NOTES_EDITOR, json!({}))
                .unwrap(),
            json!(["future"])
        );
    }
}
