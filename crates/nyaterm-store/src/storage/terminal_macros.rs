use super::{
    ConnectionStore, PORTABLE_OPAQUE_ENTITIES_TABLE, SETTINGS_QUICK_COMMANDS, SETTINGS_TABLE,
    SETTINGS_TERMINAL_MACROS, StorageError, write_json_in_txn,
};
use nyaterm_core::QuickCommandsConfig;
use nyaterm_core::terminal_macro::{MacroCatalog, MacroExport, TerminalMacro};
use redb::ReadableDatabase;

impl ConnectionStore {
    /// Explicit participation activates the existing selected-sync coordinator without
    /// changing which categories the user has enabled or the legacy publication schema.
    pub fn activate_terminal_macro_sync(&self) -> Result<bool, StorageError> {
        let mut settings = self.load_cloud_sync_settings()?;
        if settings.selection != Default::default() {
            return Ok(false);
        }
        settings.selection.set(
            nyaterm_core::sync_schema::selection::CloudSyncCategory::Commands,
            true,
        );
        self.save_cloud_sync_settings(settings)?;
        Ok(true)
    }

    pub fn load_macro_sync_state(
        &self,
        destination: &str,
        password: &str,
    ) -> Result<nyaterm_sync::terminal_macros::MacroSyncState, StorageError> {
        let txn = self.db.begin_write()?;
        let key = macro_sync_key(destination);
        let encrypted: Option<Vec<u8>> = self.read_json_table(SETTINGS_TABLE, &key)?;
        if let Some(encrypted) = encrypted {
            let plaintext = nyaterm_core::sync_schema::encryption::open(
                password,
                "terminal-macro-local-v1",
                destination,
                &encrypted,
            )?;
            Ok(serde_json::from_slice(&plaintext)?)
        } else {
            let state = nyaterm_sync::terminal_macros::MacroSyncState::default();
            let plaintext = zeroize::Zeroizing::new(serde_json::to_vec(&state)?);
            let encrypted = nyaterm_core::sync_schema::encryption::seal(
                password,
                "terminal-macro-local-v1",
                destination,
                &plaintext,
            )?;
            write_json_in_txn(&txn, SETTINGS_TABLE, &key, &encrypted)?;
            txn.commit()?;
            Ok(state)
        }
    }

    pub fn save_macro_sync_state(
        &self,
        destination: &str,
        password: &str,
        state: &nyaterm_sync::terminal_macros::MacroSyncState,
    ) -> Result<(), StorageError> {
        let plaintext = zeroize::Zeroizing::new(serde_json::to_vec(state)?);
        let encrypted = nyaterm_core::sync_schema::encryption::seal(
            password,
            "terminal-macro-local-v1",
            destination,
            &plaintext,
        )?;
        self.save_settings_doc_value(
            &macro_sync_key(destination),
            &serde_json::to_value(encrypted)?,
        )
    }

    pub fn apply_macro_sync_plan(
        &self,
        destination: &str,
        password: &str,
        plan: &nyaterm_sync::terminal_macros::MacroSyncPlan,
    ) -> Result<(), StorageError> {
        let txn = self.db.begin_write()?;
        self.write_macro_sync_plan(&txn, destination, password, plan)?;
        txn.commit()?;
        Ok(())
    }

