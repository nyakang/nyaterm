//! Process-wide concealing of NyaTerm's windows while the application lock is up.
//!
//! The lock is a privacy lock, not a dimming layer: every window except the one
//! that shows the lock screen is taken off the screen, so nothing it contains —
//! gpui-kit popups, native dialogs, file pickers, terminal output — can be
//! uncovered, captured or clicked. `platform::privacy_lock` documents the
//! per-platform primitive each step uses.
//!
//! Ownership: this struct is the single authority over which windows the lock
//! has hidden and what has to be restored, so an unlock can never reveal a
//! window the lock never touched.

use std::cell::Cell;

use gpui::{AnyWindowHandle, App};

use crate::platform::privacy_lock::{self, WindowConcealment};

/// The lock window published for reveal paths that cannot read `DesktopController`.
///
/// `show_window` is called from inside `DesktopController` updates (for example
/// startup activation), where reading `DesktopControllerGlobal` would trip
/// GPUI's double-lease panic. `PrivacyShield` publishes its lock window here on
/// every state transition so those paths can still tell which window the lock
/// keeps on screen.
#[derive(Default)]
pub(crate) struct PrivacyLockWindowGlobal(Cell<Option<AnyWindowHandle>>);

impl gpui::Global for PrivacyLockWindowGlobal {}

impl PrivacyLockWindowGlobal {
    /// Whether the privacy lock is up and is not keeping `handle` on screen.
    pub(crate) fn conceals(cx: &App, handle: AnyWindowHandle) -> bool {
        cx.try_global::<Self>()
            .and_then(|global| global.0.get())
            .is_some_and(|lock| lock != handle)
    }

    fn publish(cx: &mut App, lock: Option<AnyWindowHandle>) {
        if let Some(lock) = lock {
            cx.set_global(Self(Cell::new(Some(lock))));
        } else {
            cx.remove_global::<Self>();
        }
    }
}

/// One window the lock took off screen, with the state to put back.
struct ConcealedWindow {
    handle: AnyWindowHandle,
    concealment: WindowConcealment,
}

/// The window that keeps showing the lock screen, and whether a native modal
/// child had disabled it before the lock.
struct LockWindow {
    handle: AnyWindowHandle,
    was_disabled: bool,
}

#[derive(Default)]
pub(crate) struct PrivacyShield {
    lock_window: Option<LockWindow>,
    concealed: Vec<ConcealedWindow>,
}

impl PrivacyShield {
    pub(crate) fn engaged(&self) -> bool {
        self.lock_window.is_some()
    }

    /// The window the lock screen is showing in, while the shield is engaged.
    pub(crate) fn lock_window(&self) -> Option<AnyWindowHandle> {
        self.lock_window.as_ref().map(|lock| lock.handle)
    }

    /// Whether that window was left on screen on purpose.
    pub(crate) fn keeps_window(&self, handle: AnyWindowHandle) -> bool {
        self.lock_window() == Some(handle)
    }

    /// Hide every window except `preferred`, which shows the lock screen.
    ///
    /// Idempotent: a second lock (an idle lock arriving while the user already
    /// locked) reuses the window that is already on screen instead of hiding the
    /// lock screen itself.
    pub(crate) fn engage(&mut self, preferred: Option<AnyWindowHandle>, cx: &mut App) {
        if self.engaged() {
            return;
        }
        let windows = cx.windows();
        // Only what is on screen needs hiding, and the lock screen must end up in
        // a window that can be seen. A window the user already sent to the tray
        // stays there and must not be revealed by the unlock either.
        // `privacy_lock::is_on_screen` asks the platform's own shown bit: on
        // macOS gpui's `Window::is_visible` is an occlusion test, so using it
        // here would skip every window behind the front one and leave it on
        // screen, only to be uncovered as the front window is hidden.
        let mut on_screen = Vec::new();
        for handle in &windows {
            if handle
                .update(cx, |_, window, _| privacy_lock::is_on_screen(window))
                .unwrap_or(false)
            {
                on_screen.push(*handle);
            }
        }
        let lock = pick_lock_window(&windows, &on_screen, preferred);
        for handle in on_screen {
            if Some(handle) == lock {
                continue;
            }
            let outcome = handle.update(cx, |_, window, _| privacy_lock::conceal(window));
            let Ok(concealment) = outcome else {
                continue;
            };
            if concealment == WindowConcealment::Unsupported {
                tracing::warn!("privacy lock could not conceal a window");
                continue;
            }
            self.concealed.push(ConcealedWindow {
                handle,
                concealment,
            });
        }
        let Some(lock) = lock else {
            return;
        };
        // A native modal child disables its owner. Hiding the child leaves that
        // bit behind, and the owner is the window the lock screen lives in, so
        // the lock screen would ignore every click until the child comes back.
        let was_disabled = lock
            .update(cx, |_, window, _| {
                privacy_lock::enable_window(window).is_some_and(|was_enabled| !was_enabled)
            })
            .unwrap_or(false);
        self.lock_window = Some(LockWindow {
            handle: lock,
            was_disabled,
        });
        PrivacyLockWindowGlobal::publish(cx, Some(lock));
    }

    /// Take a window that appeared while the lock was up straight off screen.
    pub(crate) fn conceal_new_window(&mut self, handle: AnyWindowHandle, cx: &mut App) {
        if !self.engaged() || self.keeps_window(handle) {
            return;
        }
        if self.concealed.iter().any(|window| window.handle == handle) {
            return;
        }
        let outcome = handle.update(cx, |_, window, _| privacy_lock::conceal(window));
        let Ok(concealment) = outcome else {
            return;
        };
        if concealment == WindowConcealment::Unsupported {
            return;
        }
        self.concealed.push(ConcealedWindow {
            handle,
            concealment,
        });
    }

