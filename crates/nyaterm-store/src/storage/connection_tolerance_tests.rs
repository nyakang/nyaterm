use nyaterm_core::{SavedConnection, SessionsConfig, test_support::TestTempDir};
use redb::ReadableDatabase as _;

use crate::storage::{CONNECTION_PREFIX, CONNECTIONS_TABLE, ConnectionStore, entity_key};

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
    br#"{"id":"future","name":"Web console","type":"browser","url":"https://example.com"}"#;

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
        skipped[0].error.contains("browser") || !skipped[0].error.is_empty(),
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