    pub(super) fn write_macro_sync_plan(
        &self,
        txn: &redb::WriteTransaction,
        destination: &str,
        password: &str,
        plan: &nyaterm_sync::terminal_macros::MacroSyncPlan,
    ) -> Result<(), StorageError> {
        let encrypted: Vec<u8> = self
            .read_json_table(SETTINGS_TABLE, &macro_sync_key(destination))?
            .ok_or_else(invalid)?;
        let plaintext = nyaterm_core::sync_schema::encryption::open(
            password,
            "terminal-macro-local-v1",
            destination,
            &encrypted,
        )?;
        let current: nyaterm_sync::terminal_macros::MacroSyncState =
            serde_json::from_slice(&plaintext)?;
        if self.load_terminal_macros()? != plan.expected_catalog || current != plan.expected_state {
            return Err(StorageError::CloudSyncLocalChanged);
        }
        let catalog = plan.catalog().map_err(|_| invalid())?;
        let mut state = plan.expected_state.clone();
        state.replica = Some(plan.replica.clone());
        state.effective = plan.effective.clone();
        let plaintext = zeroize::Zeroizing::new(serde_json::to_vec(&state)?);
        let encrypted = nyaterm_core::sync_schema::encryption::seal(
            password,
            "terminal-macro-local-v1",
            destination,
            &plaintext,
        )?;
        write_json_in_txn(txn, SETTINGS_TABLE, SETTINGS_TERMINAL_MACROS, &catalog)?;
        write_json_in_txn(
            txn,
            SETTINGS_TABLE,
            &macro_sync_key(destination),
            &encrypted,
        )?;
        txn.open_table(PORTABLE_OPAQUE_ENTITIES_TABLE)?
            .remove("terminal_macros")?;
        Ok(())
    }
    pub fn load_terminal_macros(&self) -> Result<MacroCatalog, StorageError> {
        let catalog = match self.read_json_table(SETTINGS_TABLE, SETTINGS_TERMINAL_MACROS)? {
            Some(value) => value,
            None => self
                .load_opaque_portable_entities()?
                .get("terminal_macros")
                .map(|raw| serde_json::from_str(raw))
                .transpose()?
                .unwrap_or_default(),
        };
        validate(&catalog)?;
        Ok(catalog)
    }

    pub fn save_terminal_macros(&self, catalog: &MacroCatalog) -> Result<(), StorageError> {
        validate(catalog)?;
        let txn = self.db.begin_write()?;
        write_json_in_txn(&txn, SETTINGS_TABLE, SETTINGS_TERMINAL_MACROS, catalog)?;
        txn.open_table(PORTABLE_OPAQUE_ENTITIES_TABLE)?
            .remove("terminal_macros")?;
        txn.commit()?;
        Ok(())
    }

    /// Expected document prevents an open editor from overwriting a synchronized change.
    pub fn upsert_terminal_macro(
        &self,
        document: TerminalMacro,
        expected: Option<&TerminalMacro>,
    ) -> Result<MacroCatalog, StorageError> {
        document.validate_storage().map_err(|_| invalid())?;
        let txn = self.db.begin_write()?;
        let mut catalog = self.load_terminal_macros()?;
        let current = catalog.macros.iter().find(|item| item.id == document.id);
        if current != expected {
            return Err(StorageError::InvalidData(
                "Macro changed; reopen the editor".into(),
            ));
        }
        if let Some(index) = catalog
            .macros
            .iter()
            .position(|item| item.id == document.id)
        {
            catalog.macros[index] = document;
        } else {
            catalog.macros.push(document);
        }
        validate(&catalog)?;
        write_json_in_txn(&txn, SETTINGS_TABLE, SETTINGS_TERMINAL_MACROS, &catalog)?;
        txn.open_table(PORTABLE_OPAQUE_ENTITIES_TABLE)?
            .remove("terminal_macros")?;
        txn.commit()?;
        Ok(catalog)
    }

    pub fn delete_terminal_macro(
        &self,
        expected: &TerminalMacro,
    ) -> Result<MacroCatalog, StorageError> {
        let txn = self.db.begin_write()?;
        let mut catalog = self.load_terminal_macros()?;
        if catalog.macros.iter().find(|item| item.id == expected.id) != Some(expected) {
            return Err(invalid());
        }
        catalog.macros.retain(|item| item.id != expected.id);
        validate(&catalog)?;
        write_json_in_txn(&txn, SETTINGS_TABLE, SETTINGS_TERMINAL_MACROS, &catalog)?;
        txn.open_table(PORTABLE_OPAQUE_ENTITIES_TABLE)?
            .remove("terminal_macros")?;
        txn.commit()?;
        Ok(catalog)
    }

