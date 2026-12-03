//! Deciding *when* the helper needs to be told about the viewport.
//!
//! The remote-desktop feature drives its native child window from the frame
//! loop: the remote picture changes on its own, so a per-frame `SetBounds` is
//! affordable there. A browser is the opposite — the page has its own
//! compositor, so an idle webview needs no sync at all. Copying the frame-driven
//! approach would keep GPUI rendering sixty times a second to re-apply a
//! rectangle that never moved, which is exactly the "a browser tab costs CPU
//! while nobody is looking at it" complaint.
//!
//! [`SurfaceSync`] is the resulting policy: send on change, resend slowly while
//! visible as a safety net, stay silent while hidden. It is pure so the policy
//! can be tested without a window system.

use std::time::{Duration, Instant};

use crate::protocol::PhysicalRect;

/// Default safety resend while the view is visible.
///
/// Not a timer that does work: it only guards against a command lost to a
/// helper restart or a dropped write. Two seconds is far below the time a user
/// would notice a stale rectangle and far above any meaningful CPU cost.
pub const DEFAULT_HEARTBEAT: Duration = Duration::from_secs(2);

/// Everything the helper needs to place the webview, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SurfaceState {
    pub rect: PhysicalRect,
    /// Device pixel ratio in thousandths (`1500` = 150%).
    pub scale_milli: u32,
    pub visible: bool,
}

impl SurfaceState {
    /// A state that asks the helper to hide the view without a rectangle.
    pub const fn hidden(scale_milli: u32) -> Self {
        Self {
            rect: PhysicalRect::new(0, 0, 0, 0),
            scale_milli,
            visible: false,
        }
    }

    /// The same state with a different rectangle, keeping visibility and scale.
    pub fn with_rect(self, rect: PhysicalRect) -> Self {
        Self { rect, ..self }
    }

    /// Whether this state can actually be displayed.
    pub fn is_displayable(&self) -> bool {
        self.visible && !self.rect.is_empty()
    }
}

/// Change detector between the layout and the helper.
#[derive(Debug)]
pub struct SurfaceSync {
    heartbeat: Duration,
    sent: Option<SurfaceState>,
    sent_at: Option<Instant>,
}

impl Default for SurfaceSync {
    fn default() -> Self {
        Self::new(DEFAULT_HEARTBEAT)
    }
}

impl SurfaceSync {
    pub fn new(heartbeat: Duration) -> Self {
        Self {
            heartbeat,
            sent: None,
            sent_at: None,
        }
    }

    /// The state the helper was last told about.
    pub fn last_sent(&self) -> Option<SurfaceState> {
        self.sent
    }

    /// Forgets what was sent, so the next [`Self::plan`] call always emits.
    ///
    /// Called when the helper restarts: the new process knows nothing about the
    /// old rectangle, so "nothing changed" would be a lie.
    pub fn forget(&mut self) {
        self.sent = None;
        self.sent_at = None;
    }

    /// Returns the state to send, or `None` when the helper already knows it.
    ///
    /// Callers pass the wall-clock instant so tests can drive the heartbeat
    /// without sleeping.
    pub fn plan(&mut self, desired: SurfaceState, now: Instant) -> Option<SurfaceState> {
        let desired = self.pending(desired, now)?;
        self.commit(desired, now);
        Some(desired)
    }

    /// Plans without advancing delivery state; callers commit only after enqueue succeeds.
    pub fn pending(&self, desired: SurfaceState, now: Instant) -> Option<SurfaceState> {
        let desired = SurfaceState {
            rect: desired.rect.sanitized(),
            ..desired
        };
        let changed = self.sent != Some(desired);
        let overdue = self
            .sent_at
            .is_none_or(|sent_at| now.duration_since(sent_at) >= self.heartbeat);
        // A hidden view never resends: there is nothing to look at, and the
        // helper is suspended anyway.
        let resend = desired.visible && !self.heartbeat.is_zero() && overdue;
        if !changed && !resend {
            return None;
        }
        Some(desired)
    }

