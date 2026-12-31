use super::DesktopController;
use crate::features::shell::tray::SystemTray;
use crate::features::shell::tray::model::TrayAction;
use crate::features::shell::tray::model::TraySnapshot;
use crate::features::shell::tray::model::TraySyncState;
use crate::features::shell::tray::show_window as show_tray_window;
#[cfg(target_os = "linux")]
use gpui::AnyWindowHandle;
use gpui::AppContext as _;
use gpui::Context;
use nyaterm_core::OpenWorkspaceRequest;
use nyaterm_core::WorkspaceId;
use std::time::Duration;

pub(super) fn tray_click_shows_window(event: &tray_icon::TrayIconEvent) -> bool {
    use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};
    matches!(
        event,
        TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } | TrayIconEvent::DoubleClick {
            button: MouseButton::Left,
            ..
        }
    )
}

enum TrayEvent {
    Action(TrayAction),
    #[cfg(target_os = "linux")]
    Installed,
    #[cfg(target_os = "linux")]
    HostAvailability(bool),
}

// tray-icon and muda install their process-wide handlers only once. Route
// events to the live controller without keeping its GPUI task alive.
type TraySender = futures::channel::mpsc::UnboundedSender<TrayEvent>;
static TRAY_EVENTS: std::sync::Mutex<std::sync::Weak<TraySender>> =
    std::sync::Mutex::new(std::sync::Weak::new());

fn send_tray_event(event: TrayEvent) {
    if let Some(sender) = TRAY_EVENTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .upgrade()
    {
        let _ = sender.unbounded_send(event);
    }
}

fn install_tray_handlers(sender: &std::sync::Arc<TraySender>) {
    *TRAY_EVENTS.lock().unwrap_or_else(|e| e.into_inner()) = std::sync::Arc::downgrade(sender);
    static INSTALL: std::sync::Once = std::sync::Once::new();
    INSTALL.call_once(|| {
        tray_icon::menu::MenuEvent::set_event_handler(Some(|event: tray_icon::menu::MenuEvent| {
            if let Some(action) = TrayAction::from_menu_id(event.id.as_ref()) {
                send_tray_event(TrayEvent::Action(action));
            }
        }));
        tray_icon::TrayIconEvent::set_event_handler(Some(|event| {
            if tray_click_shows_window(&event) {
                send_tray_event(TrayEvent::Action(TrayAction::Show));
            }
        }));
    });
}

#[cfg(target_os = "linux")]
async fn status_notifier_host_available() -> bool {
    let Ok(connection) = zbus::Connection::session().await else {
        return false;
    };
    let Ok(proxy) = zbus::Proxy::new(
        &connection,
        "org.kde.StatusNotifierWatcher",
        "/StatusNotifierWatcher",
        "org.kde.StatusNotifierWatcher",
    )
    .await
    else {
        return false;
    };
    proxy
        .get_property::<bool>("IsStatusNotifierHostRegistered")
        .await
        .unwrap_or(false)
}

#[cfg(target_os = "linux")]
fn start_status_notifier_monitor(
    sender: std::sync::Arc<TraySender>,
    cx: &mut Context<DesktopController>,
) {
    cx.spawn(async move |_, cx| {
        loop {
            let available = cx.background_spawn(status_notifier_host_available()).await;
            if sender
                .unbounded_send(TrayEvent::HostAvailability(available))
                .is_err()
            {
                return;
            }
            cx.background_executor().timer(Duration::from_secs(1)).await;
        }
    })
    .detach();
}

