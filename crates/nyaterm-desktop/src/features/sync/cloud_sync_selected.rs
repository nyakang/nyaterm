//! Selected synchronization owns orchestration; Store owns the atomic apply.
mod macros;
mod publication;
mod remote;
mod rotation;
use super::cloud_sync_v4::{ConflictSummary, PreviewSummary, SyncReport};
use nyaterm_core::cloud_sync::control::CloudSyncOperationControl;
use nyaterm_core::sync_schema::keybindings::KeybindingPlatform;
use nyaterm_core::sync_schema::selection::CloudSyncCategory;
use nyaterm_core::sync_schema::{SECRET_KINDS, SyncFieldId};
use nyaterm_core::{CloudSyncError, CloudSyncSettings, LocalCloudSyncOptions};
use nyaterm_store::sync_selection::PreparedSelectedApply;
use nyaterm_store::{StoreBlockingClient, StoreClientError, StoreDomain};
use nyaterm_sync::engine::{SyncReplica, digest};
pub(super) use rotation::rotate_password;
use std::collections::BTreeSet;
use uuid::Uuid;

pub(super) struct Preview {
    macros: Option<macros::Preview>,
    pub apply: PreparedSelectedApply,
    pub migration: bool,
    browser_upgrade: bool,
    signature: Vec<(String, String)>,
    legacy_inputs: Vec<String>,
    remote_current: bool,
    receipt: String,
    restored: bool,
    presentation: PreviewSummary,
}

impl Preview {
    pub(super) fn presentation(&self) -> &PreviewSummary {
        &self.presentation
    }

    pub(super) fn restored_unchanged(&self) -> bool {
        self.restored
            && self.presentation.local_edits == 0
            && self.presentation.conflicts.is_empty()
            && self.apply.local.pending.is_empty()
            && self.apply.plan.expected_local.edited.is_empty()
            && self
                .presentation
                .categories
                .iter()
                .all(|c| c.added + c.modified + c.deleted == 0)
            && self
                .macros
                .as_ref()
                .is_none_or(|m| m.plan.expected_state.pending.is_none())
    }

    /// A local diff cannot tell whether edits have already reached every channel.
    pub(super) fn up_to_date(&self) -> bool {
        let plan = &self.apply.plan;
        let local = &self.apply.local;
        if self.restored_unchanged() {
            return self.presentation.needs_setup.is_empty()
                && self.presentation.deferred.is_empty();
        }
        if self.migration
            || !self.remote_current
            || !self.presentation.conflicts.is_empty()
            || !self.presentation.needs_setup.is_empty()
            || !self.presentation.deferred.is_empty()
            || !local.deferred.is_empty()
            || !local.pending.is_empty()
            || plan.effective != plan.expected_local.values
            || !plan.expected_local.edited.is_empty()
        {
            return false;
        }
        // A merge can copy already published operations between categories.
        // Compare the exact outgoing channel documents, as publish() does.
        let mut next = local.published.clone();
        for (key, category) in &plan.categories {
            next.0.entry(key.clone()).or_default().replica = Some(category.replica.clone());
        }
        for extensions in [false, true] {
            if CloudSyncCategory::ALL
                .into_iter()
                .any(|c| c.default_enabled() != extensions && plan.selection.enabled(c))
            {
                let Ok(expected) = next.publication(extensions) else {
                    return false;
                };
                if !local
                    .published
                    .publication(extensions)
                    .is_ok_and(|previous| expected == previous)
                {
                    return false;
                }
            }
        }
        self.macros.as_ref().is_none_or(|preview| {
            let plan = &preview.plan;
            let state = &plan.expected_state;
            state.pending.is_none()
                && plan.conflicts.is_empty()
                && state.replica.as_ref() == Some(&plan.replica)
                && state.effective == plan.effective
                && (plan.replica.values.is_empty()
                    || (state.published.as_deref() == Some(&digest(&plan.replica.document))
                        && preview.remote_current))
        })
    }