    pub fn commit(&mut self, sent: SurfaceState, now: Instant) {
        self.sent = Some(sent);
        self.sent_at = Some(now);
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{SurfaceState, SurfaceSync};
    use crate::protocol::PhysicalRect;

    fn state(x: i32, visible: bool) -> SurfaceState {
        SurfaceState {
            rect: PhysicalRect::new(x, 0, 800, 600),
            scale_milli: 1000,
            visible,
        }
    }

    #[test]
    fn failed_enqueue_keeps_the_surface_pending_until_a_successful_commit() {
        let mut sync = SurfaceSync::default();
        let now = Instant::now();
        let desired = state(42, true);
        assert_eq!(sync.pending(desired, now), Some(desired));
        assert_eq!(sync.last_sent(), None);
        assert_eq!(sync.pending(desired, now), Some(desired));
        sync.commit(desired, now);
        assert_eq!(sync.pending(desired, now), None);
    }

    #[test]
    fn the_first_state_is_always_sent() {
        let mut sync = SurfaceSync::new(Duration::from_secs(2));
        let now = Instant::now();
        assert_eq!(sync.plan(state(0, true), now), Some(state(0, true)));
        assert_eq!(sync.last_sent(), Some(state(0, true)));
    }

    #[test]
    fn an_unchanged_visible_viewport_is_not_resent_before_the_heartbeat() {
        let mut sync = SurfaceSync::new(Duration::from_secs(2));
        let now = Instant::now();
        sync.plan(state(0, true), now);
        assert_eq!(
            sync.plan(state(0, true), now + Duration::from_millis(500)),
            None
        );
    }

    #[test]
    fn a_moved_viewport_is_sent_immediately() {
        let mut sync = SurfaceSync::new(Duration::from_secs(2));
        let now = Instant::now();
        sync.plan(state(0, true), now);
        assert_eq!(
            sync.plan(state(40, true), now + Duration::from_millis(16)),
            Some(state(40, true))
        );
    }

    #[test]
    fn hiding_is_sent_once_and_then_the_view_goes_quiet() {
        let mut sync = SurfaceSync::new(Duration::from_secs(2));
        let now = Instant::now();
        sync.plan(state(0, true), now);
        let hidden = state(0, false);
        assert_eq!(
            sync.plan(hidden, now + Duration::from_millis(30)),
            Some(hidden)
        );
        assert_eq!(
            sync.plan(hidden, now + Duration::from_secs(600)),
            None,
            "a suspended view must not keep the application rendering"
        );
    }

    #[test]
    fn a_visible_view_resends_after_the_heartbeat() {
        let mut sync = SurfaceSync::new(Duration::from_secs(2));
        let now = Instant::now();
        sync.plan(state(0, true), now);
        assert_eq!(
            sync.plan(state(0, true), now + Duration::from_secs(2)),
            Some(state(0, true)),
            "safety resend after a lost write"
        );
    }

    #[test]
    fn a_zero_heartbeat_never_resends() {
        let mut sync = SurfaceSync::new(Duration::ZERO);
        let now = Instant::now();
        sync.plan(state(0, true), now);
        assert_eq!(
            sync.plan(state(0, true), now + Duration::from_secs(60)),
            None
        );
    }

    #[test]
    fn a_dpi_change_resends_even_without_a_move() {
        let mut sync = SurfaceSync::new(Duration::from_secs(2));
        let now = Instant::now();
        sync.plan(state(0, true), now);
        let scaled = SurfaceState {
            scale_milli: 1500,
            ..state(0, true)
        };
        assert_eq!(
            sync.plan(scaled, now + Duration::from_millis(1)),
            Some(scaled)
        );
    }

    #[test]
    fn forgetting_forces_the_full_state_again() {
        let mut sync = SurfaceSync::new(Duration::from_secs(2));
        let now = Instant::now();
        sync.plan(state(0, true), now);
        sync.forget();
        assert_eq!(
            sync.plan(state(0, true), now + Duration::from_millis(1)),
            Some(state(0, true))
        );
    }

    #[test]
    fn a_zero_sized_rectangle_is_never_displayable() {
        let empty = SurfaceState {
            rect: PhysicalRect::new(10, 10, 0, 400),
            scale_milli: 1000,
            visible: true,
        };
        assert!(!empty.is_displayable());
        assert!(!SurfaceState::hidden(1000).is_displayable());
    }
}
