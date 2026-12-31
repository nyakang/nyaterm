//! Macro synchronization uses a separate namespace so older clients can still sync.
use super::{invalid, store_error};
use nyaterm_core::cloud_sync::{CloudSyncRemote, control::CloudSyncOperationControl, remote_path};
use nyaterm_core::{CloudSyncError, CloudSyncSettings, LocalCloudSyncOptions};
use nyaterm_store::{StoreBlockingClient, StoreDomain};
use nyaterm_sync::engine::{ReplicaSnapshot, digest};
use nyaterm_sync::terminal_macros::{
    MacroPublication, MacroSyncPlan, MacroSyncState, PREFIX, REGISTRY, parse_path, path,
};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

type RemoteSignature = Vec<(String, String)>;

#[derive(Clone)]
pub(super) struct Preview {
    pub plan: MacroSyncPlan,
    pub signature: RemoteSignature,
    pub remote_current: bool,
}

fn files(
    remote: &dyn CloudSyncRemote,
    settings: &CloudSyncSettings,
    options: &LocalCloudSyncOptions,
) -> Result<Vec<String>, CloudSyncError> {
    if super::remote::snippet(settings) {
        return remote.list_sync_files(&remote_path(&options.remote_root, PREFIX));
    }
    let mut files = Vec::new();
    for entry in remote.list_sync_files(&remote_path(&options.remote_root, REGISTRY))? {
        let name = entry.rsplit('/').next().ok_or_else(invalid)?;
        let writer = Uuid::parse_str(name.strip_suffix(".bin").ok_or_else(invalid)?)
            .map_err(|_| invalid())?;
        if writer.is_nil()
            || remote.read_if_exists(&entry)?.as_deref() != Some(writer.as_bytes().as_slice())
        {
            return Err(invalid());
        }
        files.extend(remote.list_sync_files(&remote_path(
            &options.remote_root,
            &format!("{PREFIX}{writer}"),
        ))?);
        if files.len() > 20_000 {
            return Err(invalid());
        }
    }
    Ok(files)
}

fn read(
    remote: &dyn CloudSyncRemote,
    settings: &CloudSyncSettings,
    options: &LocalCloudSyncOptions,
    local: &MacroSyncState,
) -> Result<(Vec<ReplicaSnapshot>, RemoteSignature), CloudSyncError> {
    let mut entries: BTreeSet<_> = files(remote, settings, options)?.into_iter().collect();
    if let Some(pending) = &local.pending {
        entries.insert(remote_path(&options.remote_root, &path(&pending.id)));
    }
    if entries.len() > 20_000 {
        return Err(invalid());
    }
    let mut identities = BTreeMap::new();
    let mut replicas = Vec::new();
    let mut signature = Vec::new();
    for entry in entries {
        let relative = entry
            .strip_prefix(&format!("{}/", options.remote_root.trim_matches('/')))
            .unwrap_or(&entry);
        let id = parse_path(relative).ok_or_else(invalid)?;
        if identities
            .insert((id.writer, id.sequence), id.hash.clone())
            .is_some_and(|hash| hash != id.hash)
        {
            return Err(invalid());
        }
        let bytes = match remote.read_if_exists(&entry)? {
            Some(bytes) => bytes,
            None if local
                .pending
                .as_ref()
                .is_some_and(|pending| pending.id == id) =>
            {
                continue;
            }
            None => return Err(CloudSyncError::StaleRemoteRevision),
        };
        let publication =
            MacroPublication::open(&id, &bytes, options.master_password.expose_secret())
                .map_err(|_| invalid())?;
        signature.push((entry, digest(&bytes)));
        replicas.push(publication.replica);
    }
    Ok((replicas, signature))
}

pub(super) fn preview(
    store: &StoreBlockingClient,
    settings: &CloudSyncSettings,
    options: &LocalCloudSyncOptions,
    destination: &str,
    control: &CloudSyncOperationControl,
) -> Result<Preview, CloudSyncError> {
    let key = destination.to_owned();
    let password = options.master_password.clone();
    let (catalog, local) = store
        .request_fn(StoreDomain::CloudSync, move |store| {
            Ok((
                store.load_terminal_macros()?,
                store.load_macro_sync_state(&key, password.expose_secret())?,
            ))
        })
        .map_err(store_error)?;
    let (remotes, signature) = super::super::cloud_sync_provider::with_remote(
        store,
        settings,
        options,
        "selected_macro_preview",
        |remote, _| read(&control.remote(remote), settings, options, &local),
    )?;
    let plan = MacroSyncPlan::prepare(local, catalog, &remotes).map_err(|_| invalid())?;
    let remote_current = remotes.contains(&plan.replica);
    Ok(Preview {
        plan,
        signature,
        remote_current,
    })
}

pub(super) fn verify(
    store: &StoreBlockingClient,
    settings: &CloudSyncSettings,
    options: &LocalCloudSyncOptions,
    preview: &Preview,
    control: &CloudSyncOperationControl,
) -> Result<(), CloudSyncError> {
    super::super::cloud_sync_provider::with_remote(
        store,
        settings,
        options,
        "selected_macro_verify",
        |remote, _| {
            if read(
                &control.remote(remote),
                settings,
                options,
                &preview.plan.expected_state,
            )?
            .1 != preview.signature
            {
                return Err(CloudSyncError::StaleRemoteRevision);
            }
            Ok(())
        },
    )
}