    #[cfg(test)]
    pub fn summary(&self) -> PreviewSummary {
        self.presentation.clone()
    }

    fn refresh(
        &mut self,
        store: &StoreBlockingClient,
        password: &str,
    ) -> Result<(), CloudSyncError> {
        let prepared = self.apply.clone();
        let password = nyaterm_core::SecretString::from(password);
        let application = store
            .request_fn(StoreDomain::CloudSync, move |store| {
                store.inspect_selected_application(&prepared, password.expose_secret())
            })
            .map_err(store_error)?;
        let mut summary = PreviewSummary {
            migration: self.migration,
            browser_upgrade: self.browser_upgrade,
            resources: self
                .apply
                .plan
                .effective
                .keys()
                .filter_map(|key| SyncFieldId::from_key(key))
                .filter(|field| {
                    field.field == "$present"
                        && self.apply.plan.selection.includes(&field.resource.kind)
                })
                .count(),
            ..Default::default()
        };
        summary.deferred = application.deferred.iter().map(field_label).collect();
        let plan = &self.apply.plan;
        summary.deferred_resources = super::preview_summary::deferred_resources(
            &application.deferred,
            &plan.expected_local.values,
            &plan.effective,
        );
        summary.categories = super::preview_summary::categories(
            &plan.selection,
            &plan.expected_local.values,
            &application.effective,
            &application.deferred,
            &plan.conflicts,
        );
        for (key, branch) in &plan.categories {
            let empty = Default::default();
            let before = self
                .apply
                .local
                .state
                .0
                .get(key)
                .map_or(&empty, |base| &base.effective);
            summary.local_edits +=
                super::preview_summary::local_edits(before, &branch.expected_local.values);
        }
        for (index, conflict) in self.apply.plan.conflicts.iter().enumerate() {
            let category =
                CloudSyncCategory::for_kind(&conflict.field.resource.kind).ok_or_else(invalid)?;
            let replica = SyncReplica::load(
                &self.apply.plan.categories[category.key()].replica,
                Uuid::nil(),
            )
            .map_err(|_| invalid())?;
            let expected = self
                .apply
                .plan
                .expected_local
                .values
                .get(&conflict.field.key());
            let local_candidate = conflict.candidates.iter().position(|candidate| {
                if candidate.value == "deleted" {
                    expected.is_none()
                } else {
                    expected.is_some_and(|value| {
                        replica
                            .candidate_value(candidate)
                            .is_ok_and(|candidate| candidate == value)
                    })
                }
            });
            summary.conflicts.push(ConflictSummary {
                index,
                field: field_label(&conflict.field),
                local_candidate,
                candidate_ids: conflict
                    .candidates
                    .iter()
                    .map(|value| value.value.clone())
                    .collect(),
                operation_ids: conflict
                    .candidates
                    .iter()
                    .map(|value| value.operation.clone())
                    .collect(),
                choices: conflict
                    .candidates
                    .iter()
                    .enumerate()
                    .map(|(index, candidate)| {
                        if candidate.value == "deleted" {
                            "∅".into()
                        } else if SECRET_KINDS.contains(&conflict.field.resource.kind.as_str()) {
                            format!("•••• ({})", index + 1)
                        } else {
                            replica
                                .candidate_value(candidate)
                                .ok()
                                .and_then(|value| value.decode().ok())
                                .map(|value| value.to_string())
                                .unwrap_or_else(|| "?".into())
                        }
                    })
                    .collect(),
            });
        }
        if let Some(macros) = &self.macros {
            let replica =
                SyncReplica::load(&macros.plan.replica, Uuid::nil()).map_err(|_| invalid())?;
            let current = nyaterm_sync::terminal_macros::project(&macros.plan.expected_catalog)
                .map_err(|_| invalid())?;
            let resources = macros
                .plan
                .effective
                .keys()
                .filter_map(|key| SyncFieldId::from_key(key))
                .filter(|field| field.field == "$present")
                .count();
            summary.resources += resources;
            summary.local_edits += super::preview_summary::local_edits(
                &macros.plan.expected_state.effective,
                &current.values,
            );
            if let Some(category) = summary
                .categories
                .iter_mut()
                .find(|item| item.category == CloudSyncCategory::Commands)
            {
                category.resources += resources;
                category.conflicts += macros.plan.conflicts.len();
                for document in macros.plan.catalog().map_err(|_| invalid())?.macros {
                    match macros
                        .plan
                        .expected_catalog
                        .macros
                        .iter()
                        .find(|old| old.id == document.id)
                    {
                        None => category.added += 1,
                        Some(old) if old != &document => category.modified += 1,
                        _ => {}
                    }
                }
                let next = macros.plan.catalog().map_err(|_| invalid())?;
                category.deleted += macros
                    .plan
                    .expected_catalog
                    .macros
                    .iter()
                    .filter(|old| !next.macros.iter().any(|item| item.id == old.id))
                    .count();
            }
            for (offset, conflict) in macros.plan.conflicts.iter().enumerate() {
                let expected = current.values.get(&conflict.field.key());
                summary.conflicts.push(ConflictSummary {
                    index: self.apply.plan.conflicts.len() + offset,
                    field: field_label(&conflict.field),
                    local_candidate: conflict.candidates.iter().position(|candidate| {
                        if candidate.value == "deleted" {
                            expected.is_none()
                        } else {
                            expected.is_some_and(|expected| {
                                replica
                                    .candidate_value(candidate)
                                    .is_ok_and(|value| value == expected)
                            })
                        }
                    }),
                    candidate_ids: conflict
                        .candidates
                        .iter()
                        .map(|candidate| candidate.value.clone())
                        .collect(),
                    operation_ids: conflict
                        .candidates
                        .iter()
                        .map(|candidate| candidate.operation.clone())
                        .collect(),
                    choices: conflict
                        .candidates
                        .iter()
                        .map(|candidate| {
                            if candidate.value == "deleted" {
                                "∅".into()
                            } else {
                                replica
                                    .candidate_value(candidate)
                                    .ok()
                                    .and_then(|value| value.decode().ok())
                                    .map(|value| value.to_string())
                                    .unwrap_or_default()
                            }
                        })
                        .collect(),
                });
            }
        }
        summary.needs_setup = application
            .needs_setup
            .into_iter()
            .filter(|issue| plan.selection.includes(&issue.resource.kind))
            .collect();
        summary.can_restore = self.migration
            && self.apply.expected_record.is_none()
            && self.apply.local.state.0.is_empty()
            && self.apply.local.pending.is_empty()
            && summary.resources > 0
            && summary.local_edits == 0
            && summary.conflicts.is_empty()
            && self.macros.as_ref().is_none_or(|m| {
                m.plan.expected_catalog.macros.is_empty()
                    && m.plan.expected_state.pending.is_none()
                    && m.plan.expected_state.replica.is_none()
            });
        self.presentation = summary;
        Ok(())
    }

