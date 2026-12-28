use crate::terminal_macros::{MacroPublication, MacroSyncPlan, MacroSyncState};
use nyaterm_core::terminal_macro::{MacroCatalog, MacroStep, TerminalMacro};
use std::collections::BTreeMap;

fn catalog(command: &str) -> MacroCatalog {
    let mut document = TerminalMacro::new("macro".into(), "deploy".into());
    document.steps = vec![
        MacroStep::SendText {
            text_mode: nyaterm_core::terminal_macro::MacroTextMode::Template,
            text: command.into(),
            enter: true,
        }
        .value(),
    ];
    MacroCatalog {
        macros: vec![document],
        extra: BTreeMap::new(),
    }
}

fn committed(plan: &MacroSyncPlan) -> MacroSyncState {
    let mut state = plan.expected_state.clone();
    state.replica = Some(plan.replica.clone());
    state.effective = plan.effective.clone();
    state
}

#[test]
fn script_sources_and_future_fields_round_trip_through_the_existing_sync_protocol() {
    let mut source = catalog("{{literal}}");
    source.macros[0].steps[0]["text_mode"] = serde_json::json!("literal");
    let script: TerminalMacro = serde_json::from_value(serde_json::json!({
        "id": "script", "name": "Script", "version": 2,
        "steps": [{"type": "script", "language": "nyascript", "language_version": 1,
            "source": "log(\"fixture\");", "future": {"keep": true}}],
        "future_document": 42
    }))
    .unwrap();
    source.macros.push(script);
    let plan = MacroSyncPlan::prepare(MacroSyncState::default(), source.clone(), &[]).unwrap();
    let mut state = committed(&plan);
    MacroPublication::reserve(&mut state, "first-password").unwrap();
    let pending = state.pending.take().unwrap();
    let opened = MacroPublication::open(&pending.id, &pending.bytes, "first-password").unwrap();
    let pulled = MacroSyncPlan::prepare(
        MacroSyncState::default(),
        MacroCatalog::default(),
        &[opened.replica],
    )
    .unwrap();
    assert_eq!(pulled.catalog().unwrap(), source);
    assert!(
        pulled
            .catalog()
            .unwrap()
            .macros
            .iter()
            .find(|m| m.id == "script")
            .unwrap()
            .program()
            .is_err()
    );

    let mut rotated = committed(&pulled);
    MacroPublication::reserve(&mut rotated, "second-password").unwrap();
    let pending = rotated.pending.take().unwrap();
    assert!(MacroPublication::open(&pending.id, &pending.bytes, "first-password").is_err());
    let opened = MacroPublication::open(&pending.id, &pending.bytes, "second-password").unwrap();
    let restored = MacroSyncPlan::prepare(
        MacroSyncState::default(),
        MacroCatalog::default(),
        &[opened.replica],
    )
    .unwrap();
    assert_eq!(restored.catalog().unwrap(), source);
}

#[test]
fn concurrent_macro_programs_remain_atomic_and_deletion_is_causal() {
    let base = MacroSyncPlan::prepare(MacroSyncState::default(), catalog("base"), &[]).unwrap();
    let left = MacroSyncPlan::prepare(committed(&base), catalog("left"), &[]).unwrap();
    let mut right_state = committed(&base);
    right_state.writer = uuid::Uuid::new_v4();
    let right = MacroSyncPlan::prepare(right_state, catalog("right"), &[]).unwrap();
    let mut merged =
        MacroSyncPlan::prepare(committed(&left), catalog("left"), &[right.replica]).unwrap();
    assert_eq!(merged.conflicts.len(), 1);
    assert_eq!(merged.conflicts[0].field.field, "document");
    assert_eq!(merged.catalog().unwrap(), catalog("left"));
    let conflict = merged.conflicts[0].clone();
    let replica = crate::engine::SyncReplica::load(&merged.replica, uuid::Uuid::nil()).unwrap();
    let choice = conflict
        .candidates
        .iter()
        .find(|candidate| {
            replica
                .candidate_value(candidate)
                .unwrap()
                .decode()
                .unwrap()["steps"][0]["text"]
                == "right"
        })
        .unwrap();
    merged.resolve(&conflict, choice).unwrap();
    assert_eq!(merged.catalog().unwrap(), catalog("right"));
    let removed = MacroSyncPlan::prepare(committed(&merged), MacroCatalog::default(), &[]).unwrap();
    let pulled =
        MacroSyncPlan::prepare(committed(&merged), catalog("right"), &[removed.replica]).unwrap();
    assert_eq!(pulled.catalog().unwrap(), MacroCatalog::default());
}

#[test]
fn macro_publications_are_encrypted_retry_stable_and_reject_wrong_password_or_corruption() {
    let plan = MacroSyncPlan::prepare(
        MacroSyncState::default(),
        catalog("private-command-fixture"),
        &[],
    )
    .unwrap();
    let mut state = committed(&plan);
    MacroPublication::reserve(&mut state, "test-password").unwrap();
    let pending = state.pending.clone().unwrap();
    MacroPublication::reserve(&mut state, "test-password").unwrap();
    assert!(state.pending.as_ref() == Some(&pending));
    assert!(!String::from_utf8_lossy(&pending.bytes).contains("private-command-fixture"));
    let opened = MacroPublication::open(&pending.id, &pending.bytes, "test-password").unwrap();
    let pulled = MacroSyncPlan::prepare(
        MacroSyncState::default(),
        MacroCatalog::default(),
        &[opened.replica],
    )
    .unwrap();
    assert_eq!(
        pulled.catalog().unwrap(),
        catalog("private-command-fixture")
    );
    assert!(MacroPublication::open(&pending.id, &pending.bytes, "wrong").is_err());
    let mut corrupt = pending.bytes;
    corrupt[10] ^= 1;
    assert!(MacroPublication::open(&pending.id, &corrupt, "test-password").is_err());
}

#[test]
fn trigger_documents_sync_and_merge_through_macro_publication_v1() {
    use nyaterm_core::terminal_macro::trigger::{
        TriggerAction, TriggerDocument, TriggerKey, TriggerScope,
    };

    let mut trigger = TriggerDocument::new(
        "--More--".into(),
        TriggerAction::SendKey {
            key: TriggerKey::Space,
        },
    );
    trigger.scope = TriggerScope::Connections {
        connection_ids: vec!["conn-a".into()],
    };
    let doc = TerminalMacro::new_trigger("trig-sync".into(), "Pager".into(), trigger);
    let source = MacroCatalog {
        macros: vec![doc.clone()],
        extra: BTreeMap::new(),
    };

    let plan = MacroSyncPlan::prepare(MacroSyncState::default(), source.clone(), &[]).unwrap();
    let mut state = committed(&plan);
    MacroPublication::reserve(&mut state, "sync-pass").unwrap();
    let pending = state.pending.take().unwrap();
    let opened = MacroPublication::open(&pending.id, &pending.bytes, "sync-pass").unwrap();

    let pulled = MacroSyncPlan::prepare(
        MacroSyncState::default(),
        MacroCatalog::default(),
        &[opened.replica],
    )
    .unwrap();
    let synced = pulled.catalog().unwrap();
    assert_eq!(synced, source);
    assert_eq!(
        synced.macros[0].trigger_document().unwrap(),
        doc.trigger_document().unwrap()
    );
}