    /// Put every concealed window back, oldest last.
    pub(crate) fn release(&mut self, cx: &mut App) {
        let Some(lock) = self.lock_window.take() else {
            return;
        };
        PrivacyLockWindowGlobal::publish(cx, None);
        let mut revealed = 0usize;
        for window in std::mem::take(&mut self.concealed).into_iter().rev() {
            let concealment = window.concealment;
            let restored = window
                .handle
                .update(cx, |_, window, _| privacy_lock::reveal(window, concealment))
                .unwrap_or(false);
            if restored {
                revealed += 1;
            } else {
                tracing::debug!("a locked window was closed before it could be revealed");
            }
        }
        // Restore modality only when the dialog that imposed it is back. A
        // dialog closed while the lock was up leaves its owner usable instead
        // of stranding a disabled window with nothing on top.
        if lock.was_disabled && revealed > 0 {
            let still_modal = lock
                .handle
                .update(cx, |_, window, _| {
                    privacy_lock::owned_popup_is_visible(window)
                })
                .unwrap_or(false);
            if still_modal {
                let _ = lock
                    .handle
                    .update(cx, |_, window, _| privacy_lock::disable_window(window));
            }
        }
    }
}

/// The window that shows the lock screen: the one the lock came from when it is
/// on screen, else any window that is, else the window that exists at all.
fn pick_lock_window(
    windows: &[AnyWindowHandle],
    on_screen: &[AnyWindowHandle],
    preferred: Option<AnyWindowHandle>,
) -> Option<AnyWindowHandle> {
    preferred
        .filter(|preferred| on_screen.contains(preferred))
        .or_else(|| on_screen.first().copied())
        .or_else(|| preferred.filter(|preferred| windows.contains(preferred)))
        .or_else(|| windows.first().copied())
}

#[cfg(test)]
mod tests {
    use super::{PrivacyLockWindowGlobal, PrivacyShield, pick_lock_window};
    use gpui::{AnyWindowHandle, AppContext as _, TestAppContext, Window};

    fn window(cx: &mut TestAppContext) -> AnyWindowHandle {
        cx.add_window(|_, _| Empty).into()
    }

    #[gpui::test]
    fn locking_twice_does_not_conceal_the_lock_screen(cx: &mut TestAppContext) {
        let locked = window(cx);
        let controller = cx.new(|_| PrivacyShield::default());
        controller.update(cx, |shield, cx| shield.engage(Some(locked), cx));
        // An idle lock can arrive while the user already locked; it must reuse
        // the window that is on screen instead of hiding the lock screen.
        controller.update(cx, |shield, cx| shield.engage(Some(locked), cx));
        controller.read_with(cx, |shield, _| {
            assert!(shield.engaged());
            assert_eq!(shield.lock_window(), Some(locked));
            assert!(shield.keeps_window(locked));
        });
        controller.update(cx, |shield, cx| shield.release(cx));
        controller.read_with(cx, |shield, _| {
            assert!(!shield.engaged());
            assert_eq!(shield.lock_window(), None);
        });
    }

    #[gpui::test]
    fn a_window_that_appears_while_locked_is_never_the_lock_screen(cx: &mut TestAppContext) {
        let locked = window(cx);
        let controller = cx.new(|_| PrivacyShield::default());
        controller.update(cx, |shield, cx| shield.engage(Some(locked), cx));
        let opened = window(cx);
        controller.update(cx, |shield, cx| shield.conceal_new_window(opened, cx));
        controller.read_with(cx, |shield, _| {
            assert!(shield.keeps_window(locked));
            assert!(!shield.keeps_window(opened));
        });
    }

    #[gpui::test]
    fn the_published_lock_window_is_visible_to_reveal_paths(cx: &mut TestAppContext) {
        let locked = window(cx);
        let other = window(cx);
        let shield = cx.new(|_| PrivacyShield::default());
        cx.update(|cx| assert!(!PrivacyLockWindowGlobal::conceals(cx, other)));
        shield.update(cx, |shield, cx| shield.engage(Some(locked), cx));
        cx.update(|cx| {
            assert!(!PrivacyLockWindowGlobal::conceals(cx, locked));
            assert!(PrivacyLockWindowGlobal::conceals(cx, other));
        });
        shield.update(cx, |shield, cx| shield.release(cx));
        cx.update(|cx| assert!(!PrivacyLockWindowGlobal::conceals(cx, other)));
    }

    #[gpui::test]
    fn the_preferred_window_wins_over_the_first_handle(cx: &mut TestAppContext) {
        let first = window(cx);
        let second = window(cx);
        cx.update(|cx| {
            let windows = cx.windows();
            assert_eq!(
                pick_lock_window(&windows, &windows, Some(second)),
                Some(second)
            );
            assert_eq!(pick_lock_window(&windows, &windows, None), Some(first));
            // A preferred window that is not on screen loses to one that is.
            assert_eq!(
                pick_lock_window(&windows, &[second], Some(first)),
                Some(second)
            );
            // A stale preferred handle must not pick a window that is gone.
            assert_eq!(
                pick_lock_window(&[second], &[second], Some(first)),
                Some(second)
            );
            assert_eq!(pick_lock_window(&[], &[], Some(second)), None);
        });
    }

    struct Empty;

    impl gpui::Render for Empty {
        fn render(
            &mut self,
            _: &mut Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            gpui::div()
        }
    }
}