    pub fn resolve_batch(
        &mut self,
        store: &StoreBlockingClient,
        password: &str,
        decisions: &[(usize, usize)],
    ) -> Result<usize, CloudSyncError> {
        let conflicts = self.apply.plan.conflicts.clone();
        let macro_conflicts = self
            .macros
            .as_ref()
            .map(|value| value.plan.conflicts.clone())
            .unwrap_or_default();
        let mut seen = BTreeSet::new();
        for (index, choice) in decisions {
            if !seen.insert(*index) {
                continue;
            }
            if *index >= conflicts.len() {
                let conflict = macro_conflicts
                    .get(*index - conflicts.len())
                    .ok_or_else(invalid)?;
                let candidate = conflict.candidates.get(*choice).ok_or_else(invalid)?;
                self.macros
                    .as_mut()
                    .ok_or_else(invalid)?
                    .plan
                    .resolve(conflict, candidate)
                    .map_err(|_| invalid())?;
                continue;
            }
            let conflict = conflicts.get(*index).ok_or_else(invalid)?;
            let candidate = conflict.candidates.get(*choice).ok_or_else(invalid)?;
            self.apply
                .plan
                .resolve(conflict, candidate)
                .map_err(|_| invalid())?;
        }
        self.refresh(store, password)?;
        self.presentation.can_restore = false;
        self.restored = false;
        Ok(seen.len())
    }
}

