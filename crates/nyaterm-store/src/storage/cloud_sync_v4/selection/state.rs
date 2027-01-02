use std::collections::BTreeMap;

use nyaterm_core::sync_schema::keybindings::KeybindingPlatform;
use nyaterm_core::sync_schema::secrets::EncryptedSecretValue;
use nyaterm_core::sync_schema::selection::{CloudSyncCategory, CloudSyncSelection};
use nyaterm_core::sync_schema::{
    SyncFieldId, SyncProjection, SyncValues, encryption, project_entities,
};
use nyaterm_sync::application::SyncApplication;
use nyaterm_sync::engine::digest;
use redb::{ReadableTable, TableDefinition};
use serde_json::Value;
use uuid::Uuid;
use zeroize::Zeroizing;

use super::super::{
    ApplyPoint, EDITS, PROCESS_ACTOR, constrain_application, generation, invalid, reconstruct,
    secrets, write_sync_business,
};
use crate::storage::{ConnectionStore, StorageError};
use crate::sync_selection::{PreparedSelectedApply, SelectedReplica, SelectedView};

pub(in crate::storage) const RECORDS: TableDefinition<&str, &[u8]> =
    TableDefinition::new("sync_selection_v1");

pub(super) fn decode(
    destination: &str,
    password: &str,
    bytes: &[u8],
) -> Result<SelectedReplica, StorageError> {
    let plain = encryption::open(password, "local-replica", &binding(destination), bytes)?;
    let record: SelectedReplica = serde_json::from_slice(&plain)?;
    if record.schema != 1 || record.writer.is_nil() || record.next_sequence == 0 {
        return Err(invalid());
    }
    Ok(record)
}

pub(super) fn binding(destination: &str) -> String {
    format!("selection-v1/{destination}")
}

pub(in crate::storage::cloud_sync_v4) fn watermarks(
    txn: &redb::WriteTransaction,
    password: &str,
) -> Result<BTreeMap<String, u64>, StorageError> {
    let mut result = BTreeMap::<String, u64>::new();
    for row in txn.open_table(RECORDS)?.iter()? {
        let (key, bytes) = row?;
        let record = decode(key.value(), password, bytes.value())?;
        for category in CloudSyncCategory::ALL {
            let consumed = record.watermarks.get(category.key()).copied().unwrap_or(0);
            result
                .entry(category.key().into())
                .and_modify(|previous| *previous = (*previous).min(consumed))
                .or_insert(consumed);
        }
    }
    Ok(result)
}

impl ConnectionStore {
    pub fn has_selected_replicas(&self) -> Result<bool, StorageError> {
        let txn = self.db.begin_write()?;
        Ok(txn.open_table(RECORDS)?.iter()?.next().is_some())
    }
    pub fn build_selected_compatibility_snapshot(
        &self,
        values: &SyncValues,
        device_id: &str,
        app_version: &str,
    ) -> Result<nyaterm_core::RawPortableSnapshot, StorageError> {
        let source = self.v4_entities()?;
        let mut entities = source
            .iter()
            .map(|(key, raw)| Ok((key.clone(), serde_json::from_str::<Value>(raw)?)))
            .collect::<Result<BTreeMap<_, _>, StorageError>>()?;
        // Compatibility snapshots use the historical fixed entity set. The
        // monitoring collection remains in the regular V4 sync stream and in
        // full backups, but must not change this legacy wire contract.
        entities.remove("monitoring_dashboards");
        reconstruct(
            &mut entities,
            values,
            &nyaterm_core::sync_schema::FIXED_CLOUD_SYNC_SCOPE,
        )?;
        let mut snapshot = nyaterm_core::RawPortableSnapshot::sync(device_id, app_version);
        snapshot.entities = entities
            .into_iter()
            .map(|(key, value)| (key, value.to_string()))
            .collect();
        Ok(nyaterm_core::portable_snapshot::project_fixed_sync_snapshot(&snapshot)?)
    }
    pub fn load_selected_replica(
        &self,
        destination: &str,
        password: &str,
    ) -> Result<Option<(SelectedReplica, String)>, StorageError> {
        let txn = self.db.begin_write()?;
        let bytes = txn
            .open_table(RECORDS)?
            .get(destination)?
            .map(|raw| raw.value().to_vec());
        drop(txn);
        bytes
            .map(|bytes| Ok((decode(destination, password, &bytes)?, digest(&bytes))))
            .transpose()
    }

