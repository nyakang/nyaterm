use std::time::{Duration, Instant};

use serde_json::json;

use super::{IdempotencyLedger, LedgerError, Lookup, MAX_ENTRIES, MAX_OWNER_ENTRIES, RESULT_TTL};

fn begin(
    ledger: &mut IdempotencyLedger,
    owner: &str,
    key: &str,
    now: Instant,
) -> Result<Lookup, LedgerError> {
    ledger.begin(
        owner,
        "session_open",
        Some(key),
        &json!({"connectionId":"a"}),
        now,
        format!("{owner}/{key}"),
    )
}

#[test]
fn retries_join_results_and_expired_or_conflicting_keys_never_reexecute() {
    let mut ledger = IdempotencyLedger::default();
    let now = Instant::now();
    let Lookup::New(operation) = begin(&mut ledger, "owner", "key", now).unwrap() else {
        panic!()
    };
    assert!(
        matches!(begin(&mut ledger, "owner", "key", now).unwrap(), Lookup::Pending(id) if id == operation)
    );
    ledger.finish(&operation, Ok(json!({"sessionId":"created"})), now);
    assert!(
        matches!(begin(&mut ledger, "owner", "key", now + RESULT_TTL - Duration::from_nanos(1)).unwrap(), Lookup::Complete(Ok(value)) if value["sessionId"] == "created")
    );
    assert!(matches!(
        ledger.begin(
            "owner",
            "session_open",
            Some("key"),
            &json!({"connectionId":"b"}),
            now,
            "unused".into()
        ),
        Err(LedgerError::Conflict)
    ));
    ledger.cleanup(now + RESULT_TTL);
    assert!(matches!(
        begin(&mut ledger, "owner", "key", now + RESULT_TTL),
        Err(LedgerError::Expired)
    ));
    assert!(matches!(
        begin(&mut ledger, "other", "key", now).unwrap(),
        Lookup::New(_)
    ));
}

#[test]
fn expired_keys_keep_capacity_protection_instead_of_allowing_replay() {
    let mut ledger = IdempotencyLedger::default();
    let now = Instant::now();
    for index in 0..MAX_OWNER_ENTRIES {
        let Lookup::New(operation) = begin(&mut ledger, "owner", &index.to_string(), now).unwrap()
        else {
            panic!()
        };
        ledger.finish(&operation, Ok(json!({})), now);
    }
    ledger.cleanup(now + RESULT_TTL);
    assert!(matches!(
        begin(&mut ledger, "owner", "new", now + RESULT_TTL),
        Err(LedgerError::Capacity)
    ));
    assert!(matches!(
        begin(&mut ledger, "owner", "0", now + RESULT_TTL),
        Err(LedgerError::Expired)
    ));
    ledger.forget_expired_owner("owner");
    assert!(matches!(
        begin(&mut ledger, "owner", "0", now + RESULT_TTL).unwrap(),
        Lookup::New(_)
    ));
}

#[test]
fn global_capacity_is_shared_but_expiring_one_owner_keeps_other_owners() {
    let mut ledger = IdempotencyLedger::default();
    let now = Instant::now();
    for index in 0..MAX_ENTRIES {
        begin(&mut ledger, &format!("owner-{index}"), "key", now).unwrap();
    }
    assert!(matches!(
        begin(&mut ledger, "new-owner", "key", now),
        Err(LedgerError::Capacity)
    ));
    ledger.forget_expired_owner("owner-0");
    assert!(matches!(
        begin(&mut ledger, "owner-1", "key", now).unwrap(),
        Lookup::Pending(_)
    ));
    assert!(matches!(
        begin(&mut ledger, "new-owner", "key", now).unwrap(),
        Lookup::New(_)
    ));
}

#[test]
fn aliases_share_completion_and_unpin_starts_a_fresh_result_lifetime() {
    let mut ledger = IdempotencyLedger::default();
    let now = Instant::now();
    let Lookup::New(operation) = begin(&mut ledger, "owner", "original", now).unwrap() else {
        panic!()
    };
    let Lookup::New(alias) = begin(&mut ledger, "owner", "alias", now).unwrap() else {
        panic!()
    };
    ledger.alias(&alias, &operation);
    ledger.finish(&operation, Ok(json!({"sessionId":"shared"})), now);
    ledger.pin(&operation, true, now);
    let later = now + RESULT_TTL * 2;
    ledger.cleanup(later);
    for key in ["original", "alias"] {
        assert!(
            matches!(begin(&mut ledger, "owner", key, later).unwrap(), Lookup::Complete(Ok(value)) if value["sessionId"] == "shared")
        );
    }
    ledger.pin(&operation, false, later);
    assert!(matches!(
        begin(&mut ledger, "owner", "alias", later).unwrap(),
        Lookup::Complete(_)
    ));
    ledger.cleanup(later + RESULT_TTL);
    assert!(matches!(
        begin(&mut ledger, "owner", "original", later + RESULT_TTL),
        Err(LedgerError::Expired)
    ));
}

#[test]
fn operations_without_keys_are_not_registered() {
    let mut ledger = IdempotencyLedger::default();
    assert!(
        matches!(ledger.begin("owner", "tool", None, &json!({}), Instant::now(), "provided".into()).unwrap(), Lookup::New(id) if id == "provided")
    );
    assert!(ledger.entries.is_empty());
}