    pub fn export_terminal_macros(&self, id: Option<&str>) -> Result<Vec<u8>, StorageError> {
        // Categories and documents must come from the same snapshot during a rename/delete.
        let txn = self.db.begin_read()?;
        let settings = txn.open_table(SETTINGS_TABLE)?;
        let catalog: MacroCatalog = match settings.get(SETTINGS_TERMINAL_MACROS)? {
            Some(raw) => super::deserialize_json(raw.value())?,
            None => {
                let opaque = txn.open_table(PORTABLE_OPAQUE_ENTITIES_TABLE)?;
                match opaque.get("terminal_macros")? {
                    Some(raw) => serde_json::from_str(raw.value())?,
                    None => MacroCatalog::default(),
                }
            }
        };
        let commands: QuickCommandsConfig = match settings.get(SETTINGS_QUICK_COMMANDS)? {
            Some(raw) => super::deserialize_json(raw.value())?,
            None => QuickCommandsConfig::default(),
        };
        Ok(MacroExport::from_catalog(&catalog, &commands.categories, id)?.encode()?)
    }

    pub fn import_terminal_macros(&self, bytes: &[u8]) -> Result<MacroCatalog, StorageError> {
        let export = MacroExport::parse(bytes)?;
        let txn = self.db.begin_write()?;
        let catalog = self.load_terminal_macros()?;
        let mut commands: QuickCommandsConfig = self.load_quick_commands()?;
        let plan = export.plan_import(&catalog, &commands.categories, nyaterm_core::uuid)?;
        let catalog = plan.catalog;
        commands.categories = plan.categories;
        write_json_in_txn(&txn, SETTINGS_TABLE, SETTINGS_QUICK_COMMANDS, &commands)?;
        write_json_in_txn(&txn, SETTINGS_TABLE, SETTINGS_TERMINAL_MACROS, &catalog)?;
        txn.open_table(PORTABLE_OPAQUE_ENTITIES_TABLE)?
            .remove("terminal_macros")?;
        txn.commit()?;
        Ok(catalog)
    }
}

fn invalid() -> StorageError {
    StorageError::InvalidData("Invalid terminal macro document".into())
}
fn macro_sync_key(destination: &str) -> String {
    format!(
        "settings/doc/terminal-macro-sync/{}",
        nyaterm_sync::engine::digest(destination.as_bytes())
    )
}
fn validate(catalog: &MacroCatalog) -> Result<(), StorageError> {
    catalog.validate().map_err(|_| invalid())
}

#[cfg(test)]
mod exchange_tests;

#[cfg(test)]
mod tests {
    use super::super::ConnectionStore;
    use nyaterm_core::terminal_macro::{MacroCatalog, MacroStep, TerminalMacro};
    use nyaterm_core::test_support::TestTempDir;

