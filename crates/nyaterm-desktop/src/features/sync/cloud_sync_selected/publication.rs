use super::{invalid, remote, store_error};
use nyaterm_core::cloud_sync::{CloudSyncRemote, control::CloudSyncOperationControl, remote_path};
use nyaterm_core::sync_schema::selection::CloudSyncCategory;
use nyaterm_core::sync_schema::{FIXED_CLOUD_SYNC_SCOPE, encryption};
use nyaterm_core::{CloudSyncError, CloudSyncSettings, LocalCloudSyncOptions};
use nyaterm_store::sync_selection::{SelectedPublication, SelectedReplica};
use nyaterm_store::{StoreBlockingClient, StoreDomain};
use nyaterm_sync::engine::{SyncReplica, causally_contains, digest};
use nyaterm_sync::extensions::{ExtensionPublication, fits_capacity};
use nyaterm_sync::protocol::{PendingPublication, PublishedReplica};
use nyaterm_sync::selection::SelectionState;
use uuid::Uuid;
use zeroize::Zeroizing;

fn persist(
    store: &StoreBlockingClient,
    options: &LocalCloudSyncOptions,
    key: &str,
    hash: &mut String,
    record: &SelectedReplica,
) -> Result<(), CloudSyncError> {
    let key = key.to_owned();
    let expected = hash.clone();
    let record = record.clone();
    let password = options.master_password.clone();
    *hash = store
        .request_fn(StoreDomain::CloudSync, move |store| {
            store.persist_selected_replica(&key, password.expose_secret(), Some(&expected), &record)
        })
        .map_err(store_error)?;
    Ok(())
}

fn outgoing(record: &SelectedReplica, settings: &CloudSyncSettings) -> SelectionState {
    let mut state = record.published.clone();
    for category in CloudSyncCategory::ALL {
        if settings.selection.enabled(category)
            && let Some(branch) = record.state.0.get(category.key())
        {
            state.0.insert(category.key().into(), branch.clone());
        }
    }
    state
}

