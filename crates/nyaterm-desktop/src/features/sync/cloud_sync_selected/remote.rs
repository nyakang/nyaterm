use super::invalid;
use nyaterm_core::cloud_sync::{CloudSyncRemote, remote_path};
use nyaterm_core::sync_schema::{FIXED_CLOUD_SYNC_SCOPE, SyncValues};
use nyaterm_core::{CloudSyncError, CloudSyncSettings, LocalCloudSyncOptions};
use nyaterm_store::StoreBlockingClient;
use nyaterm_store::sync_selection::SelectedReplica;
use nyaterm_sync::engine::{ReplicaSnapshot, SyncReplica, digest};
use nyaterm_sync::extensions::{ExtensionPublication, WRITERS_PREFIX, parse_path};
use nyaterm_sync::protocol::{PublicationId, PublishedReplica};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

pub(super) struct Sources {
    pub basic: Vec<ReplicaSnapshot>,
    pub extensions: Vec<ReplicaSnapshot>,
    pub signature: Vec<(String, String)>,
    pub legacy_inputs: Vec<String>,
}

pub(super) fn snippet(settings: &CloudSyncSettings) -> bool {
    matches!(settings.provider.as_str(), "github_gist" | "gitee_snippet")
}

pub(super) fn files(
    remote: &dyn CloudSyncRemote,
    options: &LocalCloudSyncOptions,
    settings: &CloudSyncSettings,
    extensions: bool,
) -> Result<Vec<String>, CloudSyncError> {
    let prefix = if extensions {
        WRITERS_PREFIX
    } else {
        "sync/v5/writers/"
    };
    if snippet(settings) {
        return remote.list_sync_files(&remote_path(&options.remote_root, prefix));
    }
    let registry = if extensions {
        "sync/extensions/v1/registry"
    } else {
        "sync/v5/registry"
    };
    let mut files = Vec::new();
    for entry in remote.list_sync_files(&remote_path(&options.remote_root, registry))? {
        let filename = entry.rsplit('/').next().ok_or_else(invalid)?;
        let writer = Uuid::parse_str(filename.strip_suffix(".bin").ok_or_else(invalid)?)
            .map_err(|_| invalid())?;
        if writer.is_nil()
            || filename != format!("{writer}.bin")
            || remote.read_if_exists(&entry)?.as_deref() != Some(writer.as_bytes().as_slice())
        {
            return Err(invalid());
        }
        files.extend(remote.list_sync_files(&remote_path(
            &options.remote_root,
            &format!("{prefix}{writer}"),
        ))?);
        if files.len() > 20_000 {
            return Err(invalid());
        }
    }
    Ok(files)
}