    pub fn persist_selected_replica(
        &self,
        destination: &str,
        password: &str,
        expected: Option<&str>,
        record: &SelectedReplica,
    ) -> Result<String, StorageError> {
        if record.schema != 1 {
            return Err(invalid());
        }
        let plain = Zeroizing::new(serde_json::to_vec(record)?);
        let bytes =
            encryption::seal_compressed(password, "local-replica", &binding(destination), &plain)?;
        let txn = self.db.begin_write()?;
        let actual = txn
            .open_table(RECORDS)?
            .get(destination)?
            .map(|raw| digest(raw.value()));
        if actual.as_deref() != expected {
            return Err(StorageError::CloudSyncLocalChanged);
        }
        txn.open_table(RECORDS)?
            .insert(destination, bytes.as_slice())?;
        txn.commit()?;
        Ok(digest(&bytes))
    }

    pub fn load_selected_view(
        &self,
        destination: &str,
        password: &str,
        selection: &CloudSyncSelection,
        platform: KeybindingPlatform,
    ) -> Result<SelectedView, StorageError> {
        let txn = self.db.begin_write()?;
        super::super::ensure_destination_active(&txn, destination)?;
        let before = generation(&txn)?;
        let bytes = txn
            .open_table(RECORDS)?
            .get(destination)?
            .map(|raw| raw.value().to_vec());
        drop(txn);
        let record_hash = bytes.as_deref().map(digest);
        let mut record = bytes
            .map(|bytes| decode(destination, password, &bytes))
            .transpose()?
            .unwrap_or_default();
        let owner = digest(
            format!(
                "{}:{}",
                PROCESS_ACTOR.get_or_init(Uuid::new_v4),
                self.db_path().display()
            )
            .as_bytes(),
        );
        if record.owner != owner {
            record.owner = owner;
            record.writer = Uuid::new_v4();
            record.next_sequence = 1;
        }
        let settings_hash = digest(self.load_settings_value()?.to_string().as_bytes());
        let (_, mut projection) =
            self.selected_source(password, selection, platform, &mut record.secret_objects)?;
        let txn = self.db.begin_write()?;
        if generation(&txn)? != before {
            return Err(StorageError::CloudSyncLocalChanged);
        }
        for row in txn.open_table(EDITS)?.iter()? {
            let (key, edited) = row?;
            let Some(mut field) = SyncFieldId::from_key(key.value()) else {
                return Err(invalid());
            };
            let Some(category) = CloudSyncCategory::for_kind(&field.resource.kind) else {
                continue;
            };
            if !selection.enabled(category)
                || edited.value() <= record.watermarks.get(category.key()).copied().unwrap_or(0)
            {
                continue;
            }
            if field.resource.kind == "keybinding" {
                field.resource.id = platform.qualify(&field.resource.id);
            }
            // An opaque/HOTP entry makes the OTP projection incomplete. A
            // journaled deletion whose database key is actually absent still
            // proves deletion of this one previously captured TOTP resource.
            // A TOTP converted to HOTP keeps its key and is never such evidence.
            if category == CloudSyncCategory::Totp
                && txn
                    .open_table(crate::storage::OTP_ACCOUNTS_TABLE)?
                    .get(
                        crate::storage::entity_key(crate::storage::OTP_PREFIX, &field.resource.id)
                            .as_str(),
                    )?
                    .is_none()
            {
                projection.mark_deleted(field.resource.clone());
            }
            projection.edited.insert(field);
        }
        let restore_receipt = txn
            .open_table(crate::storage::META_TABLE)?
            .get(format!("sync-restored/{destination}").as_str())?
            .map(|value| value.value().to_owned());
        Ok(SelectedView {
            restore_receipt,
            record,
            record_hash,
            generation: before,
            projection,
            settings_hash,
        })
    }

