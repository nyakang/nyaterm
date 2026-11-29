//! One application-wide activity timestamp and deadline, independent of repainting.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{App, BackgroundExecutor, Context, Subscription, Task};
use nyaterm_core::AppSettingsSummary;

use super::DesktopController;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ScreenLockReason {
    #[default]
    Manual,
    Startup,
    Idle,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct IdleLockPolicy(Option<Duration>);

impl IdleLockPolicy {
    pub(crate) fn from_settings(settings: &AppSettingsSummary) -> Self {
        Self(
            (settings.enable_idle_lock && settings.idle_lock_minutes > 0)
                .then(|| Duration::from_secs(u64::from(settings.idle_lock_minutes) * 60)),
        )
    }
}

struct ActivityClock {
    last_at: Cell<Instant>,
    enabled: Cell<bool>,
    executor: BackgroundExecutor,
}

impl ActivityClock {
    fn record(&self) {
        if self.enabled.get() {
            self.last_at.set(self.executor.now());
        }
    }
}

pub(super) struct IdleLockCoordinator {
    activity: Rc<ActivityClock>,
    policy: IdleLockPolicy,
    generation: u64,
    task: Option<Task<()>>,
    _subscription: Subscription,
    pub(super) reason: ScreenLockReason,
}

impl IdleLockCoordinator {
    pub(super) fn new(cx: &mut App) -> Self {
        let activity = Rc::new(ActivityClock {
            last_at: Cell::new(cx.background_executor().now()),
            enabled: Cell::new(false),
            executor: cx.background_executor().clone(),
        });
        let sink = activity.clone();
        let subscription = cx.observe_input_activity(move |_| sink.record());
        Self {
            activity,
            policy: IdleLockPolicy::default(),
            generation: 0,
            task: None,
            _subscription: subscription,
            reason: ScreenLockReason::Manual,
        }
    }

    fn remaining(&self, now: Instant) -> Option<Duration> {
        let timeout = self.policy.0?;
        self.activity.enabled.get().then(|| {
            timeout.saturating_sub(now.saturating_duration_since(self.activity.last_at.get()))
        })
    }

    fn cancel(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.task = None;
    }

    pub(super) fn suspend(&mut self) {
        self.activity.enabled.set(false);
        self.cancel();
    }
}

impl DesktopController {
    pub(crate) fn screen_lock_reason(&self) -> ScreenLockReason {
        self.idle_lock.reason
    }

    fn effective_idle_lock_policy(&self, cx: &App) -> IdleLockPolicy {
        let preview = self
            .settings_owners
            .last()
            .and_then(|id| self.windows.get(id))
            .and_then(|entry| entry.shell.upgrade())
            .and_then(|shell| shell.read(cx).app.clone())
            .and_then(|app| app.read(cx).idle_lock_preview());
        preview.unwrap_or_else(|| {
            self.process_state
                .as_ref()
                .map_or_else(IdleLockPolicy::default, |state| {
                    IdleLockPolicy::from_settings(&state.read(cx).snapshot().settings)
                })
        })
    }

    /// Defer policy reads out of window/entity update borrows. Input never uses this path.
    pub(crate) fn request_idle_lock_refresh(&self, cx: &mut Context<Self>) {
        let controller = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = controller.update(cx, |controller, cx| controller.refresh_idle_lock(cx));
        });
    }

    pub(super) fn refresh_idle_lock(&mut self, cx: &mut Context<Self>) {
        let policy = self.effective_idle_lock_policy(cx);
        let enabled = policy.0.is_some() && !self.screen_locked && !self.process_quitting;
        let changed =
            policy != self.idle_lock.policy || enabled != self.idle_lock.activity.enabled.get();
        if changed {
            self.idle_lock.cancel();
            self.idle_lock.policy = policy;
            self.idle_lock.activity.enabled.set(enabled);
            self.idle_lock
                .activity
                .last_at
                .set(cx.background_executor().now());
        }
        if !enabled || self.idle_lock.task.is_some() {
            return;
        }
        let generation = self.idle_lock.generation;
        self.idle_lock.task = Some(cx.spawn(async move |controller, cx| {
            loop {
                let Ok(remaining) = controller.update(cx, |controller, cx| {
                    controller.tick_idle_lock(generation, cx)
                }) else {
                    break;
                };
                let Some(remaining) = remaining else { break };
                cx.background_executor().timer(remaining).await;
            }
        }));
    }

    fn tick_idle_lock(&mut self, generation: u64, cx: &mut Context<Self>) -> Option<Duration> {
        if generation != self.idle_lock.generation || self.screen_locked || self.process_quitting {
            return None;
        }
        let remaining = self.idle_lock.remaining(cx.background_executor().now())?;
        if remaining.is_zero() {
            self.set_screen_locked_for_reason(true, None, ScreenLockReason::Idle, cx);
            None
        } else {
            Some(remaining)
        }
    }
}
