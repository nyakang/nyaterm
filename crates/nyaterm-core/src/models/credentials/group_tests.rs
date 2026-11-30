use crate::credential_autofill::CredentialPromptKind;
use crate::credential_autofill::matching::{
    CredentialAutofillMatchOutcome, CredentialAutofillMatchRequest,
    CredentialAutofillMatchRequestKey, CredentialAutofillMatcher, CredentialAutofillTarget,
    PendingCredentialAutofill,
};
use crate::models::credentials::{CredentialAuthSource, SavedCredential, SavedPassword};
use serde_json::json;

fn group() -> SavedCredential {
    serde_json::from_value(
        json!({"id":"g", "name":"Servers", "username":"unused", "password":"must-not-use",
        "auth_source":"account_group", "account_ids":["a", "b", "a", "missing"],
        "username_prompt_regex":"Login:", "password_prompt_regex":"Password:"}),
    )
    .unwrap()
}

fn accounts() -> Vec<SavedPassword> {
    ["a", "b"]
        .map(|id| {
            let mut account: SavedPassword = serde_json::from_value(
                json!({"id":id, "name":"Same name", "username":"same-user"}),
            )
            .unwrap();
            account.has_password = true;
            account
        })
        .into()
}

#[test]
fn credential_group_projects_distinct_members_and_never_defaults_to_the_first() {
    let mut group = group();
    let mut accounts = accounts();
    let candidates = group.prompt_candidates(&accounts);
    assert_eq!(candidates.len(), 3);
    assert_ne!(candidates[0].candidate_key(), candidates[1].candidate_key());
    assert_eq!(candidates[0].username, "same-user");
    assert!(!candidates[2].has_password);
    assert!(candidates[2].username.is_empty());
    assert!(!group.prompt_metadata(&accounts).has_password);
    assert!(group.prompt_metadata(&accounts).username.is_empty());
    accounts[1].username = "changed".into();
    accounts[0].has_password = false;
    group.enabled = false;
    let candidates = group.prompt_candidates(&accounts);
    assert!(candidates.iter().all(|candidate| !candidate.enabled));
    assert!(!candidates[0].has_password);
    assert_eq!(candidates[1].username, "changed");
    let raw = serde_json::to_value(&group).unwrap();
    let loaded: SavedCredential = serde_json::from_value(raw).unwrap();
    assert_eq!(loaded.auth_source, CredentialAuthSource::AccountGroup);
    assert_eq!(loaded.account_ids, group.account_ids);
}

#[test]
fn credential_group_password_continuation_binds_both_group_and_selected_account() {
    let group = group();
    let accounts = accounts();
    let candidates = group.prompt_candidates(&accounts);
    let selected = candidates[1].candidate_key();
    let mut other = group.clone();
    other.id = "other-group".into();
    let targets = other
        .prompt_candidates(&accounts)
        .into_iter()
        .chain(candidates.clone())
        .map(CredentialAutofillTarget::Vault)
        .collect::<Vec<_>>();
    let request = |targets| CredentialAutofillMatchRequest {
        key: CredentialAutofillMatchRequestKey {
            request_id: 1,
            session_id: "s".into(),
            prompt_text: "Password:".into(),
        },
        current_line: "Password:".into(),
        prompt_kind: CredentialPromptKind::Password,
        credentials: targets,
        pending: Some(PendingCredentialAutofill {
            session_id: "s".into(),
            candidate: selected.clone(),
            expires_at_ms: u64::MAX,
        }),
    };
    let mut matcher = CredentialAutofillMatcher::default();
    let outcome = matcher.evaluate(request(targets.clone()));
    let CredentialAutofillMatchOutcome::AutoFill {
        credential: CredentialAutofillTarget::Vault(candidate),
        ..
    } = outcome
    else {
        panic!("expected selected account")
    };
    assert_eq!(candidate.candidate_key(), selected);
    let remaining = targets.into_iter().filter(|target| !matches!(target, CredentialAutofillTarget::Vault(candidate) if candidate.candidate_key() == selected)).collect();
    assert!(matches!(
        matcher.evaluate(request(remaining)),
        CredentialAutofillMatchOutcome::Suggest {
            clear_pending: true,
            ..
        }
    ));
}
