use nyaterm_core::sync_schema::keybindings::KeybindingPlatform;
use nyaterm_core::sync_schema::selection::{CloudSyncCategory, CloudSyncSelection};
use nyaterm_core::sync_schema::{SyncFieldId, SyncProjection, SyncResourceId};
use serde_json::json;

use super::SelectionState;

fn notes(title: &str) -> SyncProjection {
    let mut projection = SyncProjection::default();
    projection.complete.insert("note".into());
    projection
        .record("note", "n", &json!({"title":title}))
        .unwrap();
    projection
}

#[test]
fn reenable_branches_before_observing_changes_received_while_disabled() {
    let policy = CloudSyncSelection::only(CloudSyncCategory::Notes);
    let initial = SelectionState::default()
        .prepare(
            policy.clone(),
            notes("original"),
            &[],
            &[],
            KeybindingPlatform::Linux,
        )
        .unwrap();
    let state = SelectionState::default().applied(&initial, &initial.effective);
    let initial_wire = state.publication(false).unwrap();
    let remote = state
        .prepare(
            policy.clone(),
            notes("remote edit"),
            &[initial_wire],
            &[],
            KeybindingPlatform::Linux,
        )
        .unwrap();
    let remote_state = state.applied(&remote, &remote.effective);
    let remote_wire = remote_state.publication(false).unwrap();

    let mut disabled = policy.clone();
    disabled.set(CloudSyncCategory::Notes, false);
    let paused = state
        .prepare(
            disabled,
            notes("offline local edit"),
            std::slice::from_ref(&remote_wire),
            &[],
            KeybindingPlatform::Linux,
        )
        .unwrap();
    assert!(paused.categories.is_empty());
    assert!(paused.conflicts.is_empty());
    assert!(paused.effective == notes("offline local edit").values);
    let paused_state = state.applied(&paused, &paused.effective);
    assert!(paused_state == state);

    let mut resumed = paused_state
        .prepare(
            policy,
            notes("offline local edit"),
            &[remote_wire],
            &[],
            KeybindingPlatform::Linux,
        )
        .unwrap();
    assert_eq!(resumed.conflicts.len(), 1);
    assert_eq!(resumed.conflicts[0].field.field, "title");
    let title = SyncFieldId::new(SyncResourceId::new("note", "n"), "title").key();
    assert_eq!(
        resumed.effective[&title].decode().unwrap(),
        json!("offline local edit")
    );
    let conflict = resumed.conflicts[0].clone();
    let candidate = conflict.candidates[0].clone();
    resumed.resolve(&conflict, &candidate).unwrap();
    assert!(resumed.conflicts.is_empty());
    assert!(resumed.resolve(&conflict, &candidate).is_err());
}

#[test]
fn disabling_does_not_publish_local_deletion_or_apply_remote_deletion() {
    let policy = CloudSyncSelection::only(CloudSyncCategory::Notes);
    let initial = SelectionState::default()
        .prepare(
            policy.clone(),
            notes("keep"),
            &[],
            &[],
            KeybindingPlatform::Linux,
        )
        .unwrap();
    let state = SelectionState::default().applied(&initial, &initial.effective);
    let mut removed = SyncProjection::default();
    removed.complete.insert("note".into());
    let deletion = state
        .prepare(
            policy.clone(),
            removed.clone(),
            &[],
            &[],
            KeybindingPlatform::Linux,
        )
        .unwrap();
    let remote = state
        .applied(&deletion, &deletion.effective)
        .publication(false)
        .unwrap();
    let mut disabled = policy.clone();
    disabled.set(CloudSyncCategory::Notes, false);
    let paused = state
        .prepare(
            disabled.clone(),
            notes("keep"),
            std::slice::from_ref(&remote),
            &[],
            KeybindingPlatform::Linux,
        )
        .unwrap();
    assert!(paused.effective == notes("keep").values);
    let paused = state
        .prepare(
            disabled,
            removed,
            std::slice::from_ref(&remote),
            &[],
            KeybindingPlatform::Linux,
        )
        .unwrap();
    assert!(state.applied(&paused, &paused.effective) == state);
    let resumed = state
        .prepare(
            policy,
            notes("keep"),
            &[remote],
            &[],
            KeybindingPlatform::Linux,
        )
        .unwrap();
    assert!(resumed.effective.is_empty());
}