    fn selected_source(
        &self,
        password: &str,
        selection: &CloudSyncSelection,
        platform: KeybindingPlatform,
        objects: &mut BTreeMap<String, EncryptedSecretValue>,
    ) -> Result<(BTreeMap<String, String>, SyncProjection), StorageError> {
        let mut entities = self.v4_entities()?;
        entities.insert(secrets::SELECTION.into(), serde_json::to_string(selection)?);
        let mut projection =
            project_entities(&entities, &selection.scope()).map_err(|_| invalid())?;
        projection.complete.insert("connection_icon".into());
        if selection.scope().secrets {
            let secrets =
                secrets::attach_selected(self, &mut entities, password, objects, selection)?;
            projection.values.extend(secrets.values);
            projection.complete.extend(secrets.complete);
        }
        platform.qualify_projection(&mut projection);
        Ok((entities, projection))
    }

    pub fn inspect_selected_application(
        &self,
        prepared: &PreparedSelectedApply,
        password: &str,
    ) -> Result<SyncApplication, StorageError> {
        prepared.plan.validate().map_err(|_| invalid())?;
        let mut objects = prepared.local.secret_objects.clone();
        let (entities, projection) = self.selected_source(
            password,
            &prepared.plan.selection,
            prepared.plan.platform,
            &mut objects,
        )?;
        if projection.values != prepared.plan.expected_local.values {
            return Err(StorageError::CloudSyncLocalChanged);
        }
        let desired = prepared
            .plan
            .selection
            .overlay(&projection.values, &prepared.plan.effective);
        let application = constrain_application(
            &entities,
            &localize(&projection.values, prepared.plan.platform),
            &localize(&desired, prepared.plan.platform),
            &prepared.plan.selection.scope(),
            &BTreeMap::new(),
        )?;
        Ok(qualify_application(application, prepared.plan.platform))
    }

    pub fn apply_selected_plan(
        &self,
        prepared: PreparedSelectedApply,
        password: &str,
    ) -> Result<SelectedReplica, StorageError> {
        self.apply_selected_observed(prepared, password, |_| {})
    }

    pub fn apply_selected_plan_with_macros(
        &self,
        prepared: PreparedSelectedApply,
        password: &str,
        macros: Option<&nyaterm_sync::terminal_macros::MacroSyncPlan>,
    ) -> Result<SelectedReplica, StorageError> {
        self.apply_selected_and_macros_observed(prepared, password, macros, None, |_| {})
    }

    pub fn restore_selected_plan(
        &self,
        prepared: PreparedSelectedApply,
        password: &str,
        macros: Option<&nyaterm_sync::terminal_macros::MacroSyncPlan>,
        receipt: &str,
    ) -> Result<SelectedReplica, StorageError> {
        if prepared.expected_record.is_some()
            || !prepared.plan.conflicts.is_empty()
            || prepared
                .plan
                .categories
                .values()
                .any(|category| !category.expected_local.values.is_empty())
            || macros.is_some_and(|plan| {
                !plan.expected_catalog.macros.is_empty() || !plan.conflicts.is_empty()
            })
        {
            return Err(StorageError::CloudSyncLocalChanged);
        }
        self.apply_selected_and_macros_observed(prepared, password, macros, Some(receipt), |_| {})
    }

    fn apply_selected_observed(
        &self,
        prepared: PreparedSelectedApply,
        password: &str,
        observe: impl FnMut(ApplyPoint),
    ) -> Result<SelectedReplica, StorageError> {
        self.apply_selected_and_macros_observed(prepared, password, None, None, observe)
    }