pub(super) fn destination(settings: &CloudSyncSettings, options: &LocalCloudSyncOptions) -> String {
    let target = match settings.provider.as_str() {
        "github_gist" => serde_json::json!([settings.github_gist.gist_id]),
        "gitee_snippet" => serde_json::json!([
            settings.gitee_snippet.api_endpoint,
            settings.gitee_snippet.gist_id
        ]),
        "local_directory" => serde_json::json!([options.remote_dir]),
        "webdav" => serde_json::json!([
            settings.webdav.endpoint,
            settings.webdav.root,
            settings.webdav.username
        ]),
        "s3" => serde_json::json!([
            settings.s3.endpoint,
            settings.s3.bucket,
            settings.s3.region,
            settings.s3.root,
            settings.s3.virtual_host_style
        ]),
        "google_drive" => {
            serde_json::json!([settings.google_drive.root, settings.google_drive.client_id])
        }
        "onedrive" => serde_json::json!([settings.onedrive.root, settings.onedrive.client_id]),
        "aliyun_drive" => serde_json::json!([
            settings.aliyun_drive.root,
            settings.aliyun_drive.client_id,
            settings.aliyun_drive.drive_type
        ]),
        _ => serde_json::Value::Null,
    };
    digest(
        serde_json::json!([
            "selected-sync-v1",
            settings.provider,
            options.remote_root,
            target
        ])
        .to_string()
        .as_bytes(),
    )
}

fn drive_provider(settings: &CloudSyncSettings) -> bool {
    matches!(
        settings.provider.as_str(),
        "google_drive" | "onedrive" | "aliyun_drive"
    )
}

pub(super) fn resolved_destination(
    store: &StoreBlockingClient,
    settings: &CloudSyncSettings,
    options: &LocalCloudSyncOptions,
    control: &CloudSyncOperationControl,
) -> Result<String, CloudSyncError> {
    if !drive_provider(settings) {
        return Ok(destination(settings, options));
    }
    super::cloud_sync_provider::with_remote(
        store,
        settings,
        options,
        "selected_identity",
        |remote, _| remote_destination(settings, options, &control.remote(remote)),
    )
}

pub(super) fn remote_destination(
    settings: &CloudSyncSettings,
    options: &LocalCloudSyncOptions,
    remote: &dyn nyaterm_core::CloudSyncRemote,
) -> Result<String, CloudSyncError> {
    let base = destination(settings, options);
    if !drive_provider(settings) {
        return Ok(base);
    }
    let identity = remote.destination_identity()?.ok_or_else(invalid)?;
    Ok(digest(
        serde_json::json!([base, identity]).to_string().as_bytes(),
    ))
}

