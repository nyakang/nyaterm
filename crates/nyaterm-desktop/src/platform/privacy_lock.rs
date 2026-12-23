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
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum WindowConcealment {
    /// The window is off screen and [`reveal`] can put it back.
    Hidden(NativeWindowState),
    /// Preserve the user's minimized state.
    #[cfg(any(windows, all(target_os = "macos", not(test))))]
    Minimized,
    /// The window could not be taken off screen.
    Unsupported,
}

#[cfg(target_os = "linux")]
pub(crate) use crate::platform::linux::NativeWindowState;

#[cfg(not(target_os = "linux"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct NativeWindowState;

/// Choose a visible host. On macOS occlusion does not imply orderOut.
/// Linux independently checks map state on a worker before withdrawal.
pub(crate) fn is_on_screen(window: &Window) -> bool {
    #[cfg(windows)]
    {
        windows::is_on_screen(window)
    }

    #[cfg(all(target_os = "macos", not(test)))]
    {
        macos::is_on_screen(window)
    }

    #[cfg(target_os = "linux")]
    {
        crate::platform::linux::is_on_screen(window)
    }

    #[cfg(not(any(windows, all(target_os = "macos", not(test)), target_os = "linux")))]
    {
        window.is_visible()
    }
}

/// Take one window off screen. Only visible windows are worth concealing, and
/// the caller keeps the window it wants to stay on screen out of this call.
pub(crate) fn conceal(window: &mut Window) -> WindowConcealment {
    #[cfg(windows)]
    {
        windows::conceal(window)
    }

    #[cfg(all(target_os = "macos", not(test)))]
    {
        macos::conceal(window)
    }

    #[cfg(target_os = "linux")]
    {
        crate::platform::linux::conceal(window)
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
                windows::reveal(window, state)
            }

            #[cfg(all(target_os = "macos", not(test)))]
            {
                let _ = state;
                macos::reveal(window)
            }

            #[cfg(target_os = "linux")]
            {
                // Mapping without activation: the lock window keeps the
                // keyboard until the user hands it back. EWMH state and desktop
                // are restored along with the map request.
                crate::platform::linux::reveal(window, state)
            }

            #[cfg(not(any(windows, all(target_os = "macos", not(test)), target_os = "linux")))]
            {
                let _ = (window, state);
                false
            }
        }
        // A minimized window is already back in the task switcher; restoring
        // focus is the caller's decision, not a visibility change. The user
        // brings such a window back through the compositor or the Dock.
        #[cfg(any(windows, all(target_os = "macos", not(test))))]
        WindowConcealment::Minimized => false,
        WindowConcealment::Unsupported => false,
    }
}

/// Make a window accept input again. Returns the previous state, or `None` when
/// the platform has no such concept.
pub(crate) fn enable_window(window: &Window) -> Option<bool> {
    #[cfg(windows)]
    {
        windows::enable_window(window)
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
        windows::disable_window(window)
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
        windows::owned_popup_is_visible(window)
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
        GW_ENABLEDPOPUP, GetWindow, IsIconic, IsWindowVisible, SW_HIDE, SW_SHOWNA, ShowWindow,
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
            unsafe { IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 }
        })
    }

    pub(super) fn conceal(window: &mut Window) -> WindowConcealment {
        let Some(hwnd) = win32_hwnd(window) else {
            return WindowConcealment::Unsupported;
        };
        // Do not undo a user's minimized state when the lock is released.
        // SAFETY: `hwnd` is a live top-level window of this process.
        if unsafe { IsIconic(hwnd) } != 0 {
            return WindowConcealment::Minimized;
        }
        // SAFETY: do not reveal a window that was already hidden.
        if unsafe { IsWindowVisible(hwnd) } == 0 {
            return WindowConcealment::Unsupported;
        }
        // SW_HIDE rather than a disabled owner: a hidden window cannot be
        // captured, uncovered or clicked, and `reveal` restores it.
        // SAFETY: same live window, and SW_HIDE only changes its visibility.
        unsafe { ShowWindow(hwnd, SW_HIDE) };
        // SAFETY: same live window.
        if (unsafe { IsWindowVisible(hwnd) }) != 0 {
            return WindowConcealment::Unsupported;
        }
        WindowConcealment::Hidden(NativeWindowState)
    }

    pub(super) fn reveal(window: &mut Window, _: NativeWindowState) -> bool {
        let Some(hwnd) = win32_hwnd(window) else {
            return false;
        };
        // SW_SHOWNA: the lock screen keeps the keyboard.
        // SAFETY: `hwnd` is a live window of this process.
        unsafe { ShowWindow(hwnd, SW_SHOWNA) };
        // Only the lock host was explicitly enabled. Other owners retain
        // their current state, including a dialog closed during the lock.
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
        // GW_ENABLEDPOPUP reports an enabled popup owned by this window, or
        // the window itself when it owns none. A closed dialog leaves nothing
        // behind, so this also rules out re-disabling a window whose modal
        // child was closed while the lock was up.
        // SAFETY: `hwnd` is a live window of this process.
        let popup = unsafe { GetWindow(hwnd, GW_ENABLEDPOPUP) };
        // SAFETY: IsWindowVisible accepts the returned popup handle.
        !popup.is_null() && popup != hwnd && unsafe { IsWindowVisible(popup) != 0 }
    }
}

#[cfg(all(target_os = "macos", not(test)))]
mod macos {
    use std::ptr::NonNull;

    use gpui::Window;
    use objc2::MainThreadMarker;
    use objc2::rc::Retained;
    use objc2_app_kit::{NSView, NSWindow};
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
        // GPUI owns the matching AppKit modal session and restores it on reveal.
        if window.set_concealed(true) {
            WindowConcealment::Hidden(NativeWindowState)
        } else {
            WindowConcealment::Unsupported
        }
    }

    pub(super) fn reveal(window: &mut Window) -> bool {
        window.set_concealed(false)
    }
}
