use gpui::Window;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use x11rb::connection::Connection;

use super::privacy_lock::WindowConcealment;

/// Subscribe to systemd-logind's sleep signal on the system bus.
///
/// The blocking D-Bus client runs on a dedicated thread so GPUI never waits on
/// the bus. Unit tests use the empty stub below and never connect to D-Bus.
#[cfg(not(test))]
mod power {
    use crate::platform::SystemPowerEvent;
    use futures::StreamExt;
    use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
    use futures::future::{AbortHandle, Abortable};
    use std::thread::JoinHandle;
    use std::time::Duration;

    pub(crate) struct SystemPowerObserver {
        abort: AbortHandle,
        _thread: JoinHandle<()>,
    }

    impl Drop for SystemPowerObserver {
        fn drop(&mut self) {
            // Wakes setup, signal reception and retry waits alike; no blocking
            // D-Bus read survives its owner or delays the UI's teardown.
            self.abort.abort();
        }
    }

    pub(crate) fn observe_system_power()
    -> Option<(SystemPowerObserver, UnboundedReceiver<SystemPowerEvent>)> {
        let (sender, receiver) = unbounded();
        let (abort, registration) = AbortHandle::new_pair();
        let thread = crate::thread_owner::spawn_joinable("nya-power-linux", move || {
            let _ = futures::executor::block_on(Abortable::new(listen(sender), registration));
        })
        .ok()?;
        Some((
            SystemPowerObserver {
                abort,
                _thread: thread,
            },
            receiver,
        ))
    }

    async fn listen(sender: UnboundedSender<SystemPowerEvent>) {
        loop {
            let _ = receive(&sender).await;
            if sender.is_closed() {
                return;
            }
            async_io::Timer::after(Duration::from_secs(30)).await;
        }
    }

    async fn receive(sender: &UnboundedSender<SystemPowerEvent>) -> zbus::Result<()> {
        let connection = zbus::Connection::system().await?;
        let proxy = zbus::Proxy::new(
            &connection,
            "org.freedesktop.login1",
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
        )
        .await?;
        let mut signals = proxy.receive_signal("PrepareForSleep").await?;
        while let Some(message) = signals.next().await {
            let Ok(sleeping) = message.body().deserialize::<bool>() else {
                continue;
            };
            let event = if sleeping {
                SystemPowerEvent::Suspended
            } else {
                SystemPowerEvent::Resumed
            };
            if sender.unbounded_send(event).is_err() {
                break;
            }
        }
        Ok(())
    }
}

#[cfg(not(test))]
pub(crate) use power::{SystemPowerObserver, observe_system_power};

#[cfg(test)]
pub(crate) struct SystemPowerObserver;

#[cfg(test)]
pub(crate) fn observe_system_power() -> Option<(
    SystemPowerObserver,
    futures::channel::mpsc::UnboundedReceiver<super::SystemPowerEvent>,
)> {
    None
}

use x11rb::errors::{ConnectionError, ReplyOrIdError};
use x11rb::rust_connection::RustConnection;
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConnectionExt, EventMask, MapState, UNMAP_NOTIFY_EVENT,
    UnmapNotifyEvent,
};
use x11rb::wrapper::ConnectionExt as _;
use x11rb::xcb_ffi::XCBConnection;

/// Resolve the server-wide atom off the UI thread. The borrowed GPUI
/// connection below must never block waiting for an InternAtom reply.
pub(super) fn window_icon_atom() -> Option<u32> {
    std::env::var_os("DISPLAY")?;
    let (connection, _) = x11rb::connect(None).ok()?;
    Some(
        connection
            .intern_atom(false, b"_NET_WM_ICON")
            .ok()?
            .reply()
            .ok()?
            .atom,
    )
}

pub(super) fn set_window_icon(
    window: &(impl HasDisplayHandle + HasWindowHandle),
    atom: u32,
    pixels: &[u32],
) {
    with_x11_window(window, |connection, window, _| {
        connection
            .change_property32(
                x11rb::protocol::xproto::PropMode::REPLACE,
                window,
                atom,
                x11rb::protocol::xproto::AtomEnum::CARDINAL,
                pixels,
            )?
            .ignore_error();
        connection.flush()
    });
}

