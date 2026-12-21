use std::{collections::HashMap, rc::Rc};

use gpui::{App, Global, WindowId};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, DestroyIcon, HICON, ICON_BIG, ICON_SMALL, SendMessageW, WM_SETICON,
};

struct Icon(HICON);
impl Icon {
    fn new(png: &[u8], size: i32) -> Option<Self> {
        // Windows accepts a PNG as an RT_ICON resource. Without LR_SHARED
        // we own the returned HICON and may destroy it after replacement.
        let icon = unsafe {
            CreateIconFromResourceEx(
                png.as_ptr(),
                png.len().try_into().ok()?,
                1,
                0x30000,
                size,
                size,
                0,
            )
        };
        (!icon.is_null()).then(|| Self(icon))
    }
}
impl Drop for Icon {
    fn drop(&mut self) {
        unsafe {
            DestroyIcon(self.0);
        }
    }
}

#[derive(Default)]
struct WindowIcons {
    current: Option<Rc<[Icon; 2]>>,
    // WM_SETICON borrows both handles for the entire lifetime of the window.
    installed: HashMap<WindowId, Rc<[Icon; 2]>>,
}
impl Global for WindowIcons {}

pub(super) fn install(images: &[Vec<u8>; 2], cx: &mut App) {
    let (Some(small), Some(big)) = (Icon::new(&images[0], 32), Icon::new(&images[1], 64)) else {
        tracing::warn!("could not create native window icons");
        return;
    };
    if !cx.has_global::<WindowIcons>() {
        cx.on_window_closed(|cx, id| {
            if cx.has_global::<WindowIcons>() {
                cx.global_mut::<WindowIcons>().installed.remove(&id);
            }
        })
        .detach();
    }
    cx.default_global::<WindowIcons>().current = Some(Rc::new([small, big]));
    apply_pending(cx);
}

pub(super) fn apply_pending(cx: &mut App) {
    let Some(icons) = cx
        .try_global::<WindowIcons>()
        .and_then(|state| state.current.clone())
    else {
        return;
    };
    for handle in cx.windows() {
        let id = handle.window_id();
        if cx
            .global::<WindowIcons>()
            .installed
            .get(&id)
            .is_some_and(|prev| Rc::ptr_eq(prev, &icons))
        {
            continue;
        }
        // Resolve the HWND while the GPUI window is borrowed, then release the
        // borrow before SendMessageW can re-enter its native window procedure.
        let Ok(Some(hwnd)) = handle.update(cx, |_, window, _| {
            let RawWindowHandle::Win32(raw) = HasWindowHandle::window_handle(window).ok()?.as_raw()
            else {
                return None;
            };
            Some(raw.hwnd.get() as windows_sys::Win32::Foundation::HWND)
        }) else {
            continue;
        };
        unsafe {
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, icons[0].0 as isize);
            SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, icons[1].0 as isize);
        }
        cx.global_mut::<WindowIcons>()
            .installed
            .insert(id, icons.clone());
    }
}
