use gpui::{Context, Instant};
use nyaterm_ui::icons::{CatMascotAnimation, CatMascotDeck, CatMascotPlayback};

use crate::features::NyaTermApp;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ActiveMascotAnimation {
    generation: u64,
    animation: CatMascotAnimation,
    started_at: Instant,
}

/// Owns click-triggered random animation selection and active playback window for the
/// empty/startup workbench cat watermark.
pub(in crate::features) struct StartupMascotState {
    deck: CatMascotDeck,
    active: Option<ActiveMascotAnimation>,
    generation: u64,
    epoch: Instant,
}

impl StartupMascotState {
    pub fn new(now: Instant) -> Self {
        Self {
            deck: CatMascotDeck::from_entropy(),
            active: None,
            generation: 0,
            epoch: now,
        }
    }

    #[cfg(test)]
    pub fn with_seed_for_test(seed: u64, now: Instant) -> Self {
        Self {
            deck: CatMascotDeck::with_seed(seed),
            active: None,
            generation: 0,
            epoch: now,
        }
    }

    pub fn playback(&self, now: Instant, reduce_motion: bool) -> CatMascotPlayback {
        if reduce_motion {
            return CatMascotPlayback::Static;
        }
        let Some(active) = self.active else {
            return CatMascotPlayback::Static;
        };
        if now.saturating_duration_since(active.started_at) < active.animation.duration() {
            CatMascotPlayback::Animate {
                generation: active.generation,
                animation: active.animation,
            }
        } else {
            CatMascotPlayback::Static
        }
    }

    pub fn trigger(&mut self, now: Instant, reduce_motion: bool) -> Option<CatMascotAnimation> {
        if reduce_motion {
            return None;
        }
        if self.active.is_some_and(|active| {
            now.saturating_duration_since(active.started_at) < active.animation.duration()
        }) {
            return None;
        }
        let timing_entropy = (now.saturating_duration_since(self.epoch).as_nanos() as u64)
            ^ self.generation.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let animation = self.deck.next_with_entropy(timing_entropy);
        self.generation += 1;
        self.active = Some(ActiveMascotAnimation {
            generation: self.generation,
            animation,
            started_at: now,
        });
        Some(animation)
    }

    #[cfg(test)]
    pub fn generation(&self) -> u64 {
        self.generation
    }
}

impl NyaTermApp {
    pub(in crate::features) fn trigger_startup_mascot_animation(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<CatMascotAnimation> {
        let now = cx.background_executor().now();
        let reduce_motion = cx.reduce_motion();
        let triggered = self.start_workspace.trigger_mascot(now, reduce_motion);
        if triggered.is_some() {
            cx.notify();
        }
        triggered
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::time::Duration;

    use gpui::Instant;
    use nyaterm_ui::icons::{CatMascotAnimationKind, CatMascotPlayback};

    use crate::features::assets::mascot::StartupMascotState;

    #[test]
    fn startup_mascot_state_guards_in_flight_playback_expires_to_static_and_cycles_all_kinds() {
        let t0 = Instant::now();
        let mut state = StartupMascotState::with_seed_for_test(77, t0);
        assert_eq!(state.playback(t0, false), CatMascotPlayback::Static);

        let first = state.trigger(t0, false).expect("first click triggers");
        assert_eq!(state.generation(), 1);
        assert_eq!(
            state.playback(t0 + Duration::from_millis(80), false),
            CatMascotPlayback::Animate {
                generation: 1,
                animation: first,
            }
        );

        // Mid-animation clicks are ignored so the cat pose never snaps abruptly.
        assert!(
            state
                .trigger(t0 + Duration::from_millis(120), false)
                .is_none()
        );
        assert_eq!(state.generation(), 1);

        // Once the animation window completes, playback returns to Static so remounting the
        // empty workbench after tab/mode switches never replays a stale click animation.
        let mut cursor = t0 + first.duration();
        assert_eq!(state.playback(cursor, false), CatMascotPlayback::Static);

        let mut seen = HashSet::from([first.kind]);
        let mut prev = first.kind;
        for _ in 1..CatMascotAnimationKind::ALL.len() {
            let next = state
                .trigger(cursor, false)
                .expect("post-duration click triggers next animation");
            assert_ne!(next.kind, prev, "must not repeat previous animation kind");
            seen.insert(next.kind);
            prev = next.kind;
            cursor += next.duration();
            assert_eq!(state.playback(cursor, false), CatMascotPlayback::Static);
        }
        assert_eq!(seen.len(), CatMascotAnimationKind::ALL.len());

        // Reduced motion mode suppresses both playback and new triggers.
        assert!(state.trigger(cursor, true).is_none());
        assert_eq!(state.playback(cursor, true), CatMascotPlayback::Static);
    }
}
