pub(crate) mod model;

use crate::features::NyaTermApp;
use crate::features::sync::CloudSyncLiveState;
use crate::models::NavItem;
use gpui::{Context, Window};

use tray_icon::{
    TrayIcon, TrayIconBuilder,
    menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu},
};

use model::{
    TrayAction, TrayEntry, TraySession, TraySnapshot, TraySyncState, TrayWindowSnapshot,
    escape_menu_text,
};

#[cfg(target_os = "linux")]
enum TrayUpdate {
    Menu(TraySnapshot),
    Icon(Vec<u8>),
}

pub(crate) struct SystemTray {
    #[cfg(not(target_os = "linux"))]
    icon: TrayIcon,
    #[cfg(target_os = "linux")]
    updates: Option<futures::channel::mpsc::UnboundedSender<TrayUpdate>>,
    #[cfg(target_os = "linux")]
    installed: std::sync::mpsc::Receiver<Result<TraySnapshot, String>>,
    #[cfg(target_os = "linux")]
    update_pending: bool,
    #[cfg(target_os = "linux")]
    worker: Option<std::thread::JoinHandle<()>>,
    // Only successfully installed menus are cached, so a failed rebuild is retried.
    snapshot: Option<TraySnapshot>,
    refresh_required: bool,
}

impl SystemTray {
    pub(crate) fn new(
        snapshot: TraySnapshot,
        pixels: Vec<u8>,
        width: u32,
        height: u32,
        #[cfg(target_os = "linux")] installed_notify: impl Fn() + Send + 'static,
    ) -> Result<Self, String> {
        #[cfg(not(target_os = "linux"))]
        {
            let icon = build_tray(&snapshot, pixels, width, height)?;
            Ok(Self {
                icon,
                snapshot: Some(snapshot),
                refresh_required: false,
            })
        }
        #[cfg(target_os = "linux")]
        {
            linux_tray(snapshot, pixels, width, height, installed_notify)
        }
    }

    #[cfg(not(target_os = "macos"))]
    pub(crate) fn set_artwork(&self, pixels: Vec<u8>) {
        #[cfg(target_os = "linux")]
        if let Some(updates) = &self.updates {
            let _ = updates.unbounded_send(TrayUpdate::Icon(pixels));
        }
        #[cfg(not(target_os = "linux"))]
        replace_icon(&self.icon, pixels);
    }

    pub(crate) fn available(&self) -> bool {
        #[cfg(target_os = "linux")]
        if self
            .worker
            .as_ref()
            .is_none_or(|worker| worker.is_finished())
        {
            return false;
        }
        self.snapshot.is_some()
    }

    pub(crate) fn update(&mut self, snapshot: TraySnapshot) {
        #[cfg(target_os = "linux")]
        {
            while let Ok(result) = self.installed.try_recv() {
                self.update_pending = false;
                match result {
                    Ok(installed) => {
                        self.snapshot = Some(installed);
                    }
                    Err(_) => {
                        self.refresh_required = true;
                        tracing::warn!("could not install tray menu");
                        return;
                    }
                }
            }
            if self.update_pending || !self.available() {
                return;
            }
        }
        if self.snapshot.as_ref() == Some(&snapshot) && !self.refresh_required {
            return;
        }
        #[cfg(not(target_os = "linux"))]
        match menu(&snapshot) {
            Ok(menu) => {
                self.icon.set_menu(Some(Box::new(menu)));
                self.snapshot = Some(snapshot);
                self.refresh_required = false;
            }
            Err(_) => {
                self.refresh_required = true;
                tracing::warn!("could not install tray menu");
            }
        }
        #[cfg(target_os = "linux")]
        if let Some(updates) = &self.updates {
            self.update_pending = updates.unbounded_send(TrayUpdate::Menu(snapshot)).is_ok();
            if self.update_pending {
                self.refresh_required = false;
            }
        }
    }

    pub(crate) fn needs_retry(&self) -> bool {
        #[cfg(target_os = "linux")]
        if self.update_pending {
            return false;
        }
        self.refresh_required && self.available()
    }

    pub(crate) fn refresh_checkmark(&mut self) {
        // Native check items toggle themselves before emitting their event.
        // Reinstall the authoritative snapshot even if saving is rejected.
        self.refresh_required = true;
    }
}

