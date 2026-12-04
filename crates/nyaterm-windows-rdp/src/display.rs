use std::time::{Duration, Instant};

const DEBOUNCE: Duration = Duration::from_millis(400);
const MAX_FAILURES: u32 = 4;
const SURFACE_SETTLE: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayRequest {
    pub generation: u64,
    pub width: u32,
    pub height: u32,
    pub scale: u32,
}

pub struct DisplayUpdates {
    generation: u64,
    desired: Option<DisplayRequest>,
    applied: Option<DisplayRequest>,
    due: Option<Instant>,
    failures: u32,
    ready: bool,
    in_flight: Option<DisplayRequest>,
    /// Set after the requested DPI scale was rejected: the ladder then keeps
    /// following the resolution while pinning the scale at 100. Servers that
    /// accept resolution changes but not DPI sync reject the whole
    /// UpdateSessionDisplaySettings call otherwise.
    degraded: bool,
    /// When the session last completed a logon. A reconnect completes a new
    /// logon, so the caller can tell a fresh session from the previous one.
    logon_completed_at: Option<Instant>,
    surface_ready_since: Option<Instant>,
    /// A manual refit remains explicit through debounce and the retry ladder.
    manual_retry: bool,
}

impl DisplayUpdates {
    pub fn new(generation: u64) -> Self {
        Self {
            generation,
            desired: None,
            applied: None,
            due: None,
            failures: 0,
            ready: false,
            in_flight: None,
            degraded: false,
            logon_completed_at: None,
            surface_ready_since: None,
            manual_retry: false,
        }
    }

    pub fn observe(&mut self, width: u32, height: u32, scale: u32, now: Instant) {
        let request = DisplayRequest {
            generation: self.generation,
            width: width.clamp(200, 8192) & !1,
            height: height.clamp(200, 8192) & !1,
            scale: scale.clamp(100, 500),
        };
        if self.desired == Some(request) {
            return;
        }
        self.desired = Some(request);
        self.failures = 0;
        self.due = (self.applied != Some(request)).then_some(now + DEBOUNCE);
    }

    /// Clears a previous resize failure so the currently observed panel size is
    /// requested again. Keeps the current surface readiness. Keeps
    /// `degraded` too: re-burning the retry ladder at the rejected DPI scale
    /// would just repeat the failures before reaching the same working scale.
    /// A caller that wants the next drive to send immediately passes `now`.
    pub fn retry(&mut self, now: Instant) {
        self.manual_retry = true;
        self.failures = 0;
        self.applied = None;
        self.in_flight = None;
        // `observe` early-returns when the desired size is unchanged, so the
        // retry must schedule the request itself.
        self.due = self.desired.map(|_| now);
    }

    /// The size the session currently wants, if any. Unlike
    /// [`Self::unapplied_size`] this ignores whether the size was already
    /// recorded as applied.
    pub fn pending_size(&self) -> Option<(u32, u32)> {
        self.desired.map(|desired| (desired.width, desired.height))
    }

    /// Whether a request is scheduled and its debounce has elapsed. Read-only
    /// counterpart of [`Self::take_due`] for callers that must decide before
    /// consuming the request.
    pub fn is_due(&self, now: Instant) -> bool {
        self.ready && self.in_flight.is_none() && self.due.is_some_and(|due| now >= due)
    }

    /// The size the session still wants but has not recorded as applied. A
    /// degraded request counts as applied: only the resolution is compared, so
    /// giving up on a size stops the fallback from repeating it every drive.
    pub fn unapplied_size(&self) -> Option<(u32, u32)> {
        let desired = self.desired?;
        if self.applied.is_some_and(|applied| {
            applied.width == desired.width && applied.height == desired.height
        }) {
            return None;
        }
        Some((desired.width, desired.height))
    }

    /// Whether the surface can accept display updates, independently of login.
    pub fn is_ready(&self) -> bool {
        self.ready
    }

    /// Records the desired size as already in effect and stops scheduling
    /// fast-path attempts for it. Used when the size was reached through the
    /// reconnect fallback instead of UpdateSessionDisplaySettings.
    pub fn mark_applied(&mut self) {
        self.manual_retry = false;
        self.applied = self.desired;
        self.due = None;
        self.in_flight = None;
        self.failures = 0;
    }

    /// OnConnected exposes a surface but is not proof of authentication.
    pub fn surface_ready(&mut self, now: Instant) {
        if !self.ready {
            self.surface_ready_since.get_or_insert(now);
        }
    }