    #[test]
    fn script_sources_survive_legacy_catalog_export_backup_and_stale_edits() {
        let source_dir = TestTempDir::new("nyaterm-script-source");
        let target_dir = TestTempDir::new("nyaterm-script-target");
        let source = ConnectionStore::open(source_dir.path()).unwrap();
        let target = ConnectionStore::open(target_dir.path()).unwrap();
        // This fixture deliberately uses the released catalog reader, not a script
        // compiler. Older readers must preserve even unsupported source extensions.
        let raw = serde_json::json!({
            "id": "script", "name": "巡检", "version": 2,
            "description": "", "category_id": null,
            "steps": [{"type": "script", "language": "nyascript", "language_version": 1,
                "source": "let unfinished =", "future_source_field": {"keep": true}}],
            "future_document_field": [1, 2, 3]
        });
        let script: TerminalMacro = serde_json::from_value(raw.clone()).unwrap();
        assert!(script.program().is_err());
        let legacy = TerminalMacro::new("legacy".into(), "Legacy".into());
        source.upsert_terminal_macro(legacy.clone(), None).unwrap();
        source.upsert_terminal_macro(script.clone(), None).unwrap();
        let export = source.export_terminal_macros(None).unwrap();
        let imported = target.import_terminal_macros(&export).unwrap();
        assert_eq!(imported.macros.len(), 2);
        let mut imported_legacy = imported.macros[0].clone();
        let mut imported_script = imported.macros[1].clone();
        // Import intentionally creates fresh identities; program contents remain opaque.
        assert_ne!(imported_script.id, script.id);
        imported_legacy.id = legacy.id.clone();
        imported_script.id = script.id.clone();
        assert_eq!(imported_legacy, legacy);
        assert_eq!(serde_json::to_value(imported_script).unwrap(), raw);

        let mut changed = script.clone();
        changed.name = "Changed".into();
        source
            .upsert_terminal_macro(changed, Some(&script))
            .unwrap();
        assert!(
            source
                .upsert_terminal_macro(script.clone(), Some(&script))
                .is_err()
        );
        let mut backup = target
            .build_raw_portable_snapshot(
                nyaterm_core::PortableSnapshotKind::Backup,
                "test",
                "2.0.9",
            )
            .unwrap();
        backup.recalculate_hash().unwrap();
        source.apply_raw_portable_snapshot(&backup).unwrap();
        assert_eq!(source.load_terminal_macros().unwrap(), imported);

        let mut invalid: serde_json::Value = serde_json::from_slice(&export).unwrap();
        invalid["macros"][1]["version"] = serde_json::json!(0);
        assert!(
            target
                .import_terminal_macros(&serde_json::to_vec(&invalid).unwrap())
                .is_err()
        );
        assert_eq!(target.load_terminal_macros().unwrap(), imported);
    }

    #[test]
    fn macro_storage_preserves_future_programs_and_rejects_stale_edits() {
        let dir = TestTempDir::new("nyaterm-terminal-macro-storage");
        let store = ConnectionStore::open(dir.path()).unwrap();
        assert_eq!(
            store.load_terminal_macros().unwrap(),
            MacroCatalog::default()
        );
        let mut document = TerminalMacro::new("macro".into(), "巡检".into());
        document.steps.push(
            MacroStep::SendText {
                text_mode: nyaterm_core::terminal_macro::MacroTextMode::Template,
                text: "pwd".into(),
                enter: true,
            }
            .value(),
        );
        store.upsert_terminal_macro(document.clone(), None).unwrap();
        let mut future = document.clone();
        future
            .steps
            .push(serde_json::json!({"type":"future", "opaque":42}));
        store
            .upsert_terminal_macro(future.clone(), Some(&document))
            .unwrap();
        assert!(
            store
                .upsert_terminal_macro(document.clone(), Some(&document))
                .is_err()
        );
        assert_eq!(store.load_terminal_macros().unwrap().macros, vec![future]);
        let export = store.export_terminal_macros(None).unwrap();
        store.import_terminal_macros(&export).unwrap();
        let loaded = store.load_terminal_macros().unwrap();
        assert_ne!(loaded.macros[0].id, loaded.macros[1].id);
        assert_eq!(
            loaded.macros[1].steps[1],
            serde_json::json!({"type":"future", "opaque":42})
        );
    }
    #[test]
    fn macro_backups_round_trip_and_invalid_restore_leaves_existing_data_intact() {
        let source_dir = TestTempDir::new("nyaterm-macro-backup-source");
        let target_dir = TestTempDir::new("nyaterm-macro-backup-target");
        let source = ConnectionStore::open(source_dir.path()).unwrap();
        let target = ConnectionStore::open(target_dir.path()).unwrap();
        let mut document = TerminalMacro::new("future".into(), "Future".into());
        document
            .steps
            .push(serde_json::json!({"type":"future", "opaque":{"data":42}}));
        source
            .upsert_terminal_macro(document.clone(), None)
            .unwrap();
        let mut backup = source
            .build_raw_portable_snapshot(
                nyaterm_core::PortableSnapshotKind::Backup,
                "test",
                "2.0.9",
            )
            .unwrap();
        backup.recalculate_hash().unwrap();
        target.apply_raw_portable_snapshot(&backup).unwrap();
        assert_eq!(
            target.load_terminal_macros().unwrap().macros,
            vec![document.clone()]
        );
        let sync = source
            .build_raw_portable_snapshot(nyaterm_core::PortableSnapshotKind::Sync, "test", "2.0.9")
            .unwrap();
        assert!(!sync.entities.contains_key("terminal_macros"));
        backup
            .entities
            .insert("terminal_macros".into(), "{invalid".into());
        backup.recalculate_hash().unwrap();
        assert!(target.apply_raw_portable_snapshot(&backup).is_err());
        assert_eq!(
            target.load_terminal_macros().unwrap().macros,
            vec![document]
        );
        // Older backups have no macros and remain readable.
        backup.entities.remove("terminal_macros");
        backup.recalculate_hash().unwrap();
        target.apply_raw_portable_snapshot(&backup).unwrap();
        assert!(target.load_terminal_macros().unwrap().macros.is_empty());
    }

