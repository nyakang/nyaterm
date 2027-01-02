//! Count each affected resource once even if several of its fields changed.
use std::collections::{BTreeMap, BTreeSet};

use nyaterm_core::sync_schema::selection::{CloudSyncCategory, CloudSyncSelection};
use nyaterm_core::sync_schema::{SyncFieldId, SyncResourceId, SyncValues};
use nyaterm_sync::engine::SyncConflict;

use super::cloud_sync_v4::CategorySummary;

/// Only names from non-secret catalogs are suitable for the review list.
/// Keep raw field identities separately for the opt-in technical details.
pub(super) fn deferred_resources(
    fields: &[SyncFieldId],
    before: &SyncValues,
    desired: &SyncValues,
) -> Vec<(CloudSyncCategory, Option<String>)> {
    fields
        .iter()
        .map(|field| &field.resource)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter_map(|resource| {
            let category = CloudSyncCategory::for_kind(&resource.kind)?;
            let name = if category.default_enabled() {
                let key = SyncFieldId::new(resource.clone(), "name").key();
                before
                    .get(&key)
                    .or_else(|| desired.get(&key))
                    .and_then(|v| v.decode().ok())
                    .and_then(|v| {
                        v.as_str()
                            .map(|s| s.chars().filter(|c| !c.is_control()).take(120).collect())
                    })
            } else {
                None
            };
            Some((category, name))
        })
        .collect()
}

fn changed_resources(before: &SyncValues, after: &SyncValues) -> BTreeSet<SyncResourceId> {
    before
        .keys()
        .chain(after.keys())
        .filter(|key| before.get(*key) != after.get(*key))
        .filter_map(|key| SyncFieldId::from_key(key))
        .map(|field| field.resource)
        .collect()
}

pub(super) fn local_edits(before: &SyncValues, current: &SyncValues) -> usize {
    changed_resources(before, current).len()
}

pub(super) fn categories(
    selection: &CloudSyncSelection,
    before: &SyncValues,
    after: &SyncValues,
    deferred: &[SyncFieldId],
    conflicts: &[SyncConflict],
) -> Vec<CategorySummary> {
    let mut rows = BTreeMap::new();
    for category in CloudSyncCategory::ALL
        .into_iter()
        .filter(|category| selection.enabled(*category))
    {
        rows.insert(
            category.key(),
            CategorySummary {
                category,
                resources: 0,
                added: 0,
                modified: 0,
                deleted: 0,
                deferred: 0,
                conflicts: 0,
            },
        );
    }
    let category_key = |resource: &SyncResourceId| {
        CloudSyncCategory::for_kind(&resource.kind).map(|category| category.key())
    };
    let present = |values: &SyncValues| {
        values
            .keys()
            .filter_map(|key| SyncFieldId::from_key(key))
            .filter(|field| field.field == "$present")
            .map(|field| field.resource)
            .collect::<BTreeSet<_>>()
    };
    let original = present(before);
    let merged = present(after);
    for resource in &merged {
        if let Some(row) = category_key(resource).and_then(|key| rows.get_mut(key)) {
            row.resources += 1;
        }
    }
    for resource in changed_resources(before, after) {
        if let Some(row) = category_key(&resource).and_then(|key| rows.get_mut(key)) {
            match (original.contains(&resource), merged.contains(&resource)) {
                (true, false) => row.deleted += 1,
                (false, true) => row.added += 1,
                _ => row.modified += 1,
            }
        }
    }
    for resource in deferred
        .iter()
        .map(|field| &field.resource)
        .collect::<BTreeSet<_>>()
    {
        if let Some(row) = category_key(resource).and_then(|key| rows.get_mut(key)) {
            row.deferred += 1;
        }
    }
    for resource in conflicts
        .iter()
        .map(|item| &item.field.resource)
        .collect::<BTreeSet<_>>()
    {
        if let Some(row) = category_key(resource).and_then(|key| rows.get_mut(key)) {
            row.conflicts += 1;
        }
    }
    CloudSyncCategory::ALL
        .into_iter()
        .filter_map(|category| rows.remove(category.key()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{categories, local_edits};
    use nyaterm_core::sync_schema::selection::{CloudSyncCategory, CloudSyncSelection};
    use nyaterm_core::sync_schema::{SyncFieldId, SyncProjection, SyncResourceId};
    use serde_json::json;

    #[test]
    fn preview_counts_resources_once_and_only_in_selected_categories() {
        let mut before = SyncProjection::default();
        let mut after = SyncProjection::default();
        for (view, value, id) in [(&mut before, "old", "gone"), (&mut after, "new", "added")] {
            view.record(
                "connection",
                "changed",
                &json!({"host": value, "name": value}),
            )
            .unwrap();
            view.record("connection", id, &json!({"name": value}))
                .unwrap();
        }
        after
            .record("note", "excluded", &json!({"name":"note"}))
            .unwrap();
        let resource = SyncResourceId::new("connection", "changed");
        let deferred = [
            SyncFieldId::new(resource.clone(), "name"),
            SyncFieldId::new(resource, "host"),
        ];
        let rows = categories(
            &CloudSyncSelection::only(CloudSyncCategory::Connections),
            &before.values,
            &after.values,
            &deferred,
            &[],
        );
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(
            (row.added, row.modified, row.deleted, row.deferred),
            (1, 1, 1, 1)
        );
        assert_eq!(local_edits(&before.values, &after.values), 4);
    }
}