fn native_entry(entry: &TrayEntry) -> Result<Box<dyn IsMenuItem>, String> {
    Ok(match entry {
        TrayEntry::Action {
            action,
            label,
            enabled,
        } => Box::new(MenuItem::with_id(
            action.menu_id(),
            escape_menu_text(label),
            *enabled,
            None,
        )),
        TrayEntry::Check {
            action,
            label,
            enabled,
            checked,
        } => Box::new(CheckMenuItem::with_id(
            action.menu_id(),
            escape_menu_text(label),
            *enabled,
            *checked,
            None,
        )),
        TrayEntry::Info { id, label } => Box::new(MenuItem::with_id(
            format!("nyaterm::tray::info::{id}"),
            escape_menu_text(label),
            false,
            None,
        )),
        TrayEntry::Separator => Box::new(PredefinedMenuItem::separator()),
        TrayEntry::Submenu { id, label, entries } => {
            let submenu = Submenu::with_id(
                format!("nyaterm::tray::submenu::{id}"),
                escape_menu_text(label),
                true,
            );
            for entry in entries {
                submenu
                    .append(native_entry(entry)?.as_ref())
                    .map_err(|error| error.to_string())?;
            }
            Box::new(submenu)
        }
    })
}

fn menu(snapshot: &TraySnapshot) -> Result<Menu, String> {
    let menu = Menu::new();
    for entry in &snapshot.entries {
        menu.append(native_entry(entry)?.as_ref())
            .map_err(|error| error.to_string())?;
    }
    Ok(menu)
}

#[cfg(not(target_os = "macos"))]
fn replace_icon(tray: &TrayIcon, pixels: Vec<u8>) {
    let Ok(icon) = tray_icon::Icon::from_rgba(pixels, 32, 32) else {
        return;
    };
    if tray.set_icon(Some(icon)).is_err() {
        tracing::warn!("could not update tray icon");
    }
}

fn build_tray(
    snapshot: &TraySnapshot,
    pixels: Vec<u8>,
    width: u32,
    height: u32,
) -> Result<TrayIcon, String> {
    let icon =
        tray_icon::Icon::from_rgba(pixels, width, height).map_err(|error| error.to_string())?;
    let builder = TrayIconBuilder::new()
        .with_id(nyaterm_core::app_identity::AppFlavor::current().desktop_id())
        .with_tooltip(nyaterm_core::app_identity::AppFlavor::current().display_name())
        .with_icon(icon)
        .with_menu(Box::new(menu(snapshot)?))
        .with_menu_on_left_click(false);
    #[cfg(target_os = "macos")]
    let builder = builder.with_icon_as_template(true);
    builder.build().map_err(|error| error.to_string())
}

impl NyaTermApp {
    fn tray_sync_state(&self) -> TraySyncState {
        if self.cloud_sync.job_running() {
            TraySyncState::Running
        } else if self.cloud_sync.conflict().is_some() {
            TraySyncState::Conflict
        } else {
            match self.cloud_sync.live_state() {
                CloudSyncLiveState::Running => TraySyncState::Running,
                CloudSyncLiveState::Success => TraySyncState::Success,
                CloudSyncLiveState::Failed => TraySyncState::Failed,
                CloudSyncLiveState::Idle => match self
                    .cloud_sync
                    .history()
                    .first()
                    .map(|entry| entry.status.as_str())
                {
                    Some("success") => TraySyncState::Success,
                    Some("failed") => TraySyncState::Failed,
                    Some("conflict") => TraySyncState::Conflict,
                    _ => TraySyncState::Idle,
                },
            }
        }
    }

    pub(crate) fn tray_change_key(&self) -> impl PartialEq + use<> {
        (
            self.session.tray_revision(),
            self.tray_sync_state(),
            self.tray_screen_locked(),
            self.cloud_sync.settings().enabled,
            self.settings.summary().minimize_to_tray,
            self.settings.summary().enable_startup_lock || self.settings.summary().enable_idle_lock,
        )
    }

    pub(crate) fn tray_window_snapshot(&self) -> TrayWindowSnapshot {
        TrayWindowSnapshot {
            sessions: self
                .session
                .ordered_sessions()
                .into_iter()
                .map(|session| TraySession {
                    name: self.session.display_name_by_info(&session),
                    id: session.id,
                    kind: session.kind,
                })
                .collect(),
            sync_state: self.tray_sync_state(),
            sync_enabled: self.cloud_sync.settings().enabled,
            minimize_to_tray: self.settings.summary().minimize_to_tray,
            lock_available: self.settings.summary().enable_startup_lock
                || self.settings.summary().enable_idle_lock,
        }
    }

    pub(crate) fn owns_tray_session(&self, id: &str) -> bool {
        self.session.has_session(id)
    }