pub(crate) fn set_window_class(
    window: &(impl HasDisplayHandle + HasWindowHandle),
    instance: &str,
    class: &str,
) {
    // Wayland keeps the lowercase desktop ID. X11's class matches the desktop
    // entry's StartupWMClass while its instance retains that same desktop ID.
    with_x11_window(window, |connection, window, _| {
        let value = format!("{instance}\0{class}\0");
        connection
            .change_property8(
                x11rb::protocol::xproto::PropMode::REPLACE,
                window,
                x11rb::protocol::xproto::AtomEnum::WM_CLASS,
                x11rb::protocol::xproto::AtomEnum::STRING,
                value.as_bytes(),
            )?
            .ignore_error();
        connection.flush()
    });
}

pub(crate) fn hide_to_tray(window: &(impl HasDisplayHandle + HasWindowHandle)) -> bool {
    with_x11_window(window, withdraw_window)
}

pub(crate) fn restore_from_tray(window: &(impl HasDisplayHandle + HasWindowHandle)) {
    // _NET_ACTIVE_WINDOW alone cannot restore a withdrawn window. Map it first,
    // on GPUI's connection, so its subsequent activation request stays ordered.
    with_x11_window(window, |connection, window, _| {
        connection.map_window(window)?.ignore_error();
        connection.flush()
    });
}

fn with_x11_window(
    window: &(impl HasDisplayHandle + HasWindowHandle),
    operation: impl FnOnce(&XCBConnection, u32, u32) -> Result<(), ConnectionError>,
) -> bool {
    let (Ok(display), Ok(handle)) = (window.display_handle(), window.window_handle()) else {
        return false;
    };
    let (RawDisplayHandle::Xcb(display), RawWindowHandle::Xcb(handle)) =
        (display.as_raw(), handle.as_raw())
    else {
        // Native Wayland has no general window-withdrawal request. The caller
        // may fall back to minimization if the compositor advertises support.
        return false;
    };
    let Some(pointer) = display.connection else {
        return false;
    };
    // GPUI owns the connection. This non-owning wrapper lives only while the
    // borrowed handles do; it never reads events or waits for server replies.
    let Ok(connection) =
        (unsafe { XCBConnection::from_raw_xcb_connection(pointer.as_ptr(), false) })
    else {
        return false;
    };
    let Some(screen) = usize::try_from(display.screen)
        .ok()
        .and_then(|screen| connection.setup().roots.get(screen))
    else {
        return false;
    };
    operation(&connection, handle.window.get(), screen.root).is_ok()
}

fn withdraw_window(
    connection: &XCBConnection,
    window: u32,
    root: u32,
) -> Result<(), ConnectionError> {
    connection.unmap_window(window)?.ignore_error();
    // ICCCM withdrawal also needs a synthetic UnmapNotify on the root. In
    // particular, an already-iconified window emits no real unmap event.
    connection
        .send_event(
            false,
            root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            UnmapNotifyEvent {
                response_type: UNMAP_NOTIFY_EVENT,
                sequence: 0,
                event: root,
                window,
                from_configure: false,
            },
        )?
        .ignore_error();
    connection.flush()
}

/// EWMH `_NET_WM_STATE` atoms a withdrawn window carries and needs re-applied
/// when it is mapped again. A fixed array keeps `NativeWindowState` `Copy` so
/// `WindowConcealment` can remain `Copy` on every platform.
const MAX_SAVED_WM_STATES: usize = 8;

/// The native state a revealed Linux window has to return to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NativeWindowState {
    X11Withdrawn { saved: X11SavedState },
    /// Wayland withdrew the surface buffer; the next draw maps it again.
    WaylandConcealed,
}

/// The native X11 state the privacy lock has to restore on unlock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct X11SavedState {
    net_wm_state_atom: u32,
    net_wm_state: [u32; MAX_SAVED_WM_STATES],
    net_wm_state_len: usize,
    net_wm_desktop_atom: u32,
    net_wm_desktop: Option<u32>,
}

/// The window's own X11 mapped/iconic state, independent of what covers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Presence {
    /// Mapped and not iconified. A sibling may still cover it.
    OnScreen,
    /// Iconified by the user or already in the tray; the lock must not reveal it.
    UserMinimized,
    /// Withdrawn (`MapState::UNMAPPED` or ICCCM `WithdrawnState`).
    OffScreen,
}

struct X11Atoms {
    wm_state: u32,
    net_wm_state: u32,
    net_wm_state_hidden: u32,
    net_wm_state_focused: u32,
    net_wm_desktop: u32,
}

