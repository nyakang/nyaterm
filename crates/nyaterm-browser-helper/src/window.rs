//! The native child window that the webview lives inside.
//!
//! The window belongs to the helper process but is parented to NyaTerm's main
//! window, so it moves, clips and z-orders with the GPUI scene while the page
//! keeps its own message loop. It is deliberately dumb: no custom painting, no
//! hit testing of its own — WebView2 creates its own children underneath it.

use std::sync::OnceLock;

use nyaterm_browser::PhysicalRect;
use windows::core::{HSTRING, PCWSTR, w};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, HWND_MESSAGE, IDC_ARROW,
    IsWindow, LoadCursorW, RegisterClassW, SW_HIDE, SW_SHOW, SWP_NOACTIVATE, SWP_NOZORDER,
    SetWindowPos, ShowWindow, WNDCLASSW, WS_CHILD, WS_CLIPCHILDREN,
    WS_CLIPSIBLINGS, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};

const CLASS_NAME: PCWSTR = w!("NyaTermBrowserHost");

/// A created child (or, for standalone runs, top-level) host window.
pub struct Container {
    hwnd: HWND,
}

impl Container {
    /// Creates the container inside `parent`, or a top-level window when
    /// `parent` is null (used by the smoke test and by manual runs).
    pub fn create(parent: HWND, rect: PhysicalRect, title: &str) -> Result<Self, String> {
        let rect = rect.sanitized();
        let module = unsafe { GetModuleHandleW(None) }
            .map_err(|error| format!("cannot resolve the helper module handle: {error}"))?;
        let instance = HINSTANCE(module.0);
        if !ensure_class(instance) {
            return Err("cannot register the browser host window class".to_string());
        }
        let top_level = parent.0.is_null();
        let style = if top_level {
            WS_OVERLAPPEDWINDOW
        } else {
            WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS
        };
        let (x, y) = if top_level {
            (CW_USEDEFAULT, CW_USEDEFAULT)
        } else {
            (rect.x, rect.y)
        };
        let width = rect.width.max(1);
        let height = rect.height.max(1);
        let window = unsafe {
            CreateWindowExW(
                Default::default(),
                CLASS_NAME,
                &HSTRING::from(title),
                style,
                x,
                y,
                width,
                height,
                if top_level { None } else { Some(parent) },
                None,
                Some(instance),
                None,
            )
        }
        .map_err(|error| format!("cannot create the browser host window: {error}"))?;
        if top_level {
            unsafe {
                let _ = ShowWindow(window, SW_SHOW);
            }
        }
        Ok(Self { hwnd: window })
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    /// A hidden window that exists only to own a message queue and the
    /// heartbeat timer.
    ///
    /// Created before the application can post its first command, so the reader
    /// thread never posts into a thread that has no queue yet.
    pub fn create_message_only() -> Result<Self, String> {
        let module = unsafe { GetModuleHandleW(None) }
            .map_err(|error| format!("cannot resolve the helper module handle: {error}"))?;
        let instance = HINSTANCE(module.0);
        if !ensure_class(instance) {
            return Err("cannot register the browser host window class".to_string());
        }
        let window = unsafe {
            CreateWindowExW(
                Default::default(),
                CLASS_NAME,
                &HSTRING::from("NyaTermBrowserHostAnchor"),
                Default::default(),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(instance),
                None,
            )
        }
        .map_err(|error| format!("cannot create the helper message window: {error}"))?;
        Ok(Self { hwnd: window })
    }

    /// Moves and resizes the container. Coordinates are the parent's client
    /// area, in physical pixels.
    pub fn set_bounds(&self, rect: PhysicalRect) {
        let rect = rect.sanitized();
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                rect.x,
                rect.y,
                rect.width.max(1),
                rect.height.max(1),
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    pub fn set_visible(&self, visible: bool) {
        unsafe {
            let _ = ShowWindow(self.hwnd, if visible { SW_SHOW } else { SW_HIDE });
        }
    }

    /// Destroys the window if it still exists. Called before the process exits
    /// so WebView2 sees a normal teardown instead of a dead parent.
    pub fn destroy(&self) {
        unsafe {
            if IsWindow(Some(self.hwnd)).as_bool() {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

fn ensure_class(instance: HINSTANCE) -> bool {
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    *REGISTERED.get_or_init(|| unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: CLASS_NAME,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&class) != 0
    })
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // No behaviour of its own: WebView2 owns the children and the page's input.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}
