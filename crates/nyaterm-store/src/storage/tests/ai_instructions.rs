use crate::storage::ConnectionStore;
use crate::storage::tests::unique_temp_dir;
use nyaterm_core::{AiSettings, PortableSnapshotKind, mask_ai_settings};
use serde_json::json;

#[test]
fn agent_custom_instructions_load_legacy_settings_and_preserve_future_fields() {
    let dir = unique_temp_dir("ai-instructions-legacy");
    let mut store = ConnectionStore::open(&dir).unwrap();
    // The Tauri document used the same snake_case field. Older documents omit it.
    for instructions in [
        None,
        Some("  Prefer read-only diagnostics.\n先检查日志。\n"),
    ] {
        let mut raw = json!({
            "ai": {
                "schema_version": 5,
                "enabled": true,
                "active_profile_id": "ollama",
                "provider_profiles": [{
                    "id": "ollama",
                    "name": "Ollama",
                    "provider_kind": "ollama",
                    "model": "llama3",
                    "base_url": "http://localhost:11434/v1/",
                    "enabled": true
                }],
                "models": [],
                "provider_credentials": [],
                "future_ai_option": {"keep": true}
            }
        });
        if let Some(instructions) = instructions {
            raw["ai"]["agent_custom_instructions"] = json!(instructions);
        }
        store.save_settings_value(&raw).unwrap();
        let loaded = store.load_ai_settings().unwrap();
        assert_eq!(
            loaded.agent_custom_instructions,
            instructions.unwrap_or_default()
        );
        assert_eq!(loaded.default_model_id.as_deref(), Some("ollama:llama3"));
        store
            .save_ai_settings(mask_ai_settings(loaded.clone()))
            .unwrap();
        drop(store);
        store = ConnectionStore::open(&dir).unwrap();
        assert_eq!(store.load_ai_settings().unwrap(), loaded);
        assert_eq!(
            store.load_settings_value().unwrap()["ai"]["future_ai_option"],
            json!({"keep": true})
        );
        let mut cleared = loaded;
        cleared.agent_custom_instructions.clear();
        store.save_ai_settings(cleared).unwrap();
        assert_eq!(
            store.load_settings_value().unwrap()["ai"]["agent_custom_instructions"],
            ""
        );
    }
    drop(store);
    assert!(
        ConnectionStore::open(&dir)
            .unwrap()
            .load_ai_settings()
            .unwrap()
            .agent_custom_instructions
            .is_empty()
    );
}

#[test]
fn agent_custom_instructions_restore_from_backup_and_stay_local_during_cloud_sync() {
    let source_dir = unique_temp_dir("ai-instructions-source");
    let backup_dir = unique_temp_dir("ai-instructions-backup");
    let sync_dir = unique_temp_dir("ai-instructions-sync");
    let source = ConnectionStore::open(&source_dir).unwrap();
    let backup = ConnectionStore::open(&backup_dir).unwrap();
    let sync = ConnectionStore::open(&sync_dir).unwrap();
    let local = sync
        .save_ai_settings(AiSettings {
            agent_custom_instructions: "local-instructions".into(),
            ..AiSettings::default()
        })
        .unwrap();
    let password = "ai-instructions-fixture-password";
    source.save_master_password(Some(password)).unwrap();
    for instructions in ["  Prefer read-only diagnostics.\n先检查日志。\n", ""] {
        let saved = source
            .save_ai_settings(AiSettings {
                agent_custom_instructions: instructions.into(),
                ..AiSettings::default()
            })
            .unwrap();
        for kind in [PortableSnapshotKind::Backup, PortableSnapshotKind::Sync] {
            let mut snapshot = source
                .build_raw_portable_snapshot(kind.clone(), "fixture", "2.0.0")
                .unwrap();
            snapshot.recalculate_hash().unwrap();
            let encoded =
                crate::encode_encrypted_raw_portable_snapshot(&snapshot, password).unwrap();
            if kind == PortableSnapshotKind::Backup {
                let path = source_dir.join("instructions.nya");
                std::fs::write(&path, encoded).unwrap();
                backup
                    .import_encrypted_portable_snapshot_into_open_store(&path, password)
                    .unwrap();
                assert_eq!(backup.load_ai_settings().unwrap(), saved);
            } else {
                let decoded =
                    crate::decode_encrypted_raw_portable_snapshot(&encoded, password).unwrap();
                sync.apply_cloud_sync_snapshot(&sync_dir, &decoded, password)
                    .unwrap();
                // Fixed cloud sync excludes AI configuration, even when the
                // incoming legacy snapshot contains a complete settings entity.
                assert_eq!(sync.load_ai_settings().unwrap(), local);
            }
        }
    }
    drop(source);
    drop(backup);
    drop(sync);
    for dir in [&source_dir, &backup_dir] {
        assert!(
            ConnectionStore::open(dir)
                .unwrap()
                .load_ai_settings()
                .unwrap()
                .agent_custom_instructions
                .is_empty()
        );
    }
    assert_eq!(
        ConnectionStore::open(&sync_dir)
            .unwrap()
            .load_ai_settings()
            .unwrap(),
        local
    );
}
