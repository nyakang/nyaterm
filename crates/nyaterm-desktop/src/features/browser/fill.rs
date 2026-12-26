//! Whether a tab can be handed its credentials as a page form fill.
//!
//! The button and the shortcut both ask the same question, and the answer is a
//! property of the tab rather than of either control, so it lives here as a pure
//! function. The rules that matter:
//!
//! - The page has to be the connection's own origin. A console that redirected
//!   to somewhere else would otherwise be handed the saved secret, which is the
//!   one failure mode a password manager must never have.
//! - The helper has to advertise [`capability::LOGIN_FILL`], because an older
//!   host treats an unknown command as fatal.
//! - A fill in flight owns the tab until it answers or times out, so a second
//!   press cannot queue a second script behind the first.

use std::time::{Duration, Instant};

use nyaterm_core::browser::browser_url_origin;

use super::BrowserTab;

/// How long a fill may stay unanswered before the tab accepts another attempt.
///
/// The helper answers from a script callback, which a wedged page can starve.
/// Timing out is what keeps one stuck page from disabling the control for good.
pub(crate) const FILL_TIMEOUT: Duration = Duration::from_secs(3);

/// The last fill this tab ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FillState {
    /// Nothing has been filled in this document.
    Idle,
    /// A script is running; `generation` is the tab generation it was sent to.
    Pending {
        token: u64,
        generation: u64,
        since: Instant,
    },
    /// The last script answered.
    Settled { outcome: FillOutcome, at: Instant },
}

/// What the last fill achieved, in the terms the toolbar can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FillOutcome {
    /// A password field received the secret.
    Filled,
    /// The page has nothing that looks like a login form.
    NoForm,
    /// The script threw, or the host could not run it.
    Failed,
}

/// Why the control is not (or is) available.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FillGate {
    /// Filling is possible right now.
    Ready,
    /// No page is running, or the page was stopped to respect the budget.
    NoPage,
    /// The page failed to load; the toolbar shows the failure instead.
    PageFailed,
    /// The running host cannot run the script.
    Unsupported,
    /// The connection has no identity and secret to fill.
    NoCredentials,
    /// A script is already running.
    Busy,
    /// The page is not the connection's own origin.
    ForeignOrigin,
}

impl FillGate {
    pub(crate) fn is_ready(self) -> bool {
        self == Self::Ready
    }
}

/// Whether this tab can be filled now.
///
/// `has_page` is [`BrowserTab::has_page`](super::BrowserTab::has_page); it is an
/// argument rather than a field read so the decision stays testable without a
/// helper process to point at.
pub(crate) fn gate(tab: &BrowserTab, has_page: bool, now: Instant) -> FillGate {
    if !has_page || !tab.initialized || tab.loading {
        return FillGate::NoPage;
    }
    if tab.error.is_some() {
        return FillGate::PageFailed;
    }
    if !tab.login_fill_supported {
        return FillGate::Unsupported;
    }
    if let FillState::Pending { since, .. } = tab.fill
        && now.saturating_duration_since(since) < FILL_TIMEOUT
    {
        return FillGate::Busy;
    }
    if tab.credentials_pending || tab.credentials.is_none() {
        return FillGate::NoCredentials;
    }
    // The saved origin is what the credentials belong to. A page that navigated
    // somewhere else has no claim on them, whatever it shows.
    match (
        browser_url_origin(&tab.url),
        browser_url_origin(&tab.origin_url),
    ) {
        (Some(current), Some(saved)) if current == saved => FillGate::Ready,
        _ => FillGate::ForeignOrigin,
    }
}

/// Whether this answer belongs to the fill the tab is waiting for.
///
/// A page that navigated while the script ran can answer afterwards; the token
/// and the tab generation are what keep that answer from repainting the new
/// document's state.
pub(crate) fn accepts(tab: &BrowserTab, token: u64) -> bool {
    matches!(
        tab.fill,
        FillState::Pending {
            token: pending,
            generation,
            ..
        } if pending == token && generation == tab.generation
    )
}

impl BrowserTab {
    pub(crate) fn reset_login_fill(&mut self) {
        self.login_fill_supported = false;
        self.fill = FillState::Idle;
    }

