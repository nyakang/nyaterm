//! Taking NyaTerm's own windows off screen for the application privacy lock.
//!
//! The lock screen must not be a layer painted over private content. gpui-kit
//! paints popups, notifications, dialogs and toasts at priorities a workspace
//! layer cannot outrank, native menus and file dialogs are separate top-level
//! windows, and on Wayland no client may raise one toplevel above another. What
//! every platform does provide is a way to take a window off the screen, so the
//! lock hides the windows it does not want seen instead of dimming them.

use gpui::Window;

/// What the platform did with a window the privacy lock took off screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowConcealment {
    /// The window is off screen and [`reveal`] can put it back.
    Hidden(NativeWindowState),
    /// The window is in the Dock, or this display server has no withdrawal
    /// request and the window was minimized instead. Nothing needs restoring:
    /// an unminiaturize is the user's, and a compositor that ignores
    /// `set_minimized` left the window where it was.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Minimized,
    /// The window could not be taken off screen.
    Unsupported,
}

/// The native state a revealed window has to return to.
///
/// Windows disables an owner while a native modal child is open, and the lock
/// screen lives in a window such a child may have disabled: hiding the child
/// does not re-enable its owner. X11 and macOS keep no comparable bit.
#[cfg(windows)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NativeWindowState {
    was_enabled: bool,
}

#[cfg(not(windows))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct NativeWindowState;

/// Whether the platform is still presenting this window, whatever covers it.
///
/// This is deliberately not [`Window::is_visible`]. On macOS gpui answers that
/// from `NSWindow.occlusionState`, so a window a sibling covers reports hidden
/// while it is still on screen: filtering concealment by it skips exactly the
/// windows sitting behind the front one, they stay on screen, and taking the
/// front window away uncovers them while the lock is up. What concealment needs
/// is the window's own shown state, which is what each platform branch reads.
pub(crate) fn is_on_screen(window: &Window) -> bool {
    #[cfg(windows)]
    {
        return windows::is_on_screen(window);
    }

    #[cfg(all(target_os = "macos", not(test)))]
    {
        return macos::is_on_screen(window);
    }

    #[cfg(not(any(windows, all(target_os = "macos", not(test)))))]
    {
        window.is_visible()
    }
}

/// Take one window off screen. Only visible windows are worth concealing, and
/// the caller keeps the window it wants to stay on screen out of this call.
pub(crate) fn conceal(window: &mut Window) -> WindowConcealment {
    #[cfg(windows)]
    {
        return windows::conceal(window);
    }

    #[cfg(all(target_os = "macos", not(test)))]
    {
        return macos::conceal(window);
    }

    #[cfg(target_os = "linux")]
    {
        if crate::platform::linux::hide_to_tray(&*window) {
            return WindowConcealment::Hidden(NativeWindowState);
        }
        // Native Wayland has no window-withdrawal request. Minimizing is the
        // only way to get the window off the screen there.
        if window.is_minimizable() {
            window.minimize_window();
            return WindowConcealment::Minimized;
        }
        return WindowConcealment::Unsupported;
    }

    #[cfg(not(any(windows, all(target_os = "macos", not(test)), target_os = "linux")))]
    {
        let _ = window;
        WindowConcealment::Unsupported
    }
}

/// Bring one concealed window back. Returns whether the window is on screen
/// again; a window that was closed while the lock was up cannot be revealed.
pub(crate) fn reveal(window: &mut Window, concealment: WindowConcealment) -> bool {
    match concealment {
        WindowConcealment::Hidden(state) => {
            #[cfg(windows)]
            {
                return windows::reveal(window, state);
            }

            #[cfg(all(target_os = "macos", not(test)))]
            {
                let _ = state;
                return macos::reveal(window);
            }

            #[cfg(target_os = "linux")]
            {
                let _ = state;
                // Mapping alone: the lock window keeps the keyboard until the
                // user hands it back. The map request is asynchronous, so this
                // reports that it was issued rather than that X has already
                // drawn the window.
                crate::platform::linux::restore_from_tray(&*window);
                return true;
            }

            #[cfg(not(any(windows, all(target_os = "macos", not(test)), target_os = "linux")))]
            {
                let _ = (window, state);
                false
            }
        }
        // A minimized window is already back in the task switcher; restoring
        // focus is the caller's decision, not a visibility change. Wayland is
        // the only platform that takes this path, and there the user brings the
        // window back through the compositor.
        WindowConcealment::Minimized => false,
        WindowConcealment::Unsupported => false,
    }
}

