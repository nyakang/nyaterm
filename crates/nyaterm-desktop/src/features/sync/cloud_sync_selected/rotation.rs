use super::{invalid, publication, remote, resolved_destination, store_error};
use nyaterm_core::cloud_sync::{CloudSyncRemote, control::CloudSyncOperationControl, remote_path};
use nyaterm_core::{CloudSyncError, CloudSyncSettings, LocalCloudSyncOptions, SecretString};
use nyaterm_store::{StoreBlockingClient, StoreDomain};
use uuid::Uuid;

pub(in crate::features::sync) fn rotate_password(
    store: &StoreBlockingClient,
    settings: &CloudSyncSettings,
    options: &LocalCloudSyncOptions,
    next_password: SecretString,
    control: &CloudSyncOperationControl,
) -> Result<CloudSyncSettings, CloudSyncError> {
    let source = resolved_destination(store, settings, options, control)?;
    let key = source.clone();
    let password = next_password.clone();
    let staged = store
        .request_fn(StoreDomain::CloudSync, move |store| {
            store.load_selected_password_rotation(&key, password.expose_secret())
        })
        .map_err(store_error)?;
    let staged = if let Some(staged) = staged {
        staged
    } else {
        // Rotation preserves captured histories even for currently closed
        // categories. It does not export new local values from those categories.
        let apply = if settings.selection.is_empty() {
            let key = source.clone();
            let password = options.master_password.clone();
            let selection = settings.selection.clone();
            let platform = nyaterm_core::sync_schema::keybindings::KeybindingPlatform::current()
                .ok_or_else(invalid)?;
            let view = store
                .request_fn(StoreDomain::CloudSync, move |store| {
                    store.load_selected_view(&key, password.expose_secret(), &selection, platform)
                })
                .map_err(store_error)?;
            let plan = view
                .record
                .state
                .prepare(
                    settings.selection.clone(),
                    view.projection,
                    &[],
                    &[],
                    platform,
                )
                .map_err(|_| invalid())?;
            nyaterm_store::sync_selection::PreparedSelectedApply {
                destination: source.clone(),
                expected_record: view.record_hash,
                generation: view.generation,
                settings_hash: view.settings_hash,
                local: view.record,
                plan,
            }
        } else {
            super::preview(store, settings, options, control)?.apply
        };
        if !apply.local.migration_complete {
            return Err(CloudSyncError::Remote(
                "Complete the sync preview before rotating the master password".into(),
            ));
        }
        let root = remote_path(
            &options.remote_root,
            &format!("rotation-{}", Uuid::new_v4()),
        );
        let mut target_options = options.clone();
        target_options.remote_root = root.clone();
        let target = resolved_destination(store, settings, &target_options, control)?;
        let password = next_password.clone();
        store
            .request_fn(StoreDomain::CloudSync, move |store| {
                store.stage_selected_password_rotation(
                    apply,
                    password.expose_secret(),
                    &target,
                    &root,
                )
            })
            .map_err(store_error)?
    };
    let mut target_options = options.clone();
    target_options.remote_root = staged.remote_root.clone();
    target_options.master_password = next_password;
    let mut target_settings = settings.clone();
    target_settings.remote_root = staged.remote_root.clone();
    super::super::cloud_sync_provider::with_remote(
        store,
        settings,
        &target_options,
        "selected_password_rotation",
        |remote_adapter, _| {
            let remote_adapter = control.remote(remote_adapter);
            if super::remote_destination(settings, options, &remote_adapter)? != source {
                return Err(CloudSyncError::CredentialsChanged);
            }
            if let Some(capacity) = remote_adapter.file_capacity()? {
                let present = remote_adapter
                    .list_sync_files(&target_options.remote_root)?
                    .len();
                let required = 5 + staged
                    .publications
                    .iter()
                    .filter(|ticket| ticket.extensions)
                    .count();
                if capacity
                    .used
                    .saturating_add(required.saturating_sub(present))
                    > capacity.limit
                {
                    return Err(CloudSyncError::GistCapacity);
                }
            }
            let existing = nyaterm_core::cloud_sync::read_legacy_sync_branches(
                store,
                &remote_adapter,
                &target_options,
            )?;
            let expected_hash = staged.compatibility.sync_content_hash()?;
            if existing
                .iter()
                .any(|snapshot| snapshot.sync_content_hash().ok().as_ref() != Some(&expected_hash))
            {
                return Err(invalid());
            }
            let inputs = existing
                .iter()
                .map(|snapshot| snapshot.source_payload_hash().to_owned())
                .collect::<Vec<_>>();
            let mut state = store
                .request_fn(StoreDomain::CloudSync, |store| {
                    store.load_cloud_sync_state()
                })
                .map_err(store_error)?;
            state.last_synced_clock = None;
            nyaterm_core::cloud_sync::publish_merged_sync_snapshot(
                store,
                &remote_adapter,
                &target_options,
                &state,
                &staged.compatibility,
                &inputs,
                control,
            )?;
            let macro_target =
                super::remote_destination(settings, &target_options, &remote_adapter)?;
            super::macros::rotate(
                store,
                settings,
                options,
                &target_options,
                &source,
                &macro_target,
                &remote_adapter,
                control,
            )?;
            for ticket in &staged.publications {
                if !ticket.extensions && remote::snippet(settings) {
                    continue;
                }
                publication::upload(&remote_adapter, &target_settings, &target_options, ticket)?;
            }
            Ok(())
        },
    )?;
    control.begin_commit()?;
    store
        .request_fn(StoreDomain::CloudSync, move |store| {
            store.commit_verified_selected_password_rotation(&staged.ticket)?;
            store.load_cloud_sync_settings()
        })
        .map_err(store_error)
}