    #[test]
    fn macro_import_validates_before_writes_and_category_deletion_keeps_documents() {
        let dir = TestTempDir::new("nyaterm-macro-category");
        let store = ConnectionStore::open(dir.path()).unwrap();
        let mut commands = store.load_quick_commands().unwrap();
        commands
            .categories
            .push(nyaterm_core::QuickCommandCategory {
                id: "group".into(),
                name: "Group".into(),
                parent_id: None,
                sort_order: 0,
            });
        store.save_quick_commands(commands.clone()).unwrap();
        let mut document = TerminalMacro::new("macro".into(), "M".into());
        document.category_id = Some("group".into());
        store.upsert_terminal_macro(document.clone(), None).unwrap();
        let mut export: serde_json::Value =
            serde_json::from_slice(&store.export_terminal_macros(None).unwrap()).unwrap();
        export["categories"][0]["parent_id"] = serde_json::json!("group");
        assert!(
            store
                .import_terminal_macros(&serde_json::to_vec(&export).unwrap())
                .is_err()
        );
        assert_eq!(store.load_quick_commands().unwrap(), commands);
        assert_eq!(
            store.load_terminal_macros().unwrap().macros,
            vec![document.clone()]
        );
        commands.categories.clear();
        store.save_quick_commands(commands).unwrap();
        document.category_id = None;
        assert_eq!(store.load_terminal_macros().unwrap().macros, vec![document]);
    }