/// Make a window accept input again. Returns the previous state, or `None` when
/// the platform has no such concept.
pub(crate) fn enable_window(window: &Window) -> Option<bool> {
    #[cfg(windows)]
    {
        return windows::enable_window(window);
    }

    #[cfg(not(windows))]
    {
        let _ = window;
        None
    }
}

/// Restore a disable the window carried before the lock.
pub(crate) fn disable_window(window: &Window) -> bool {
    #[cfg(windows)]
    {
        return windows::disable_window(window);
    }

    #[cfg(not(windows))]
    {
        let _ = window;
        false
    }
}

/// Whether an enabled popup owned by `window` is on screen right now, which is
/// what makes Windows treat `window` as modal-blocked.
pub(crate) fn owned_popup_is_visible(window: &Window) -> bool {
    #[cfg(windows)]
    {
        return windows::owned_popup_is_visible(window);
    }

    #[cfg(not(windows))]
    {
        let _ = window;
        false
    }
}

#[cfg(windows)]
mod windows {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GW_ENABLEDPOPUP, GetWindow, IsWindowVisible, SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow,
    };

    use super::{NativeWindowState, WindowConcealment};
    use gpui::Window;

    fn win32_hwnd(window: &Window) -> Option<HWND> {
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as HWND),
            _ => None,
        }
    }

    pub(super) fn is_on_screen(window: &Window) -> bool {
        // WS_VISIBLE. A window another window covers still has it.
        win32_hwnd(window).is_some_and(|hwnd| {
            // SAFETY: `hwnd` is a live window of this process.
            (unsafe { IsWindowVisible(hwnd) }) != 0
        })
    }

    pub(super) fn conceal(window: &mut Window) -> WindowConcealment {
        let Some(hwnd) = win32_hwnd(window) else {
            return WindowConcealment::Unsupported;
        };
        let state = NativeWindowState {
            // SAFETY: `hwnd` is a live top-level window of this process.
            was_enabled: unsafe { IsWindowEnabled(hwnd) } != 0,
        };
        // SW_HIDE rather than a disabled owner: a hidden window cannot be
        // captured, uncovered or clicked, and `reveal` restores it.
        // SAFETY: same live window, and SW_HIDE only changes its visibility.
        unsafe { ShowWindow(hwnd, SW_HIDE) };
        // SAFETY: same live window.
        if (unsafe { IsWindowVisible(hwnd) }) != 0 {
            return WindowConcealment::Unsupported;
        }
        WindowConcealment::Hidden(state)
    }

    pub(super) fn reveal(window: &mut Window, state: NativeWindowState) -> bool {
        let Some(hwnd) = win32_hwnd(window) else {
            return false;
        };
        // SW_SHOWNOACTIVATE: the lock screen keeps the keyboard.
        // SAFETY: `hwnd` is a live window of this process.
        unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        if !state.was_enabled {
            // SAFETY: same live window; restoring the disabled bit a native
            // modal had applied keeps its owner relationship intact.
            unsafe { EnableWindow(hwnd, 0) };
        }
        // SAFETY: same live window.
        (unsafe { IsWindowVisible(hwnd) }) != 0
    }

    pub(super) fn enable_window(window: &Window) -> Option<bool> {
        let hwnd = win32_hwnd(window)?;
        // SAFETY: `hwnd` is a live window of this process.
        let was_enabled = (unsafe { IsWindowEnabled(hwnd) }) != 0;
        // SAFETY: enabling an owned window only affects this process's input.
        unsafe { EnableWindow(hwnd, 1) };
        Some(was_enabled)
    }

    pub(super) fn disable_window(window: &Window) -> bool {
        let Some(hwnd) = win32_hwnd(window) else {
            return false;
        };
        // SAFETY: disabling an owned window only affects this process's input.
        unsafe { EnableWindow(hwnd, 0) };
        true
    }

    pub(super) fn owned_popup_is_visible(window: &Window) -> bool {
        let Some(hwnd) = win32_hwnd(window) else {
            return false;
        };
        // GW_ENABLEDPOPUP reports the enabled popup that owns this window, or
        // the window itself when it owns none. A closed dialog leaves nothing
        // behind, so this also rules out re-disabling a window whose modal
        // child was closed while the lock was up.
        // SAFETY: `hwnd` is a live window of this process.
        let popup = unsafe { GetWindow(hwnd, GW_ENABLEDPOPUP) };
        !popup.is_null() && popup != hwnd
    }
}

#[cfg(all(target_os = "macos", not(test)))]
mod macos {
    use std::ptr::NonNull;

