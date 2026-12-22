use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};

use super::{AgentQuestions, OTHER, fixture_form};

#[test]
fn blocking_form_keeps_choices_and_note_keys_and_accepts_one_complete_reply() {
    let (form, mut reply) = AgentQuestions::fixture("codex", false);
    assert!(!form.asynchronous());
    assert_eq!(form.questions()[0].choices.len(), 2);
    assert_eq!(
        form.questions()[0].choices[0].description.as_deref(),
        Some("First option")
    );
    assert!(!form.submit(&[("scope".into(), "Selected".into())]));
    assert!(!form.submit(&[
        ("scope".into(), "Selected".into()),
        ("scope".into(), "Second".into())
    ]));
    assert!(form.submit(&[
        ("scope".into(), "Another".into()),
        ("summary".into(), "Text".into())
    ]));
    assert!(!form.clone().skip());
    assert_eq!(
        serde_json::to_value(reply.try_recv().unwrap().unwrap()).unwrap(),
        json!({"action":"accept","content":{"scope":OTHER,"scope_note_2":"Another","summary":"Text"}})
    );
    assert!(!format!("{form:?}").contains("Another"));
}

#[test]
fn async_form_allows_individual_answers_and_explicit_decline() {
    let (form, mut reply) = AgentQuestions::fixture("codex", true);
    assert!(form.asynchronous());
    assert!(form.submit(&[("scope".into(), "Selected".into())]));
    assert_eq!(
        serde_json::to_value(reply.try_recv().unwrap().unwrap()).unwrap(),
        json!({"action":"accept","content":{"scope":"Selected"}})
    );
    let (form, mut reply) = AgentQuestions::fixture("codex", true);
    assert!(form.skip());
    assert_eq!(
        serde_json::to_value(reply.try_recv().unwrap().unwrap()).unwrap(),
        json!({"action":"decline"})
    );
}

fn parse(request: Value) -> Option<AgentQuestions> {
    AgentQuestions::from_codex(
        serde_json::from_value(request).unwrap(),
        Some("fixture"),
        "codex",
        Arc::new(AtomicBool::new(false)),
    )
    .map(|(questions, _)| questions)
}

#[test]
fn rejects_unrelated_forms_secrets_wrong_sessions_and_invalid_notes() {
    for (pointer, value) in [
        ("/sessionId", json!("wrong")),
        ("/_meta", Value::Null),
        (
            "/requestedSchema/properties/scope/_meta/codex/isSecret",
            json!(true),
        ),
        (
            "/requestedSchema/properties/scope_note_2/_meta/codex/questionId",
            json!("unknown"),
        ),
        ("/requestedSchema/properties/summary/type", json!("boolean")),
        ("/requestedSchema/required", json!(["scope", "scope"])),
    ] {
        let mut request = fixture_form(false);
        *request.pointer_mut(pointer).unwrap() = value;
        assert!(parse(request).is_none());
    }
}

#[test]
fn a_closed_or_stopped_turn_never_accepts_an_answer() {
    let (form, reply) = AgentQuestions::fixture("codex", true);
    drop(reply);
    assert!(!form.is_pending());
    assert!(!form.submit(&[("scope".into(), "Selected".into())]));
    let (form, _reply) = AgentQuestions::fixture("codex", true);
    form.0.stopped.store(true, Ordering::Release);
    assert!(!form.is_pending());
    assert!(!form.skip());
}
