//! The retry that follows a refused HTTP authentication challenge.
//!
//! Everything here is about one user-visible rule: a page behind a password
//! prompt has to open once. WebView2 reports the `401` as a finished navigation
//! and then starts the same address again with the credentials it was handed,
//! so a retry issued at the moment of that report reloads a page that was
//! already on its way — the refresh this file exists to prevent.

use std::time::{Duration, Instant};

use nyaterm_browser::BrowserEvent;

use super::{AUTH_RETRY_LULL, BrowserCredentials, BrowserFeature, BrowserTab, CredentialOutcome};
use nyaterm_browser::error::AUTHENTICATION_REQUIRED;

fn tab_with_credentials() -> BrowserTab {
    let mut tab = BrowserTab::new("switch".to_string(), "http://10.11.8.60/".to_string());
    tab.settle_credentials(Some(BrowserCredentials {
        username: "admin".to_string(),
        password: "s3cret".to_string(),
    }));
    tab
}

fn refused(tab: &mut BrowserTab) -> bool {
    BrowserFeature::apply_event(
        tab,
        BrowserEvent::LoadingFinished {
            url: "http://10.11.8.60/".to_string(),
            success: false,
            error: Some(AUTHENTICATION_REQUIRED.to_string()),
        },
    )
}

#[test]
fn a_refused_challenge_is_not_a_reason_to_ask_for_the_page_at_once() {
    let mut tab = tab_with_credentials();
    assert!(refused(&mut tab));
    assert!(tab.auth_retry_pending, "the retry is still available");
    assert!(
        !tab.auth_retry_due(Instant::now()),
        "the runtime gets its own moment to answer the challenge"
    );
    // Still nothing on screen: the failure is not the verdict.
    assert!(tab.error.is_none());
    assert!(tab.loading);
}

#[test]
fn the_retry_that_the_runtime_started_cancels_the_one_we_scheduled() {
    let mut tab = tab_with_credentials();
    refused(&mut tab);
    // This is what WebView2 does two milliseconds later on its own.
    BrowserFeature::apply_event(
        &mut tab,
        BrowserEvent::LoadingStarted {
            url: "http://10.11.8.60/".to_string(),
        },
    );
    assert!(!tab.auth_retry_pending);
    assert!(!tab.auth_retry_due(Instant::now() + AUTH_RETRY_LULL * 2));
}

#[test]
fn the_retry_becomes_due_when_nothing_else_happened() {
    let mut tab = tab_with_credentials();
    refused(&mut tab);
    // A device that stops answering after the challenge leaves the tab with
    // nothing in flight, and then the silence has to be acted on.
    assert!(tab.auth_retry_due(Instant::now() + AUTH_RETRY_LULL + Duration::from_millis(1)));
}

#[test]
fn a_page_that_loaded_leaves_nothing_scheduled() {
    let mut tab = tab_with_credentials();
    refused(&mut tab);
    BrowserFeature::apply_event(
        &mut tab,
        BrowserEvent::LoadingFinished {
            url: "http://10.11.8.60/".to_string(),
            success: true,
            error: None,
        },
    );
    assert!(!tab.auth_retry_pending);
    assert!(!tab.auth_retry_due(Instant::now() + AUTH_RETRY_LULL * 2));
    assert!(!tab.loading && tab.error.is_none());
}

#[test]
fn a_failed_challenge_with_the_answer_already_in_the_vault_is_a_reload() {
    // The other half of "opens once": when the secret really did arrive late,
    // the tab has to be asked for the page again — that reload is the fix, not
    // the flicker.
    let mut tab = BrowserTab::new("switch".to_string(), "http://10.11.8.60/".to_string());
    tab.await_credentials();
    refused(&mut tab);
    assert_eq!(
        tab.deferred_auth_error.as_deref(),
        Some(AUTHENTICATION_REQUIRED)
    );
    let outcome = tab.settle_credentials(Some(BrowserCredentials {
        username: "admin".to_string(),
        password: "s3cret".to_string(),
    }));
    assert_eq!(outcome, CredentialOutcome::Reload);
}

#[test]
fn a_process_failure_clears_the_history_so_the_buttons_cannot_go_anywhere() {
    // `COREWEBVIEW2_PROCESS_FAILED_KIND(0)` reaches the tab as a named failure;
    // the history it walks belonged to the webview that just died, so back and
    // forward have nowhere to go. The toolbar keys off `can_back`/`can_forward`
    // (and off the helper being gone) to disable them, so clearing these is what
    // stops them from firing into a dead page.
    let mut tab = tab_with_credentials();
    tab.can_back = true;
    tab.can_forward = true;
    BrowserFeature::apply_event(
        &mut tab,
        BrowserEvent::ProcessFailed {
            reason: nyaterm_browser::error::BROWSER_PROCESS_EXITED.to_string(),
        },
    );
    assert!(!tab.can_back, "back has nowhere to go");
    assert!(!tab.can_forward, "forward has nowhere to go");
    assert_eq!(
        tab.error.as_deref(),
        Some(nyaterm_browser::error::BROWSER_PROCESS_EXITED)
    );
    assert!(!tab.loading);
}

#[test]
fn a_renderer_crash_is_a_process_failure_but_not_a_fatal_one() {
    // A dead renderer is restarted by the runtime itself, so the environment is
    // still usable and only the page needs asking again. The distinction lives
    // in the error vocabulary the helper and the application share.
    use nyaterm_browser::error::{is_fatal_process_failure, process_failed_code};
    assert!(!is_fatal_process_failure(process_failed_code(1))); // renderer exited
    assert!(!is_fatal_process_failure(process_failed_code(2))); // renderer unresponsive
    assert!(!is_fatal_process_failure(process_failed_code(6))); // gpu exited
    assert!(is_fatal_process_failure(process_failed_code(0))); // browser exited
    assert!(is_fatal_process_failure(process_failed_code(5))); // sandbox helper exited
    assert!(is_fatal_process_failure(process_failed_code(42))); // unknown → fatal
}