pub(super) fn preview(
    store: &StoreBlockingClient,
    settings: &CloudSyncSettings,
    options: &LocalCloudSyncOptions,
    control: &CloudSyncOperationControl,
) -> Result<Preview, CloudSyncError> {
    if settings.selection.is_empty() {
        return Err(CloudSyncError::Disabled);
    }
    control.checkpoint()?;
    let target = resolved_destination(store, settings, options, control)?;
    let password = options.master_password.clone();
    let selection = settings.selection.clone();
    let platform = KeybindingPlatform::current().ok_or_else(invalid)?;
    let key = target.clone();
    let mut view = store
        .request_fn(StoreDomain::CloudSync, move |store| {
            store.load_selected_view(&key, password.expose_secret(), &selection, platform)
        })
        .map_err(store_error)?;
    if view.record_hash.is_none() {
        let old_key = super::cloud_sync_v4::destination(settings, options);
        let password = options.master_password.clone();
        let legacy = store
            .request_fn(StoreDomain::CloudSync, move |store| {
                store.load_v4_replica(&old_key, password.expose_secret())
            })
            .map_err(store_error)?;
        if let Some((legacy, _)) = legacy
            && legacy.pending.is_none()
            && let Some(snapshot) = legacy.replica
            && legacy.published_document.as_deref() == Some(digest(&snapshot.document).as_str())
        {
            // Only verified history may seed closed categories. An old pending
            // upload stays in its original record and cannot bypass a new opt-out.
            let mut replica = SyncReplica::load(&snapshot, Uuid::nil()).map_err(|_| invalid())?;
            let fixed = replica.fixed_snapshot().map_err(|_| invalid())?;
            for category in CloudSyncCategory::ALL
                .into_iter()
                .filter(|category| category.default_enabled())
            {
                let mut effective = legacy.effective.clone();
                nyaterm_core::sync_schema::selection::CloudSyncSelection::only(category)
                    .filter_values(&mut effective);
                let branch = nyaterm_sync::selection::CategoryBranch {
                    replica: Some(fixed.clone()),
                    effective,
                };
                view.record
                    .state
                    .0
                    .insert(category.key().into(), branch.clone());
                view.record
                    .published
                    .0
                    .insert(category.key().into(), branch);
            }
        }
    }
    // read() can import newly discovered legacy heads. Only a previously
    // acknowledged head can prove the compatibility channel is current.
    let known_heads = view
        .record
        .legacy_inputs
        .keys()
        .cloned()
        .collect::<BTreeSet<_>>();
    let sources = super::cloud_sync_provider::with_remote(
        store,
        settings,
        options,
        "selected_prepare",
        |remote, _| {
            if remote_destination(settings, options, &control.remote(remote))? != target {
                return Err(CloudSyncError::CredentialsChanged);
            }
            remote::read(
                store,
                settings,
                options,
                &control.remote(remote),
                &mut view.record,
            )
        },
    )?;
    let plan = view
        .record
        .state
        .prepare(
            settings.selection.clone(),
            view.projection,
            &sources.basic,
            &sources.extensions,
            platform,
        )
        .map_err(|_| invalid())?;
    let browser_upgrade = plan.categories.values().any(|p| p.replica.schema == 6)
        && !view
            .record
            .state
            .0
            .values()
            .any(|b| b.replica.as_ref().is_some_and(|r| r.schema == 6));
    let macro_preview = if settings.selection.enabled(CloudSyncCategory::Commands) {
        Some(macros::preview(store, settings, options, &target, control)?)
    } else {
        None
    };
    let has_basic = CloudSyncCategory::ALL
        .into_iter()
        .any(|c| c.default_enabled() && settings.selection.enabled(c));
    let compatibility_current = !has_basic
        || matches!(sources.legacy_inputs.as_slice(), [head]
        if known_heads.contains(head) && view.record.published.publication(false).ok().as_ref() == view.record.legacy_inputs.get(head));
    // A cached receipt alone does not prove that a non-empty extension
    // channel is still visible on the remote. Empty channels need no object.
    let extensions_current = CloudSyncCategory::ALL
        .into_iter()
        .filter(|category| !category.default_enabled())
        .filter_map(|category| plan.categories.get(category.key()))
        .all(|branch| {
            branch.replica.values.is_empty() || sources.extensions.contains(&branch.replica)
        });
    let receipt = digest(
        &serde_json::to_vec(&(
            &settings.selection,
            &sources.signature,
            macro_preview.as_ref().map(|m| &m.signature),
        ))
        .map_err(|_| invalid())?,
    );
    let mut preview = Preview {
        restored: view.restore_receipt.as_ref() == Some(&receipt),
        receipt,
        remote_current: compatibility_current && extensions_current,
        macros: macro_preview,
        migration: !view.record.migration_complete || browser_upgrade,
        browser_upgrade,
        apply: PreparedSelectedApply {
            destination: target,
            expected_record: view.record_hash,
            generation: view.generation,
            settings_hash: view.settings_hash,
            local: view.record,
            plan,
        },
        signature: sources.signature,
        legacy_inputs: sources.legacy_inputs,
        presentation: PreviewSummary::default(),
    };
    preview.refresh(store, options.master_password.expose_secret())?;
    Ok(preview)
}

