//! Device-local selected-sync views. No plaintext secret value leaves Store.
use std::collections::BTreeMap;

use nyaterm_core::sync_schema::SyncFieldId;
use nyaterm_core::sync_schema::SyncProjection;
use nyaterm_core::sync_schema::secrets::EncryptedSecretValue;
use nyaterm_core::sync_schema::selection::CloudSyncSelection;
use nyaterm_sync::engine::ReplicaSnapshot;
use nyaterm_sync::protocol::PendingPublication;
use nyaterm_sync::selection::{SelectionPlan, SelectionState};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub struct SelectedSyncProjection {
    pub generation: u64,
    pub projection: SyncProjection,
    pub secret_objects: BTreeMap<String, EncryptedSecretValue>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectedPublication {
    pub extensions: bool,
    pub selection: CloudSyncSelection,
    pub pending: PendingPublication,
    pub state: SelectionState,
}

/// A separate versioned record keeps released strict V4 readers intact.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectedReplica {
    pub schema: u32,
    pub writer: Uuid,
    pub owner: String,
    pub next_sequence: u64,
    pub state: SelectionState,
    pub published: SelectionState,
    pub secret_objects: BTreeMap<String, EncryptedSecretValue>,
    pub watermarks: BTreeMap<String, u64>,
    pub pending: BTreeMap<String, SelectedPublication>,
    pub legacy_inputs: BTreeMap<String, ReplicaSnapshot>,
    pub legacy_clocks: BTreeMap<String, nyaterm_core::portable_snapshot::SnapshotSyncClock>,
    pub deferred: Vec<SyncFieldId>,
    pub migration_complete: bool,
}

impl Default for SelectedReplica {
    fn default() -> Self {
        Self {
            schema: 1,
            writer: Uuid::new_v4(),
            owner: String::new(),
            next_sequence: 1,
            state: SelectionState::default(),
            published: SelectionState::default(),
            secret_objects: BTreeMap::new(),
            watermarks: BTreeMap::new(),
            pending: BTreeMap::new(),
            legacy_inputs: BTreeMap::new(),
            legacy_clocks: BTreeMap::new(),
            deferred: Vec::new(),
            migration_complete: false,
        }
    }
}

pub struct SelectedView {
    /// Read-only imports are not publication acknowledgements.
    pub restore_receipt: Option<String>,
    pub record: SelectedReplica,
    pub record_hash: Option<String>,
    pub generation: u64,
    pub projection: SyncProjection,
    pub settings_hash: String,
}

#[derive(Clone)]
pub struct PreparedSelectedApply {
    pub destination: String,
    pub expected_record: Option<String>,
    pub generation: u64,
    pub settings_hash: String,
    pub local: SelectedReplica,
    pub plan: SelectionPlan,
}

pub struct SelectedRotationPublication {
    pub ticket: String,
    pub remote_root: String,
    pub publications: Vec<SelectedPublication>,
    pub compatibility: nyaterm_core::RawPortableSnapshot,
}