impl X11Atoms {
    fn intern(connection: &impl Connection) -> Result<Self, ReplyOrIdError> {
        Ok(Self {
            wm_state: connection.intern_atom(false, b"WM_STATE")?.reply()?.atom,
            net_wm_state: connection
                .intern_atom(false, b"_NET_WM_STATE")?
                .reply()?
                .atom,
            net_wm_state_hidden: connection
                .intern_atom(false, b"_NET_WM_STATE_HIDDEN")?
                .reply()?
                .atom,
            net_wm_state_focused: connection
                .intern_atom(false, b"_NET_WM_STATE_FOCUSED")?
                .reply()?
                .atom,
            net_wm_desktop: connection
                .intern_atom(false, b"_NET_WM_DESKTOP")?
                .reply()?
                .atom,
        })
    }
}

/// Open a separate connection for read-only state queries.
///
/// Reading a reply on GPUI's borrowed connection would consume events that
/// belong to GPUI's event queue, so all queries go over their own connection.
fn query_connection() -> Option<RustConnection> {
    std::env::var_os("DISPLAY")?;
    Some(x11rb::connect(None).ok()?.0)
}

fn x11_window_id(window: &(impl HasDisplayHandle + HasWindowHandle)) -> Option<u32> {
    let (Ok(display), Ok(handle)) = (window.display_handle(), window.window_handle()) else {
        return None;
    };
    let (RawDisplayHandle::Xcb(_), RawWindowHandle::Xcb(handle)) =
        (display.as_raw(), handle.as_raw())
    else {
        return None;
    };
    Some(handle.window.get())
}

fn query_presence(
    connection: &impl Connection,
    window: u32,
    atoms: &X11Atoms,
) -> Result<Presence, ReplyOrIdError> {
    let attributes = connection.get_window_attributes(window)?.reply()?;
    if attributes.map_state == MapState::UNMAPPED {
        return Ok(Presence::OffScreen);
    }
    // ICCCM `WM_STATE`: [state, icon_window]; IconicState = 3, WithdrawnState = 0.
    let wm_state = connection
        .get_property(false, window, atoms.wm_state, atoms.wm_state, 0, 2)?
        .reply()?;
    if wm_state
        .value32()
        .is_some_and(|values| values.into_iter().next() == Some(3))
    {
        return Ok(Presence::UserMinimized);
    }
    // EWMH: `_NET_WM_STATE_HIDDEN` is set by the WM for iconified windows,
    // including compositing WMs that minimize without unmapping the client.
    let wm_states = connection
        .get_property(false, window, atoms.net_wm_state, AtomEnum::ATOM, 0, 64)?
        .reply()?;
    if wm_states
        .value32()
        .is_some_and(|mut values| values.any(|atom| atom == atoms.net_wm_state_hidden))
    {
        return Ok(Presence::UserMinimized);
    }
    Ok(Presence::OnScreen)
}

fn snapshot_state(
    connection: &impl Connection,
    window: u32,
    atoms: &X11Atoms,
) -> Result<X11SavedState, ReplyOrIdError> {
    let mut saved = X11SavedState {
        net_wm_state_atom: atoms.net_wm_state,
        net_wm_state: [0; MAX_SAVED_WM_STATES],
        net_wm_state_len: 0,
        net_wm_desktop_atom: atoms.net_wm_desktop,
        net_wm_desktop: None,
    };
    let wm_states = connection
        .get_property(
            false,
            window,
            atoms.net_wm_state,
            AtomEnum::ATOM,
            0,
            MAX_SAVED_WM_STATES as u32,
        )?
        .reply()?;
    if let Some(values) = wm_states.value32() {
        for atom in values {
            // `HIDDEN` is WM-owned and `FOCUSED` must not be forced back onto
            // whichever window holds focus after the unlock.
            if atom == atoms.net_wm_state_hidden || atom == atoms.net_wm_state_focused {
                continue;
            }
            if saved.net_wm_state_len < MAX_SAVED_WM_STATES {
                saved.net_wm_state[saved.net_wm_state_len] = atom;
                saved.net_wm_state_len += 1;
            }
        }
    }
    let desktop = connection
        .get_property(false, window, atoms.net_wm_desktop, AtomEnum::CARDINAL, 0, 1)?
        .reply()?;
    saved.net_wm_desktop = desktop.value32().and_then(|mut values| values.next());
    Ok(saved)
}

fn send_client_message(
    connection: &XCBConnection,
    window: u32,
    root: u32,
    message_type: u32,
    data: [u32; 5],
) -> Result<(), ConnectionError> {
    connection
        .send_event(
            false,
            root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            ClientMessageEvent::new(32, window, message_type, data),
        )?
        .ignore_error();
    Ok(())
}

