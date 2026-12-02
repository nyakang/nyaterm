//! Independent encrypted macro publications. Never widen released sync allowlists.
use crate::engine::{ReplicaSnapshot, SyncCandidate, SyncConflict, SyncError, SyncReplica, digest};
use crate::protocol::{MAX_PUBLICATION_BYTES, PendingPublication, PublicationId};
use nyaterm_core::sync_schema::{SyncFieldId, SyncProjection, SyncValues, encryption};
use nyaterm_core::terminal_macro::{MacroCatalog, TerminalMacro};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;
use zeroize::Zeroizing;

pub const PREFIX: &str = "sync/macros/v1/writers/";
pub const REGISTRY: &str = "sync/macros/v1/registry";

#[cfg(test)]
mod tests;

pub fn path(id: &PublicationId) -> String {
    format!("{PREFIX}{}/{}-{}.bin", id.writer, id.sequence, id.hash)
}
pub fn parse_path(value: &str) -> Option<PublicationId> {
    PublicationId::parse_with_prefix(value, PREFIX)
}
fn allows(field: &SyncFieldId) -> bool {
    field.resource.kind == "terminal_macro"
        && matches!(field.field.as_str(), "$present" | "document")
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MacroSyncState {
    pub writer: Uuid,
    pub next_sequence: u64,
    pub replica: Option<ReplicaSnapshot>,
    pub effective: SyncValues,
    pub pending: Option<PendingPublication>,
    pub published: Option<String>,
}

impl Default for MacroSyncState {
    fn default() -> Self {
        Self {
            writer: Uuid::new_v4(),
            next_sequence: 1,
            replica: None,
            effective: BTreeMap::new(),
            pending: None,
            published: None,
        }
    }
}

#[derive(Clone)]
pub struct MacroSyncPlan {
    pub expected_catalog: MacroCatalog,
    pub expected_state: MacroSyncState,
    pub replica: ReplicaSnapshot,
    pub effective: SyncValues,
    pub conflicts: Vec<SyncConflict>,
}

pub fn project(catalog: &MacroCatalog) -> Result<SyncProjection, SyncError> {
    catalog.validate().map_err(|_| SyncError::InvalidReplica)?;
    let mut projection = SyncProjection::default();
    projection.complete.insert("terminal_macro".into());
    for document in &catalog.macros {
        projection
            .record(
                "terminal_macro",
                &document.id,
                &serde_json::json!({"document": document}),
            )
            .map_err(|_| SyncError::InvalidReplica)?;
    }
    Ok(projection)
}

impl MacroSyncPlan {
    pub fn prepare(
        state: MacroSyncState,
        current: MacroCatalog,
        remotes: &[ReplicaSnapshot],
    ) -> Result<Self, SyncError> {
        let mut replica = match &state.replica {
            Some(snapshot) => load(snapshot, state.writer)?,
            None => SyncReplica::new(state.writer),
        };
        let local = project(&current)?;
        replica.capture_with_policy(&state.effective, &local, &allows)?;
        for remote in remotes {
            load(remote, Uuid::nil())?;
            replica.merge(remote)?;
        }
        let effective = replica.materialize_with_policy(&local.values, &allows)?;
        let conflicts = replica.conflicts()?;
        Ok(Self {
            expected_catalog: current,
            expected_state: state,
            replica: replica.snapshot(),
            effective,
            conflicts,
        })
    }
    pub fn resolve(
        &mut self,
        conflict: &SyncConflict,
        candidate: &SyncCandidate,
    ) -> Result<(), SyncError> {
        let mut replica = load(&self.replica, self.expected_state.writer)?;
        replica.resolve_with_policy(conflict, candidate, &allows)?;
        self.effective =
            replica.materialize_with_policy(&project(&self.expected_catalog)?.values, &allows)?;
        self.conflicts = replica.conflicts()?;
        self.replica = replica.snapshot();
        Ok(())
    }
    pub fn catalog(&self) -> Result<MacroCatalog, SyncError> {
        let mut catalog = MacroCatalog {
            macros: Vec::new(),
            extra: self.expected_catalog.extra.clone(),
        };
        for (key, value) in &self.effective {
            let field = SyncFieldId::from_key(key).ok_or(SyncError::InvalidReplica)?;
            if field.field == "document" {
                let document: TerminalMacro =
                    serde_json::from_value(value.decode().map_err(|_| SyncError::InvalidReplica)?)
                        .map_err(|_| SyncError::InvalidReplica)?;
                if document.id != field.resource.id {
                    return Err(SyncError::InvalidReplica);
                }
                catalog.macros.push(document);
            }
        }
        catalog.validate().map_err(|_| SyncError::InvalidReplica)?;
        Ok(catalog)
    }
}

fn load(snapshot: &ReplicaSnapshot, actor: Uuid) -> Result<SyncReplica, SyncError> {
    if snapshot.schema != 4 {
        return Err(SyncError::InvalidReplica);
    }
    let replica = SyncReplica::load(snapshot, actor)?;
    for field in replica.fields()? {
        if !allows(&field) {
            return Err(SyncError::InvalidReplica);
        }
        if field.field == "document" {
            for candidate in replica.candidates(&field)? {
                if candidate.value == "deleted" {
                    continue;
                }
                let document: TerminalMacro = serde_json::from_value(
                    replica
                        .candidate_value(&candidate)?
                        .decode()
                        .map_err(|_| SyncError::InvalidReplica)?,
                )
                .map_err(|_| SyncError::InvalidReplica)?;
                document
                    .validate_storage()
                    .map_err(|_| SyncError::InvalidReplica)?;
                if document.id != field.resource.id {
                    return Err(SyncError::InvalidReplica);
                }
            }
        }
    }
    Ok(replica)
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MacroPublication {
    pub schema: u32,
    pub writer: Uuid,
    pub sequence: u64,
    pub replica: ReplicaSnapshot,
}

impl MacroPublication {
    pub fn reserve(state: &mut MacroSyncState, password: &str) -> Result<(), SyncError> {
        if state.writer.is_nil() || state.next_sequence == 0 || state.next_sequence == u64::MAX {
            return Err(SyncError::InvalidReplica);
        }
        if state.pending.is_some() {
            return Ok(());
        }
        let Some(replica) = &state.replica else {
            return Ok(());
        };
        if replica.values.is_empty() {
            return Ok(());
        }
        load(replica, state.writer)?;
        let hash = digest(&replica.document);
        if state.published.as_deref() == Some(&hash) {
            return Ok(());
        }
        let publication = Self {
            schema: 1,
            writer: state.writer,
            sequence: state.next_sequence,
            replica: replica.clone(),
        };
        let plaintext = Zeroizing::new(
            serde_json::to_vec(&publication).map_err(|_| SyncError::InvalidReplica)?,
        );
        if plaintext.len() > MAX_PUBLICATION_BYTES {
            return Err(SyncError::InvalidReplica);
        }
        let bytes = encryption::seal(
            password,
            "terminal-macro-publication-v1",
            &format!("{}/{}", state.writer, state.next_sequence),
            &plaintext,
        )
        .map_err(|_| SyncError::InvalidReplica)?;
        state.pending = Some(
            PendingPublication::new(state.writer, state.next_sequence, bytes, hash)
                .ok_or(SyncError::InvalidReplica)?,
        );
        state.next_sequence = state
            .next_sequence
            .checked_add(1)
            .ok_or(SyncError::InvalidReplica)?;
        Ok(())
    }
    pub fn open(id: &PublicationId, bytes: &[u8], password: &str) -> Result<Self, SyncError> {
        if !id.verifies(bytes) {
            return Err(SyncError::InvalidReplica);
        }
        let plaintext = encryption::open(
            password,
            "terminal-macro-publication-v1",
            &format!("{}/{}", id.writer, id.sequence),
            bytes,
        )
        .map_err(|_| SyncError::InvalidReplica)?;
        let publication: Self =
            serde_json::from_slice(&plaintext).map_err(|_| SyncError::InvalidReplica)?;
        if publication.schema != 1
            || publication.writer != id.writer
            || publication.sequence != id.sequence
        {
            return Err(SyncError::InvalidReplica);
        }
        load(&publication.replica, Uuid::nil())?;
        Ok(publication)
    }
}
