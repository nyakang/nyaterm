use crate::storage::{
    CREDENTIAL_PREFIX, CREDENTIALS_TABLE, ConnectionStore, StorageError, entity_key,
    write_json_in_txn,
};
use nyaterm_core::models::credentials::{
    CredentialAuthSource, CredentialResolveError, PasswordUpdate, SavedCredential, SavedPassword,
};
use nyaterm_core::sync_schema::FIXED_CLOUD_SYNC_SCOPE;
use nyaterm_core::test_support::TestTempDir;
use serde_json::{Value, json};

fn account(store: &ConnectionStore) -> String {
    store
        .save_password(
            serde_json::from_value::<SavedPassword>(json!({
                "id":"a", "name":"Server", "username":"alice", "password":"original"
            }))
            .unwrap(),
        )
        .unwrap()
}

fn credential() -> SavedCredential {
    serde_json::from_value(json!({
        "id":"c", "name":"Login", "username":"obsolete", "password":"discard-me",
        "auth_source":"account", "account_id":"a", "password_prompt_regex":"Password:"
    }))
    .unwrap()
}

fn raw(store: &ConnectionStore) -> Value {
    store
        .read_json_table(CREDENTIALS_TABLE, &entity_key(CREDENTIAL_PREFIX, "c"))
        .unwrap()
        .unwrap()
}

fn credential_group(store: &ConnectionStore) -> SavedCredential {
    account(store);
    store
        .save_password(
            serde_json::from_value(
                json!({"id":"b", "name":"Second", "username":"bob", "password":"second-secret"}),
            )
            .unwrap(),
        )
        .unwrap();
    let mut entry = credential();
    entry.auth_source = CredentialAuthSource::AccountGroup;
    entry.account_ids = vec!["a".into(), "b".into(), "a".into()];
    entry
}

#[test]
fn credential_group_saves_atomically_and_converts_single_members_without_copying_secrets() {
    let dir = TestTempDir::new("nyaterm-credential-group-save");
    let store = ConnectionStore::open(dir.path()).unwrap();
    let group = credential_group(&store);
    store.save_credential(group).unwrap();
    let before = raw(&store);
    assert_eq!(before["auth_source"], "account_group");
    assert_eq!(before["account_ids"], json!(["a", "b"]));
    assert!(before.get("account_id").is_none());
    assert_eq!(before["username"], "");
    assert!(before["password"].is_null());
    assert!(matches!(
        store.load_decrypted_credential_by_id("c"),
        Err(StorageError::CredentialResolution(
            CredentialResolveError::AccountSelectionRequired
        ))
    ));

    let mut entry = store.list_credentials().unwrap().remove(0);
    entry.account_ids.push("missing-new-member".into());
    assert!(store.save_credential(entry).is_err());
    assert_eq!(raw(&store), before);
    let mut entry = store.list_credentials().unwrap().remove(0);
    entry.account_ids.clear();
    assert!(store.save_credential(entry).is_err());
    assert_eq!(raw(&store), before);

    store.delete_password("a").unwrap();
    let mut entry = store.list_credentials().unwrap().remove(0);
    entry.account_ids = vec!["a".into()];
    store.save_credential(entry).unwrap();
    assert_eq!(raw(&store)["auth_source"], "account");
    assert_eq!(raw(&store)["account_id"], "a");
    assert!(raw(&store).get("account_ids").is_none());
    assert!(matches!(
        store.load_decrypted_credential_by_id("c"),
        Err(StorageError::CredentialResolution(
            CredentialResolveError::MissingAccount
        ))
    ));

    account(&store);
    let mut entry = store.list_credentials().unwrap().remove(0);
    entry.auth_source = CredentialAuthSource::AccountGroup;
    entry.account_ids = vec!["a".into(), "b".into()];
    store.save_credential(entry).unwrap();
    let mut entry = store.list_credentials().unwrap().remove(0);
    entry.auth_source = CredentialAuthSource::Direct;
    store
        .save_credential_with_update(entry, PasswordUpdate::Keep)
        .unwrap();
    assert!(raw(&store).get("account_ids").is_none());
    assert!(raw(&store)["password"].is_null());
}