fn persist(
    store: &StoreBlockingClient,
    options: &LocalCloudSyncOptions,
    destination: &str,
    state: &MacroSyncState,
) -> Result<(), CloudSyncError> {
    let key = destination.to_owned();
    let password = options.master_password.clone();
    let state = state.clone();
    store
        .request_fn(StoreDomain::CloudSync, move |store| {
            store.save_macro_sync_state(&key, password.expose_secret(), &state)
        })
        .map_err(store_error)
}

pub(super) fn publish(
    store: &StoreBlockingClient,
    settings: &CloudSyncSettings,
    options: &LocalCloudSyncOptions,
    destination: &str,
    remote: &dyn CloudSyncRemote,
    control: &CloudSyncOperationControl,
) -> Result<bool, CloudSyncError> {
    let key = destination.to_owned();
    let password = options.master_password.clone();
    let mut state = store
        .request_fn(StoreDomain::CloudSync, move |store| {
            store.load_macro_sync_state(&key, password.expose_secret())
        })
        .map_err(store_error)?;
    let mut published = false;
    loop {
        MacroPublication::reserve(&mut state, options.master_password.expose_secret())
            .map_err(|_| invalid())?;
        let Some(pending) = state.pending.clone() else {
            break;
        };
        persist(store, options, destination, &state)?;
        super::publication::ensure_settings(store, settings, control)?;
        let file = remote_path(&options.remote_root, &path(&pending.id));
        let existing = remote.read_if_exists(&file)?;
        if let Some(capacity) = remote.file_capacity()?
            && existing.is_none()
            && capacity.used >= capacity.limit
        {
            return Err(CloudSyncError::GistCapacity);
        }
        if let Some(existing) = existing {
            if existing != pending.bytes {
                return Err(invalid());
            }
        } else {
            remote.write_sync_file(&file, &pending.bytes)?;
        }
        if remote.read_if_exists(&file)?.as_deref() != Some(pending.bytes.as_slice()) {
            return Err(CloudSyncError::StaleRemoteRevision);
        }
        if !super::remote::snippet(settings) {
            remote.write_sync_file(
                &remote_path(
                    &options.remote_root,
                    &format!("{REGISTRY}/{}.bin", state.writer),
                ),
                state.writer.as_bytes(),
            )?;
        }
        state.published = Some(pending.document_hash);
        state.pending = None;
        persist(store, options, destination, &state)?;
        published = true;
        // Only this writer's older, causally covered objects can be removed.
        for old in files(remote, settings, options)? {
            let relative = old
                .strip_prefix(&format!("{}/", options.remote_root.trim_matches('/')))
                .unwrap_or(&old);
            let Some(id) = parse_path(relative) else {
                continue;
            };
            if id.writer != pending.id.writer || id.sequence >= pending.id.sequence {
                continue;
            }
            let Some(bytes) = remote.read_if_exists(&old)? else {
                continue;
            };
            let previous =
                MacroPublication::open(&id, &bytes, options.master_password.expose_secret())
                    .map_err(|_| invalid())?;
            let uploaded = MacroPublication::open(
                &pending.id,
                &pending.bytes,
                options.master_password.expose_secret(),
            )
            .map_err(|_| invalid())?;
            if nyaterm_sync::engine::causally_contains(&uploaded.replica, &previous.replica)
                .map_err(|_| invalid())?
            {
                remote.delete(&old)?;
            }
        }
    }
    Ok(published)
}

#[expect(
    clippy::too_many_arguments,
    reason = "keep source and target credentials explicit during password rotation"
)]
pub(super) fn rotate(
    store: &StoreBlockingClient,
    settings: &CloudSyncSettings,
    source_options: &LocalCloudSyncOptions,
    target_options: &LocalCloudSyncOptions,
    source: &str,
    target: &str,
    remote: &dyn CloudSyncRemote,
    control: &CloudSyncOperationControl,
) -> Result<(), CloudSyncError> {
    let key = target.to_owned();
    let password = target_options.master_password.clone();
    let mut target_state = store
        .request_fn(StoreDomain::CloudSync, move |store| {
            store.load_macro_sync_state(&key, password.expose_secret())
        })
        .map_err(store_error)?;
    if target_state.replica.is_none() {
        let key = source.to_owned();
        let password = source_options.master_password.clone();
        let (catalog, source_state) = store
            .request_fn(StoreDomain::CloudSync, move |store| {
                Ok((
                    store.load_terminal_macros()?,
                    store.load_macro_sync_state(&key, password.expose_secret())?,
                ))
            })
            .map_err(store_error)?;
        if settings
            .selection
            .enabled(nyaterm_core::sync_schema::selection::CloudSyncCategory::Commands)
        {
            let (remotes, _) = read(remote, settings, source_options, &source_state)?;
            let plan = MacroSyncPlan::prepare(source_state, catalog.clone(), &remotes)
                .map_err(|_| invalid())?;
            target_state.replica = Some(plan.replica);
            target_state.effective = nyaterm_sync::terminal_macros::project(&catalog)
                .map_err(|_| invalid())?
                .values;
        } else {
            target_state.replica = source_state.replica;
            target_state.effective = source_state.effective;
        }
        persist(store, target_options, target, &target_state)?;
    }
    publish(store, settings, target_options, target, remote, control)?;
    Ok(())
}