    fn apply_selected_and_macros_observed(
        &self,
        mut prepared: PreparedSelectedApply,
        password: &str,
        macros: Option<&nyaterm_sync::terminal_macros::MacroSyncPlan>,
        receipt: Option<&str>,
        mut observe: impl FnMut(ApplyPoint),
    ) -> Result<SelectedReplica, StorageError> {
        prepared.plan.validate().map_err(|_| invalid())?;
        let current = self.load_selected_view(
            &prepared.destination,
            password,
            &prepared.plan.selection,
            prepared.plan.platform,
        )?;
        if current.generation != prepared.generation
            || current.record_hash != prepared.expected_record
            || current.settings_hash != prepared.settings_hash
            || current.projection != prepared.plan.expected_local
            || self.load_cloud_sync_settings()?.selection != prepared.plan.selection
        {
            return Err(StorageError::CloudSyncLocalChanged);
        }
        let scope = prepared.plan.selection.scope();
        let (snapshot, projection) = self.selected_source(
            password,
            &prepared.plan.selection,
            prepared.plan.platform,
            &mut prepared.local.secret_objects,
        )?;
        let desired = prepared
            .plan
            .selection
            .overlay(&projection.values, &prepared.plan.effective);
        let application = constrain_application(
            &snapshot,
            &localize(&projection.values, prepared.plan.platform),
            &localize(&desired, prepared.plan.platform),
            &scope,
            &BTreeMap::new(),
        )?;
        let mut entities = snapshot
            .iter()
            .map(|(key, raw)| Ok((key.clone(), serde_json::from_str::<Value>(raw)?)))
            .collect::<Result<BTreeMap<_, _>, StorageError>>()?;
        reconstruct(&mut entities, &application.effective, &scope)?;
        let txn = self.db.begin_write()?;
        let actual = txn
            .open_table(RECORDS)?
            .get(prepared.destination.as_str())?
            .map(|raw| digest(raw.value()));
        if generation(&txn)? != prepared.generation || actual != prepared.expected_record {
            return Err(StorageError::CloudSyncLocalChanged);
        }
        observe(ApplyPoint::Locked);
        if let Some(plan) = macros {
            self.write_macro_sync_plan(&txn, &prepared.destination, password, plan)?;
        }
        let effective = write_sync_business(
            &txn,
            &snapshot,
            &mut entities,
            &scope,
            &application,
            &mut observe,
        )?;
        let mut effective = SyncProjection {
            values: effective,
            ..Default::default()
        };
        prepared.plan.platform.qualify_projection(&mut effective);
        prepared.local.state = prepared
            .local
            .state
            .applied(&prepared.plan, &effective.values);
        let applied_generation = generation(&txn)?;
        for category in CloudSyncCategory::ALL {
            if prepared.plan.selection.enabled(category) {
                prepared
                    .local
                    .watermarks
                    .insert(category.key().into(), applied_generation);
            }
        }
        prepared.local.deferred = qualify_application(application, prepared.plan.platform).deferred;
        prepared.local.migration_complete = true;
        let plain = Zeroizing::new(serde_json::to_vec(&prepared.local)?);
        let bytes = encryption::seal_compressed(
            password,
            "local-replica",
            &binding(&prepared.destination),
            &plain,
        )?;
        txn.open_table(RECORDS)?
            .insert(prepared.destination.as_str(), bytes.as_slice())?;
        let key = format!("sync-restored/{}", prepared.destination);
        let mut meta = txn.open_table(crate::storage::META_TABLE)?;
        if let Some(receipt) = receipt {
            meta.insert(key.as_str(), receipt)?;
        } else {
            meta.remove(key.as_str())?;
        }
        drop(meta);
        purge_edits(&txn, password)?;
        observe(ApplyPoint::Replica);
        txn.commit()?;
        observe(ApplyPoint::Committed);
        if scope.secrets {
            crate::storage::vault::bump_ssh_key_revision();
            self.invalidate_credential_inputs();
        }
        Ok(prepared.local)
    }
}