    pub(crate) fn fail_pending_fill(&mut self, instance: uuid::Uuid, token: u64) -> bool {
        if self.instance != instance || !accepts(self, token) {
            return false;
        }
        self.fill = FillState::Settled {
            outcome: FillOutcome::Failed,
            at: Instant::now(),
        };
        true
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{FILL_TIMEOUT, FillGate, FillOutcome, FillState, accepts, gate};
    use crate::features::browser::BrowserTab;
    use crate::features::browser::credentials::BrowserCredentials;

    fn tab() -> BrowserTab {
        BrowserTab::new("console".into(), "https://10.11.8.60/".into())
    }

    fn live(tab: &mut BrowserTab) {
        tab.initialized = true;
        tab.login_fill_supported = true;
        tab.credentials = Some(BrowserCredentials {
            username: "admin".into(),
            password: "s3cret".into(),
        });
    }

    #[test]
    fn a_page_without_a_form_still_needs_a_page_and_a_capable_host() {
        let mut tab = tab();
        assert_eq!(gate(&tab, false, Instant::now()), FillGate::NoPage);
        live(&mut tab);
        // A capable host with no page is still no page.
        assert_eq!(gate(&tab, false, Instant::now()), FillGate::NoPage);
        assert_eq!(gate(&tab, true, Instant::now()), FillGate::Ready);
    }

    #[test]
    fn the_saved_origin_is_the_only_page_that_may_receive_the_secret() {
        let mut tab = tab();
        live(&mut tab);
        assert_eq!(gate(&tab, true, Instant::now()), FillGate::Ready);
        tab.url = "https://evil.example/".into();
        assert_eq!(gate(&tab, true, Instant::now()), FillGate::ForeignOrigin);
        // A different port on the same host is a different origin.
        tab.url = "https://10.11.8.60:8443/".into();
        assert_eq!(gate(&tab, true, Instant::now()), FillGate::ForeignOrigin);
        tab.url = "https://10.11.8.60/deep/path?x=1".into();
        assert_eq!(gate(&tab, true, Instant::now()), FillGate::Ready);
    }

    #[test]
    fn a_capability_less_host_and_a_page_without_secrets_are_both_refused() {
        let mut tab = tab();
        tab.initialized = true;
        assert_eq!(gate(&tab, true, Instant::now()), FillGate::Unsupported);
        live(&mut tab);
        tab.credentials = None;
        assert_eq!(gate(&tab, true, Instant::now()), FillGate::NoCredentials);
        live(&mut tab);
        tab.error = Some("authentication_credentials_required".into());
        assert_eq!(gate(&tab, true, Instant::now()), FillGate::PageFailed);
    }

    #[test]
    fn a_fill_in_flight_blocks_a_second_one_until_it_settles() {
        let mut tab = tab();
        live(&mut tab);
        let now = Instant::now();
        tab.fill = FillState::Pending {
            token: 1,
            generation: tab.generation,
            since: now,
        };
        assert_eq!(gate(&tab, true, now), FillGate::Busy);
        // A wedged script must not disable the control for good.
        let later = now + FILL_TIMEOUT + Duration::from_millis(1);
        assert_eq!(gate(&tab, true, later), FillGate::Ready);
    }

    #[test]
    fn an_answer_from_a_previous_document_is_dropped() {
        let mut tab = tab();
        live(&mut tab);
        tab.fill = FillState::Pending {
            token: 7,
            generation: tab.generation,
            since: Instant::now(),
        };
        assert!(accepts(&tab, 7));
        assert!(!accepts(&tab, 6));
        // The tab restarted its helper: the old answer belongs to nothing.
        tab.generation = tab.generation.wrapping_add(1);
        assert!(!accepts(&tab, 7));
        tab.fill = FillState::Settled {
            outcome: FillOutcome::Filled,
            at: Instant::now(),
        };
        assert!(!accepts(&tab, 7));
    }

    #[test]
    fn restart_waits_for_initialization_and_a_fresh_capability() {
        let mut tab = tab();
        live(&mut tab);
        tab.fill = FillState::Pending {
            token: 3,
            generation: tab.generation,
            since: Instant::now(),
        };
        tab.reset_login_fill();
        assert_eq!(tab.fill, FillState::Idle);
        assert!(!tab.login_fill_supported);
        tab.initialized = false;
        assert_eq!(gate(&tab, true, Instant::now()), FillGate::NoPage);
        tab.initialized = true;
        assert_eq!(gate(&tab, true, Instant::now()), FillGate::Unsupported);
        tab.login_fill_supported = true;
        tab.loading = true;
        assert_eq!(gate(&tab, true, Instant::now()), FillGate::NoPage);
    }

    #[test]
    fn timeout_failure_only_settles_the_matching_pending_request() {
        let mut tab = tab();
        live(&mut tab);
        tab.fill = FillState::Pending {
            token: 1,
            generation: tab.generation,
            since: Instant::now(),
        };
        assert!(tab.fail_pending_fill(tab.instance, 1));
        assert!(!accepts(&tab, 1));
        tab.fill = FillState::Pending {
            token: 2,
            generation: tab.generation,
            since: Instant::now(),
        };
        assert!(!tab.fail_pending_fill(tab.instance, 1));
        assert!(accepts(&tab, 2));
    }
}