#[test]
fn credential_group_resolves_only_the_selected_member_and_rejects_removed_members() {
    use crate::storage::PASSWORD_PREFIX;
    use nyaterm_core::CredentialPromptKind;
    use nyaterm_core::models::credentials::CredentialCandidateKey;
    let dir = TestTempDir::new("nyaterm-credential-group-resolve");
    let store = ConnectionStore::open(dir.path()).unwrap();
    let group = credential_group(&store);
    store.save_credential(group).unwrap();
    let entry = store.list_credentials().unwrap().remove(0);
    let candidates = entry.prompt_candidates(&store.list_passwords().unwrap());
    let selected = &candidates[1];
    assert_eq!(
        store
            .resolve_credential_input(selected, CredentialPromptKind::Username)
            .unwrap()
            .as_deref(),
        Some("bob")
    );
    assert_eq!(
        store
            .resolve_credential_input(selected, CredentialPromptKind::Password)
            .unwrap()
            .as_deref(),
        Some("second-secret")
    );
    let forbidden = CredentialCandidateKey {
        credential_id: "c".into(),
        account_id: Some("outside".into()),
    };
    assert!(
        store
            .load_decrypted_credential_candidate(&forbidden)
            .is_err()
    );

    let key = entity_key(PASSWORD_PREFIX, "a");
    let mut broken: Value = store
        .read_json_table(CREDENTIALS_TABLE, &key)
        .unwrap()
        .unwrap();
    let mut ciphertext = broken["password"].as_str().unwrap().to_owned();
    ciphertext.pop();
    ciphertext.push('!');
    broken["password"] = ciphertext.into();
    let txn = store.db.begin_write().unwrap();
    write_json_in_txn(&txn, CREDENTIALS_TABLE, &key, &broken).unwrap();
    txn.commit().unwrap();
    assert!(
        store
            .load_decrypted_credential_candidate(&candidates[0].candidate_key())
            .is_err()
    );
    assert_eq!(
        store
            .resolve_credential_input(selected, CredentialPromptKind::Password)
            .unwrap()
            .as_deref(),
        Some("second-secret")
    );
    let mut changed = store.load_password_by_id("b").unwrap().unwrap();
    store
        .save_password_with_update(
            changed.clone(),
            PasswordUpdate::Replace("new-second".into()),
        )
        .unwrap();
    assert_eq!(
        store
            .resolve_credential_input(selected, CredentialPromptKind::Password)
            .unwrap()
            .as_deref(),
        Some("new-second")
    );
    changed.username = "changed-user".into();
    store
        .save_password_with_update(changed, PasswordUpdate::Remove)
        .unwrap();
    assert!(
        store
            .resolve_credential_input(selected, CredentialPromptKind::Password)
            .is_err()
    );
    let selected_now = entry
        .prompt_candidates(&store.list_passwords().unwrap())
        .remove(1);
    assert_eq!(
        store
            .resolve_credential_input(&selected_now, CredentialPromptKind::Username)
            .unwrap()
            .as_deref(),
        Some("changed-user")
    );
    assert!(
        store
            .resolve_credential_input(&selected_now, CredentialPromptKind::Password)
            .is_err()
    );
    let mut changed_group = entry;
    changed_group.account_ids = vec!["a".into()];
    store.save_credential(changed_group).unwrap();
    assert!(
        store
            .load_decrypted_credential_candidate(&selected.candidate_key())
            .is_err()
    );
}