pub(super) fn read(
    store: &StoreBlockingClient,
    settings: &CloudSyncSettings,
    options: &LocalCloudSyncOptions,
    remote: &dyn CloudSyncRemote,
    local: &mut SelectedReplica,
) -> Result<Sources, CloudSyncError> {
    let mut result = Sources {
        basic: Vec::new(),
        extensions: Vec::new(),
        signature: Vec::new(),
        legacy_inputs: Vec::new(),
    };
    let wants_basic = nyaterm_core::sync_schema::selection::CloudSyncCategory::ALL
        .into_iter()
        .any(|category| category.default_enabled() && settings.selection.enabled(category));
    if wants_basic {
        for raw in nyaterm_core::cloud_sync::read_legacy_sync_branches(store, remote, options)? {
            let hash = raw.source_payload_hash().to_owned();
            result.legacy_inputs.push(hash.clone());
            result
                .signature
                .push((format!("legacy/{hash}"), hash.clone()));
            if !local.legacy_inputs.contains_key(&hash) {
                let current = nyaterm_core::portable_snapshot::project_fixed_sync_entities(&raw)?;
                let mut replica = SyncReplica::new(Uuid::new_v4());
                if let Some(clock) = &raw.meta.sync_clock {
                    for (parent, previous) in &local.legacy_clocks {
                        if clock == previous || clock.strictly_dominates(previous) {
                            replica
                                .merge(local.legacy_inputs.get(parent).ok_or_else(invalid)?)
                                .map_err(|_| invalid())?;
                        }
                    }
                }
                let baseline = replica
                    .materialize(&SyncValues::new(), &FIXED_CLOUD_SYNC_SCOPE)
                    .map_err(|_| invalid())?;
                replica
                    .capture(&baseline, &current, &FIXED_CLOUD_SYNC_SCOPE)
                    .map_err(|_| invalid())?;
                local.legacy_inputs.insert(
                    hash.clone(),
                    replica.fixed_snapshot().map_err(|_| invalid())?,
                );
                if let Some(clock) = raw.meta.sync_clock {
                    local.legacy_clocks.insert(hash.clone(), clock);
                }
            }
            result.basic.push(local.legacy_inputs[&hash].clone());
        }
    }
    let mut identities = BTreeMap::new();
    for extensions in [false, true] {
        if (extensions && !settings.selection.has_extensions())
            || (!extensions && (!wants_basic || snippet(settings)))
        {
            continue;
        }
        let mut entries = files(remote, options, settings, extensions)?;
        // A process can die after writing bytes but before registering its
        // writer. Our durable pending ticket supplies that missing discovery.
        for (path, pending) in &local.pending {
            if pending.extensions == extensions
                && nyaterm_core::sync_schema::selection::CloudSyncCategory::ALL
                    .into_iter()
                    .filter(|category| category.default_enabled() != extensions)
                    .all(|category| {
                        !pending.selection.enabled(category) || settings.selection.enabled(category)
                    })
            {
                entries.push(remote_path(&options.remote_root, path));
            }
        }
        let entries = entries.into_iter().collect::<BTreeSet<_>>();
        if entries.len() > 20_000 {
            return Err(invalid());
        }
        for entry in entries {
            let relative = entry
                .strip_prefix(&format!("{}/", options.remote_root.trim_matches('/')))
                .unwrap_or(&entry);
            let id = if extensions {
                parse_path(relative)
            } else {
                PublicationId::parse(relative)
            }
            .ok_or_else(invalid)?;
            if identities
                .insert((extensions, id.writer, id.sequence), id.hash.clone())
                .is_some_and(|hash| hash != id.hash)
            {
                return Err(invalid());
            }
            let Some(bytes) = remote.read_if_exists(&entry)? else {
                if local.pending.contains_key(relative) {
                    continue;
                }
                return Err(CloudSyncError::StaleRemoteRevision);
            };
            if !id.verifies(&bytes) {
                if local.pending.get(relative).is_some_and(|pending| {
                    pending.pending.id == id && id.verifies(&pending.pending.bytes)
                }) {
                    continue;
                }
                return Err(invalid());
            }
            result.signature.push((relative.into(), digest(&bytes)));
            if extensions {
                let publication = ExtensionPublication::open(
                    &id,
                    &bytes,
                    options.master_password.expose_secret(),
                )
                .map_err(|_| invalid())?;
                for (version, object) in publication.secret_objects {
                    if local
                        .secret_objects
                        .get(&version)
                        .is_some_and(|previous| previous.reference != object.reference)
                    {
                        return Err(invalid());
                    }
                    local.secret_objects.entry(version).or_insert(object);
                }
                result.extensions.push(publication.replica);
            } else {
                let publication = PublishedReplica::open_fixed(
                    &id,
                    &bytes,
                    options.master_password.expose_secret(),
                )
                .map_err(publication_error)?;
                result.basic.push(publication.replica);
            }
        }
    }
    result.signature.sort();
    result.legacy_inputs.sort();
    Ok(result)
}

fn publication_error(error: nyaterm_sync::protocol::PublicationError) -> CloudSyncError {
    match error {
        nyaterm_sync::protocol::PublicationError::Invalid => invalid(),
        nyaterm_sync::protocol::PublicationError::Encryption(error) => error.into(),
    }
}

#[cfg(test)]
mod publication_error_tests {
    use super::{invalid, publication_error};
    use nyaterm_core::{CloudSyncError, PortableSnapshotError};
    use nyaterm_sync::protocol::PublicationError;

    #[test]
    fn publication_errors_preserve_the_branch_message_and_typed_snapshot_failure() {
        assert_eq!(
            publication_error(PublicationError::Invalid).to_string(),
            invalid().to_string()
        );
        let error = publication_error(PublicationError::Encryption(
            PortableSnapshotError::LocalReplicaPayloadTooLarge { limit_bytes: 123 },
        ));
        assert!(matches!(
            error,
            CloudSyncError::PortableSnapshot(PortableSnapshotError::LocalReplicaPayloadTooLarge {
                limit_bytes: 123
            })
        ));
    }
}
