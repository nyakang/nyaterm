//! Independent extension wire contract. Released snapshots and v5 publications
//! never contain these objects; legacy clients can safely ignore this prefix.
use std::collections::BTreeMap;

use nyaterm_core::sync_schema::secrets::{EncryptedSecretValue, SecretReference};
use nyaterm_core::sync_schema::selection::CloudSyncCategory;
use nyaterm_core::sync_schema::{SECRET_KINDS, supports_field};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::engine::{ReplicaSnapshot, SyncError, SyncReplica};
use crate::protocol::{PendingPublication, PublicationId};

pub const WRITERS_PREFIX: &str = "sync/extensions/v1/writers/";

#[derive(Debug, thiserror::Error)]
pub enum ExtensionError {
    #[error("invalid or unsupported sync extension")]
    Invalid,
    #[error(transparent)]
    Encryption(#[from] nyaterm_core::PortableSnapshotError),
}

pub fn path(id: &PublicationId) -> String {
    format!(
        "{WRITERS_PREFIX}{}/{}-{}.bin",
        id.writer, id.sequence, id.hash
    )
}

pub fn parse_path(path: &str) -> Option<PublicationId> {
    PublicationId::parse_with_prefix(path, WRITERS_PREFIX)
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtensionPublication {
    pub schema: u32,
    pub writer: Uuid,
    pub sequence: u64,
    pub replica: ReplicaSnapshot,
    pub secret_objects: BTreeMap<String, EncryptedSecretValue>,
}

impl ExtensionPublication {
    /// Publish only objects referenced by live candidates in the authorized
    /// history. The local cache can also contain unsent values from a category
    /// that has since been disabled; those must never hitchhike on another one.
    pub fn retain_referenced_objects(&mut self) -> Result<(), SyncError> {
        let replica = SyncReplica::load(&self.replica, Uuid::nil())?;
        let mut versions = std::collections::BTreeSet::new();
        for field in replica.fields()? {
            if field.field != "value" || !SECRET_KINDS.contains(&field.resource.kind.as_str()) {
                continue;
            }
            for candidate in replica.candidates(&field)? {
                if candidate.value == "deleted" {
                    continue;
                }
                let reference: SecretReference = serde_json::from_value(
                    replica
                        .candidate_value(&candidate)?
                        .decode()
                        .map_err(|_| SyncError::InvalidReplica)?,
                )
                .map_err(|_| SyncError::InvalidReplica)?;
                versions.insert(reference.version);
            }
        }
        self.secret_objects
            .retain(|version, _| versions.contains(version));
        self.validate()
    }

    /// Reserve once and persist the returned bytes before any network write.
    /// A retry uses this ticket verbatim; calling this again would generate a
    /// different nonce and hence a different immutable publication identity.
    pub fn reserve(&self, password: &str) -> Result<PendingPublication, ExtensionError> {
        let mut authorized = self.clone();
        authorized
            .retain_referenced_objects()
            .map_err(|_| ExtensionError::Invalid)?;
        let plaintext =
            Zeroizing::new(serde_json::to_vec(&authorized).map_err(|_| ExtensionError::Invalid)?);
        if plaintext.len() > crate::protocol::MAX_PUBLICATION_BYTES {
            return Err(ExtensionError::Invalid);
        }
        let bytes = nyaterm_core::sync_schema::encryption::seal(
            password,
            "extension-publication-v1",
            &format!("{}/{}", self.writer, self.sequence),
            &plaintext,
        )?;
        PendingPublication::new(
            self.writer,
            self.sequence,
            bytes,
            crate::engine::digest(&plaintext),
        )
        .ok_or(ExtensionError::Invalid)
    }

    pub fn open(id: &PublicationId, bytes: &[u8], password: &str) -> Result<Self, ExtensionError> {
        if parse_path(&path(id)).as_ref() != Some(id) || !id.verifies(bytes) {
            return Err(ExtensionError::Invalid);
        }
        let plaintext = nyaterm_core::sync_schema::encryption::open(
            password,
            "extension-publication-v1",
            &format!("{}/{}", id.writer, id.sequence),
            bytes,
        )?;
        let publication: Self =
            serde_json::from_slice(&plaintext).map_err(|_| ExtensionError::Invalid)?;
        if publication.writer != id.writer || publication.sequence != id.sequence {
            return Err(ExtensionError::Invalid);
        }
        publication
            .validate()
            .map_err(|_| ExtensionError::Invalid)?;
        Ok(publication)
    }

    /// Validate the references of every live conflict candidate before any
    /// business application. Historical values remain encrypted in the outer
    /// envelope, and must never be interpreted as fields of a basic snapshot.
    pub fn validate(&self) -> Result<(), SyncError> {
        if self.schema != 1
            || self.writer.is_nil()
            || self.sequence == 0
            || self.replica.schema != 4
        {
            return Err(SyncError::InvalidReplica);
        }
        let replica = SyncReplica::load(&self.replica, Uuid::nil())?;
        for field in replica.fields()? {
            if CloudSyncCategory::for_kind(&field.resource.kind)
                .is_none_or(|category| category.default_enabled())
                || !supports_field(&field.resource.kind, &field.field)
            {
                return Err(SyncError::InvalidReplica);
            }
            if field.resource.kind == "keybinding"
                && !nyaterm_core::sync_schema::keybindings::KeybindingPlatform::recognizes(
                    &field.resource.id,
                )
            {
                return Err(SyncError::InvalidReplica);
            }
            if SECRET_KINDS.contains(&field.resource.kind.as_str()) && field.field == "value" {
                for candidate in replica.candidates(&field)? {
                    if candidate.value == "deleted" {
                        continue;
                    }
                    let reference: SecretReference = serde_json::from_value(
                        replica
                            .candidate_value(&candidate)?
                            .decode()
                            .map_err(|_| SyncError::InvalidReplica)?,
                    )
                    .map_err(|_| SyncError::InvalidReplica)?;
                    if reference.resource != field.resource
                        || self
                            .secret_objects
                            .get(&reference.version)
                            .is_none_or(|object| object.reference != reference)
                    {
                        return Err(SyncError::InvalidReplica);
                    }
                }
            }
        }
        for (version, object) in &self.secret_objects {
            if version != &object.reference.version
                || !SECRET_KINDS.contains(&object.reference.resource.kind.as_str())
            {
                return Err(SyncError::InvalidReplica);
            }
        }
        Ok(())
    }
}

/// Capacity decisions never nominate arbitrary files for deletion. A caller
/// may separately free causally dominated, verified extension publications,
/// then retry this check against a fresh provider listing.
pub fn fits_capacity(
    used: usize,
    limit: Option<usize>,
    reserved: usize,
    already_exists: bool,
) -> bool {
    limit.is_none_or(|limit| {
        used.checked_add(reserved)
            .and_then(|used| used.checked_add(usize::from(!already_exists)))
            .is_some_and(|required| required <= limit)
    })
}

pub fn valid_pending(pending: &PendingPublication) -> bool {
    parse_path(&path(&pending.id)).as_ref() == Some(&pending.id)
        && pending.id.verifies(&pending.bytes)
}

#[cfg(test)]
mod tests {
    use super::{ExtensionPublication, fits_capacity, parse_path, path, valid_pending};
    use crate::engine::SyncReplica;
    use crate::protocol::{PendingPublication, PublicationId};
    use nyaterm_core::sync_schema::{SyncProjection, SyncScope};
    use serde_json::json;
    use uuid::Uuid;

    #[test]
    fn extension_names_cannot_be_parsed_as_released_publications() {
        let pending =
            PendingPublication::new(Uuid::new_v4(), 1, vec![1, 2, 3], "state".into()).unwrap();
        assert!(valid_pending(&pending));
        assert!(PublicationId::parse(&path(&pending.id)).is_none());
        assert!(parse_path(&pending.id.path()).is_none());
        assert_eq!(parse_path(&path(&pending.id)), Some(pending.id.clone()));
        let mut corrupted = pending;
        corrupted.bytes.push(4);
        assert!(!valid_pending(&corrupted));
    }

    #[test]
    fn bounded_snippet_capacity_includes_reserved_basic_slots() {
        assert!(fits_capacity(8, Some(10), 1, false));
        assert!(!fits_capacity(9, Some(10), 1, false));
        assert!(fits_capacity(10, Some(10), 0, true));
        assert!(!fits_capacity(usize::MAX, Some(10), 1, false));
        assert!(fits_capacity(10, None, 1, false));
    }

    #[test]
    fn extension_publications_reject_basic_records_and_plaintext_secrets() {
        for kind in ["note", "password"] {
            let mut projection = SyncProjection::default();
            projection
                .record(
                    kind,
                    "n",
                    &json!({"value":"invalid-plaintext", "title":"basic"}),
                )
                .unwrap();
            let scope = SyncScope {
                secrets: true,
                ..Default::default()
            };
            let mut replica = SyncReplica::new(Uuid::new_v4());
            replica
                .capture(&Default::default(), &projection, &scope)
                .unwrap();
            let publication = ExtensionPublication {
                schema: 1,
                writer: Uuid::new_v4(),
                sequence: 1,
                replica: replica.snapshot(),
                secret_objects: Default::default(),
            };
            assert!(publication.validate().is_err());
        }
    }

    #[test]
    fn encrypted_extension_round_trip_rejects_wrong_password_corruption_and_swapped_identity() {
        let mut replica = SyncReplica::new(Uuid::new_v4());
        let publication = ExtensionPublication {
            schema: 1,
            writer: Uuid::new_v4(),
            sequence: 1,
            replica: replica.snapshot(),
            secret_objects: Default::default(),
        };
        let pending = publication.reserve("fixture-password").unwrap();
        let decoded =
            ExtensionPublication::open(&pending.id, &pending.bytes, "fixture-password").unwrap();
        assert_eq!(decoded.writer, publication.writer);
        assert!(decoded.replica == publication.replica);
        assert!(ExtensionPublication::open(&pending.id, &pending.bytes, "wrong-password").is_err());
        let mut corrupted = pending.bytes.clone();
        corrupted[0] ^= 1;
        assert!(ExtensionPublication::open(&pending.id, &corrupted, "fixture-password").is_err());
        let mut swapped = pending.id.clone();
        swapped.writer = Uuid::new_v4();
        assert!(ExtensionPublication::open(&swapped, &pending.bytes, "fixture-password").is_err());
        let encoded = serde_json::to_vec(&pending).unwrap();
        let retried: PendingPublication = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(retried.bytes, pending.bytes);
        assert_eq!(retried.id, pending.id);
    }
}

#[cfg(test)]
mod authorization_tests {
    use super::ExtensionPublication;
    use crate::engine::SyncReplica;
    use nyaterm_core::sync_schema::SyncResourceId;
    use nyaterm_core::sync_schema::secrets::{EncryptedSecretValue, SecretReference};
    use std::collections::BTreeMap;
    use uuid::Uuid;

    #[test]
    fn reserving_a_ticket_excludes_unreferenced_secrets_from_disabled_categories() {
        let mut publication = ExtensionPublication {
            schema: 1,
            writer: Uuid::new_v4(),
            sequence: 1,
            replica: SyncReplica::new(Uuid::new_v4()).snapshot(),
            secret_objects: BTreeMap::from([(
                "unsent-version".into(),
                EncryptedSecretValue {
                    reference: SecretReference {
                        resource: SyncResourceId::new("password", "unsent"),
                        version: "unsent-version".into(),
                    },
                    ciphertext: vec![1, 2, 3],
                    wrapped_reference_key: None,
                },
            )]),
        };
        let pending = publication.reserve("password").unwrap();
        let opened = ExtensionPublication::open(&pending.id, &pending.bytes, "password").unwrap();
        assert!(opened.secret_objects.is_empty());
        assert_eq!(
            publication.secret_objects.len(),
            1,
            "retained local cache must not be discarded"
        );
        publication.retain_referenced_objects().unwrap();
        assert!(publication.secret_objects.is_empty());
    }
}
