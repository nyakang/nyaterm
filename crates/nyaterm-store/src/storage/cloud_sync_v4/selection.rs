mod rotation;
mod state;
pub(in crate::storage) use state::RECORDS;
use std::collections::BTreeMap;

use nyaterm_core::sync_schema::keybindings::KeybindingPlatform;
use nyaterm_core::sync_schema::selection::CloudSyncSelection;
use nyaterm_core::sync_schema::{SyncFieldId, project_entities};
use serde_json::Value;

use crate::storage::{ConnectionStore, StorageError};
use crate::sync_selection::SelectedSyncProjection;

use super::{EDITS, generation, invalid, secrets};
use redb::ReadableTable;

impl ConnectionStore {
    /// Read selected vaults only. The generation fence covers ordinary records,
    /// vault values and the edit journal as one observation without holding a
    /// write transaction during password derivation.
    pub fn project_selected_sync(
        &self,
        password: &str,
        selection: &CloudSyncSelection,
        platform: KeybindingPlatform,
        since_generation: u64,
    ) -> Result<SelectedSyncProjection, StorageError> {
        let txn = self.db.begin_write()?;
        let before = generation(&txn)?;
        drop(txn);
        let mut entities = self.v4_entities()?;
        let scope = selection.scope();
        let mut projection = project_entities(&entities, &scope).map_err(|_| invalid())?;
        projection.complete.insert("connection_icon".into());
        let mut secret_objects = BTreeMap::new();
        if scope.secrets {
            let secrets = secrets::attach_selected(
                self,
                &mut entities,
                password,
                &mut secret_objects,
                selection,
            )?;
            projection.values.extend(secrets.values);
            projection.complete.extend(secrets.complete);
        }
        let txn = self.db.begin_write()?;
        if before != generation(&txn)? {
            return Err(StorageError::CloudSyncLocalChanged);
        }
        for row in txn.open_table(EDITS)?.iter()? {
            let (field, edited_at) = row?;
            if edited_at.value() > since_generation {
                let field = SyncFieldId::from_key(field.value()).ok_or_else(invalid)?;
                if selection.includes(&field.resource.kind) {
                    projection.edited.insert(field);
                }
            }
        }
        selection.filter_projection(&mut projection);
        platform.qualify_projection(&mut projection);
        Ok(SelectedSyncProjection {
            generation: before,
            projection,
            secret_objects,
        })
    }
}

pub(super) fn excludes_inline_credentials(
    entities: &BTreeMap<String, Value>,
) -> Result<bool, StorageError> {
    Ok(entities
        .get(secrets::SELECTION)
        .cloned()
        .map(serde_json::from_value::<CloudSyncSelection>)
        .transpose()?
        .is_some_and(|selection| !selection.includes("inline_secret")))
}

#[cfg(test)]
mod tests {
    use crate::storage::{
        CREDENTIALS_TABLE, ConnectionStore, OTP_ACCOUNTS_TABLE, OTP_PREFIX, PASSWORD_PREFIX,
        SSH_KEY_PREFIX, entity_key, write_json_in_txn,
    };
    use nyaterm_core::sync_schema::keybindings::KeybindingPlatform;
    use nyaterm_core::sync_schema::secrets::SecretValueCodec;
    use nyaterm_core::sync_schema::selection::{CloudSyncCategory, CloudSyncSelection};
    use nyaterm_core::test_support::TestTempDir;
    use serde_json::json;

    #[test]
    fn totp_projection_does_not_decrypt_disabled_vaults_or_hotp() {
        let dir = TestTempDir::new("nyaterm-selected-sync-secret-isolation");
        let store = ConnectionStore::open(dir.path()).unwrap();
        store.save_master_password(Some("password")).unwrap();
        store
            .save_otp_entry(
                serde_json::from_value(
                    json!({"id":"totp", "otp_type":"totp", "secret":"JBSWY3DPEHPK3PXP"}),
                )
                .unwrap(),
            )
            .unwrap();
        // These ciphertexts deliberately cannot be decrypted. An accidental
        // read of any excluded secret would make the selected projection fail.
        let txn = store.db.begin_write().unwrap();
        write_json_in_txn(
            &txn,
            CREDENTIALS_TABLE,
            &entity_key(PASSWORD_PREFIX, "excluded"),
            &json!({"id":"excluded", "name":"Excluded", "password":"broken"}),
        )
        .unwrap();
        write_json_in_txn(
            &txn,
            CREDENTIALS_TABLE,
            &entity_key(SSH_KEY_PREFIX, "excluded"),
            &json!({"id":"excluded", "name":"Excluded", "key":"broken"}),
        )
        .unwrap();
        write_json_in_txn(
            &txn,
            OTP_ACCOUNTS_TABLE,
            &entity_key(OTP_PREFIX, "hotp"),
            &json!({"id":"hotp", "otp_type":"hotp", "secret":"broken", "counter":37}),
        )
        .unwrap();
        txn.commit().unwrap();
        let selection = CloudSyncSelection::only(CloudSyncCategory::Totp);
        let view = store
            .project_selected_sync("password", &selection, KeybindingPlatform::Linux, 0)
            .unwrap();
        assert_eq!(view.secret_objects.len(), 1);
        assert!(!view.projection.complete.contains("otp"));
        let object = view.secret_objects.values().next().unwrap();
        assert_eq!(object.reference.resource.kind, "otp");
        assert_eq!(object.reference.resource.id, "totp");
        let codec = SecretValueCodec::new("password").unwrap();
        assert_eq!(
            codec
                .open(&object.reference, object)
                .unwrap()
                .decode()
                .unwrap()["otp_type"],
            "totp"
        );
        assert!(
            SecretValueCodec::new("wrong")
                .unwrap()
                .open(&object.reference, object)
                .is_err()
        );
    }

    #[test]
    fn category_settings_survive_store_round_trip_without_enabling_legacy_secret_scope() {
        let dir = TestTempDir::new("nyaterm-selected-sync-settings");
        let store = ConnectionStore::open(dir.path()).unwrap();
        let mut settings: nyaterm_core::CloudSyncSettings = serde_json::from_value(json!({
            "v4_scope": {"secrets":true, "ai":true, "keybindings":true},
            "selection": {"notes":false, "future_category":true}
        }))
        .unwrap();
        assert!(!settings.selection.includes("password"));
        settings.selection.set(CloudSyncCategory::Totp, true);
        store.save_cloud_sync_settings(settings.clone()).unwrap();
        drop(store);
        let reopened = ConnectionStore::open(dir.path()).unwrap();
        let restored = reopened.load_cloud_sync_settings().unwrap();
        assert_eq!(restored.selection, settings.selection);
        assert!(restored.v4_scope.secrets);
        assert!(!restored.selection.includes("password"));
        assert!(!restored.selection.includes("note"));
        assert!(restored.selection.includes("otp"));
        assert_eq!(
            serde_json::to_value(restored.selection).unwrap()["future_category"],
            true
        );
    }
}