pub(super) fn needs_remote(
    store: &StoreBlockingClient,
    settings: &CloudSyncSettings,
    options: &LocalCloudSyncOptions,
) -> Result<bool, CloudSyncError> {
    if settings.selection.is_empty() {
        return Ok(false);
    }
    // Macro publications have independent heads; the basic-channel cache cannot prove them unchanged.
    if settings.selection.enabled(CloudSyncCategory::Commands) {
        return Ok(true);
    }
    if drive_provider(settings) {
        return Ok(true);
    }
    let key = destination(settings, options);
    let password = options.master_password.clone();
    let selection = settings.selection.clone();
    let platform = KeybindingPlatform::current().ok_or_else(invalid)?;
    let view = store
        .request_fn(StoreDomain::CloudSync, move |store| {
            store.load_selected_view(&key, password.expose_secret(), &selection, platform)
        })
        .map_err(store_error)?;
    if !view.record.migration_complete {
        return Ok(true);
    }
    if view.record.pending.values().any(|ticket| {
        CloudSyncCategory::ALL
            .into_iter()
            .filter(|category| category.default_enabled() != ticket.extensions)
            .all(|category| {
                !ticket.selection.enabled(category) || settings.selection.enabled(category)
            })
    }) {
        return Ok(true);
    }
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
    Ok(plan.categories.iter().any(|(key, plan)| {
        view.record
            .state
            .0
            .get(key)
            .and_then(|branch| branch.replica.as_ref())
            != Some(&plan.replica)
            || view
                .record
                .published
                .0
                .get(key)
                .and_then(|branch| branch.replica.as_ref())
                != Some(&plan.replica)
    }))
}

pub(super) fn apply_and_publish(
    store: &StoreBlockingClient,
    settings: &CloudSyncSettings,
    options: &LocalCloudSyncOptions,
    preview: Preview,
    control: &CloudSyncOperationControl,
) -> Result<SyncReport, CloudSyncError> {
    apply_reviewed(store, settings, options, preview, control, false)
}