    pub(crate) fn tray_screen_locked(&self) -> bool {
        self.security.screen_locked()
    }

    pub(crate) fn handle_tray_action(
        &mut self,
        action: TrayAction,
        already_revealed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A native menu can outlive the state it described. Enforce the lock again here.
        if self.security.screen_locked() && action.requires_unlock() {
            if !already_revealed {
                show_window(window, cx);
            }
            return;
        }
        if action.shows_window() && !already_revealed {
            show_window(window, cx);
        }
        match action {
            TrayAction::Show => {}
            TrayAction::Hide => {
                if !self.minimize_to_system_tray(window, cx) {
                    self.notify_operation(
                        "tray-unavailable",
                        nyaterm_ui::notification::NyaNotificationKind::Warning,
                        nyaterm_i18n::t!("tray.unavailable").to_string(),
                        cx,
                    );
                    minimize_window_if_supported(window);
                }
            }
            TrayAction::NewConnection => self.open_connection_editor(None, None, false, window, cx),
            TrayAction::SyncPush => self.prompt_provider_cloud_sync_push(window, cx),
            TrayAction::SyncPull => self.prompt_provider_cloud_sync_pull(window, cx),
            TrayAction::ActiveSessions => {
                self.ensure_panel_open(NavItem::ActiveSessions, cx);
                self.persist_ui_layout();
            }
            TrayAction::SyncHistory => {
                self.ensure_panel_open(NavItem::SyncBackupHistory, cx);
                self.persist_ui_layout();
                self.queue_cloud_sync_history_refresh(None, cx);
            }
            TrayAction::Settings => self.open_page(NavItem::Settings, cx),
            TrayAction::MinimizeMode => self.toggle_minimize_to_tray_from_tray(cx),
            TrayAction::Lock => self.lock_app(window, cx),
            TrayAction::Update => self.open_update_dialog(window, cx),
            TrayAction::FocusSession(id) => {
                if self.session.has_session(&id) {
                    self.activate_session_id(&id, cx);
                }
            }
            // Process-level actions are handled by DesktopController.
            TrayAction::NewWindow | TrayAction::Quit => {}
        }
        cx.notify();
    }

    pub(in crate::features) fn minimize_to_system_tray(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self
            .desktop_controller
            .as_ref()
            .and_then(gpui::WeakEntity::upgrade)
            .is_some_and(|controller| controller.read(cx).tray_available())
        {
            return false;
        }
        #[cfg(windows)]
        {
            if let Some(hwnd) = win32_window_hwnd(window) {
                let window_handle = window.window_handle();
                cx.spawn(async move |_, cx| {
                    hide_native_window_when_live(window_handle, hwnd, cx);
                })
                .detach();
                return true;
            }
        }
        #[cfg(target_os = "macos")]
        {
            let _ = window;
            // Preserve macOS application-hide semantics: all workspace windows
            // hide together and are restored when the application is activated.
            cx.hide();
            true
        }
        #[cfg(target_os = "linux")]
        {
            let hidden = crate::platform::linux::hide_to_tray(window);
            if hidden
                && let Some(controller) = self
                    .desktop_controller
                    .as_ref()
                    .and_then(gpui::WeakEntity::upgrade)
            {
                controller.update(cx, |controller, _| {
                    controller.remember_tray_hidden(window.window_handle());
                });
            }
            hidden
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            let _ = (window, cx);
            false
        }
    }
}

pub(in crate::features) fn minimize_window_if_supported(window: &mut Window) -> bool {
    // The window option alone does not reflect Wayland compositor capabilities.
    // For example, niri accepts set_minimized but does not minimize the window.
    if !window.is_minimizable()
        || !window.window_controls_confirmed()
        || !window.window_controls().minimize
    {
        return false;
    }
    // GPUI's test window does not implement native minimization.
    #[cfg(not(test))]
    window.minimize_window();
    true
}