    /// Interactive sessions may become usable without OnLoginComplete. This
    /// deliberately leaves the authentication timestamp unset.
    pub fn promote_surface(&mut self, now: Instant) -> bool {
        if self.ready
            || self
                .surface_ready_since
                .is_none_or(|since| now.saturating_duration_since(since) < SURFACE_SETTLE)
        {
            return false;
        }
        self.activate_surface(now);
        true
    }

    fn activate_surface(&mut self, now: Instant) {
        self.ready = true;
        self.surface_ready_since = None;
        self.applied = None;
        self.failures = 0;
        self.due = self.desired.map(|_| now);
    }

    pub fn manual_retry_pending(&self) -> bool {
        self.manual_retry
    }

    pub fn login_complete(&mut self, now: Instant) {
        self.activate_surface(now);
        self.logon_completed_at = Some(now);
        self.degraded = false;
    }

    pub fn reconnecting(&mut self) {
        self.ready = false;
        self.logon_completed_at = None;
        self.surface_ready_since = None;
        self.manual_retry = false;
        self.applied = None;
        self.due = None;
        self.in_flight = None;
        self.degraded = false;
    }

    /// When the current logon completed. A reconnect starts a new logon, so
    /// this instant moves forward and can be used to tell whether a desktop
    /// size was observed before or after a reconnect.
    pub fn logon_completed_at(&self) -> Option<Instant> {
        self.logon_completed_at
    }

    pub fn take_due(&mut self, now: Instant) -> Option<DisplayRequest> {
        if !self.ready || self.in_flight.is_some() || self.due.is_none_or(|due| now < due) {
            return None;
        }
        let mut request = self.desired?;
        if self.degraded {
            request.scale = 100;
        }
        self.due = None;
        self.in_flight = Some(request);
        self.in_flight
    }

    /// Returns true once when dynamic resize has exhausted its bounded retries.
    pub fn complete(&mut self, request: DisplayRequest, success: bool, now: Instant) -> bool {
        if self.in_flight != Some(request) {
            return false;
        }
        self.in_flight = None;
        if !self.ready || request.generation != self.generation || !self.desired_is(&request) {
            return false;
        }
        if success {
            self.manual_retry = false;
            self.applied = Some(request);
            self.failures = 0;
            return false;
        }
        self.failures += 1;
        if self.failures >= MAX_FAILURES {
            // Last resort: a server may refuse the DPI scale while still
            // accepting a plain resolution change at 100%. Degrade once before
            // declaring the size unsupported; a degraded exhaustion is final.
            if !self.degraded && self.desired.is_some_and(|desired| desired.scale > 100) {
                self.degraded = true;
                self.failures = 0;
                self.due = Some(now);
                tracing::warn!(
                    width = request.width,
                    height = request.height,
                    scale = request.scale,
                    "Windows RDP dynamic resize rejected; retrying with the DPI scale pinned to 100"
                );
                return false;
            }
            tracing::warn!(
                width = request.width,
                height = request.height,
                scale = request.scale,
                "Windows RDP dynamic resize rejected; giving up on this size"
            );
            return true;
        }
        // 0.3/0.6/1.2s: the final attempt lands ~2.1s after the first, which
        // still covers the transient "rejected right after logon, works two
        // seconds later" behaviour seen on some servers without burning ~5s.
        self.due = Some(now + Duration::from_millis(300 * (1 << (self.failures - 1))));
        false
    }