fn purge_edits(txn: &redb::WriteTransaction, password: &str) -> Result<(), StorageError> {
    let old_cap = super::super::visit_local_replicas(txn, password, None, |_, _, _| Ok(()))?;
    if old_cap.is_none()
        && txn
            .open_table(super::super::REPLICAS)?
            .iter()?
            .next()
            .is_some()
    {
        return Ok(());
    }
    let Ok(watermarks) = watermarks(txn, password) else {
        return Ok(());
    };
    let mut consumed = Vec::new();
    for row in txn.open_table(EDITS)?.iter()? {
        let (key, edited) = row?;
        let Some(category) = SyncFieldId::from_key(key.value())
            .and_then(|field| CloudSyncCategory::for_kind(&field.resource.kind))
        else {
            continue;
        };
        if edited.value() <= watermarks.get(category.key()).copied().unwrap_or(0)
            && old_cap.is_none_or(|cap| edited.value() <= cap)
        {
            consumed.push(key.value().to_owned());
        }
    }
    for key in consumed {
        txn.open_table(EDITS)?.remove(key.as_str())?;
    }
    Ok(())
}

fn localize(values: &SyncValues, platform: KeybindingPlatform) -> SyncValues {
    values
        .iter()
        .filter_map(|(key, value)| {
            let mut field = SyncFieldId::from_key(key)?;
            if field.resource.kind == "keybinding" {
                field.resource.id = platform.action(&field.resource.id)?.into();
            }
            Some((field.key(), value.clone()))
        })
        .collect()
}

fn qualify_application(
    mut application: SyncApplication,
    platform: KeybindingPlatform,
) -> SyncApplication {
    let mut projection = SyncProjection {
        values: application.effective,
        ..Default::default()
    };
    platform.qualify_projection(&mut projection);
    application.effective = projection.values;
    for field in &mut application.deferred {
        if field.resource.kind == "keybinding" {
            field.resource.id = platform.qualify(&field.resource.id);
        }
    }
    application
}

#[cfg(test)]
mod tests {
    use super::super::super::ApplyPoint;
    use crate::sync_selection::PreparedSelectedApply;
    use crate::{ConnectionStore, StorageError};
    use nyaterm_core::sync_schema::keybindings::KeybindingPlatform;
    use nyaterm_core::sync_schema::selection::{CloudSyncCategory, CloudSyncSelection};
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_sync::selection::SelectionState;
    use redb::ReadableTable;
    use serde_json::json;
    use std::collections::HashMap;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    fn selection() -> CloudSyncSelection {
        let mut policy = CloudSyncSelection::only(CloudSyncCategory::Credentials);
        policy.set(CloudSyncCategory::Connections, true);
        policy
    }

    fn configure(store: &ConnectionStore) {
        store.save_master_password(Some("password")).unwrap();
        let mut settings = store.load_cloud_sync_settings().unwrap();
        settings.selection = selection();
        store.save_cloud_sync_settings(settings).unwrap();
    }

    fn incoming(
        source: &ConnectionStore,
        target: &ConnectionStore,
        policy: CloudSyncSelection,
    ) -> PreparedSelectedApply {
        let source = source
            .project_selected_sync("password", &policy, KeybindingPlatform::Linux, 0)
            .unwrap();
        let empty = SelectionState::default();
        let source_plan = empty
            .prepare(
                policy.clone(),
                source.projection,
                &[],
                &[],
                KeybindingPlatform::Linux,
            )
            .unwrap();
        let source_state = empty.applied(&source_plan, &source_plan.effective);
        let mut view = target
            .load_selected_view("target", "password", &policy, KeybindingPlatform::Linux)
            .unwrap();
        let plan = view
            .record
            .state
            .prepare(
                policy,
                view.projection,
                &[source_state.publication(false).unwrap()],
                &[source_state.publication(true).unwrap()],
                KeybindingPlatform::Linux,
            )
            .unwrap();
        view.record.secret_objects.extend(source.secret_objects);
        PreparedSelectedApply {
            destination: "target".into(),
            expected_record: view.record_hash,
            generation: view.generation,
            settings_hash: view.settings_hash,
            local: view.record,
            plan,
        }
    }

