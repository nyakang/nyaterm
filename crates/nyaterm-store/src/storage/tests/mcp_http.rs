use crate::storage::ConnectionStore;
use crate::storage::tests::unique_temp_dir;
use nyaterm_core::{AiSettings, PortableSnapshotKind, mask_ai_settings};

#[test]
fn fixed_http_token_is_encrypted_and_survives_restart_and_masked_updates() {
    let dir = unique_temp_dir("mcp-fixed-token-restart");
    let store = ConnectionStore::open(&dir).unwrap();
    let mut settings = AiSettings::default();
    let token = "ab01".repeat(16);
    settings.external_mcp.http_fixed_token = Some(token.clone().into());
    settings
        .external_mcp
        .extra
        .insert("future".into(), serde_json::json!({"keep":true}));
    let saved = store.save_ai_settings(settings).unwrap();
    let raw = store.load_settings_value().unwrap();
    assert!(!raw.to_string().contains(&token));
    let ciphertext = raw["ai"]["external_mcp"]["http_fixed_token"]
        .as_str()
        .unwrap();
    assert_eq!(
        store
            .credential_crypto()
            .unwrap()
            .decrypt_secret(&store.load_master_key_token().unwrap().unwrap(), ciphertext)
            .unwrap(),
        token
    );
    assert!(store.load_master_key_token().unwrap().is_some());
    assert_eq!(
        store
            .save_ai_settings(mask_ai_settings(saved.clone()))
            .unwrap(),
        saved
    );
    drop(store);
    let store = ConnectionStore::open(&dir).unwrap();
    assert_eq!(store.load_ai_settings().unwrap(), saved);
    let mut cleared = mask_ai_settings(saved);
    cleared.external_mcp.http_fixed_token = None;
    store.save_ai_settings(cleared).unwrap();
    assert!(
        store
            .load_ai_settings()
            .unwrap()
            .external_mcp
            .http_fixed_token
            .is_none()
    );
    let raw = store.load_settings_value().unwrap();
    assert!(raw["ai"]["external_mcp"]["http_fixed_token"].is_null());
    assert_eq!(raw["ai"]["external_mcp"]["future"]["keep"], true);
}

#[test]
fn fixed_http_token_survives_portable_restore_and_stays_local_in_fixed_cloud_sync() {
    let dir = unique_temp_dir("mcp-fixed-token-portable");
    let store = ConnectionStore::open(&dir).unwrap();
    let restore_dir = unique_temp_dir("mcp-fixed-token-restore");
    let restore = ConnectionStore::open(&restore_dir).unwrap();
    let token = "ab02".repeat(16);
    let mut settings = AiSettings::default();
    settings.external_mcp.http_fixed_token = Some(token.clone().into());
    let saved = store.save_ai_settings(settings).unwrap();
    for kind in [PortableSnapshotKind::Backup, PortableSnapshotKind::Sync] {
        let mut snapshot = store
            .build_raw_portable_snapshot(kind, "fixture", "2.0.0")
            .unwrap();
        snapshot.recalculate_hash().unwrap();
        assert!(!snapshot.entities["settings"].contains(&token));
        restore.apply_raw_portable_snapshot(&snapshot).unwrap();
        assert_eq!(restore.load_ai_settings().unwrap(), saved);
    }
    store
        .save_master_password(Some("mcp-fixture-password"))
        .unwrap();
    assert_eq!(store.load_ai_settings().unwrap(), saved);
    restore
        .save_master_password(Some("mcp-restore-password"))
        .unwrap();
    let mut snapshot = store
        .build_raw_portable_snapshot(PortableSnapshotKind::Sync, "fixture", "2.0.0")
        .unwrap();
    snapshot.recalculate_hash().unwrap();
    let wire =
        crate::encode_encrypted_raw_portable_snapshot(&snapshot, "mcp-fixture-password").unwrap();
    assert!(
        crate::decode_encrypted_raw_portable_snapshot(&wire, "wrong-fixture-password").is_err()
    );
    let snapshot =
        crate::decode_encrypted_raw_portable_snapshot(&wire, "mcp-fixture-password").unwrap();
    assert_eq!(restore.load_ai_settings().unwrap(), saved);
    let mut local = saved.clone();
    local.external_mcp.http_fixed_token = Some("abff".repeat(16).into());
    let local = restore.save_ai_settings(local).unwrap();
    restore
        .apply_cloud_sync_snapshot(&restore_dir, &snapshot, "mcp-fixture-password")
        .unwrap();
    assert_eq!(restore.load_ai_settings().unwrap(), local);
    store.save_master_password(None).unwrap();
    assert_eq!(store.load_ai_settings().unwrap(), saved);

    let mut cleared = saved;
    cleared.external_mcp.http_fixed_token = None;
    store.save_ai_settings(cleared.clone()).unwrap();
    restore.save_master_password(None).unwrap();
    let mut snapshot = store
        .build_raw_portable_snapshot(PortableSnapshotKind::Sync, "fixture", "2.0.0")
        .unwrap();
    snapshot.recalculate_hash().unwrap();
    restore.apply_raw_portable_snapshot(&snapshot).unwrap();
    assert_eq!(restore.load_ai_settings().unwrap(), cleared);
}

#[test]
fn invalid_or_corrupted_fixed_http_token_cannot_overwrite_settings() {
    let dir = unique_temp_dir("mcp-fixed-token-corrupt");
    let store = ConnectionStore::open(&dir).unwrap();
    let mut settings = AiSettings::default();
    settings.external_mcp.http_fixed_token = Some("ab03".repeat(16).into());
    let saved = store.save_ai_settings(settings).unwrap();
    let original = store.load_settings_value().unwrap();
    for token in [String::new(), "short".into(), "x".repeat(64)] {
        let mut invalid = saved.clone();
        invalid.external_mcp.http_fixed_token = Some(token.into());
        assert!(store.save_ai_settings(invalid).is_err());
        assert_eq!(store.load_settings_value().unwrap(), original);
    }
    let mut corrupted = original;
    corrupted["ai"]["external_mcp"]["http_fixed_token"] =
        serde_json::json!("enc:v1:corrupt-fixture");
    store.save_settings_value(&corrupted).unwrap();
    assert!(store.load_ai_settings().is_err());
    assert!(store.save_ai_settings(saved).is_err());
    assert_eq!(store.load_settings_value().unwrap(), corrupted);
}

#[test]
fn older_http_settings_keep_rotating_tokens_and_future_fields() {
    let dir = unique_temp_dir("mcp-fixed-token-legacy");
    let store = ConnectionStore::open(&dir).unwrap();
    store
        .save_settings_value(&serde_json::json!({
            "ai": {
                "external_mcp": {
                    "enabled": true,
                    "transport": "streamable_http",
                    "http_port": 8002,
                    "future": {"keep": true}
                }
            }
        }))
        .unwrap();
    let settings = store.load_ai_settings().unwrap();
    assert!(settings.external_mcp.http_fixed_token.is_none());
    store.save_ai_settings(mask_ai_settings(settings)).unwrap();
    assert!(
        store
            .load_ai_settings()
            .unwrap()
            .external_mcp
            .http_fixed_token
            .is_none()
    );
    assert_eq!(
        store.load_settings_value().unwrap()["ai"]["external_mcp"]["future"]["keep"],
        true
    );
}