    #[test]
    fn simultaneous_macro_edits_cannot_both_overwrite_the_same_revision() {
        let dir = TestTempDir::new("nyaterm-macro-concurrent");
        let store = ConnectionStore::open(dir.path()).unwrap();
        let document = TerminalMacro::new("macro".into(), "Original".into());
        store.upsert_terminal_macro(document.clone(), None).unwrap();
        let barrier = std::sync::Barrier::new(2);
        let results = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..2)
                .map(|index| {
                    let store = &store;
                    let document = &document;
                    let barrier = &barrier;
                    scope.spawn(move || {
                        let mut changed = document.clone();
                        changed.name = format!("Edit {index}");
                        barrier.wait();
                        store.upsert_terminal_macro(changed, Some(document)).is_ok()
                    })
                })
                .collect();
            workers
                .into_iter()
                .map(|worker| worker.join().unwrap())
                .collect::<Vec<_>>()
        });
        assert_eq!(results.into_iter().filter(|success| *success).count(), 1);
    }
    #[test]
    fn macro_activation_explicitly_preserves_default_categories_and_disabled_commands() {
        use nyaterm_core::sync_schema::selection::CloudSyncCategory;
        let dir = TestTempDir::new("nyaterm-macro-sync-activation");
        let store = ConnectionStore::open(dir.path()).unwrap();
        let original = store.load_cloud_sync_settings().unwrap();
        assert!(store.activate_terminal_macro_sync().unwrap());
        let active = store.load_cloud_sync_settings().unwrap();
        for category in CloudSyncCategory::ALL {
            assert_eq!(
                active.selection.enabled(category),
                original.selection.enabled(category)
            );
        }
        assert_ne!(active.selection, Default::default());
        assert!(!store.activate_terminal_macro_sync().unwrap());
        let mut disabled = active;
        disabled.selection.set(CloudSyncCategory::Commands, false);
        store.save_cloud_sync_settings(disabled).unwrap();
        assert!(!store.activate_terminal_macro_sync().unwrap());
        assert!(
            !store
                .load_cloud_sync_settings()
                .unwrap()
                .selection
                .enabled(CloudSyncCategory::Commands)
        );
    }

    #[test]
    fn macro_activation_migrates_legacy_settings_without_losing_extensions() {
        use super::super::SETTINGS_CLOUD_SYNC;
        let dir = TestTempDir::new("nyaterm-macro-legacy-sync");
        let store = ConnectionStore::open(dir.path()).unwrap();
        let legacy = serde_json::json!({
            "enabled": true,
            "future_option": { "mode": "preserve" }
        });
        store
            .save_settings_doc_value(SETTINGS_CLOUD_SYNC, &legacy)
            .unwrap();

        assert!(store.activate_terminal_macro_sync().unwrap());
        let settings = store.load_settings_value().unwrap();
        assert_eq!(settings["cloud_sync"]["enabled"], true);
        assert_eq!(settings["cloud_sync"]["selection"]["commands"], true);
        assert_eq!(
            settings["cloud_sync"]["future_option"],
            legacy["future_option"]
        );
        drop(store);
        let reopened = ConnectionStore::open(dir.path()).unwrap();
        assert!(!reopened.activate_terminal_macro_sync().unwrap());
        assert_eq!(reopened.load_settings_value().unwrap(), settings);
    }

    #[test]
    fn trigger_documents_round_trip_through_store_export_portable_and_bootstrap() {
        use nyaterm_core::terminal_macro::trigger::{
            TriggerAction, TriggerDocument, TriggerKey, TriggerScope,
        };
        let dir = TestTempDir::new("nyaterm-trigger-store-roundtrip");
        let store = ConnectionStore::open(dir.path()).unwrap();
        let mut trigger = TriggerDocument::new(
            "--More--".into(),
            TriggerAction::SendKey {
                key: TriggerKey::Space,
            },
        );
        trigger.scope = TriggerScope::Connections {
            connection_ids: vec!["conn-1".into()],
        };
        let document = TerminalMacro::new_trigger("trig-1".into(), "Pager".into(), trigger);
        let saved = store.upsert_terminal_macro(document.clone(), None).unwrap();
        assert_eq!(saved.macros, vec![document.clone()]);

        let bootstrap = crate::LoadBootstrap.load(&store).unwrap();
        assert_eq!(bootstrap.terminal_macros.macros, vec![document.clone()]);

        let exported = store.export_terminal_macros(Some("trig-1")).unwrap();
        let mut backup = store
            .build_raw_portable_snapshot(
                nyaterm_core::PortableSnapshotKind::Backup,
                "test",
                "2.2.0",
            )
            .unwrap();
        backup.recalculate_hash().unwrap();
        assert!(backup.entities.contains_key("terminal_macros"));

        let target_dir = TestTempDir::new("nyaterm-trigger-store-target");
        let target = ConnectionStore::open(target_dir.path()).unwrap();
        let imported = target.import_terminal_macros(&exported).unwrap();
        assert_eq!(imported.macros.len(), 1);
        assert_eq!(
            imported.macros[0].trigger_document().unwrap(),
            document.trigger_document().unwrap()
        );

        let restored_dir = TestTempDir::new("nyaterm-trigger-store-backup");
        let restored = ConnectionStore::open(restored_dir.path()).unwrap();
        restored.apply_raw_portable_snapshot(&backup).unwrap();
        assert_eq!(
            restored.load_terminal_macros().unwrap().macros,
            vec![document]
        );
    }
}