impl DesktopController {
    #[cfg(target_os = "linux")]
    fn handle_tray_host_availability(&mut self, available: bool, cx: &mut Context<Self>) {
        let was_available = self.tray_host_available;
        self.tray_host_available = available;
        if was_available && !available {
            let controller = cx.weak_entity();
            cx.spawn(async move |_, cx| {
                cx.background_executor().timer(Duration::from_secs(3)).await;
                let _ = controller.update(cx, |controller, cx| {
                    if !controller.tray_host_available {
                        controller.restore_tray_hidden_windows(cx);
                    }
                });
            })
            .detach();
        }
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn remember_tray_hidden(&mut self, handle: AnyWindowHandle) {
        if let Some((workspace_id, _)) = self
            .windows
            .iter()
            .find(|(_, entry)| entry.handle == handle)
        {
            self.tray_hidden_workspaces.insert(*workspace_id);
        }
    }

    fn restore_tray_hidden_windows(&mut self, cx: &mut Context<Self>) {
        let pending = std::mem::take(&mut self.tray_hidden_workspaces);
        let lock_host = self.privacy_lock.lock_window();
        for workspace_id in pending {
            let Some(entry) = self.windows.get(&workspace_id) else {
                continue;
            };
            if self.screen_locked && Some(entry.handle) != lock_host {
                self.tray_hidden_workspaces.insert(workspace_id);
                continue;
            }
            let _ = entry
                .handle
                .update(cx, |_, window, cx| show_tray_window(window, cx));
        }
    }

    pub(super) fn restore_tray_hidden_after_unlock(&mut self, cx: &mut Context<Self>) {
        if !self.tray_hidden_workspaces.is_empty() {
            self.restore_tray_hidden_windows(cx);
        }
    }

    pub(super) fn start_tray(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let image = cx
                .background_spawn(async {
                    #[cfg(target_os = "macos")]
                    let icon_bytes = include_bytes!(concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/../nyaterm-app/resources/icons/tray-template.png"
                    ));
                    #[cfg(not(target_os = "macos"))]
                    let icon_bytes = include_bytes!(concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/../nyaterm-app/resources/icons/32x32.png"
                    ));
                    nyaterm_preview::icons::decode_tray_icon(icon_bytes)
                })
                .await;
            let Ok(image) = image else {
                return;
            };
            use futures::StreamExt as _;
            let (tx, mut events) = futures::channel::mpsc::unbounded();
            let sender = std::sync::Arc::new(tx);
            let initialized = this
                .update(cx, |controller, cx| {
                    let snapshot = controller.tray_snapshot(cx);
                    install_tray_handlers(&sender);
                    #[cfg(target_os = "linux")]
                    let monitor_sender = sender.clone();
                    cx.on_release(move |_, _| drop(sender)).detach();
                    controller.tray = SystemTray::new(
                        snapshot,
                        image.pixels,
                        image.width,
                        image.height,
                        #[cfg(target_os = "linux")]
                        || send_tray_event(TrayEvent::Installed),
                    )
                    .ok();
                    #[cfg(target_os = "linux")]
                    start_status_notifier_monitor(monitor_sender, cx);
                    #[cfg(not(target_os = "macos"))]
                    controller.refresh_tray_icon();
                    controller.tray.is_some()
                })
                .unwrap_or(false);
            if !initialized {
                return;
            }
            while let Some(event) = events.next().await {
                if this
                    .update(cx, |controller, cx| {
                        match event {
                            TrayEvent::Action(action) => {
                                if action == TrayAction::MinimizeMode
                                    && let Some(tray) = controller.tray.as_mut()
                                {
                                    tray.refresh_checkmark();
                                }
                                controller.handle_tray_action(action, cx);
                            }
                            #[cfg(target_os = "linux")]
                            TrayEvent::Installed => {}
                            #[cfg(target_os = "linux")]
                            TrayEvent::HostAvailability(available) => {
                                controller.handle_tray_host_availability(available, cx);
                            }
                        }
                        controller.refresh_tray(cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn tray_apps(
        &self,
        cx: &gpui::App,
    ) -> Vec<(WorkspaceId, gpui::Entity<crate::features::NyaTermApp>)> {
        let mut apps: Vec<_> = self
            .windows
            .iter()
            .filter_map(|(id, entry)| {
                if self.closing_workspaces.contains(id) {
                    return None;
                }
                entry
                    .shell
                    .upgrade()
                    .and_then(|shell| shell.read(cx).app.clone())
                    .map(|app| (*id, app))
            })
            .collect();
        apps.sort_by_key(|(id, _)| {
            (
                self.device_windows
                    .window_order
                    .iter()
                    .position(|candidate| candidate == id)
                    .unwrap_or(usize::MAX),
                id.0,
            )
        });
        apps
    }

    pub(super) fn recent_tray_workspace(&self, cx: &gpui::App) -> Option<WorkspaceId> {
        let apps = self.tray_apps(cx);
        self.most_recent_workspace_id
            .filter(|id| apps.iter().any(|(candidate, _)| candidate == id))
            .or_else(|| apps.first().map(|(id, _)| *id))
    }

    pub(super) fn tray_action_workspace(
        &self,
        action: &TrayAction,
        cx: &gpui::App,
    ) -> Option<WorkspaceId> {
        match action {
            TrayAction::FocusSession(session_id) => self
                .tray_apps(cx)
                .iter()
                .find(|(_, app)| app.read(cx).owns_tray_session(session_id))
                .map(|(id, _)| *id),
            _ => self.recent_tray_workspace(cx),
        }
    }

    pub(super) fn tray_snapshot(&self, cx: &gpui::App) -> TraySnapshot {
        let apps = self.tray_apps(cx);
        let Some(target_id) = self
            .most_recent_workspace_id
            .filter(|id| apps.iter().any(|(candidate, _)| candidate == id))
            .or_else(|| apps.first().map(|(id, _)| *id))
        else {
            return TraySnapshot::empty();
        };
        let mut snapshots: Vec<_> = apps
            .iter()
            .map(|(id, app)| (*id, app.read(cx).tray_window_snapshot()))
            .collect();
        let target = &snapshots
            .iter()
            .find(|(id, _)| *id == target_id)
            .expect("ready tray target")
            .1;
        let (enabled, causal, minimize, lock_available) = self
            .process_state
            .as_ref()
            .map(|state| {
                let snapshot = state.read(cx).snapshot();
                (
                    snapshot.cloud_sync_settings.enabled,
                    crate::features::sync::uses_causal_sync(&snapshot.cloud_sync_settings),
                    snapshot.settings.minimize_to_tray,
                    snapshot.settings.enable_startup_lock || snapshot.settings.enable_idle_lock,
                )
            })
            .unwrap_or((
                target.sync_enabled,
                target.causal,
                target.minimize_to_tray,
                target.lock_available,
            ));
        let sync = TraySyncState::aggregate(
            enabled,
            self.auto_sync.running(),
            snapshots.iter().map(|(_, snapshot)| snapshot.sync_state),
            target.sync_state,
        );
        let locked = self.screen_locked
            || apps
                .iter()
                .any(|(_, app)| app.read(cx).tray_screen_locked());
        let sessions = snapshots
            .iter_mut()
            .flat_map(|(_, snapshot)| std::mem::take(&mut snapshot.sessions))
            .collect();
        TraySnapshot::new(sessions, sync, causal, minimize, lock_available, locked)
    }

    pub(in crate::app_shell) fn request_tray_refresh(&mut self, cx: &mut Context<Self>) {
        if self.tray.is_none() || self.tray_refresh_pending || self.process_quitting {
            return;
        }
        self.tray_refresh_pending = true;
        cx.spawn(async move |this, cx| {
            // Coalesce bursts of title changes and notifications during tab moves.
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            let _ = this.update(cx, |controller, cx| {
                controller.tray_refresh_pending = false;
                controller.refresh_tray(cx);
            });
        })
        .detach();
    }

    fn refresh_tray(&mut self, cx: &mut Context<Self>) {
        if self.process_quitting || self.tray.is_none() {
            return;
        }
        let snapshot = self.tray_snapshot(cx);
        if let Some(tray) = self.tray.as_mut() {
            tray.update(snapshot);
            if tray.needs_retry() {
                self.request_tray_refresh(cx);
            }
        }
    }

    pub(super) fn show_recent_tray_window(&mut self, cx: &mut Context<Self>) {
        // While the privacy lock is up the lock screen is the only window the
        // process may show, so a tray click brings that one forward instead of
        // revealing a window the lock took off screen.
        if let Some(handle) = self.privacy_lock.lock_window() {
            let _ = handle.update(cx, |_, window, cx| show_tray_window(window, cx));
            return;
        }
        let id = self
            .most_recent_workspace_id
            .filter(|id| self.windows.contains_key(id))
            .or_else(|| {
                self.device_windows
                    .window_order
                    .iter()
                    .copied()
                    .find(|id| self.windows.contains_key(id))
            });
        if let Some(entry) = id.and_then(|id| self.windows.get(&id)) {
            let _ = entry
                .handle
                .update(cx, |_, window, cx| show_tray_window(window, cx));
        } else if let Err(error) = self.open_workspace(OpenWorkspaceRequest::default(), cx) {
            tracing::error!(%error, "could not show NyaTerm window");
        }
    }

    pub(super) fn handle_tray_action(&mut self, action: TrayAction, cx: &mut Context<Self>) {
        if self.process_quitting {
            return;
        }
        let locked = self.screen_locked
            || self
                .tray_apps(cx)
                .iter()
                .any(|(_, app)| app.read(cx).tray_screen_locked());
        if locked && action.requires_unlock() {
            self.show_recent_tray_window(cx);
            return;
        }
        match action {
            TrayAction::Show => self.show_recent_tray_window(cx),
            TrayAction::NewWindow => {
                if let Err(error) = self.open_workspace(OpenWorkspaceRequest::default(), cx) {
                    tracing::error!(%error, "could not open NyaTerm window");
                }
            }
            TrayAction::Quit => self.request_quit(cx),
            _ => {
                // Resolve ownership on the next foreground turn, reveal any
                // Win32 target window while App is unborrowed (so synchronous
                // WndProc messages can borrow App and GetActiveWindow is set
                // before any modal dialog opens), then enter the feature owner.
                cx.spawn(async move |controller, cx| {
                    let Ok(resolved) = controller.update(cx, |state, cx| {
                        if state.process_quitting {
                            return None;
                        }
                        let apps = state.tray_apps(cx);
                        let locked = state.screen_locked
                            || apps
                                .iter()
                                .any(|(_, app)| app.read(cx).tray_screen_locked());
                        let needs_lock_screen = locked && action.requires_unlock();
                        let action = if needs_lock_screen {
                            TrayAction::Show
                        } else {
                            action
                        };
                        if matches!(
                            action,
                            TrayAction::SyncNow
                                | TrayAction::SyncPush
                                | TrayAction::SyncPull
                                | TrayAction::Lock
                        ) && !state.tray_snapshot(cx).action_enabled(&action)
                        {
                            return None;
                        }
                        // While the privacy lock is up, a tray action that
                        // requires unlocking must bring the lock window forward
                        // rather than addressing a concealed workspace window.
                        let lock_target = needs_lock_screen
                            .then(|| state.privacy_lock.lock_window())
                            .flatten()
                            .and_then(|handle| {
                                state.windows.iter().find_map(|(id, entry)| {
                                    (entry.handle == handle)
                                        .then(|| {
                                            apps.iter()
                                                .find(|(candidate, _)| *candidate == *id)
                                                .map(|(_, app)| (handle, app.clone()))
                                        })
                                        .flatten()
                                })
                            });
                        let (handle, app) = lock_target.or_else(|| {
                            let id = state.tray_action_workspace(&action, cx)?;
                            let entry = state.windows.get(&id)?;
                            let app = apps
                                .iter()
                                .find(|(candidate, _)| *candidate == id)?
                                .1
                                .clone();
                            Some((entry.handle, app))
                        })?;
                        #[cfg(windows)]
                        let native_hwnd = action
                            .shows_window()
                            .then(|| {
                                handle
                                    .update(cx, |_, window, _| {
                                        crate::features::shell::tray::win32_window_hwnd(window)
                                    })
                                    .ok()
                                    .flatten()
                            })
                            .flatten();
                        #[cfg(not(windows))]
                        let native_hwnd: Option<isize> = None;
                        Some((handle, app, action, native_hwnd))
                    }) else {
                        return;
                    };
                    let Some((handle, app, action, native_hwnd)) = resolved else {
                        return;
                    };
                    #[cfg(windows)]
                    let already_revealed = native_hwnd.is_some_and(|hwnd| {
                        crate::features::shell::tray::reveal_native_window_when_permitted(
                            handle, hwnd, cx,
                        )
                    });
                    #[cfg(not(windows))]
                    let already_revealed = {
                        let _ = native_hwnd;
                        false
                    };
                    let _ = handle.update(cx, |_, window, cx| {
                        app.update(cx, |app, cx| {
                            app.handle_tray_action(action, already_revealed, window, cx)
                        })
                    });
                })
                .detach();
            }
        }
    }

    pub fn tray_available(&self) -> bool {
        self.tray.as_ref().is_some_and(SystemTray::available) && {
            #[cfg(target_os = "linux")]
            {
                self.tray_host_available
            }
            #[cfg(not(target_os = "linux"))]
            {
                true
            }
        }
    }
}