    /// Whether `request` is still what the session wants. In degraded mode the
    /// wire scale (100) intentionally differs from the observed DPI scale.
    fn desired_is(&self, request: &DisplayRequest) -> bool {
        self.desired.is_some_and(|desired| {
            desired.generation == request.generation
                && desired.width == request.width
                && desired.height == request.height
                && (self.degraded || desired.scale == request.scale)
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::display::DisplayUpdates;
    use std::time::{Duration, Instant};

    use super::DisplayRequest;

    #[test]
    fn usable_surface_enables_resize_without_claiming_authentication() {
        let now = Instant::now();
        let mut updates = DisplayUpdates::new(1);
        updates.observe(1200, 800, 100, now);
        assert!(!updates.promote_surface(now + Duration::from_secs(60)));
        updates.surface_ready(now);
        updates.surface_ready(now + Duration::from_secs(10));
        assert!(!updates.promote_surface(now + Duration::from_secs(14)));
        assert!(updates.promote_surface(now + Duration::from_secs(15)));
        assert!(updates.is_ready());
        assert_eq!(updates.logon_completed_at(), None);
        assert!(updates.take_due(now + Duration::from_secs(15)).is_some());
        assert!(!updates.promote_surface(now + Duration::from_secs(60)));
    }

    #[test]
    fn real_login_wins_and_reconnecting_cancels_surface_fallback() {
        let now = Instant::now();
        let mut updates = DisplayUpdates::new(1);
        updates.surface_ready(now);
        updates.login_complete(now + Duration::from_secs(1));
        assert_eq!(
            updates.logon_completed_at(),
            Some(now + Duration::from_secs(1))
        );
        assert!(!updates.promote_surface(now + Duration::from_secs(60)));
        updates.reconnecting();
        assert!(!updates.is_ready());
        assert_eq!(updates.logon_completed_at(), None);
        updates.surface_ready(now + Duration::from_secs(70));
        updates.reconnecting();
        assert!(!updates.promote_surface(now + Duration::from_secs(90)));
    }

    #[test]
    fn manual_refit_intent_survives_the_retry_ladder_until_retired() {
        let now = Instant::now();
        let mut updates = DisplayUpdates::new(1);
        updates.observe(1200, 800, 150, now);
        updates.login_complete(now);
        updates.retry(now);
        for attempt in 0..8 {
            let at = now + Duration::from_secs(attempt * 5);
            assert!(updates.manual_retry_pending());
            let request = updates.take_due(at).unwrap();
            assert_eq!(updates.complete(request, false, at), attempt == 7);
        }
        assert!(updates.manual_retry_pending());
        updates.mark_applied();
        assert!(!updates.manual_retry_pending());
        updates.retry(now + Duration::from_secs(60));
        let request = updates.take_due(now + Duration::from_secs(60)).unwrap();
        updates.complete(request, true, now + Duration::from_secs(60));
        assert!(!updates.manual_retry_pending());
    }

    #[test]
    fn an_applied_size_is_no_longer_unapplied_even_when_the_scale_was_degraded() {
        let mut updates = DisplayUpdates::new(1);
        let now = Instant::now();
        updates.observe(1000, 800, 150, now);
        updates.login_complete(now);
        assert_eq!(updates.unapplied_size(), Some((1000, 800)));
        // The degraded attempt keeps the observed 150% scale on the request but
        // applies the size at 100%; the size itself must count as applied.
        for attempt in 0..4 {
            let at = now + Duration::from_secs(attempt * 5);
            let request = updates.take_due(at).unwrap();
            updates.complete(request, false, at);
        }
        let degraded = updates.take_due(now + Duration::from_secs(20)).unwrap();
        assert_eq!(degraded.scale, 100);
        updates.complete(degraded, true, now + Duration::from_secs(20));
        assert_eq!(updates.unapplied_size(), None);
        // Giving up on a size (reconnect fallback unavailable) also clears it.
        updates.observe(1200, 800, 150, now + Duration::from_secs(30));
        assert_eq!(updates.unapplied_size(), Some((1200, 800)));
        updates.mark_applied();
        assert_eq!(updates.unapplied_size(), None);
    }

    #[test]
    fn debounces_and_stops_retrying_one_rejected_viewport() {
        let mut updates = DisplayUpdates::new(1);
        let now = Instant::now();
        updates.observe(1000, 800, 100, now);
        assert!(updates.take_due(now + Duration::from_secs(1)).is_none());
        updates.login_complete(now);
        for attempt in 0..4 {
            let at = now + Duration::from_secs(attempt * 5);
            let request = updates.take_due(at).unwrap();
            assert_eq!(updates.complete(request, false, at), attempt == 3);
        }
        assert!(updates.take_due(now + Duration::from_secs(100)).is_none());
        updates.observe(1200, 800, 100, now + Duration::from_secs(100));
        assert!(updates.take_due(now + Duration::from_secs(100)).is_none());
        assert!(updates.take_due(now + Duration::from_secs(101)).is_some());
    }

    #[test]
    fn rejected_dpi_scale_degrades_to_100_before_giving_up() {
        let mut updates = DisplayUpdates::new(1);
        let now = Instant::now();
        updates.observe(1000, 800, 150, now);
        updates.login_complete(now);
        // Four failures at the requested DPI scale...
        for attempt in 0..4 {
            let at = now + Duration::from_secs(attempt * 5);
            let request = updates.take_due(at).unwrap();
            assert_eq!(request.scale, 150);
            assert!(!updates.complete(request, false, at));
        }
        // ...then one automatic attempt with the scale pinned to 100.
        let degraded = updates.take_due(now + Duration::from_secs(20)).unwrap();
        assert_eq!(degraded.scale, 100);
        assert!(!updates.complete(degraded, true, now + Duration::from_secs(20)));
        assert!(updates.take_due(now + Duration::from_secs(40)).is_none());
    }

    #[test]
    fn a_rejected_degraded_attempt_exhausts_for_good() {
        let mut updates = DisplayUpdates::new(1);
        let now = Instant::now();
        updates.observe(1000, 800, 150, now);
        updates.login_complete(now);
        for attempt in 0..4 {
            let at = now + Duration::from_secs(attempt * 5);
            let request = updates.take_due(at).unwrap();
            assert!(!updates.complete(request, false, at));
        }
        // The degraded attempt gets the same bounded retries.
        for attempt in 0..4 {
            let at = now + Duration::from_secs(20 + attempt * 5);
            let request = updates.take_due(at).unwrap();
            assert_eq!(request.scale, 100);
            assert_eq!(updates.complete(request, false, at), attempt == 3);
        }
        assert!(updates.take_due(now + Duration::from_secs(100)).is_none());
    }

    #[test]
    fn retry_rerequests_the_unchanged_size_without_waiting_for_layout() {
        let mut updates = DisplayUpdates::new(1);
        let now = Instant::now();
        updates.observe(1000, 800, 150, now);
        updates.login_complete(now);
        // Exhaust the bounded retries for this size; the ladder then degrades.
        for attempt in 0..4 {
            let at = now + Duration::from_secs(attempt * 5);
            let request = updates.take_due(at).unwrap();
            assert!(!updates.complete(request, false, at));
        }
        // The ladder schedules a degraded attempt right away.
        let degraded = updates.take_due(now + Duration::from_secs(20)).unwrap();
        assert_eq!(degraded.scale, 100);
        assert!(!updates.complete(degraded, true, now + Duration::from_secs(20)));
        assert!(updates.take_due(now + Duration::from_secs(40)).is_none());
        // A manual retry reschedules the same size even though nothing changed,
        // keeping the degraded scale that already works.
        updates.retry(now + Duration::from_secs(100));
        let retried = updates.take_due(now + Duration::from_secs(100)).unwrap();
        assert_eq!(retried.width, 1000);
        assert_eq!(retried.scale, 100);
        // Success records the applied size and returns false (no exhaustion).
        assert!(!updates.complete(retried, true, now + Duration::from_secs(100)));
    }

    #[test]
    fn mark_applied_suppresses_attempts_until_the_size_changes() {
        let mut updates = DisplayUpdates::new(1);
        let now = Instant::now();
        updates.observe(1000, 800, 100, now);
        updates.login_complete(now);
        assert_eq!(updates.pending_size(), Some((1000, 800)));
        // The controller applied the size through the reconnect fallback.
        updates.mark_applied();
        assert!(updates.take_due(now + Duration::from_secs(10)).is_none());
        // login_complete after the reconnect resets state, but the pending
        // size is unchanged, so the controller can re-mark without attempts.
        updates.login_complete(now + Duration::from_secs(10));
        assert!(updates.take_due(now + Duration::from_secs(10)).is_some());
        updates.mark_applied();
        assert!(updates.take_due(now + Duration::from_secs(20)).is_none());
        // A new panel size re-arms the schedule through observe.
        updates.observe(1200, 856, 100, now + Duration::from_secs(20));
        assert!(updates.take_due(now + Duration::from_secs(20)).is_none());
        assert_eq!(
            updates
                .take_due(now + Duration::from_secs(20) + Duration::from_millis(500))
                .unwrap(),
            DisplayRequest {
                generation: 1,
                width: 1200,
                height: 856,
                scale: 100
            }
        );
    }

    #[test]
    fn repeated_bounds_do_not_postpone_resize_and_stale_results_do_not_replace_new_layout() {
        let mut updates = DisplayUpdates::new(1);
        let now = Instant::now();
        updates.observe(1000, 800, 150, now);
        updates.login_complete(now);
        let initial = updates.take_due(now).unwrap();
        updates.complete(initial, true, now);
        updates.observe(1200, 800, 150, now);
        updates.observe(1200, 800, 150, now + Duration::from_millis(300));
        let request = updates.take_due(now + Duration::from_millis(400)).unwrap();
        assert!(updates.take_due(now + Duration::from_secs(5)).is_none());
        updates.observe(1400, 800, 150, now + Duration::from_secs(1));
        assert!(!updates.complete(request, true, now + Duration::from_secs(1)));
        let latest = updates.take_due(now + Duration::from_secs(2)).unwrap();
        assert_eq!(latest.width, 1400);
        updates.reconnecting();
        assert!(!updates.complete(latest, true, now + Duration::from_secs(2)));
        assert!(updates.take_due(now + Duration::from_secs(100)).is_none());
    }
}