#[test]
fn credential_group_backup_preserves_members_extensions_and_dangling_references() {
    let dir = TestTempDir::new("nyaterm-credential-group-backup");
    let store = ConnectionStore::open(dir.path().join("source")).unwrap();
    let group = credential_group(&store);
    store.save_credential(group).unwrap();
    let mut extended = raw(&store);
    extended["future_extension"] = json!({"keep":true});
    let txn = store.db.begin_write().unwrap();
    write_json_in_txn(
        &txn,
        CREDENTIALS_TABLE,
        &entity_key(CREDENTIAL_PREFIX, "c"),
        &extended,
    )
    .unwrap();
    txn.commit().unwrap();
    store.delete_password("a").unwrap();
    let mut group = store.list_credentials().unwrap().remove(0);
    group.name = "Edited group".into();
    store.save_credential(group).unwrap();
    assert_eq!(raw(&store)["future_extension"], json!({"keep":true}));
    let backup = dir.path().join("group.nya");
    store
        .export_encrypted_portable_snapshot_from_open_store(
            &backup,
            "fixture",
            "2.0.9",
            "backup-fixture",
        )
        .unwrap();
    let restored = ConnectionStore::open(dir.path().join("restored")).unwrap();
    assert!(
        restored
            .import_encrypted_portable_snapshot_into_open_store(&backup, "wrong")
            .is_err()
    );
    assert!(restored.list_credentials().unwrap().is_empty());
    restored
        .import_encrypted_portable_snapshot_into_open_store(&backup, "backup-fixture")
        .unwrap();
    assert_eq!(raw(&restored), raw(&store));
    let candidates = restored
        .list_credentials()
        .unwrap()
        .remove(0)
        .prompt_candidates(&restored.list_passwords().unwrap());
    assert!(!candidates[0].has_password);
    assert_eq!(
        restored
            .load_decrypted_credential_candidate(&candidates[1].candidate_key())
            .unwrap()
            .unwrap()
            .password
            .as_deref(),
        Some("second-secret")
    );
}

#[test]
fn credential_reference_follows_account_and_never_stores_a_secret_copy() {
    let dir = TestTempDir::new("nyaterm-credential-reference");
    let store = ConnectionStore::open(dir.path()).unwrap();
    account(&store);
    store.save_credential(credential()).unwrap();
    assert_eq!(raw(&store)["username"], "");
    assert!(raw(&store)["password"].is_null());
    let loaded = store.load_decrypted_credential_by_id("c").unwrap().unwrap();
    assert_eq!(loaded.username, "alice");
    assert_eq!(loaded.password.as_deref(), Some("original"));
    let mut changed = store.list_passwords().unwrap().remove(0);
    changed.username = "bob".into();
    store
        .save_password_with_update(changed, PasswordUpdate::Replace(" new secret \t".into()))
        .unwrap();
    let loaded = store.load_decrypted_credential_by_id("c").unwrap().unwrap();
    assert_eq!(loaded.username, "bob");
    assert_eq!(loaded.password.as_deref(), Some(" new secret \t"));
    assert!(raw(&store)["password"].is_null());
    store.delete_credential("c").unwrap();
    assert_eq!(
        store
            .load_decrypted_password_by_id("a")
            .unwrap()
            .unwrap()
            .password
            .as_deref(),
        Some(" new secret \t")
    );
}

#[test]
fn credential_reference_switches_discard_old_secrets_and_preserve_extensions() {
    let dir = TestTempDir::new("nyaterm-credential-reference-switch");
    let store = ConnectionStore::open(dir.path()).unwrap();
    account(&store);
    let mut direct = credential();
    direct.auth_source = CredentialAuthSource::Direct;
    store
        .save_credential_with_update(direct, PasswordUpdate::Replace(" independent \t".into()))
        .unwrap();
    assert!(raw(&store).get("account_id").is_none());
    assert_eq!(
        store
            .load_decrypted_credential_by_id("c")
            .unwrap()
            .unwrap()
            .password
            .as_deref(),
        Some(" independent \t")
    );
    let mut original = raw(&store);
    original["future_extension"] = json!({"keep":true});
    let txn = store.db.begin_write().unwrap();
    write_json_in_txn(
        &txn,
        CREDENTIALS_TABLE,
        &entity_key(CREDENTIAL_PREFIX, "c"),
        &original,
    )
    .unwrap();
    txn.commit().unwrap();
    store.save_credential(credential()).unwrap();
    assert!(raw(&store)["password"].is_null());
    assert_eq!(raw(&store)["future_extension"], json!({"keep":true}));
    let mut direct = store.list_credentials().unwrap().remove(0);
    direct.auth_source = CredentialAuthSource::Direct;
    store
        .save_credential_with_update(direct, PasswordUpdate::Keep)
        .unwrap();
    assert!(raw(&store)["password"].is_null());
    assert_eq!(raw(&store)["username"], "");
    assert!(raw(&store).get("account_id").is_none());
}