pub(super) fn publish(
    store: &StoreBlockingClient,
    settings: &CloudSyncSettings,
    options: &LocalCloudSyncOptions,
    remote: &dyn CloudSyncRemote,
    key: &str,
    legacy_inputs: &[String],
    control: &CloudSyncOperationControl,
) -> Result<bool, CloudSyncError> {
    let target = key.to_owned();
    let password = options.master_password.clone();
    let (mut record, mut hash) = store
        .request_fn(StoreDomain::CloudSync, move |store| {
            store.load_selected_replica(&target, password.expose_secret())
        })
        .map_err(store_error)?
        .ok_or_else(invalid)?;
    let mut published = false;
    if remote.file_capacity()?.is_some() {
        collect_verified(remote, settings, options, &record)?;
    }
    for extensions in [false, true] {
        let enabled = CloudSyncCategory::ALL.into_iter().any(|category| {
            category.default_enabled() != extensions && settings.selection.enabled(category)
        });
        if !enabled {
            continue;
        }
        let eligible = |ticket: &SelectedPublication| {
            ticket.extensions == extensions
                && CloudSyncCategory::ALL
                    .into_iter()
                    .filter(|category| category.default_enabled() != extensions)
                    .all(|category| {
                        !ticket.selection.enabled(category) || settings.selection.enabled(category)
                    })
        };
        // Finish eligible reserved bytes before creating another publication.
        let waiting = record
            .pending
            .iter()
            .filter(|(_, ticket)| eligible(ticket))
            .map(|(path, ticket)| (path.clone(), ticket.clone()))
            .collect::<Vec<_>>();
        for (path, ticket) in waiting {
            ensure_settings(store, settings, control)?;
            upload(remote, settings, options, &ticket)?;
            acknowledge(&mut record, &ticket);
            record.pending.remove(&path);
            persist(store, options, key, &mut hash, &record)?;
            published = true;
        }
        let state = outgoing(&record, settings);
        let snapshot = state.publication(extensions).map_err(|_| invalid())?;
        let previous = record
            .published
            .publication(extensions)
            .map_err(|_| invalid())?;
        if !extensions {
            let replica = SyncReplica::load(&snapshot, Uuid::nil()).map_err(|_| invalid())?;
            // A legacy snapshot cannot represent multiple candidates. Keep its
            // verified head while field replicas retain the unresolved choices.
            if replica.conflicts().map_err(|_| invalid())?.is_empty() {
                ensure_settings(store, settings, control)?;
                let values = replica
                    .materialize(&Default::default(), &FIXED_CLOUD_SYNC_SCOPE)
                    .map_err(|_| invalid())?;
                let device = options.device_id.clone();
                let version = options.app_version.clone();
                let mut compatibility = store
                    .request_fn(StoreDomain::CloudSync, move |store| {
                        store.build_selected_compatibility_snapshot(&values, &device, &version)
                    })
                    .map_err(store_error)?;
                if snapshot.schema == 6 {
                    compatibility.meta.schema_version = 6;
                    compatibility.recalculate_hash()?;
                }
                let current = store
                    .request_fn(StoreDomain::CloudSync, |store| {
                        store.load_cloud_sync_state()
                    })
                    .map_err(store_error)?;
                let result = nyaterm_core::cloud_sync::publish_merged_sync_snapshot(
                    store,
                    remote,
                    options,
                    &current,
                    &compatibility,
                    legacy_inputs,
                    control,
                )?;
                if let Some(pointer) = result.pointer {
                    record
                        .legacy_inputs
                        .insert(pointer.payload_hash.clone(), snapshot.clone());
                    if let Some(clock) = pointer.sync_clock {
                        record.legacy_clocks.insert(pointer.payload_hash, clock);
                    }
                }
                published |= matches!(result.outcome, nyaterm_core::CloudSyncOutcome::Uploaded);
                if remote::snippet(settings) {
                    for category in CloudSyncCategory::ALL.into_iter().filter(|category| {
                        category.default_enabled() && settings.selection.enabled(*category)
                    }) {
                        if let Some(branch) = state.0.get(category.key()) {
                            record
                                .published
                                .0
                                .insert(category.key().into(), branch.clone());
                        }
                    }
                }
                persist(store, options, key, &mut hash, &record)?;
            }
            if remote::snippet(settings) {
                continue;
            }
        }
        if snapshot == previous {
            continue;
        }
        let sequence = record.next_sequence;
        record.next_sequence = sequence.checked_add(1).ok_or_else(invalid)?;
        let pending = if extensions {
            ExtensionPublication {
                schema: 1,
                writer: record.writer,
                sequence,
                replica: snapshot,
                secret_objects: record.secret_objects.clone(),
            }
            .reserve(options.master_password.expose_secret())
            .map_err(|_| invalid())?
        } else {
            let publication = PublishedReplica::fixed(record.writer, sequence, &snapshot)
                .map_err(|_| invalid())?;
            let plain = Zeroizing::new(serde_json::to_vec(&publication).map_err(|_| invalid())?);
            let bytes = encryption::seal(
                options.master_password.expose_secret(),
                "publication",
                &format!("{}/{}", record.writer, sequence),
                &plain,
            )?;
            PendingPublication::new(record.writer, sequence, bytes, digest(&snapshot.document))
                .ok_or_else(invalid)?
        };
        let path = if extensions {
            nyaterm_sync::extensions::path(&pending.id)
        } else {
            pending.id.path()
        };
        let ticket = SelectedPublication {
            extensions,
            selection: settings.selection.clone(),
            pending,
            state,
        };
        record.pending.insert(path.clone(), ticket.clone());
        persist(store, options, key, &mut hash, &record)?;
        ensure_settings(store, settings, control)?;
        upload(remote, settings, options, &ticket)?;
        acknowledge(&mut record, &ticket);
        record.pending.remove(&path);
        persist(store, options, key, &mut hash, &record)?;
        published = true;
        if extensions && remote.file_capacity()?.is_some() {
            collect_verified(remote, settings, options, &record)?;
        }
    }
    store
        .request_fn(StoreDomain::CloudSync, |store| {
            let mut state = store.load_cloud_sync_state()?;
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            state.last_checked_at_ms = Some(now);
            state.last_synced_at_ms = Some(now);
            store.save_cloud_sync_state(&state)
        })
        .map_err(store_error)?;
    Ok(published)
}

fn acknowledge(record: &mut SelectedReplica, ticket: &SelectedPublication) {
    for category in CloudSyncCategory::ALL {
        if category.default_enabled() == ticket.extensions || !ticket.selection.enabled(category) {
            continue;
        }
        if let Some(branch) = ticket.state.0.get(category.key()) {
            record
                .published
                .0
                .insert(category.key().into(), branch.clone());
        }
    }
}

