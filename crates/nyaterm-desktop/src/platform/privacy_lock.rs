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
    /// This display server has no withdrawal request, so the window was
    /// minimized instead. A compositor that ignores `set_minimized` leaves it
    /// where it was; nothing else is available on that surface protocol.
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
    use objc2_app_kit::{NSView, NSWindow};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    fn ns_window(window: &Window) -> Option<objc2::rc::Retained<NSWindow>> {
        let handle = window.window_handle().ok()?;
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return None;
        };
        let view = NonNull::new(handle.ns_view.as_ptr().cast::<NSView>())?;
        // SAFETY: GPUI keeps the view alive for the whole window lifetime, and
        // this call only reads the window that currently hosts it.
        unsafe { view.as_ref().window() }
    }

    pub(super) fn conceal(window: &mut Window) -> super::WindowConcealment {
        let Some(marker) = MainThreadMarker::new() else {
            return super::WindowConcealment::Unsupported;
        };
        let _ = marker;
        let Some(ns_window) = ns_window(window) else {
            return super::WindowConcealment::Unsupported;
        };
        // orderOut: takes the window off screen and lets AppKit hand key status
        // to the next visible window, which is the lock screen.
        // SAFETY: the main thread owns this window, and the sender is unused.
        unsafe { ns_window.orderOut(None) };
        if unsafe { ns_window.isVisible() } {
            return super::WindowConcealment::Unsupported;
        }
        super::WindowConcealment::Hidden(super::NativeWindowState)
    }

    pub(super) fn reveal(window: &mut Window) -> bool {
        if MainThreadMarker::new().is_none() {
            return false;
        }
        let Some(ns_window) = ns_window(window) else {
            return false;
        };
        // orderFront rather than makeKeyAndOrderFront: the lock screen keeps
        // key status so the user can finish unlocking the same window.
        // SAFETY: the main thread owns this window, and the sender is unused.
        unsafe { ns_window.orderFront(None) };
        // SAFETY: read-only state query on the main thread.
        unsafe { ns_window.isVisible() }
    }
}
