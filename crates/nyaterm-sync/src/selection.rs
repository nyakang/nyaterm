//! A separate causal branch for each device-local participation category.
//!
//! A disabled branch must not observe remote changes. Retaining just its old
//! effective values is insufficient: a later local edit would otherwise be
//! authored after the unseen remote edit and silently supersede it.
use std::collections::BTreeMap;

use nyaterm_core::sync_schema::keybindings::KeybindingPlatform;
use nyaterm_core::sync_schema::selection::{CloudSyncCategory, CloudSyncSelection};
use nyaterm_core::sync_schema::{SyncProjection, SyncValues};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::engine::{
    ReplicaSnapshot, SyncCandidate, SyncConflict, SyncError, SyncPlan, SyncReplica, prepare,
};

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CategoryBranch {
    pub replica: Option<ReplicaSnapshot>,
    pub effective: SyncValues,
}

/// Stored in the versioned selection envelope, never in released LocalReplica
/// documents whose readers reject unknown fields.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SelectionState(pub BTreeMap<String, CategoryBranch>);

#[derive(Clone)]
pub struct SelectionPlan {
    pub expected_local: SyncProjection,
    pub selection: CloudSyncSelection,
    pub categories: BTreeMap<String, SyncPlan>,
    pub effective: SyncValues,
    pub conflicts: Vec<SyncConflict>,
    pub platform: KeybindingPlatform,
}

impl SelectionPlan {
    pub fn validate(&self) -> Result<(), SyncError> {
        let mut selected = SyncValues::new();
        let mut expected_keys = std::collections::BTreeSet::new();
        for category in CloudSyncCategory::ALL {
            if !self.selection.enabled(category) {
                continue;
            }
            expected_keys.insert(category.key().to_owned());
            let policy = CloudSyncSelection::only(category);
            let plan = self
                .categories
                .get(category.key())
                .ok_or(SyncError::InvalidReplica)?;
            let mut expected = self.expected_local.clone();
            policy.filter_projection(&mut expected);
            if category == CloudSyncCategory::Keybindings {
                self.platform.retain_platform(&mut expected.values);
                expected
                    .edited
                    .retain(|field| self.platform.action(&field.resource.id).is_some());
            }
            if plan.expected_local != expected || plan.scope != policy.scope() {
                return Err(SyncError::StalePlan);
            }
            let replica = SyncReplica::load(&plan.replica, Uuid::nil())?;
            let mut effective = replica.materialize(&expected.values, &plan.scope)?;
            policy.filter_values(&mut effective);
            if category == CloudSyncCategory::Keybindings {
                self.platform.retain_platform(&mut effective);
            }
            if effective != plan.effective {
                return Err(SyncError::InvalidReplica);
            }
            selected.extend(effective);
        }
        if self
            .categories
            .keys()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
            != expected_keys
            || self.effective
                != self
                    .selection
                    .overlay(&self.expected_local.values, &selected)
        {
            return Err(SyncError::InvalidReplica);
        }
        Ok(())
    }
    /// A choice is authorized only for the still-selected category and exact
    /// conflict candidates from this preview. Values remain references here;
    /// resolving a credential never exposes its plaintext to presentation.
    pub fn resolve(
        &mut self,
        conflict: &SyncConflict,
        candidate: &SyncCandidate,
    ) -> Result<(), SyncError> {
        let category = CloudSyncCategory::for_kind(&conflict.field.resource.kind)
            .ok_or(SyncError::Excluded)?;
        if !self.selection.enabled(category)
            || (category == CloudSyncCategory::Keybindings
                && self.platform.action(&conflict.field.resource.id).is_none())
        {
            return Err(SyncError::Excluded);
        }
        if !self.conflicts.contains(conflict) {
            return Err(SyncError::StaleConflict);
        }
        let plan = self
            .categories
            .get_mut(category.key())
            .ok_or(SyncError::Excluded)?;
        let mut replica = SyncReplica::load(&plan.replica, Uuid::new_v4())?;
        replica.resolve(conflict, candidate, &plan.scope)?;
        let policy = CloudSyncSelection::only(category);
        plan.effective = replica.materialize(&plan.expected_local.values, &plan.scope)?;
        policy.filter_values(&mut plan.effective);
        if category == CloudSyncCategory::Keybindings {
            self.platform.retain_platform(&mut plan.effective);
        }
        plan.conflicts = replica
            .conflicts()?
            .into_iter()
            .filter(|conflict| {
                policy.includes(&conflict.field.resource.kind)
                    && (category != CloudSyncCategory::Keybindings
                        || self.platform.action(&conflict.field.resource.id).is_some())
            })
            .collect();
        plan.replica = replica.snapshot();
        let selected = self
            .categories
            .values()
            .flat_map(|plan| plan.effective.clone())
            .collect();
        self.effective = self
            .selection
            .overlay(&self.expected_local.values, &selected);
        self.conflicts = self
            .categories
            .values()
            .flat_map(|plan| plan.conflicts.clone())
            .collect();
        Ok(())
    }
}