#[test]
fn credential_reference_missing_accounts_remain_repairable_without_fallback() {
    let dir = TestTempDir::new("nyaterm-credential-reference-missing");
    let store = ConnectionStore::open(dir.path()).unwrap();
    assert!(matches!(
        store.save_credential(credential()),
        Err(StorageError::CredentialResolution(
            CredentialResolveError::MissingAccount
        ))
    ));
    account(&store);
    store.save_credential(credential()).unwrap();
    store.delete_password("a").unwrap();
    let mut entry = store.list_credentials().unwrap().remove(0);
    entry.name = "Still editable".into();
    store.save_credential(entry).unwrap();
    assert_eq!(raw(&store)["account_id"], "a");
    assert!(matches!(
        store.load_decrypted_credential_by_id("c"),
        Err(StorageError::CredentialResolution(
            CredentialResolveError::MissingAccount
        ))
    ));
    account(&store);
    assert_eq!(
        store
            .load_decrypted_credential_by_id("c")
            .unwrap()
            .unwrap()
            .username,
        "alice"
    );
}

#[test]
fn credential_reference_backup_round_trip_and_fixed_sync_exclusion() {
    let dir = TestTempDir::new("nyaterm-credential-reference-backup");
    let store = ConnectionStore::open(dir.path().join("source")).unwrap();
    account(&store);
    store.save_credential(credential()).unwrap();
    let backup = dir.path().join("backup.nya");
    store
        .export_encrypted_portable_snapshot_from_open_store(
            &backup,
            "fixture",
            "2.0.9",
            "fixture-backup",
        )
        .unwrap();
    let restored = ConnectionStore::open(dir.path().join("restored")).unwrap();
    assert!(
        restored
            .import_encrypted_portable_snapshot_into_open_store(&backup, "wrong-password")
            .is_err()
    );
    assert!(restored.list_credentials().unwrap().is_empty());
    restored
        .import_encrypted_portable_snapshot_into_open_store(&backup, "fixture-backup")
        .unwrap();
    assert_eq!(raw(&restored)["account_id"], "a");
    assert!(raw(&restored)["password"].is_null());
    assert_eq!(
        restored
            .load_decrypted_credential_by_id("c")
            .unwrap()
            .unwrap()
            .password
            .as_deref(),
        Some("original")
    );
    let view = restored
        .load_v4_view("fixture", "fixture-sync", &FIXED_CLOUD_SYNC_SCOPE)
        .unwrap();
    assert!(
        view.projection
            .values
            .keys()
            .all(|key| !key.contains("credential") && !key.contains("password"))
    );
    restored.delete_password("a").unwrap();
    let backup = dir.path().join("missing.nya");
    restored
        .export_encrypted_portable_snapshot_from_open_store(
            &backup,
            "fixture",
            "2.0.9",
            "fixture-backup",
        )
        .unwrap();
    let missing = ConnectionStore::open(dir.path().join("missing")).unwrap();
    missing
        .import_encrypted_portable_snapshot_into_open_store(&backup, "fixture-backup")
        .unwrap();
    assert_eq!(raw(&missing)["account_id"], "a");
    assert!(matches!(
        missing.load_decrypted_credential_by_id("c"),
        Err(StorageError::CredentialResolution(
            CredentialResolveError::MissingAccount
        ))
    ));
}