fn restore_saved_state(
    connection: &XCBConnection,
    window: u32,
    root: u32,
    saved: X11SavedState,
) -> Result<(), ConnectionError> {
    // EWMH carries at most two state atoms per `_NET_WM_STATE` message.
    for pair in saved.net_wm_state[..saved.net_wm_state_len].chunks(2) {
        let mut data = [0u32; 5];
        data[0] = 1; // _NET_WM_STATE_ADD
        data[1] = pair[0];
        if let Some(second) = pair.get(1) {
            data[2] = *second;
        }
        data[3] = 1; // source indication: client
        send_client_message(connection, window, root, saved.net_wm_state_atom, data)?;
    }
    if let Some(desktop) = saved.net_wm_desktop {
        send_client_message(
            connection,
            window,
            root,
            saved.net_wm_desktop_atom,
            [desktop, 2, 0, 0, 0],
        )?;
    }
    Ok(())
}

/// Poll the X server for `expected` with a short bounded retry. `flush()` on
/// GPUI's connection has already written the request, and each round trip here
/// gives the server a chance to process it before we decide concealment failed.
fn wait_for_map_state(window: u32, expected: impl Fn(MapState) -> bool) -> bool {
    let Some(connection) = query_connection() else {
        return false;
    };
    for attempt in 0..4 {
        if let Some(state) = connection
            .get_window_attributes(window)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            && expected(state.map_state)
        {
            return true;
        }
        if attempt < 3 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    false
}

/// Whether the X11 window is presented by the X server, regardless of what
/// covers it. Falls back to GPUI's occlusion-aware visibility for Wayland.
pub(crate) fn is_on_screen(window: &Window) -> bool {
    let Some(id) = x11_window_id(window) else {
        return window.is_visible();
    };
    let Some(connection) = query_connection() else {
        return window.is_visible();
    };
    let Ok(atoms) = X11Atoms::intern(&connection) else {
        return window.is_visible();
    };
    query_presence(&connection, id, &atoms)
        .map(|presence| presence == Presence::OnScreen)
        .unwrap_or_else(|_| window.is_visible())
}

/// Take one window off screen for the privacy lock.
pub(crate) fn conceal(window: &Window) -> WindowConcealment {
    let Some(id) = x11_window_id(window) else {
        // Native Wayland has no unmap request for an xdg_toplevel, but
        // detaching the surface buffer withdraws the window from screen
        // without minimizing it; revealing attaches a buffer again.
        if window.set_concealed(true) {
            return WindowConcealment::Hidden(NativeWindowState::WaylandConcealed);
        }
        // Platforms without surface detachment fall back to minimization.
        if window.is_minimizable() && window.window_controls().minimize {
            // GPUI's test window does not implement native minimization.
            #[cfg(not(test))]
            window.minimize_window();
            return WindowConcealment::Minimized;
        }
        return WindowConcealment::Unsupported;
    };
    let Some(connection) = query_connection() else {
        return WindowConcealment::Unsupported;
    };
    let Ok(atoms) = X11Atoms::intern(&connection) else {
        return WindowConcealment::Unsupported;
    };
    let Ok(presence) = query_presence(&connection, id, &atoms) else {
        return WindowConcealment::Unsupported;
    };
    match presence {
        Presence::UserMinimized => return WindowConcealment::Minimized,
        Presence::OffScreen => return WindowConcealment::Unsupported,
        Presence::OnScreen => {}
    }
    let Ok(saved) = snapshot_state(&connection, id, &atoms) else {
        return WindowConcealment::Unsupported;
    };
    if !with_x11_window(window, withdraw_window) {
        return WindowConcealment::Unsupported;
    }
    // Only record the window once the server has actually withdrawn it; an
    // unverified `unmap_window` would let the lock claim a visible window is hidden.
    if !wait_for_map_state(id, |state| state == MapState::UNMAPPED) {
        return WindowConcealment::Unsupported;
    }
    WindowConcealment::Hidden(NativeWindowState::X11Withdrawn { saved })
}

/// Bring one withdrawn X11 window back without taking focus from the lock
/// screen, restoring the EWMH state it carried before the withdrawal.
pub(crate) fn reveal(window: &Window, state: NativeWindowState) -> bool {
    let saved = match state {
        NativeWindowState::WaylandConcealed => return window.set_concealed(false),
        NativeWindowState::X11Withdrawn { saved } => saved,
    };
    let Some(id) = x11_window_id(window) else {
        return false;
    };
    let mapped = with_x11_window(window, |connection, window, root| {
        connection.map_window(window)?.ignore_error();
        restore_saved_state(connection, window, root, saved)?;
        connection.flush()
    });
    mapped && wait_for_map_state(id, |state| state != MapState::UNMAPPED)
}

#[cfg(test)]
mod tests {
    use super::{
        with_x11_window, X11Atoms, hide_to_tray, query_presence, restore_from_tray,
        restore_saved_state, set_window_class, set_window_icon, snapshot_state,
        wait_for_map_state, window_icon_atom, withdraw_window,
    };
    use raw_window_handle::{
        DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
        XcbDisplayHandle, XcbWindowHandle,
    };
    use std::num::NonZeroU32;
    use std::ptr::NonNull;
    use std::time::{Duration, Instant};
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{
        AtomEnum, ClientMessageEvent, ConnectionExt, CreateWindowAux, EventMask, MapState,
        WindowClass,
    };
    use x11rb::xcb_ffi::XCBConnection;

    struct NativeWindow<'a> {
        connection: &'a XCBConnection,
        screen: usize,
        id: u32,
    }

    impl HasDisplayHandle for NativeWindow<'_> {
        fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
            let handle = XcbDisplayHandle::new(
                NonNull::new(self.connection.get_raw_xcb_connection()),
                self.screen as i32,
            );
            // The connection is borrowed for the entire native window lifetime.
            Ok(unsafe { DisplayHandle::borrow_raw(handle.into()) })
        }
    }

    impl HasWindowHandle for NativeWindow<'_> {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            let handle = XcbWindowHandle::new(NonZeroU32::new(self.id).unwrap());
            // This window is destroyed only after its borrowed handle expires.
            Ok(unsafe { WindowHandle::borrow_raw(handle.into()) })
        }
    }

    impl Drop for NativeWindow<'_> {
        fn drop(&mut self) {
            self.connection
                .destroy_window(self.id)
                .unwrap()
                .check()
                .unwrap();
        }
    }

    fn wait_until(mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while !condition() {
            assert!(Instant::now() < deadline, "window manager did not settle");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    #[ignore = "requires an X11 display"]
    fn startup_class_and_runtime_icon_are_applied_to_the_same_window() {
        let (connection, screen_index) = XCBConnection::connect(None).unwrap();
        let screen = &connection.setup().roots[screen_index];
        let window = NativeWindow {
            connection: &connection,
            screen: screen_index,
            id: connection.generate_id().unwrap(),
        };
        connection
            .create_window(
                screen.root_depth,
                window.id,
                screen.root,
                0,
                0,
                32,
                32,
                0,
                WindowClass::INPUT_OUTPUT,
                screen.root_visual,
                &CreateWindowAux::new(),
            )
            .unwrap()
            .check()
            .unwrap();
        let atom = window_icon_atom().unwrap();
        for color in [0xffff0000, 0xff0000ff] {
            let pixels = [1, 1, color];
            set_window_icon(&window, atom, &pixels);
            let property = connection
                .get_property(false, window.id, atom, AtomEnum::CARDINAL, 0, 3)
                .unwrap()
                .reply()
                .unwrap();
            assert_eq!(property.value32().unwrap().collect::<Vec<_>>(), pixels);
        }
        for (instance, class) in [
            ("nyaterm", "NyaTerm"),
            ("nyaterm-preview", "NyaTerm Preview"),
        ] {
            set_window_class(&window, instance, class);
            let property = connection
                .get_property(
                    false,
                    window.id,
                    AtomEnum::WM_CLASS,
                    AtomEnum::STRING,
                    0,
                    1024,
                )
                .unwrap()
                .reply()
                .unwrap();
            assert_eq!(property.value, format!("{instance}\0{class}\0").as_bytes());
        }
    }

    #[test]
    #[ignore = "requires an X11 display with an EWMH window manager"]
    fn hiding_and_restoring_normal_and_iconified_windows_preserves_the_native_window() {
        let (connection, screen_index) = XCBConnection::connect(None).unwrap();
        let screen = &connection.setup().roots[screen_index];
        let window = NativeWindow {
            connection: &connection,
            screen: screen_index,
            id: connection.generate_id().unwrap(),
        };
        connection
            .create_window(
                screen.root_depth,
                window.id,
                screen.root,
                50,
                50,
                320,
                240,
                0,
                WindowClass::INPUT_OUTPUT,
                screen.root_visual,
                &CreateWindowAux::new(),
            )
            .unwrap()
            .check()
            .unwrap();
        let clients_atom = connection
            .intern_atom(false, b"_NET_CLIENT_LIST")
            .unwrap()
            .reply()
            .unwrap()
            .atom;
        let change_state_atom = connection
            .intern_atom(false, b"WM_CHANGE_STATE")
            .unwrap()
            .reply()
            .unwrap()
            .atom;
        let is_managed = || {
            connection
                .get_property(
                    false,
                    screen.root,
                    clients_atom,
                    AtomEnum::WINDOW,
                    0,
                    u32::MAX,
                )
                .unwrap()
                .reply()
                .unwrap()
                .value32()
                .unwrap()
                .any(|id| id == window.id)
        };
        let is_viewable = || {
            connection
                .get_window_attributes(window.id)
                .unwrap()
                .reply()
                .unwrap()
                .map_state
                == MapState::VIEWABLE
        };

        restore_from_tray(&window);
        wait_until(|| is_viewable() && is_managed());
        for iconified in [false, true, false] {
            if iconified {
                connection
                    .send_event(
                        false,
                        screen.root,
                        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                        ClientMessageEvent::new(32, window.id, change_state_atom, [3, 0, 0, 0, 0]),
                    )
                    .unwrap()
                    .check()
                    .unwrap();
                wait_until(|| !is_viewable());
                assert!(
                    is_managed(),
                    "iconified windows still appear in the taskbar"
                );
            }
            assert!(hide_to_tray(&window));
            wait_until(|| !is_viewable() && !is_managed());
            restore_from_tray(&window);
            wait_until(|| is_viewable() && is_managed());
            let geometry = connection.get_geometry(window.id).unwrap().reply().unwrap();
            assert_eq!((geometry.width, geometry.height), (320, 240));
        }
        // The adapter's temporary wrappers must not disconnect GPUI's connection.
        connection.get_input_focus().unwrap().reply().unwrap();
    }

    #[test]
    #[ignore = "requires an X11 display with an EWMH window manager"]
    fn privacy_lock_sees_covered_windows_and_restores_ewmh_state() {
        use super::Presence;
        use x11rb::protocol::xproto::{ConfigureWindowAux, StackMode};

        let (connection, screen_index) = XCBConnection::connect(None).unwrap();
        let screen = &connection.setup().roots[screen_index];
        let make_window = |x, y| {
            let window = NativeWindow {
                connection: &connection,
                screen: screen_index,
                id: connection.generate_id().unwrap(),
            };
            connection
                .create_window(
                    screen.root_depth,
                    window.id,
                    screen.root,
                    x,
                    y,
                    320,
                    240,
                    0,
                    WindowClass::INPUT_OUTPUT,
                    screen.root_visual,
                    &CreateWindowAux::new(),
                )
                .unwrap()
                .check()
                .unwrap();
            window
        };
        let back = make_window(50, 50);
        let front = make_window(50, 50);
        restore_from_tray(&back);
        restore_from_tray(&front);
        wait_until(|| {
            connection
                .get_window_attributes(front.id)
                .unwrap()
                .reply()
                .unwrap()
                .map_state
                == MapState::VIEWABLE
        });
        // `front` completely covers `back`. The lock's shown-bit query must
        // still report `back` as on screen so it is concealed too.
        connection
            .configure_window(front.id, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE))
            .unwrap()
            .check()
            .unwrap();
        let atoms = X11Atoms::intern(&connection).unwrap();
        assert_eq!(
            query_presence(&connection, back.id, &atoms).unwrap(),
            Presence::OnScreen
        );
        let saved = snapshot_state(&connection, back.id, &atoms).unwrap();

        // Withdraw and verify via the exact predicate the lock uses.
        with_x11_window(&back, withdraw_window);
        assert!(wait_for_map_state(back.id, |state| state == MapState::UNMAPPED));
        assert_eq!(
            query_presence(&connection, back.id, &atoms).unwrap(),
            Presence::OffScreen
        );

        // Restore the map and re-apply the saved EWMH state.
        with_x11_window(&back, |connection, window, root| {
            connection.map_window(window)?.ignore_error();
            restore_saved_state(connection, window, root, saved)?;
            connection.flush()
        });
        assert!(wait_for_map_state(back.id, |state| state == MapState::VIEWABLE));
        assert_eq!(
            query_presence(&connection, back.id, &atoms).unwrap(),
            Presence::OnScreen
        );
    }
}