    #[test]
    fn custom_and_disabled_keybindings_survive_backup_and_selected_cloud_sync() {
        let dir = TestTempDir::new("nyaterm-keybinding-round-trip");
        let source = ConnectionStore::open(dir.join("source")).unwrap();
        let target = ConnectionStore::open(dir.join("target")).unwrap();
        let bindings = HashMap::from([
            ("terminal.copy".to_string(), String::new()),
            (
                "terminal.paste".to_string(),
                "ctrl+shift+v,shift+insert,ctrl+v".to_string(),
            ),
        ]);
        source.save_keybindings(&bindings).unwrap();

        let backup = dir.join("shortcuts.nya");
        source
            .export_encrypted_portable_snapshot_from_open_store(
                &backup, "source", "fixture", "password",
            )
            .unwrap();
        let restored = ConnectionStore::open(dir.join("restored")).unwrap();
        restored
            .import_encrypted_portable_snapshot_into_open_store(&backup, "password")
            .unwrap();
        assert_eq!(
            restored.load_app_settings_summary().unwrap().keybindings,
            bindings
        );

        let policy = CloudSyncSelection::only(CloudSyncCategory::Keybindings);
        let mut settings = target.load_cloud_sync_settings().unwrap();
        settings.selection = policy.clone();
        target.save_cloud_sync_settings(settings).unwrap();
        target
            .apply_selected_plan(incoming(&restored, &target, policy), "password")
            .unwrap();
        assert_eq!(
            target.load_app_settings_summary().unwrap().keybindings,
            bindings
        );
    }

    #[test]
    fn selected_business_and_causal_state_commit_together_and_survive_restart() {
        let source_dir = TestTempDir::new("nyaterm-selected-atomic-source");
        let target_dir = TestTempDir::new("nyaterm-selected-atomic-target");
        let source = ConnectionStore::open(source_dir.path()).unwrap();
        let target = ConnectionStore::open(target_dir.path()).unwrap();
        configure(&source);
        configure(&target);
        source
            .save_password(
                serde_json::from_value(
                    json!({"id":"account", "name":"Account", "password":"fixture-password"}),
                )
                .unwrap(),
            )
            .unwrap();
        source.save_connection(&serde_json::from_value(json!({"id":"server", "name":"Remote", "type":"ssh", "host":"example.test", "port":22, "username":"root"})).unwrap()).unwrap();
        for point in [
            ApplyPoint::Connections,
            ApplyPoint::Settings,
            ApplyPoint::Replica,
        ] {
            let prepared = incoming(&source, &target, selection());
            assert!(
                catch_unwind(AssertUnwindSafe(|| target.apply_selected_observed(
                    prepared,
                    "password",
                    |actual| {
                        if actual == point {
                            panic!("injected transaction interruption");
                        }
                    }
                )))
                .is_err()
            );
            assert!(target.get_connection("server").unwrap().is_none());
            assert!(
                target
                    .load_selected_replica("target", "password")
                    .unwrap()
                    .is_none()
            );
        }
        let prepared = incoming(&source, &target, selection());
        let record = target.apply_selected_plan(prepared, "password").unwrap();
        assert!(record.migration_complete);
        assert!(record.deferred.is_empty());
        assert_eq!(
            target.get_connection("server").unwrap().unwrap().name,
            "Remote"
        );
        let before = target
            .project_selected_sync("password", &selection(), KeybindingPlatform::Linux, 0)
            .unwrap();
        assert!(
            before
                .secret_objects
                .values()
                .any(|object| object.reference.resource.id == "account")
        );
        drop(target);
        let target = ConnectionStore::open(target_dir.path()).unwrap();
        let (restored, _) = target
            .load_selected_replica("target", "password")
            .unwrap()
            .unwrap();
        assert!(restored.state == record.state);
        assert!(
            target
                .load_selected_replica("target", "wrong-password")
                .is_err()
        );
        let after = target
            .project_selected_sync("password", &selection(), KeybindingPlatform::Linux, 0)
            .unwrap();
        assert!(before.projection.values == after.projection.values);
    }

