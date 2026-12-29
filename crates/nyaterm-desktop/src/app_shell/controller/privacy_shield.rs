//! Process-wide protection of GPUI content. Native concealment is an additional
//! layer: a failed hide or a user-restored window must still paint a safe root.

use crate::app_shell::{AppShell, DesktopControllerGlobal};
use crate::platform::privacy_lock::{self, WindowConcealment};
use gpui::{
    AnyElement, AnyWindowHandle, App, IntoElement, Styled, WeakEntity, WindowContentOverride, div,
    rgb,
};

/// Read-only projection for callbacks that may run inside a controller update.
pub(crate) struct PrivacyLockWindowGlobal {
    host: Option<AnyWindowHandle>,
    shell: Option<WeakEntity<AppShell>>,
}
impl gpui::Global for PrivacyLockWindowGlobal {}

impl PrivacyLockWindowGlobal {
    #[cfg(all(test, windows))]
    pub(crate) fn for_test(host: Option<AnyWindowHandle>) -> Self {
        Self { host, shell: None }
    }

    pub(crate) fn conceals(cx: &App, handle: AnyWindowHandle) -> bool {
        cx.try_global::<Self>()
            .is_some_and(|lock| lock.host != Some(handle))
    }

    fn render(handle: AnyWindowHandle, cx: &App) -> AnyElement {
        let lock = cx.global::<Self>();
        // Bypass the component root, including independent notifications and
        // popups. During bootstrap or a host handoff there may be no app yet.
        if lock.host == Some(handle)
            && let Some(shell) = lock.shell.as_ref().and_then(WeakEntity::upgrade)
            && let Some(app) = &shell.read(cx).app
            && app.read(cx).tray_screen_locked()
        {
            return app.clone().into_any_element();
        }
        div().size_full().bg(rgb(0x17191e)).into_any_element()
    }