pub(crate) fn show_window(window: &mut Window, cx: &mut gpui::App) {
    // The privacy lock takes every other top-level window off screen. On Linux
    // `restore_from_tray` maps the X11 window back, so a reveal path that missed
    // the controller's lock guard would re-expose a concealed window while the
    // lock is up. Enforce it centrally; the lock window itself is never concealed.
    if crate::app_shell::PrivacyLockWindowGlobal::conceals(cx, window.window_handle()) {
        return;
    }
    // An external activation can also reveal a workspace hidden by Quake Mode.
    #[cfg(target_os = "macos")]
    window.set_concealed(false);
    #[cfg(target_os = "linux")]
    crate::platform::linux::restore_from_tray(window);

    #[cfg(windows)]
    if let Some(hwnd) = win32_window_hwnd(window) {
        let window_handle = window.window_handle();
        // Never invoke ShowWindow/SetFocus while App is mutably borrowed: Win32
        // synchronously dispatches WM_SHOWWINDOW, WM_ACTIVATE, WM_SIZE and
        // WM_MOVE into GPUI's window procedure, which needs a mutable App
        // borrow to present frames and synchronize bounds.
        cx.spawn(async move |cx| {
            reveal_native_window_when_permitted(window_handle, hwnd, cx);
        })
        .detach();
        return;
    }
    cx.activate(true);
    window.activate_window();
}

#[cfg(windows)]
pub(crate) fn win32_window_hwnd(window: &Window) -> Option<isize> {
    let handle = raw_window_handle::HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        raw_window_handle::RawWindowHandle::Win32(raw) => Some(raw.hwnd.get()),
        _ => None,
    }
}

#[cfg(windows)]
pub(crate) fn reveal_native_window_when_permitted(
    window_handle: gpui::AnyWindowHandle,
    hwnd: isize,
    cx: &gpui::AsyncApp,
) -> bool {
    // Check live registration and privacy-lock concealment in a short read
    // borrow, then drop it before Win32 messages can re-enter GPUI.
    let should_reveal = cx
        .try_read(|cx| {
            !crate::app_shell::PrivacyLockWindowGlobal::conceals(cx, window_handle)
                && cx.windows().contains(&window_handle)
        })
        .unwrap_or(false);
    if should_reveal {
        unsafe { show_native_window(hwnd as _) };
    }
    should_reveal
}

#[cfg(windows)]
fn hide_native_window_when_live(
    window_handle: gpui::AnyWindowHandle,
    hwnd: isize,
    cx: &gpui::AsyncApp,
) {
    let is_live = cx
        .try_read(|cx| cx.windows().contains(&window_handle))
        .unwrap_or(false);
    if is_live {
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow(
                hwnd as _,
                windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE,
            );
        }
    }
}

#[cfg(windows)]
unsafe fn show_native_window(hwnd: windows_sys::Win32::Foundation::HWND) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{SetActiveWindow, SetFocus};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IsIconic, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
    };

    // SW_RESTORE also unmaximizes; only minimized windows need restoring.
    unsafe {
        let command = if IsIconic(hwnd) != 0 {
            SW_RESTORE
        } else {
            SW_SHOW
        };
        ShowWindow(hwnd, command);
        // SW_SHOW leaves an already-visible window inactive. The tray menu's
        // hidden HWND may still be active, and GPUI uses GetActiveWindow as the
        // owner of a new dialog. Select the real owner synchronously.
        SetForegroundWindow(hwnd);
        SetActiveWindow(hwnd);
        SetFocus(hwnd);
    }
}

#[cfg(target_os = "linux")]
fn linux_tray(
    snapshot: TraySnapshot,
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    installed_notify: impl Fn() + Send + 'static,
) -> Result<SystemTray, String> {
    use futures::StreamExt as _;
    // At most one outstanding update, acknowledged on the GPUI thread.
    let (updates, mut rx) = futures::channel::mpsc::unbounded::<TrayUpdate>();
    let (installed_tx, installed) = std::sync::mpsc::channel();
    let worker = crate::thread_owner::spawn_joinable("nyaterm-tray", move || {
        let initialized = gtk::init()
            .map_err(|error| error.to_string())
            .and_then(|_| build_tray(&snapshot, pixels, width, height));
        let icon = match initialized {
            Ok(icon) => icon,
            Err(error) => {
                let _ = installed_tx.send(Err(error));
                installed_notify();
                return;
            }
        };
        let _ = installed_tx.send(Ok(snapshot));
        installed_notify();
        gtk::glib::MainContext::default().spawn_local(async move {
            while let Some(update) = rx.next().await {
                let snapshot = match update {
                    TrayUpdate::Icon(pixels) => {
                        replace_icon(&icon, pixels);
                        continue;
                    }
                    TrayUpdate::Menu(snapshot) => snapshot,
                };
                let result = menu(&snapshot).map(|menu| {
                    icon.set_menu(Some(Box::new(menu)));
                    snapshot
                });
                if installed_tx.send(result).is_err() {
                    break;
                }
                installed_notify();
            }
            gtk::main_quit();
        });
        gtk::main();
    })
    .map_err(|error| error.to_string())?;
    Ok(SystemTray {
        updates: Some(updates),
        installed,
        update_pending: true,
        worker: Some(worker),
        snapshot: None,
        refresh_required: false,
    })
}