    #[test]
    fn saving_a_new_selection_invalidates_a_prepared_apply() {
        let dir = TestTempDir::new("nyaterm-selected-stale-plan");
        let store = ConnectionStore::open(dir.path()).unwrap();
        configure(&store);
        let prepared = incoming(&store, &store, selection());
        let mut settings = store.load_cloud_sync_settings().unwrap();
        settings
            .selection
            .set(CloudSyncCategory::Credentials, false);
        store.save_cloud_sync_settings(settings).unwrap();
        assert!(matches!(
            store.apply_selected_plan(prepared, "password"),
            Err(StorageError::CloudSyncLocalChanged)
        ));
        assert!(
            store
                .load_selected_replica("target", "password")
                .unwrap()
                .is_none()
        );
    }
    #[test]
    fn deleting_totp_with_hotp_present_publishes_only_the_explicit_totp_deletion() {
        let dir = TestTempDir::new("nyaterm-selected-totp-delete");
        let store = ConnectionStore::open(dir.path()).unwrap();
        store.save_master_password(Some("password")).unwrap();
        let selection = CloudSyncSelection::only(CloudSyncCategory::Totp);
        let mut settings = store.load_cloud_sync_settings().unwrap();
        settings.selection = selection.clone();
        store.save_cloud_sync_settings(settings).unwrap();
        store
            .save_otp_entry(
                serde_json::from_value(
                    json!({"id":"totp", "otp_type":"totp", "secret":"JBSWY3DPEHPK3PXP"}),
                )
                .unwrap(),
            )
            .unwrap();
        let txn = store.db.begin_write().unwrap();
        crate::storage::write_json_in_txn(&txn, crate::storage::OTP_ACCOUNTS_TABLE, "otp_accounts/hotp",
            &json!({"id":"hotp", "otp_type":"hotp", "secret":"opaque-invalid-ciphertext", "counter":37})).unwrap();
        txn.commit().unwrap();
        fn capture(
            store: &ConnectionStore,
            selection: &CloudSyncSelection,
        ) -> PreparedSelectedApply {
            let view = store
                .load_selected_view(
                    "totp-space",
                    "password",
                    selection,
                    KeybindingPlatform::Linux,
                )
                .unwrap();
            let plan = view
                .record
                .state
                .prepare(
                    selection.clone(),
                    view.projection,
                    &[],
                    &[],
                    KeybindingPlatform::Linux,
                )
                .unwrap();
            PreparedSelectedApply {
                destination: "totp-space".into(),
                expected_record: view.record_hash,
                generation: view.generation,
                settings_hash: view.settings_hash,
                local: view.record,
                plan,
            }
        }
        store
            .apply_selected_plan(capture(&store, &selection), "password")
            .unwrap();
        store.delete_otp_entry("totp").unwrap();
        let deletion = capture(&store, &selection);
        assert!(!deletion.plan.expected_local.complete.contains("otp"));
        assert!(
            deletion
                .plan
                .effective
                .keys()
                .filter_map(|key| nyaterm_core::sync_schema::SyncFieldId::from_key(key))
                .all(|field| field.resource.kind != "otp")
        );
        store.apply_selected_plan(deletion, "password").unwrap();
        let txn = store.db.begin_write().unwrap();
        let table = txn.open_table(crate::storage::OTP_ACCOUNTS_TABLE).unwrap();
        let hotp: serde_json::Value =
            serde_json::from_slice(table.get("otp_accounts/hotp").unwrap().unwrap().value())
                .unwrap();
        assert_eq!(hotp["counter"], 37);
        assert_eq!(hotp["secret"], "opaque-invalid-ciphertext");
        assert!(table.get("otp_accounts/totp").unwrap().is_none());
    }
}