    fn opened(handle: AnyWindowHandle, cx: &mut App) {
        // First paint is already protected. Registration can run inside a
        // controller update, so defer the native operation until it returns.
        cx.defer(move |cx| {
            if Self::conceals(cx, handle)
                && let Some(controller) = cx
                    .try_global::<DesktopControllerGlobal>()
                    .map(|g| g.0.clone())
            {
                controller.update(cx, |state, cx| {
                    state.privacy_lock.conceal_new_window(handle, cx)
                });
            }
        });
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
    #[cfg(target_os = "linux")]
    pending: Vec<(AnyWindowHandle, u32)>,
    #[cfg(target_os = "linux")]
    generation: u64,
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

    pub(super) fn engage(
        &mut self,
        preferred: Option<AnyWindowHandle>,
        workspaces: &[AnyWindowHandle],
        cx: &mut App,
    ) {
        if self
            .lock_window()
            .is_some_and(|host| workspaces.contains(&host))
        {
            return;
        }
        let mut windows = cx.window_stack().unwrap_or_default();
        for handle in cx.windows() {
            if !windows.contains(&handle) {
                windows.push(handle);
            }
        }
        let shown: Vec<_> = windows
            .iter()
            .copied()
            .filter(|handle| {
                handle
                    .update(cx, |_, window, _| privacy_lock::is_on_screen(window))
                    .unwrap_or(false)
            })
            .collect();
        let active = cx
            .active_window()
            .filter(|h| workspaces.contains(h) && shown.contains(h));
        let lock = pick_lock_window(workspaces, &shown, active.or(preferred));
        self.lock_window = lock.map(|handle| LockWindow {
            handle,
            was_disabled: false,
        });
        cx.set_global(PrivacyLockWindowGlobal {
            host: lock,
            shell: None,
        });
        cx.set_global(WindowContentOverride {
            render: PrivacyLockWindowGlobal::render,
            opened: PrivacyLockWindowGlobal::opened,
        });
        cx.refresh_windows();
        // Suspended Wayland surfaces and covered X11 windows can become
        // visible again without passing through an application reveal path.
        #[cfg(target_os = "linux")]
        let shown = windows;
        for handle in shown {
            self.conceal_new_window(handle, cx);
        }
        if let Some(host) = &mut self.lock_window {
            let saved = self
                .concealed
                .iter()
                .position(|w| w.handle == host.handle)
                .map(|i| self.concealed.remove(i));
            host.was_disabled |= host
                .handle
                .update(cx, |_, window, _| {
                    if let Some(saved) = saved {
                        privacy_lock::reveal(window, saved.concealment);
                    }
                    privacy_lock::enable_window(window).is_some_and(|enabled| !enabled)
                })
                .unwrap_or(false);
        }
    }

    /// Take a window that appeared while the lock was up straight off screen.
    pub(crate) fn conceal_new_window(&mut self, handle: AnyWindowHandle, cx: &mut App) {
        if !cx.has_global::<PrivacyLockWindowGlobal>() || self.keeps_window(handle) {
            return;
        }
        if self.concealed.iter().any(|window| window.handle == handle) {
            return;
        }
        #[cfg(target_os = "linux")]
        if let Ok(Some(id)) = handle.update(cx, |_, window, _| {
            crate::platform::linux::x11_window_id(window)
        }) {
            if self.pending.iter().any(|(queued, _)| *queued == handle) {
                return;
            }
            if self.pending.is_empty() {
                cx.defer(Self::prepare_x11);
            }
            self.pending.push((handle, id));
            return;
        }
        let outcome = handle.update(cx, |_, window, _| privacy_lock::conceal(window));
        let Ok(concealment) = outcome else {
            return;
        };
        if concealment == WindowConcealment::Unsupported {
            tracing::warn!("native concealment unavailable, retaining protected window content");
            return;
        }
        self.concealed.push(ConcealedWindow {
            handle,
            concealment,
        });
        // A native dialog can disable its owner before the opening callback
        // reaches the shield. The lock host must remain interactive while the
        // dialog is concealed. Modal state is re-evaluated during release.
        #[cfg(windows)]
        if let Some(lock) = self.lock_window.as_mut() {
            lock.was_disabled |= lock
                .handle
                .update(cx, |_, window, _| {
                    privacy_lock::enable_window(window).is_some_and(|enabled| !enabled)
                })
                .unwrap_or(false);
        }
    }

    #[cfg(target_os = "linux")]
    fn prepare_x11(cx: &mut App) {
        use crate::platform::linux;
        let Some(controller) = cx
            .try_global::<DesktopControllerGlobal>()
            .map(|g| g.0.clone())
        else {
            return;
        };
        let (generation, pending) = controller.update(cx, |state, _| {
            let shield = &mut state.privacy_lock;
            (shield.generation, std::mem::take(&mut shield.pending))
        });
        if pending.is_empty() {
            return;
        }
        let ids = pending.iter().map(|(_, id)| *id).collect();
        let task = cx
            .background_executor()
            .spawn(async move { linux::prepare_withdrawals(ids) });
        let controller = controller.downgrade();
        cx.spawn(async move |cx| {
            let Some(saved) = task.await else {
                tracing::warn!("X11 unavailable, retaining protected window content");
                return;
            };
            let _ = controller.update(cx, |state, cx| {
                let shield = &mut state.privacy_lock;
                if !state.screen_locked || shield.generation != generation {
                    return;
                }
                for (id, snapshot) in saved {
                    let Some(&(handle, _)) = pending.iter().find(|(_, key)| *key == id) else {
                        continue;
                    };
                    if shield.keeps_window(handle)
                        || shield.concealed.iter().any(|w| w.handle == handle)
                    {
                        continue;
                    }
                    if let Ok(concealment @ WindowConcealment::Hidden(_)) =
                        handle.update(cx, |_, window, _| linux::withdraw(window, id, snapshot))
                    {
                        shield.concealed.push(ConcealedWindow {
                            handle,
                            concealment,
                        });
                    }
                }
            });
        })
        .detach();
    }

    /// Put every concealed window back, oldest last.
    pub(crate) fn release(&mut self, cx: &mut App) {
        #[cfg(target_os = "linux")]
        {
            self.generation = self.generation.wrapping_add(1);
            self.pending.clear();
        }
        let lock = self.lock_window.take();
        if cx.has_global::<PrivacyLockWindowGlobal>() {
            cx.remove_global::<PrivacyLockWindowGlobal>();
            cx.remove_global::<WindowContentOverride>();
            cx.refresh_windows();
        }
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
        if let Some(lock) = lock
            && lock.was_disabled
            && revealed > 0
        {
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
        .filter(|preferred| windows.contains(preferred) && on_screen.contains(preferred))
        .or_else(|| on_screen.iter().find(|h| windows.contains(h)).copied())
        .or_else(|| preferred.filter(|preferred| windows.contains(preferred)))
        .or_else(|| windows.first().copied())
}

impl super::DesktopController {
    pub(super) fn reconcile_lock_host(
        &mut self,
        source: Option<nyaterm_core::WorkspaceId>,
        cx: &mut gpui::Context<Self>,
    ) {
        let workspaces: Vec<_> = self
            .device_windows
            .window_order
            .iter()
            .filter_map(|id| self.windows.get(id).map(|entry| entry.handle))
            .collect();
        let preferred = source
            .or(self.most_recent_workspace_id)
            .and_then(|id| self.windows.get(&id))
            .map(|entry| entry.handle);
        self.privacy_lock.engage(preferred, &workspaces, cx);
        let host = self.privacy_lock.lock_window();
        cx.global_mut::<PrivacyLockWindowGlobal>().shell = self
            .windows
            .values()
            .find(|entry| Some(entry.handle) == host)
            .map(|entry| entry.shell.clone());
        // `engage` refreshes windows as soon as it installs the override. At
        // that point the host shell has not been attached yet, so the first
        // protected paint can legitimately fall back to the solid safety
        // background. Refresh again after attaching the shell so the lock
        // screen replaces that bootstrap frame immediately.
        cx.refresh_windows();
    }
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
        controller.update(cx, |shield, cx| shield.engage(Some(locked), &[locked], cx));
        // An idle lock can arrive while the user already locked; it must reuse
        // the window that is on screen instead of hiding the lock screen.
        controller.update(cx, |shield, cx| shield.engage(Some(locked), &[locked], cx));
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
        controller.update(cx, |shield, cx| shield.engage(Some(locked), &[locked], cx));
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
        shield.update(cx, |shield, cx| shield.engage(Some(locked), &[locked], cx));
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
            assert_eq!(
                pick_lock_window(&[first], &[second], Some(second)),
                Some(first)
            );
            assert_eq!(pick_lock_window(&[], &[second], None), None);
        });
    }