#[test]
fn extension_categories_never_enter_fixed_publications() {
    let policy = CloudSyncSelection::only(CloudSyncCategory::Keybindings);
    let mut projection = SyncProjection::default();
    projection
        .record("keybinding", "linux/copy", &json!({"value":"ctrl-shift-c"}))
        .unwrap();
    let state = SelectionState::default();
    let plan = state
        .prepare(policy, projection, &[], &[], KeybindingPlatform::Linux)
        .unwrap();
    let state = state.applied(&plan, &plan.effective);
    assert!(state.publication(false).unwrap().values.is_empty());
    assert!(!state.publication(true).unwrap().values.is_empty());
    assert_eq!(state.publication(true).unwrap().schema, 4);
}

#[test]
fn copying_database_to_another_platform_never_deletes_its_previous_bindings() {
    let policy = CloudSyncSelection::only(CloudSyncCategory::Keybindings);
    let mut linux = SyncProjection::default();
    linux.complete.insert("keybinding".into());
    linux
        .record("keybinding", "linux/copy", &json!({"value":"ctrl-shift-c"}))
        .unwrap();
    let initial = SelectionState::default()
        .prepare(
            policy.clone(),
            linux.clone(),
            &[],
            &[],
            KeybindingPlatform::Linux,
        )
        .unwrap();
    let original = SelectionState::default().applied(&initial, &initial.effective);
    let mut mac = SyncProjection::default();
    mac.complete.insert("keybinding".into());
    mac.record("keybinding", "macos/copy", &json!({"value":"cmd-c"}))
        .unwrap();
    let moved = original
        .prepare(
            policy.clone(),
            mac.clone(),
            &[],
            &[],
            KeybindingPlatform::Macos,
        )
        .unwrap();
    assert!(moved.effective == mac.values);
    let remote = original
        .applied(&moved, &moved.effective)
        .publication(true)
        .unwrap();
    let back = original
        .prepare(
            policy,
            linux.clone(),
            &[],
            &[remote],
            KeybindingPlatform::Linux,
        )
        .unwrap();
    assert!(back.effective == linux.values);
    assert!(back.conflicts.is_empty());
}

#[test]
fn incomplete_projection_deletes_only_a_resource_with_explicit_deletion_evidence() {
    let selection = CloudSyncSelection::only(CloudSyncCategory::Notes);
    let initial = SelectionState::default()
        .prepare(
            selection.clone(),
            notes("Keep"),
            &[],
            &[],
            KeybindingPlatform::Linux,
        )
        .unwrap();
    let state = SelectionState::default().applied(&initial, &initial.effective);
    let incomplete = SyncProjection::default();
    let retained = state
        .prepare(
            selection.clone(),
            incomplete.clone(),
            &[],
            &[],
            KeybindingPlatform::Linux,
        )
        .unwrap();
    assert!(!retained.effective.is_empty());
    let mut deleted = incomplete;
    // Ordinary journal edits cannot turn an opaque resource into a deletion.
    deleted
        .edited
        .insert(SyncFieldId::presence(SyncResourceId::new("note", "n")));
    let opaque = state
        .prepare(
            selection.clone(),
            deleted.clone(),
            &[],
            &[],
            KeybindingPlatform::Linux,
        )
        .unwrap();
    assert!(!opaque.effective.is_empty());
    deleted.mark_deleted(SyncResourceId::new("note", "n"));
    let removed = state
        .prepare(selection, deleted, &[], &[], KeybindingPlatform::Linux)
        .unwrap();
    assert!(removed.effective.is_empty());
    removed.validate().unwrap();
}