impl SelectionState {
    pub fn prepare(
        &self,
        selection: CloudSyncSelection,
        current: SyncProjection,
        basic: &[ReplicaSnapshot],
        extensions: &[ReplicaSnapshot],
        platform: KeybindingPlatform,
    ) -> Result<SelectionPlan, SyncError> {
        // Never combine the schema-5 fixed inventory with a schema-4 extended
        // inventory. Fixed replicas deliberately omit optional value bytes.
        if extensions.iter().any(|snapshot| snapshot.schema != 4) {
            return Err(SyncError::InvalidReplica);
        }
        let mut categories = BTreeMap::new();
        let mut selected = SyncValues::new();
        let mut conflicts = Vec::new();
        for category in CloudSyncCategory::ALL {
            if !selection.enabled(category) {
                continue;
            }
            let policy = CloudSyncSelection::only(category);
            let mut projection = current.clone();
            policy.filter_projection(&mut projection);
            let branch = self.0.get(category.key()).cloned().unwrap_or_default();
            let mut baseline = branch.effective.clone();
            if category == CloudSyncCategory::Keybindings {
                // A copied/restored database may have a baseline from another
                // platform. Its absence here must not publish a deletion.
                platform.retain_platform(&mut baseline);
                platform.retain_platform(&mut projection.values);
                projection
                    .edited
                    .retain(|field| platform.action(&field.resource.id).is_some());
            }
            let mut plan = prepare(
                // Each independent branch needs its own actor; sharing an
                // actor across branches would reuse Automerge operation IDs.
                Uuid::new_v4(),
                branch.replica.as_ref(),
                &baseline,
                projection,
                if category.default_enabled() {
                    basic
                } else {
                    extensions
                },
                policy.scope(),
            )?;
            policy.filter_values(&mut plan.effective);
            if category == CloudSyncCategory::Keybindings {
                platform.retain_platform(&mut plan.effective);
            }
            plan.conflicts.retain(|conflict| {
                policy.includes(&conflict.field.resource.kind)
                    && (category != CloudSyncCategory::Keybindings
                        || platform.action(&conflict.field.resource.id).is_some())
            });
            selected.extend(plan.effective.clone());
            conflicts.extend(plan.conflicts.clone());
            categories.insert(category.key().into(), plan);
        }
        Ok(SelectionPlan {
            effective: selection.overlay(&current.values, &selected),
            expected_local: current,
            selection,
            categories,
            conflicts,
            platform,
        })
    }

    /// Call only with actual transaction-local business values, after deferred
    /// dependencies have been isolated. Disabled branches stay byte-for-byte
    /// unchanged, including their last confirmed effective baseline.
    pub fn applied(&self, plan: &SelectionPlan, actual: &SyncValues) -> Self {
        let mut next = self.clone();
        for category in CloudSyncCategory::ALL {
            let Some(prepared) = plan.categories.get(category.key()) else {
                continue;
            };
            let mut effective = actual.clone();
            CloudSyncSelection::only(category).filter_values(&mut effective);
            if category == CloudSyncCategory::Keybindings {
                plan.platform.retain_platform(&mut effective);
            }
            next.0.insert(
                category.key().into(),
                CategoryBranch {
                    replica: Some(prepared.replica.clone()),
                    effective,
                },
            );
        }
        next
    }

    /// Aggregate already-authorized histories for publication. This never
    /// captures local values, and therefore cannot upload edits in a closed
    /// category. The two channels always remain disjoint.
    pub fn publication(&self, extensions: bool) -> Result<ReplicaSnapshot, SyncError> {
        let mut replica = SyncReplica::new(Uuid::new_v4());
        for category in CloudSyncCategory::ALL {
            if category.default_enabled() == extensions {
                continue;
            }
            if let Some(snapshot) = self
                .0
                .get(category.key())
                .and_then(|branch| branch.replica.as_ref())
            {
                if extensions && snapshot.schema != 4 {
                    return Err(SyncError::InvalidReplica);
                }
                replica.merge(snapshot)?;
            }
        }
        if extensions {
            Ok(replica.snapshot())
        } else {
            replica.fixed_snapshot()
        }
    }
}

#[cfg(test)]
mod tests;