    #[gpui::test]
    fn losing_the_host_keeps_children_protected_until_a_workspace_returns(cx: &mut TestAppContext) {
        let first = window(cx);
        let child = window(cx);
        let mut shield = PrivacyShield::default();
        cx.update(|cx| {
            shield.engage(Some(first), &[first], cx);
            shield.engage(None, &[], cx);
            assert_eq!(shield.lock_window(), None);
            assert!(PrivacyLockWindowGlobal::conceals(cx, child));
            assert!(cx.has_global::<gpui::WindowContentOverride>());
        });
        let next = window(cx);
        cx.update(|cx| {
            shield.engage(Some(next), &[next], cx);
            assert_eq!(shield.lock_window(), Some(next));
            assert!(PrivacyLockWindowGlobal::conceals(cx, child));
            assert!(!PrivacyLockWindowGlobal::conceals(cx, next));
            shield.release(cx);
            assert!(!cx.has_global::<gpui::WindowContentOverride>());
        });
    }

    #[cfg(target_os = "linux")]
    #[gpui::test]
    fn unlocking_invalidates_pending_x11_withdrawals_before_relocking(cx: &mut TestAppContext) {
        let first = window(cx);
        let child = window(cx);
        cx.update(|cx| {
            let mut shield = PrivacyShield::default();
            shield.engage(Some(first), &[first], cx);
            let generation = shield.generation;
            shield.pending.push((child, 10));
            shield.release(cx);
            shield.engage(Some(first), &[first], cx);
            assert!(shield.pending.is_empty());
            assert_ne!(shield.generation, generation);
            shield.release(cx);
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