pub(super) fn apply_reviewed(
    store: &StoreBlockingClient,
    settings: &CloudSyncSettings,
    options: &LocalCloudSyncOptions,
    preview: Preview,
    control: &CloudSyncOperationControl,
    restore: bool,
) -> Result<SyncReport, CloudSyncError> {
    if restore && !preview.presentation.can_restore {
        return Err(CloudSyncError::LocalChangedDuringSync);
    }
    let needs_setup = preview.presentation.needs_setup.len();
    if settings.selection.is_empty() {
        return Err(CloudSyncError::Disabled);
    }
    if preview.apply.destination != resolved_destination(store, settings, options, control)?
        || preview.apply.plan.selection != settings.selection
    {
        return Err(CloudSyncError::LocalChangedDuringSync);
    }
    // Re-reading does not rebase decisions. The Store checks the same local
    // generation and saved settings immediately before the atomic commit.
    let mut verification = preview.apply.local.clone();
    super::cloud_sync_provider::with_remote(
        store,
        settings,
        options,
        "selected_verify",
        |remote, _| {
            if remote_destination(settings, options, &control.remote(remote))?
                != preview.apply.destination
            {
                return Err(CloudSyncError::CredentialsChanged);
            }
            let sources = remote::read(
                store,
                settings,
                options,
                &control.remote(remote),
                &mut verification,
            )?;
            if sources.signature != preview.signature {
                return Err(CloudSyncError::StaleRemoteRevision);
            }
            Ok(())
        },
    )?;
    if let Some(macros) = &preview.macros {
        macros::verify(store, settings, options, macros, control)?;
    }
    if preview.migration {
        store
            .export_verified_v4_safety_backup(
                options.config_dir.join(format!(
                    "cloud-sync-selection-safety-{}.nya",
                    Uuid::new_v4()
                )),
                options.master_password.clone(),
            )
            .map_err(|error| match error {
                nyaterm_store::safety_backup::VerifiedBackupError::Export(error) => {
                    store_error(error)
                }
                nyaterm_store::safety_backup::VerifiedBackupError::Decode(error) => {
                    CloudSyncError::PortableSnapshot(error)
                }
                nyaterm_store::safety_backup::VerifiedBackupError::Sync(_)
                | nyaterm_store::safety_backup::VerifiedBackupError::Read(_) => invalid(),
            })?;
    }
    let conflicts = preview.apply.plan.conflicts.len()
        + preview
            .macros
            .as_ref()
            .map_or(0, |macros| macros.plan.conflicts.len());
    if preview.restored_unchanged() {
        control.checkpoint()?;
        super::cloud_sync_v4::record_sync(store);
        return Ok(SyncReport {
            restored: false,
            needs_setup,
            conflicts,
            deferred: preview.presentation.deferred,
            kept: vec![],
            verified: true,
            published: false,
            publication_error: None,
        });
    }
    let macro_plan = preview.macros.map(|value| value.plan);
    let key = preview.apply.destination.clone();
    let password = options.master_password.clone();
    control.begin_commit()?;
    let record = store
        .request_fn(StoreDomain::CloudSync, move |store| {
            if restore {
                return store.restore_selected_plan(
                    preview.apply,
                    password.expose_secret(),
                    macro_plan.as_ref(),
                    &preview.receipt,
                );
            }
            store.apply_selected_plan_with_macros(
                preview.apply,
                password.expose_secret(),
                macro_plan.as_ref(),
            )
        })
        .map_err(store_error)?;
    let deferred = record.deferred.iter().map(field_label).collect();
    if restore {
        super::cloud_sync_v4::record_sync(store);
        return Ok(SyncReport {
            restored: true,
            needs_setup,
            conflicts,
            deferred,
            kept: vec![],
            verified: true,
            published: false,
            publication_error: None,
        });
    }
    let outcome = super::cloud_sync_provider::with_remote(
        store,
        settings,
        options,
        "selected_publish",
        |remote, _| {
            if remote_destination(settings, options, &control.remote(remote))? != key {
                return Err(CloudSyncError::CredentialsChanged);
            }
            let macros_published = if settings.selection.enabled(CloudSyncCategory::Commands) {
                macros::publish(
                    store,
                    settings,
                    options,
                    &key,
                    &control.remote(remote),
                    control,
                )?
            } else {
                false
            };
            publication::publish(
                store,
                settings,
                options,
                &control.remote(remote),
                &key,
                &preview.legacy_inputs,
                control,
            )
            .map(|published| published || macros_published)
        },
    );
    let mut report = SyncReport {
        restored: false,
        needs_setup,
        conflicts,
        deferred,
        kept: Vec::new(),
        verified: outcome.is_ok(),
        published: false,
        publication_error: None,
    };
    match outcome {
        Ok(published) => report.published = published,
        Err(error) => report.publication_error = Some(error.to_string()),
    }
    Ok(report)
}

fn field_label(field: &SyncFieldId) -> String {
    format!(
        "{} / {} / {}",
        field.resource.kind, field.resource.id, field.field
    )
}
fn invalid() -> CloudSyncError {
    CloudSyncError::Remote("Invalid selected cloud sync data".into())
}
fn store_error(error: StoreClientError) -> CloudSyncError {
    super::cloud_sync_v4::store_error(error)
}

#[cfg(test)]
mod tests;
