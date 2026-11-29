use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AppContext as _, EmptyView, Entity, MouseDownEvent, PlatformInput, TestAppContext, point, px,
    size,
};
use nyaterm_core::{AppRuntime, RuntimeMode};

use super::{IdleLockCoordinator, IdleLockPolicy, ScreenLockReason};
use crate::app_shell::{
    AppShellStartup, DesktopController, GlobalStateMutation, ProcessStateStore,
};
use crate::test_support::{TestAppCleanup, TestConfigDir};

fn controller(
    cx: &mut TestAppContext,
    root: &TestConfigDir,
    minutes: u32,
) -> Entity<DesktopController> {
    let runtime = AppRuntime::from_parts_for_test(
        RuntimeMode::Portable,
        root.path().into(),
        root.join("config"),
        root.join("logs"),
        root.join("cache"),
        None,
    );
    let mut startup = AppShellStartup::prepare(&runtime);
    let mut snapshot = futures::executor::block_on(startup.take_pending_bootstrap().unwrap())
        .outcome
        .unwrap();
    snapshot.settings.enable_idle_lock = true;
    snapshot.settings.idle_lock_minutes = minutes;
    let state = cx.new(|_| ProcessStateStore::new(snapshot));
    let controller = cx.new(|cx| DesktopController::new(runtime, startup, cx));
    controller.update(cx, |controller, cx| {
        controller.process_state = Some(state);
        controller.refresh_idle_lock(cx);
    });
    cx.run_until_parked();
    controller
}

fn advance(cx: &mut TestAppContext, seconds: u64) {
    cx.executor().advance_clock(Duration::from_secs(seconds));
    cx.run_until_parked();
}

fn configure(controller: &Entity<DesktopController>, cx: &mut TestAppContext, minutes: u32) {
    controller.update(cx, |controller, cx| {
        let state = controller.process_state.clone().unwrap();
        let mut settings = state.read(cx).snapshot().settings.clone();
        settings.idle_lock_minutes = minutes;
        state.update(cx, |state, cx| {
            state.mutate(GlobalStateMutation::UpdateSettings(Box::new(settings)), cx);
        });
        controller.refresh_idle_lock(cx);
    });
    cx.run_until_parked();
}

#[test]
fn input_in_any_window_extends_one_deadline_without_notifying_the_controller() {
    let root = TestConfigDir::new("nyaterm-idle-lock-global-input");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let controller = controller(&mut cx, &root, 1);
    let first = cx.open_window(size(px(300.), px(200.)), |_, _| EmptyView);
    let child = cx.open_window(size(px(300.), px(200.)), |_, _| EmptyView);
    let notifications = Rc::new(Cell::new(0));
    let sink = notifications.clone();
    let _observer = cx.update(|cx| cx.observe(&controller, move |_, _| sink.set(sink.get() + 1)));
    let generation = cx.read(|cx| controller.read(cx).idle_lock.generation);
    for window in [first, child, first, child] {
        advance(&mut cx, 50);
        window
            .update(&mut cx, |_, window, cx| {
                window.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        position: point(px(20.), px(20.)),
                        ..Default::default()
                    }),
                    cx,
                );
            })
            .unwrap();
        cx.run_until_parked();
        assert!(!cx.read(|cx| controller.read(cx).screen_locked()));
    }
    assert_eq!(notifications.get(), 0);
    assert_eq!(
        cx.read(|cx| controller.read(cx).idle_lock.generation),
        generation
    );
    advance(&mut cx, 59);
    assert!(!cx.read(|cx| controller.read(cx).screen_locked()));
    advance(&mut cx, 1);
    assert!(cx.read(|cx| controller.read(cx).screen_locked()));
    assert_eq!(
        cx.read(|cx| controller.read(cx).screen_lock_reason()),
        ScreenLockReason::Idle
    );
}

