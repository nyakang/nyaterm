use super::super::{REPLICAS, generation, invalid};
use super::state::{RECORDS, binding, decode};
use crate::storage::{
    ConnectionStore, LEGACY_TEXT_MASTER_KEY, META_MASTER_KEY, META_TABLE, SETTINGS_DEFAULT,
    SETTINGS_TABLE, StorageError, TEXT_DOCS_TABLE, set_nested_json_value, write_json_in_txn,
};
use crate::sync_selection::{
    PreparedSelectedApply, SelectedPublication, SelectedRotationPublication,
};
use crate::sync_v4::LocalReplica;
use nyaterm_core::CredentialCrypto;
use nyaterm_core::sync_schema::selection::CloudSyncSelection;
use nyaterm_core::sync_schema::{FIXED_CLOUD_SYNC_SCOPE, encryption, secrets::SecretValueCodec};
use nyaterm_sync::engine::{SyncReplica, digest};
use nyaterm_sync::extensions::ExtensionPublication;
use nyaterm_sync::protocol::{PendingPublication, PublishedReplica};
use redb::{ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use uuid::Uuid;
use zeroize::Zeroizing;

const ROTATIONS: TableDefinition<&str, &[u8]> = TableDefinition::new("sync_selection_rotations_v1");
const PENDING: &str = "pending";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stage {
    schema: u32,
    source: String,
    generation: u64,
    settings_hash: String,
    old_replicas: BTreeMap<String, String>,
    selected_replicas: BTreeMap<String, String>,
    old_replacements: BTreeMap<String, Vec<u8>>,
    selected_replacements: BTreeMap<String, Vec<u8>>,
    settings: Value,
    master_key: Option<String>,
    proof: Vec<u8>,
    remote_root: String,
    publications: Vec<SelectedPublication>,
    compatibility: nyaterm_core::RawPortableSnapshot,
}

fn hashes(
    txn: &redb::WriteTransaction,
    table: TableDefinition<&str, &[u8]>,
) -> Result<BTreeMap<String, String>, StorageError> {
    txn.open_table(table)?
        .iter()?
        .map(|row| {
            let (key, bytes) = row?;
            Ok((key.value().into(), digest(bytes.value())))
        })
        .collect()
}

fn settings_hash(txn: &redb::WriteTransaction) -> Result<String, StorageError> {
    Ok(txn
        .open_table(SETTINGS_TABLE)?
        .get(SETTINGS_DEFAULT)?
        .map(|raw| digest(raw.value()))
        .unwrap_or_default())
}

fn matches(txn: &redb::WriteTransaction, stage: &Stage) -> Result<bool, StorageError> {
    Ok(stage.schema == 1
        && generation(txn)? == stage.generation
        && settings_hash(txn)? == stage.settings_hash
        && hashes(txn, REPLICAS)? == stage.old_replicas
        && hashes(txn, RECORDS)? == stage.selected_replicas)
}

impl ConnectionStore {
    pub fn load_selected_password_rotation(
        &self,
        source: &str,
        next_password: &str,
    ) -> Result<Option<SelectedRotationPublication>, StorageError> {
        let password = self
            .load_cloud_sync_master_password()?
            .ok_or_else(invalid)?;
        let txn = self.db.begin_write()?;
        let bytes = txn
            .open_table(ROTATIONS)?
            .get(PENDING)?
            .map(|raw| raw.value().to_vec());
        let Some(bytes) = bytes else {
            return Ok(None);
        };
        let plain = encryption::open(
            password.expose_secret(),
            "selected-password-rotation",
            PENDING,
            &bytes,
        )?;
        let stage: Stage = serde_json::from_slice(&plain)?;
        if stage.source != source
            || !matches(&txn, &stage)?
            || encryption::open(
                next_password,
                "selected-rotation-proof",
                source,
                &stage.proof,
            )
            .is_err()
        {
            return Ok(None);
        }
        for ticket in &stage.publications {
            if !ticket.pending.id.verifies(&ticket.pending.bytes) {
                return Err(invalid());
            }
            if ticket.extensions {
                ExtensionPublication::open(
                    &ticket.pending.id,
                    &ticket.pending.bytes,
                    next_password,
                )
                .map_err(|_| invalid())?;
            } else {
                let plain = encryption::open(
                    next_password,
                    "publication",
                    &format!(
                        "{}/{}",
                        ticket.pending.id.writer, ticket.pending.id.sequence
                    ),
                    &ticket.pending.bytes,
                )?;
                let publication: PublishedReplica = serde_json::from_slice(&plain)?;
                publication.validate_fixed().map_err(|_| invalid())?;
            }
        }
        Ok(Some(SelectedRotationPublication {
            ticket: digest(&bytes),
            remote_root: stage.remote_root,
            publications: stage.publications,
            compatibility: stage.compatibility,
        }))
    }

    pub fn stage_selected_password_rotation(
        &self,
        source: PreparedSelectedApply,
        next_password: &str,
        target: &str,
        remote_root: &str,
    ) -> Result<SelectedRotationPublication, StorageError> {
        let password = self
            .load_cloud_sync_master_password()?
            .ok_or_else(invalid)?;
        if next_password.trim().is_empty()
            || next_password == password.expose_secret()
            || source.destination == target
            || !source.local.migration_complete
        {
            return Err(invalid());
        }
        source.plan.validate().map_err(|_| invalid())?;
        let view = self.load_selected_view(
            &source.destination,
            password.expose_secret(),
            &source.plan.selection,
            source.plan.platform,
        )?;
        if view.generation != source.generation
            || view.record_hash != source.expected_record
            || view.settings_hash != source.settings_hash
            || view.projection != source.plan.expected_local
        {
            return Err(StorageError::CloudSyncLocalChanged);
        }
        let codec = SecretValueCodec::new(password.expose_secret())?;
        let mut record = source.local;
        record.state = record
            .state
            .applied(&source.plan, &source.plan.expected_local.values);
        for object in record.secret_objects.values_mut() {
            *object = codec.rewrap(object, next_password)?;
        }
        record.writer = Uuid::new_v4();
        record.next_sequence = 3;
        record.owner.clear();
        record.pending.clear();
        record.legacy_inputs.clear();
        record.legacy_clocks.clear();
        record.published = record.state.clone();
        let basic = record.state.publication(false).map_err(|_| invalid())?;
        let extended = record.state.publication(true).map_err(|_| invalid())?;
        let publication =
            PublishedReplica::fixed(record.writer, 1, &basic).map_err(|_| invalid())?;
        let plain = Zeroizing::new(serde_json::to_vec(&publication)?);
        let bytes = encryption::seal(
            next_password,
            "publication",
            &format!("{}/1", record.writer),
            &plain,
        )?;
        let mut publications = vec![SelectedPublication {
            extensions: false,
            selection: CloudSyncSelection::all(),
            pending: PendingPublication::new(record.writer, 1, bytes, digest(&basic.document))
                .ok_or_else(invalid)?,
            state: record.state.clone(),
        }];
        if !extended.values.is_empty() {
            let pending = ExtensionPublication {
                schema: 1,
                writer: record.writer,
                sequence: 2,
                replica: extended,
                secret_objects: record.secret_objects.clone(),
            }
            .reserve(next_password)
            .map_err(|_| invalid())?;
            publications.push(SelectedPublication {
                extensions: true,
                selection: CloudSyncSelection::all(),
                pending,
                state: record.state.clone(),
            });
        }
        let basic = SyncReplica::load(&basic, Uuid::nil()).map_err(|_| invalid())?;
        if !basic.conflicts().map_err(|_| invalid())?.is_empty() {
            return Err(invalid());
        }
        let values = basic
            .materialize(&Default::default(), &FIXED_CLOUD_SYNC_SCOPE)
            .map_err(|_| invalid())?;
        let cloud_state = self.load_cloud_sync_state()?;
        let compatibility = self.build_selected_compatibility_snapshot(
            &values,
            &cloud_state.device_id,
            env!("CARGO_PKG_VERSION"),
        )?;
        let mut settings = self.load_settings_value()?;
        let bootstrap = CredentialCrypto::new(self.portable_key_path.clone(), None);
        set_nested_json_value(
            &mut settings,
            &["cloud_sync", "remote_root"],
            Value::String(remote_root.into()),
        );
        set_nested_json_value(
            &mut settings,
            &["security", "master_password"],
            Value::String(bootstrap.encrypt_settings_secret(next_password)?),
        );
        let master_key = self
            .load_master_key_token()?
            .map(|token| {
                CredentialCrypto::new(self.portable_key_path.clone(), Some(password.clone()))
                    .rewrap_master_key_token(&token, Some(next_password))
            })
            .transpose()?;
        let txn = self.db.begin_write()?;
        if generation(&txn)? != source.generation
            || txn
                .open_table(RECORDS)?
                .get(source.destination.as_str())?
                .map(|raw| digest(raw.value()))
                != source.expected_record
            || txn.open_table(RECORDS)?.get(target)?.is_some()
        {
            return Err(StorageError::CloudSyncLocalChanged);
        }
        let old_replicas = hashes(&txn, REPLICAS)?;
        let selected_replicas = hashes(&txn, RECORDS)?;
        let mut old_replacements = BTreeMap::new();
        for row in txn.open_table(REPLICAS)?.iter()? {
            let (key, raw) = row?;
            let plain = encryption::open(
                password.expose_secret(),
                "local-replica",
                key.value(),
                raw.value(),
            )?;
            let mut archived: LocalReplica = serde_json::from_slice(&plain)?;
            for object in archived.secret_objects.values_mut() {
                *object = codec.rewrap(object, next_password)?;
            }
            let plain = Zeroizing::new(serde_json::to_vec(&archived)?);
            old_replacements.insert(
                key.value().to_owned(),
                encryption::seal_compressed(next_password, "local-replica", key.value(), &plain)?,
            );
        }
        let mut selected_replacements = BTreeMap::new();
        for row in txn.open_table(RECORDS)?.iter()? {
            let (key, raw) = row?;
            let mut archived = decode(key.value(), password.expose_secret(), raw.value())?;
            for object in archived.secret_objects.values_mut() {
                *object = codec.rewrap(object, next_password)?;
            }
            let plain = Zeroizing::new(serde_json::to_vec(&archived)?);
            selected_replacements.insert(
                key.value().to_owned(),
                encryption::seal_compressed(
                    next_password,
                    "local-replica",
                    &binding(key.value()),
                    &plain,
                )?,
            );
        }
        let plain = Zeroizing::new(serde_json::to_vec(&record)?);
        selected_replacements.insert(
            target.into(),
            encryption::seal_compressed(next_password, "local-replica", &binding(target), &plain)?,
        );
        let stage = Stage {
            schema: 1,
            source: source.destination.clone(),
            generation: source.generation,
            settings_hash: settings_hash(&txn)?,
            old_replicas,
            selected_replicas,
            old_replacements,
            selected_replacements,
            settings,
            master_key,
            proof: encryption::seal(
                next_password,
                "selected-rotation-proof",
                &source.destination,
                b"verified-selected-space-switch",
            )?,
            remote_root: remote_root.into(),
            publications: publications.clone(),
            compatibility: compatibility.clone(),
        };
        let plain = Zeroizing::new(serde_json::to_vec(&stage)?);
        let bytes = encryption::seal(
            password.expose_secret(),
            "selected-password-rotation",
            PENDING,
            &plain,
        )?;
        let previous = txn
            .open_table(ROTATIONS)?
            .get(PENDING)?
            .map(|raw| raw.value().to_vec());
        if let Some(previous) = previous {
            txn.open_table(ROTATIONS)?.insert(
                format!("retained/{}", digest(&previous)).as_str(),
                previous.as_slice(),
            )?;
        }
        txn.open_table(ROTATIONS)?
            .insert(PENDING, bytes.as_slice())?;
        txn.commit()?;
        Ok(SelectedRotationPublication {
            ticket: digest(&bytes),
            remote_root: remote_root.into(),
            publications,
            compatibility,
        })
    }

    pub fn commit_verified_selected_password_rotation(
        &self,
        ticket: &str,
    ) -> Result<(), StorageError> {
        let password = self
            .load_cloud_sync_master_password()?
            .ok_or_else(invalid)?;
        let txn = self.db.begin_write()?;
        let bytes = txn
            .open_table(ROTATIONS)?
            .get(PENDING)?
            .ok_or_else(invalid)?
            .value()
            .to_vec();
        if digest(&bytes) != ticket {
            return Err(StorageError::CloudSyncLocalChanged);
        }
        let plain = encryption::open(
            password.expose_secret(),
            "selected-password-rotation",
            PENDING,
            &bytes,
        )?;
        let stage: Stage = serde_json::from_slice(&plain)?;
        if !matches(&txn, &stage)? {
            return Err(StorageError::CloudSyncLocalChanged);
        }
        write_json_in_txn(&txn, SETTINGS_TABLE, SETTINGS_DEFAULT, &stage.settings)?;
        if let Some(token) = stage.master_key {
            txn.open_table(META_TABLE)?
                .insert(META_MASTER_KEY, token.as_str())?;
            txn.open_table(TEXT_DOCS_TABLE)?
                .insert(LEGACY_TEXT_MASTER_KEY, token.as_str())?;
        }
        // Preserve archived tickets verbatim, but never retry their old-password
        // wire bytes in an active space after the key switch.
        for key in stage
            .old_replicas
            .keys()
            .chain(stage.selected_replicas.keys())
        {
            txn.open_table(super::super::RETIRED)?
                .insert(key.as_str(), true)?;
        }
        for (key, bytes) in stage.old_replacements {
            txn.open_table(REPLICAS)?
                .insert(key.as_str(), bytes.as_slice())?;
        }
        for (key, bytes) in stage.selected_replacements {
            txn.open_table(RECORDS)?
                .insert(key.as_str(), bytes.as_slice())?;
        }
        txn.open_table(ROTATIONS)?.remove(PENDING)?;
        txn.commit()?;
        Ok(())
    }
}