pub(super) fn ensure_settings(
    store: &StoreBlockingClient,
    settings: &CloudSyncSettings,
    control: &CloudSyncOperationControl,
) -> Result<(), CloudSyncError> {
    control.checkpoint()?;
    let current = store
        .request_fn(StoreDomain::CloudSync, |store| {
            store.load_cloud_sync_settings()
        })
        .map_err(store_error)?;
    let mut expected = settings.clone();
    let mut draft = expected.clone();
    nyaterm_core::cloud_sync::credentials::rebase_rotated_tokens(
        &mut expected,
        &mut draft,
        &current,
    );
    if current != expected {
        return Err(CloudSyncError::LocalChangedDuringSync);
    }
    Ok(())
}

pub(super) fn upload(
    remote: &dyn CloudSyncRemote,
    settings: &CloudSyncSettings,
    options: &LocalCloudSyncOptions,
    ticket: &SelectedPublication,
) -> Result<(), CloudSyncError> {
    if !ticket.extensions {
        return super::super::cloud_sync_v4::publish_bytes(remote, options, &ticket.pending);
    }
    let pending = &ticket.pending;
    ExtensionPublication::open(
        &pending.id,
        &pending.bytes,
        options.master_password.expose_secret(),
    )
    .map_err(|_| invalid())?;
    let path = remote_path(
        &options.remote_root,
        &nyaterm_sync::extensions::path(&pending.id),
    );
    let existing = remote.read_if_exists(&path)?;
    if let Some(capacity) = remote.file_capacity()? {
        // The basic channel was already reserved and verified before reaching
        // this upload. Its files count in `used`; do not reserve them twice.
        if !fits_capacity(capacity.used, Some(capacity.limit), 0, existing.is_some()) {
            return Err(CloudSyncError::GistCapacity);
        }
    }
    for suffix in [
        "sync",
        "sync/extensions",
        "sync/extensions/v1",
        "sync/extensions/v1/writers",
        "sync/extensions/v1/registry",
    ] {
        remote.create_dir(&remote_path(&options.remote_root, suffix))?;
    }
    remote.create_dir(&remote_path(
        &options.remote_root,
        &format!("sync/extensions/v1/writers/{}", pending.id.writer),
    ))?;
    if existing.as_deref() != Some(&pending.bytes) {
        if existing
            .as_ref()
            .is_some_and(|bytes| pending.id.verifies(bytes))
        {
            return Err(invalid());
        }
        if existing.is_some() {
            remote.write(&path, &pending.bytes)?;
        } else {
            remote.write_sync_file(&path, &pending.bytes)?;
        }
    }
    if remote.read_if_exists(&path)?.as_deref() != Some(pending.bytes.as_slice()) {
        return Err(CloudSyncError::StaleRemoteRevision);
    }
    if !remote::snippet(settings) {
        let registry = remote_path(
            &options.remote_root,
            &format!("sync/extensions/v1/registry/{}.bin", pending.id.writer),
        );
        remote.write_sync_file(&registry, pending.id.writer.as_bytes())?;
        if remote.read_if_exists(&registry)?.as_deref()
            != Some(pending.id.writer.as_bytes().as_slice())
        {
            return Err(CloudSyncError::StaleRemoteRevision);
        }
    }
    Ok(())
}

fn collect_verified(
    remote: &dyn CloudSyncRemote,
    settings: &CloudSyncSettings,
    options: &LocalCloudSyncOptions,
    local: &SelectedReplica,
) -> Result<(), CloudSyncError> {
    let mut verified = Vec::new();
    let paths = remote::files(remote, options, settings, true)?;
    if paths.len() > 20_000 {
        return Err(invalid());
    }
    for path in paths {
        let relative = path
            .strip_prefix(&format!("{}/", options.remote_root.trim_matches('/')))
            .unwrap_or(&path);
        if local.pending.contains_key(relative) {
            continue;
        }
        let Some(id) = nyaterm_sync::extensions::parse_path(relative) else {
            continue;
        };
        let Some(bytes) = remote.read_if_exists(&path)? else {
            continue;
        };
        let Ok(publication) =
            ExtensionPublication::open(&id, &bytes, options.master_password.expose_secret())
        else {
            continue;
        };
        verified.push((path, publication.replica));
    }
    let mut remove = Vec::new();
    for (path, replica) in &verified {
        for (other_path, other) in &verified {
            if path != other_path
                && causally_contains(other, replica).map_err(|_| invalid())?
                && (other_path > path
                    || !causally_contains(replica, other).map_err(|_| invalid())?)
            {
                remove.push(path.clone());
                break;
            }
        }
    }
    for path in remove {
        remote.delete(&path)?;
    }
    Ok(())
}