#[test]
fn credential_reference_unknown_sources_refuse_lossy_edits() {
    let dir = TestTempDir::new("nyaterm-credential-reference-unknown");
    let store = ConnectionStore::open(dir.path()).unwrap();
    let original = json!({"id":"c", "name":"Future", "username":"", "auth_source":"future", "account_id":"a", "future_extension":true});
    let txn = store.db.begin_write().unwrap();
    write_json_in_txn(
        &txn,
        CREDENTIALS_TABLE,
        &entity_key(CREDENTIAL_PREFIX, "c"),
        &original,
    )
    .unwrap();
    txn.commit().unwrap();
    let mut entry = store.list_credentials().unwrap().remove(0);
    assert!(matches!(
        store.load_decrypted_credential_by_id("c"),
        Err(StorageError::CredentialResolution(
            CredentialResolveError::UnsupportedSource
        ))
    ));
    entry.auth_source = CredentialAuthSource::Direct;
    assert!(store.save_credential(entry).is_err());
    assert_eq!(raw(&store), original);
}

#[test]
fn credential_reference_revalidates_metadata_and_username_does_not_decrypt() {
    use crate::storage::PASSWORD_PREFIX;
    use nyaterm_core::CredentialPromptKind;
    let dir = TestTempDir::new("nyaterm-credential-reference-resolve");
    let store = ConnectionStore::open(dir.path()).unwrap();
    account(&store);
    store.save_credential(credential()).unwrap();
    let entry = store.list_credentials().unwrap().remove(0);
    let expected = entry.prompt_metadata(&store.list_passwords().unwrap());
    assert_eq!(
        store
            .resolve_credential_input(&expected, CredentialPromptKind::Username)
            .unwrap()
            .as_deref(),
        Some("alice")
    );
    let mut changed = store.list_passwords().unwrap().remove(0);
    changed.username = "bob".into();
    store
        .save_password_with_update(changed, PasswordUpdate::Keep)
        .unwrap();
    assert!(matches!(
        store.resolve_credential_input(&expected, CredentialPromptKind::Username),
        Err(StorageError::CredentialResolution(
            CredentialResolveError::Changed
        ))
    ));
    let expected = entry.prompt_metadata(&store.list_passwords().unwrap());
    let key = entity_key(PASSWORD_PREFIX, "a");
    let mut broken: Value = store
        .read_json_table(CREDENTIALS_TABLE, &key)
        .unwrap()
        .unwrap();
    let mut ciphertext = broken["password"].as_str().unwrap().to_owned();
    ciphertext.pop();
    ciphertext.push('!');
    broken["password"] = ciphertext.into();
    let txn = store.db.begin_write().unwrap();
    write_json_in_txn(&txn, CREDENTIALS_TABLE, &key, &broken).unwrap();
    txn.commit().unwrap();
    assert_eq!(
        store
            .resolve_credential_input(&expected, CredentialPromptKind::Username)
            .unwrap()
            .as_deref(),
        Some("bob")
    );
    assert!(
        store
            .resolve_credential_input(&expected, CredentialPromptKind::Password)
            .is_err()
    );
    let changed = store.list_passwords().unwrap().remove(0);
    store
        .save_password_with_update(changed, PasswordUpdate::Remove)
        .unwrap();
    let expected = entry.prompt_metadata(&store.list_passwords().unwrap());
    assert!(!expected.has_password);
    assert_eq!(
        store
            .resolve_credential_input(&expected, CredentialPromptKind::Username)
            .unwrap()
            .as_deref(),
        Some("bob")
    );
    assert!(matches!(
        store.resolve_credential_input(&expected, CredentialPromptKind::Password),
        Err(StorageError::CredentialResolution(
            CredentialResolveError::MissingPassword
        ))
    ));
}
