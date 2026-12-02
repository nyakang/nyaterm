use nyaterm_core::{SavedConnection, SessionsConfig, test_support::TestTempDir};
use redb::ReadableDatabase as _;

use crate::storage::{CONNECTION_PREFIX, CONNECTIONS_TABLE, ConnectionStore, entity_key};

#[test]
fn review_backup_does_not_silently_omit_unknown_connection() {
    let root = TestTempDir::new("nyaterm-review-unknown-backup");
    let store = ConnectionStore::open(root.path()).unwrap();
    let key = entity_key(CONNECTION_PREFIX, "future");
    let txn = store.db.begin_write().unwrap();
    txn.open_table(CONNECTIONS_TABLE)
        .unwrap()
        .insert(
            key.as_str(),
            br#"{"id":"future","name":"Future","type":"future_protocol"}"#.as_slice(),
        )
        .unwrap();
    txn.commit().unwrap();
    match store.build_raw_portable_snapshot(
        nyaterm_core::PortableSnapshotKind::Backup,
        "review",
        "review",
    ) {
        Err(_) => {}
        Ok(snapshot) => {
            let sessions: serde_json::Value =
                serde_json::from_str(&snapshot.entities["sessions"]).unwrap();
            assert_eq!(
                sessions["connections"].as_array().unwrap().len(),
                1,
                "a successful backup must not silently omit the unknown record"
            );
        }
    }
}

fn connection(id: &str) -> SavedConnection {
    serde_json::from_value(serde_json::json!({
        "id": id, "name": id, "type": "ssh", "host": "example.invalid",
        "port": 22, "username": "fixture"
    }))
    .unwrap()
}

/// A record written by a newer build: a protocol this build does not know.
/// `ConnectionType` is `#[serde(tag = "type")]`, so this fails to decode here.
const FUTURE_RECORD: &[u8] =
    br#"{"id":"future","name":"Web console","type":"future_protocol","url":"https://example.com"}"#;

#[test]
fn undecodable_connection_is_reported_not_fatal() {
    let root = TestTempDir::new("nyaterm-connection-tolerance");
    let store = ConnectionStore::open(root.path()).unwrap();
    store
        .replace_sessions(&SessionsConfig {
            connections: vec![connection("kept")],
            ..Default::default()
        })
        .unwrap();

    let key = entity_key(CONNECTION_PREFIX, "future");
    let txn = store.db.begin_write().unwrap();
    txn.open_table(CONNECTIONS_TABLE)
        .unwrap()
        .insert(key.as_str(), FUTURE_RECORD)
        .unwrap();
    txn.commit().unwrap();

    let (connections, skipped) = store.list_connections_with_report().unwrap();
    assert_eq!(connections.len(), 1);
    assert_eq!(connections[0].id, "kept");
    assert_eq!(skipped.len(), 1);
    assert_eq!(skipped[0].key, key);
    assert!(
        skipped[0].error.contains("future_protocol") || !skipped[0].error.is_empty(),
        "skip report must carry the decode failure: {}",
        skipped[0].error
    );

    // The plain listing keeps its old signature and must not fail either.
    assert_eq!(store.list_connections().unwrap().len(), 1);

    // An unknown record is never rewritten or dropped by a read.
    let txn = store.db.begin_read().unwrap();
    let table = txn.open_table(CONNECTIONS_TABLE).unwrap();
    let stored = table.get(key.as_str()).unwrap().unwrap();
    assert_eq!(stored.value(), FUTURE_RECORD);
}

#[test]
fn backup_retains_unknown_fields_on_known_connections() {
    let root = TestTempDir::new("nyaterm-browser-backup-fields");
    let store = ConnectionStore::open(root.path()).unwrap();
    let raw = serde_json::json!({
        "id":"web", "name":"Console", "type":"browser", "url":"https://example.test/",
        "future":{"nested":[1,2,3]}, "allow_invalid_certificates":true
    });
    let txn = store.db.begin_write().unwrap();
    txn.open_table(CONNECTIONS_TABLE)
        .unwrap()
        .insert(
            entity_key(CONNECTION_PREFIX, "web").as_str(),
            raw.to_string().as_bytes(),
        )
        .unwrap();
    txn.commit().unwrap();
    let snapshot = store
        .build_raw_portable_snapshot(nyaterm_core::PortableSnapshotKind::Backup, "test", "test")
        .unwrap();
    let sessions: serde_json::Value = serde_json::from_str(&snapshot.entities["sessions"]).unwrap();
    assert_eq!(sessions["connections"][0]["future"], raw["future"]);
    assert_eq!(
        sessions["connections"][0]["allow_invalid_certificates"],
        true
    );
    assert_eq!(
        crate::runtime::LoadBootstrap
            .load(&store)
            .unwrap()
            .skipped_connections,
        0
    );
}