#[cfg(target_os = "linux")]
impl Drop for SystemTray {
    fn drop(&mut self) {
        self.updates.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext as _, TestAppContext};
    use nyaterm_core::uuid;

    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::{NavItem, PanelOpenMode, PanelSide};

    #[cfg(windows)]
    #[test]
    fn showing_native_window_preserves_size_and_activates_before_opening_dialogs() {
        use super::show_native_window;
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetActiveWindow, SetActiveWindow};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, IsIconic, IsWindowVisible, IsZoomed, SW_HIDE,
            SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, ShowWindow, WS_OVERLAPPEDWINDOW,
        };

        struct NativeWindow(windows_sys::Win32::Foundation::HWND);
        impl Drop for NativeWindow {
            fn drop(&mut self) {
                unsafe { DestroyWindow(self.0) };
            }
        }

        unsafe {
            let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
            let create_window = || {
                NativeWindow(CreateWindowExW(
                    0,
                    class.as_ptr(),
                    std::ptr::null(),
                    WS_OVERLAPPEDWINDOW,
                    0,
                    0,
                    320,
                    240,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                ))
            };
            let window = create_window();
            let tray_menu_owner = create_window();
            assert!(!window.0.is_null(), "create native test window");
            assert!(
                !tray_menu_owner.0.is_null(),
                "create hidden tray menu owner"
            );

            ShowWindow(window.0, SW_MAXIMIZE);
            assert_ne!(IsZoomed(window.0), 0);
            for state in [None, Some(SW_HIDE), Some(SW_MINIMIZE)] {
                if let Some(state) = state {
                    ShowWindow(window.0, state);
                }
                SetActiveWindow(tray_menu_owner.0);
                assert_eq!(GetActiveWindow(), tray_menu_owner.0);
                show_native_window(window.0);
                assert_eq!(
                    GetActiveWindow(),
                    window.0,
                    "dialog must resolve the main window as its owner immediately"
                );
                assert_ne!(IsWindowVisible(window.0), 0);
                assert_eq!(IsIconic(window.0), 0);
                assert_ne!(IsZoomed(window.0), 0, "preserve maximized state");
            }

            ShowWindow(window.0, SW_RESTORE);
            for state in [None, Some(SW_HIDE), Some(SW_MINIMIZE)] {
                if let Some(state) = state {
                    ShowWindow(window.0, state);
                }
                SetActiveWindow(tray_menu_owner.0);
                assert_eq!(GetActiveWindow(), tray_menu_owner.0);
                show_native_window(window.0);
                assert_eq!(
                    GetActiveWindow(),
                    window.0,
                    "dialog must resolve the main window as its owner immediately"
                );
                assert_ne!(IsWindowVisible(window.0), 0);
                assert_eq!(IsIconic(window.0), 0);
                assert_eq!(IsZoomed(window.0), 0, "preserve normal state");
            }
        }
    }

    #[test]
    fn tray_changes_for_new_names_but_not_repeated_titles() {
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let root = std::env::temp_dir().join(format!("nyaterm-tray-titles-{}", uuid()));
        let app = app_with_visible_local_session(&mut cx, &root, "session");
        cx.update_entity(&app, |app, _| {
            let original = app.tray_change_key();
            app.session
                .set_dynamic_title("session", Some("shell".into()));
            let titled = app.tray_change_key();
            assert!(original != titled);
            app.session
                .set_dynamic_title("session", Some("shell".into()));
            assert!(titled == app.tray_change_key());
            app.session.set_custom_name("session".into(), "work".into());
            assert!(titled != app.tray_change_key());
        });
    }

    #[test]
    fn opening_tray_panels_repeatedly_keeps_them_visible_in_each_layout() {
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let root = std::env::temp_dir().join(format!("nyaterm-tray-panels-{}", uuid()));
        let app = app_with_visible_local_session(&mut cx, &root, "session");
        cx.update_entity(&app, |app, cx| {
            for multi_open in [false, true] {
                app.shell.panels.multi_open = multi_open;
                for item in [NavItem::ActiveSessions, NavItem::SyncBackupHistory] {
                    app.ensure_panel_open(item, cx);
                    app.ensure_panel_open(item, cx);
                    assert!(
                        app.current_left_panel() == Some(item)
                            || app.current_right_panel() == Some(item)
                    );
                }
            }
            app.shell.panels.set_open_mode(PanelOpenMode::Floating);
            for item in [NavItem::ActiveSessions, NavItem::SyncBackupHistory] {
                let side = app.panel_side_for_item(item).unwrap_or(PanelSide::Right);
                app.ensure_panel_open(item, cx);
                app.ensure_panel_open(item, cx);
                assert_eq!(app.shell.floating_panel(side), Some(item));
            }
        });
    }

    #[cfg(windows)]
    #[test]
    fn native_menu_contains_checked_items_submenus_and_disabled_status_rows() {
        use super::menu;
        use super::model::{TraySession, TraySnapshot, TraySyncState};
        use nyaterm_transport::SessionKind;

        let snapshot = TraySnapshot::new(
            vec![TraySession {
                id: "id&1".into(),
                name: "R&D".into(),
                kind: SessionKind::Rdp,
            }],
            TraySyncState::Running,
            true,
            true,
            false,
        );
        let menu = menu(&snapshot).expect("native Windows menu");
        let items = menu.items();
        assert!(
            items[9]
                .as_check_menuitem()
                .expect("native check item")
                .is_checked()
        );
        let sessions = items[5].as_submenu().expect("sessions submenu").items();
        let session = sessions[0].as_menuitem().expect("session shortcut");
        assert_eq!(session.text(), "R&&D · RDP");
        assert!(session.id().as_ref().ends_with("session:id&1"));
        let sync = items[6].as_submenu().expect("sync submenu").items();
        assert!(!sync[0].as_menuitem().expect("status row").is_enabled());
        assert!(!sync[2].as_menuitem().expect("push").is_enabled());
        assert!(!sync[3].as_menuitem().expect("pull").is_enabled());
    }

    #[cfg(windows)]
    #[test]
    fn reveal_native_window_refuses_active_app_borrow_closed_windows_and_privacy_lock() {
        use super::reveal_native_window_when_permitted;
        use crate::app_shell::PrivacyLockWindowGlobal;
        use gpui::{IntoElement, Render, Window, div, px, size};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, IsWindowVisible, SW_HIDE, ShowWindow,
            WS_OVERLAPPEDWINDOW,
        };

        struct EmptyView;
        impl Render for EmptyView {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                div()
            }
        }

        struct NativeWindow(windows_sys::Win32::Foundation::HWND);
        impl Drop for NativeWindow {
            fn drop(&mut self) {
                unsafe { DestroyWindow(self.0) };
            }
        }

        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let gpui_window: gpui::AnyWindowHandle = cx
            .open_window(size(px(320.), px(240.)), |_, _| EmptyView)
            .into();
        let async_cx = cx.to_async();

        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let native = NativeWindow(unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                320,
                240,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        });
        assert!(!native.0.is_null(), "create hidden native test window");
        let hwnd = native.0 as isize;
        assert_eq!(unsafe { IsWindowVisible(native.0) }, 0);

        // Must refuse to call Win32 ShowWindow while App holds an active mutable borrow.
        cx.update(|_| {
            assert!(!reveal_native_window_when_permitted(
                gpui_window,
                hwnd,
                &async_cx,
            ));
        });
        assert_eq!(unsafe { IsWindowVisible(native.0) }, 0);

        // Must refuse to reveal a window concealed by the privacy lock.
        cx.update(|cx| {
            cx.set_global(PrivacyLockWindowGlobal::for_test(None));
        });
        assert!(!reveal_native_window_when_permitted(
            gpui_window,
            hwnd,
            &async_cx,
        ));
        assert_eq!(unsafe { IsWindowVisible(native.0) }, 0);

        // Once unlocked and outside any App borrow, the native window is revealed.
        cx.update(|cx| {
            cx.remove_global::<PrivacyLockWindowGlobal>();
        });
        assert!(reveal_native_window_when_permitted(
            gpui_window,
            hwnd,
            &async_cx,
        ));
        assert_ne!(unsafe { IsWindowVisible(native.0) }, 0);

        // Closed GPUI windows must never reveal a stale native HWND.
        unsafe {
            ShowWindow(native.0, SW_HIDE);
        }
        let _ = gpui_window.update(&mut cx, |_, window, _| window.remove_window());
        cx.run_until_parked();
        assert!(!reveal_native_window_when_permitted(
            gpui_window,
            hwnd,
            &async_cx,
        ));
        assert_eq!(unsafe { IsWindowVisible(native.0) }, 0);
    }
}