    use gpui::Window;
    use objc2::MainThreadMarker;
    use objc2::rc::Retained;
    use objc2_app_kit::{NSApplication, NSView, NSWindow};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    use super::{NativeWindowState, WindowConcealment};

    fn ns_window(window: &Window) -> Option<Retained<NSWindow>> {
        // `Window::window_handle` is the inherent gpui method returning
        // `AnyWindowHandle`, so the raw handle has to be requested explicitly.
        let handle = HasWindowHandle::window_handle(window).ok()?;
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return None;
        };
        let view = NonNull::new(handle.ns_view.as_ptr().cast::<NSView>())?;
        // SAFETY: GPUI keeps the view alive for the whole window lifetime, and
        // this call only reads the window that currently hosts it.
        unsafe { view.as_ref().window() }
    }

    /// End the modal session any concealed window is still holding.
    ///
    /// A `WindowKind::Dialog` window runs `beginModalSessionForWindow:` (gpui's
    /// macOS platform), which disables every other window of the application
    /// until that session ends. Ordering such a window out hides it but leaves
    /// the session live, so AppKit would keep filtering input and the lock
    /// screen would ignore every click and keystroke. `stopModal` ends one
    /// session — the frontmost — and the app delegate's pump performs the
    /// matching `endModalSession:` on its next tick, which is when AppKit
    /// re-enables the rest of the application.
    ///
    /// `NSApp.modalWindow` still reports the stopped window until the pump runs,
    /// so a second `stopModal` would only re-stop the same session; the caller
    /// sweeps again for every window it conceals, which covers a dialog ordered
    /// out under another one. NyaTerm's own modal editors cannot be stacked on
    /// top of each other, so the common case is one window and one sweep.
    ///
    /// The dialog keeps its open state. NyaTerm's child-window chrome owns
    /// modality itself on macOS (`nyaterm_ui::child_window::shell::modal_scrim_owns_input`),
    /// and the window is ordered back in on unlock as an ordinary window.
    fn end_stale_modal_sessions() {
        let Some(marker) = MainThreadMarker::new() else {
            return;
        };
        let app = NSApplication::sharedApplication(marker);
        let mut stopped: Option<Retained<NSWindow>> = None;
        for _ in 0..8 {
            let Some(modal) = app.modalWindow() else {
                return;
            };
            // A session whose window is on screen belongs to the user's next
            // dialog, not to the lock.
            if modal.isVisible() {
                return;
            }
            if stopped
                .as_ref()
                .is_some_and(|previous| std::ptr::eq(&**previous, &*modal))
            {
                return;
            }
            app.stopModal();
            stopped = Some(modal);
        }
    }

    /// The window's own shown state, not AppKit's occlusion report. A window
    /// covered by a sibling is still presented and still has to be hidden.
    pub(super) fn is_on_screen(window: &Window) -> bool {
        match ns_window(window) {
            Some(ns_window) => ns_window.isVisible(),
            // No native window to ask: fall back to gpui's answer rather than
            // claiming the window is gone.
            None => window.is_visible(),
        }
    }

    pub(super) fn conceal(window: &mut Window) -> WindowConcealment {
        if MainThreadMarker::new().is_none() {
            return WindowConcealment::Unsupported;
        }
        let Some(ns_window) = ns_window(window) else {
            return WindowConcealment::Unsupported;
        };
        if ns_window.isMiniaturized() {
            // Already in the Dock and already out of the way. `reveal` leaves it
            // there: unminiaturizing would undo a choice the lock did not make.
            return WindowConcealment::Minimized;
        }
        if !ns_window.isVisible() {
            // Off screen for a reason of its own; restoring it would be the lock
            // revealing a window it never hid.
            return WindowConcealment::Unsupported;
        }
        // orderOut takes the window off screen and lets AppKit hand key status
        // to the next visible window, which is the lock screen.
        ns_window.orderOut(None);
        if ns_window.isVisible() {
            return WindowConcealment::Unsupported;
        }
        end_stale_modal_sessions();
        WindowConcealment::Hidden(NativeWindowState)
    }

    pub(super) fn reveal(window: &mut Window) -> bool {
        if MainThreadMarker::new().is_none() {
            return false;
        }
        let Some(ns_window) = ns_window(window) else {
            return false;
        };
        // orderFront rather than makeKeyAndOrderFront: the window comes back
        // where it was without taking key status from the lock screen or from
        // whichever window the user is working in by then.
        ns_window.orderFront(None);
        ns_window.isVisible()
    }
}