#[test]
fn shorter_policy_replaces_the_sleep_and_disabling_invalidates_old_deadlines() {
    let root = TestConfigDir::new("nyaterm-idle-lock-policy");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let controller = controller(&mut cx, &root, 30);
    let old_generation = cx.read(|cx| controller.read(cx).idle_lock.generation);
    advance(&mut cx, 10);
    configure(&controller, &mut cx, 1);
    controller.update(&mut cx, |controller, cx| {
        assert_eq!(controller.tick_idle_lock(old_generation, cx), None);
    });
    advance(&mut cx, 59);
    assert!(!cx.read(|cx| controller.read(cx).screen_locked()));
    advance(&mut cx, 1);
    assert!(cx.read(|cx| controller.read(cx).screen_locked()));
    controller.update(&mut cx, |controller, cx| {
        controller.set_screen_locked_for_reason(false, None, ScreenLockReason::Manual, cx);
    });
    configure(&controller, &mut cx, 0);
    advance(&mut cx, 3600);
    assert!(!cx.read(|cx| controller.read(cx).screen_locked()));
    configure(&controller, &mut cx, 1);
    advance(&mut cx, 60);
    assert!(cx.read(|cx| controller.read(cx).screen_locked()));
}

#[test]
fn unrelated_settings_and_repainting_do_not_refresh_activity() {
    let root = TestConfigDir::new("nyaterm-idle-lock-no-background-activity");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let controller = controller(&mut cx, &root, 1);
    advance(&mut cx, 59);
    configure(&controller, &mut cx, 1);
    cx.update(|cx| cx.refresh_windows());
    advance(&mut cx, 1);
    assert!(cx.read(|cx| controller.read(cx).screen_locked()));
}

#[test]
fn locked_input_does_not_unlock_and_successful_unlock_starts_a_fresh_interval() {
    let root = TestConfigDir::new("nyaterm-idle-lock-unlock");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let controller = controller(&mut cx, &root, 1);
    advance(&mut cx, 60);
    let locked_at = cx.read(|cx| controller.read(cx).idle_lock.activity.last_at.get());
    advance(&mut cx, 120);
    cx.read(|cx| controller.read(cx).idle_lock.activity.record());
    assert_eq!(
        cx.read(|cx| controller.read(cx).idle_lock.activity.last_at.get()),
        locked_at
    );
    assert!(cx.read(|cx| controller.read(cx).screen_locked()));
    controller.update(&mut cx, |controller, cx| {
        controller.set_screen_locked_for_reason(false, None, ScreenLockReason::Manual, cx)
    });
    cx.run_until_parked();
    advance(&mut cx, 59);
    assert!(!cx.read(|cx| controller.read(cx).screen_locked()));
    advance(&mut cx, 1);
    assert!(cx.read(|cx| controller.read(cx).screen_locked()));
}

#[test]
fn disabled_activity_and_overdue_deadlines_are_explicit() {
    let cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    cx.update(|cx| {
        let mut clock = IdleLockCoordinator::new(cx);
        let now = cx.background_executor().now();
        clock.activity.record();
        assert_eq!(clock.remaining(now), None);
        clock.policy = IdleLockPolicy(Some(Duration::from_secs(60)));
        clock.activity.enabled.set(true);
        clock.activity.last_at.set(now);
        assert_eq!(
            clock.remaining(now + Duration::from_secs(60)),
            Some(Duration::ZERO)
        );
        assert_eq!(
            clock.remaining(now + Duration::from_secs(600)),
            Some(Duration::ZERO)
        );
    });
}

#[test]
#[ignore = "manual activity hot-path timing; no wall-clock threshold in CI"]
fn activity_hot_path_measurement() {
    let cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    cx.update(|cx| {
        let clock = IdleLockCoordinator::new(cx);
        clock.activity.enabled.set(true);
        let started = std::time::Instant::now();
        for _ in 0..1_000_000 {
            std::hint::black_box(&clock.activity).record();
        }
        eprintln!("1,000,000 activity updates: {:?}", started.elapsed());
        assert!(clock.task.is_none());
        assert_eq!(clock.generation, 0);
    });
}
