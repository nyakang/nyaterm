use crate::models::credentials::{
    CredentialAccountStatus, CredentialAuthSource, SavedCredential, SavedPassword,
};
use serde_json::json;

#[test]
fn credential_reference_legacy_and_unknown_sources_round_trip() {
    let legacy = json!({"id":"c", "name":"Login", "username":"alice", "enabled":true});
    let entry: SavedCredential = serde_json::from_value(legacy).unwrap();
    assert!(entry.auth_source.is_direct());
    let raw = serde_json::to_value(&entry).unwrap();
    assert!(raw.get("auth_source").is_none());
    assert!(raw.get("account_id").is_none());
    let future = json!({"id":"c", "name":"Login", "username":"alice", "auth_source":"future", "account_id":"a"});
    let entry: SavedCredential = serde_json::from_value(future).unwrap();
    assert_eq!(
        serde_json::to_value(&entry).unwrap()["auth_source"],
        "future"
    );
    let metadata = entry.prompt_metadata(&[]);
    assert_eq!(
        metadata.account_status,
        CredentialAccountStatus::Unsupported
    );
    assert!(!metadata.enabled);
    assert!(metadata.username.is_empty());
    assert!(!metadata.has_password);
}

#[test]
fn credential_reference_metadata_follows_account_without_copying_or_decrypting() {
    let entry: SavedCredential = serde_json::from_value(json!({
        "id":"c", "name":"Login", "username":"stale", "password":"must-not-be-used",
        "auth_source":"account", "account_id":"a", "password_prompt_regex":"Password:"
    }))
    .unwrap();
    let mut account: SavedPassword =
        serde_json::from_value(json!({"id":"a", "name":"Server", "username":"alice"})).unwrap();
    account.has_password = true;
    let metadata = entry.prompt_metadata(&[account.clone()]);
    assert_eq!(metadata.username, "alice");
    assert!(metadata.has_password);
    account.username = "bob".into();
    account.has_password = false;
    let metadata = entry.prompt_metadata(&[account.clone()]);
    assert_eq!(metadata.username, "bob");
    assert!(!metadata.has_password);
    account.username.clear();
    account.has_password = true;
    let metadata = entry.prompt_metadata(&[account]);
    assert!(metadata.username.is_empty());
    assert!(metadata.has_password);
    let missing = entry.prompt_metadata(&[]);
    assert_eq!(missing.account_status, CredentialAccountStatus::Missing);
    assert!(missing.username.is_empty());
    assert!(!missing.has_password);
    assert!(missing.enabled);
    assert_eq!(entry.username, "stale");
    assert_eq!(entry.auth_source, CredentialAuthSource::Account);
}
