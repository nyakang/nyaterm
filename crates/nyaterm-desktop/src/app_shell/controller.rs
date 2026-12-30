//! Process composition and activation ownership. Domain adapters live in child modules.

use crate::app_shell::AppShell;
use crate::app_shell::AppShellStartup;
use crate::app_shell::ProcessStateStore;
use crate::app_shell::SessionHub;
use crate::app_shell::tab_drag::TabDragCoordinator;
use crate::features::shell::tray::SystemTray;
use crate::features::update::UpdateStore;
use futures::StreamExt as _;
use gpui::AnyWindowHandle;
use gpui::AppContext as _;
use gpui::Context;
use gpui::Task;
use gpui::WeakEntity;
use nyaterm_core::ACTIVATION_QUEUE_CAPACITY;
use nyaterm_core::ActivationOpenBehavior;
use nyaterm_core::ActivationReceiver;
use nyaterm_core::ActivationRequest;
use nyaterm_core::AppRuntime;
use nyaterm_core::DeviceWindowManifest;
use nyaterm_core::MoveTabTreeRequest;
use nyaterm_core::OpenWorkspaceRequest;
use nyaterm_core::WorkspaceId;
use nyaterm_core::activation::{ActivationParseError, ParsedActivationRequest};
use nyaterm_store::BootstrapSnapshot;
use nyaterm_store::StoreTask;
use std::collections::HashMap;
use std::collections::HashSet;
use std::collections::VecDeque;
mod app_icon;
mod auto_sync;
mod bootstrap;
mod configuration_replacement;
mod global_shortcut;
pub(crate) mod idle_lock;
#[cfg(any(target_os = "macos", test))]
mod mcp_attention;
pub(crate) mod mcp_http;
pub(crate) mod native_menu;
mod notes;
mod page_scroll;
mod privacy_shield;
mod restart;
mod shutdown;
#[cfg(test)]
mod shutdown_tests;
mod shutdown_windows;
pub(super) mod system_notifications;
#[cfg(windows)]
mod system_shutdown;
#[cfg(test)]
mod tab_drag_tests;
mod tab_moves;
#[cfg(test)]
mod tests;
mod tray;
#[cfg(test)]
mod tray_tests;
mod updates;
mod window_decorations;
mod workspaces;
#[cfg(test)]
mod x11_tests;

use auto_sync::AutoSyncCoordinator;
#[cfg(test)]
use bootstrap::should_enable_startup_screen_lock;
#[cfg(test)]
use shutdown::next_recent_after_close;
#[cfg(test)]
use tab_moves::workspace_targets_from_order;
#[cfg(test)]
use tray::tray_click_shows_window;
#[cfg(test)]
use workspaces::normalize_new_workspace_ui;

pub struct DesktopControllerGlobal(pub gpui::Entity<DesktopController>);
impl gpui::Global for DesktopControllerGlobal {}

pub(crate) use privacy_shield::PrivacyLockWindowGlobal;

struct WorkspaceWindow {
    handle: AnyWindowHandle,
    shell: WeakEntity<AppShell>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WorkspaceTarget {
    pub(crate) workspace_id: WorkspaceId,
    pub(crate) ordinal: usize,
}

#[derive(Default)]
struct RecentActivationCache {
    ids: HashSet<[u8; 16]>,
    order: VecDeque<[u8; 16]>,
}

impl RecentActivationCache {
    fn remember(&mut self, id: [u8; 16]) -> bool {
        const CAPACITY: usize = ACTIVATION_QUEUE_CAPACITY * 4;
        if !self.ids.insert(id) {
            return false;
        }
        self.order.push_back(id);
        while self.order.len() > CAPACITY {
            if let Some(expired) = self.order.pop_front() {
                self.ids.remove(&expired);
            }
        }
        true
    }
}

pub struct DesktopController {
    notes_editor_preferences: notes::NotesEditorDefaults,
    pub(crate) ai_runtime: Result<crate::ai_runtime::AiRuntime, String>,
    runtime: AppRuntime,
    startup: AppShellStartup,
    session_hub: gpui::Entity<SessionHub>,
    device_windows: DeviceWindowManifest,
    windows: HashMap<WorkspaceId, WorkspaceWindow>,
    pending_tab_moves: HashMap<WorkspaceId, MoveTabTreeRequest>,
    tab_drag: TabDragCoordinator,
    /// The workspace that owns the process-wide settings editor. Settings are
    /// global, so only one window may hold a draft at a time.
    settings_owner: Option<WorkspaceId>,
    app_icon: app_icon::IconState,
    tray: Option<SystemTray>,
    tray_refresh_pending: bool,
    #[cfg(target_os = "linux")]
    tray_host_available: bool,
    tray_hidden_workspaces: HashSet<WorkspaceId>,
    screen_locked: bool,
    /// The windows the privacy lock took off screen, and the one still showing
    /// the lock screen. Set only while `screen_locked` is true.
    privacy_lock: privacy_shield::PrivacyShield,
    idle_lock: idle_lock::IdleLockCoordinator,
    most_recent_workspace_id: Option<WorkspaceId>,
    recent_activations: RecentActivationCache,
    recent_connections: nyaterm_core::activation::RecentConnectionRequests,
    closing_workspaces: HashSet<WorkspaceId>,
    shutdown_windows: Option<shutdown_windows::ShutdownWindows>,
    process_quitting: bool,
    #[cfg(windows)]
    system_shutdown: system_shutdown::SystemShutdown,
    restart: restart::DataDirectoryRestartState,
    pending_bootstrap: Option<StoreTask<BootstrapSnapshot>>,
    bootstrap_in_flight: bool,
    process_state: Option<gpui::Entity<ProcessStateStore>>,
    update_store: gpui::Entity<UpdateStore>,
    x11_service: std::sync::Arc<crate::features::session::x11_service::X11Service>,
    plugin_process: gpui::Entity<crate::features::plugins::PluginProcess>,
    shared_refresh_generation: u64,
    applied_shared_refresh_generation: u64,
    auto_sync: AutoSyncCoordinator,
    http_mcp: mcp_http::HttpMcpState,
    native_menu: native_menu::NativeMenuState,
    /// Process-wide suspend/resume registration. Dropping it unregisters.
    system_power_observer: Option<crate::platform::SystemPowerObserver>,
    quake: global_shortcut::QuakeMode,
    #[cfg(target_os = "macos")]
    mcp_attention: mcp_attention::McpApplicationAttention,
}

impl DesktopController {
    pub(in crate::app_shell) fn android_devices(
        &self,
        cx: &gpui::App,
    ) -> nyaterm_android::devices::SharedDeviceService {
        self.session_hub.read(cx).android_devices()
    }

    pub fn new(runtime: AppRuntime, mut startup: AppShellStartup, cx: &mut Context<Self>) -> Self {
        let device_windows = startup.device_windows.clone();
        let pending_bootstrap = startup.take_pending_bootstrap();
        let mutation_generation = startup
            .shared_store_runtime()
            .map_or(0, |store| store.sync_mutation_generation());
        Self {
            notes_editor_preferences: Default::default(),
            ai_runtime: crate::ai_runtime::AiRuntime::new(),
            x11_service: crate::features::session::x11_service::X11Service::new(cx),
            native_menu: Default::default(),
            system_power_observer: None,
            quake: Default::default(),
            #[cfg(target_os = "macos")]
            mcp_attention: Default::default(),
            plugin_process: cx
                .new(|cx| crate::features::plugins::PluginProcess::new(runtime.clone(), cx)),
            runtime,
            session_hub: cx.new(|_| SessionHub::new()),
            most_recent_workspace_id: startup
                .device_windows
                .most_recent_workspace_id
                .or(Some(startup.workspace_id())),
            startup,
            device_windows,
            windows: HashMap::new(),
            pending_tab_moves: HashMap::new(),
            tab_drag: TabDragCoordinator::default(),
            settings_owner: None,
            http_mcp: Default::default(),
            app_icon: Default::default(),
            tray: None,
            tray_refresh_pending: false,
            #[cfg(target_os = "linux")]
            tray_host_available: false,
            tray_hidden_workspaces: HashSet::new(),
            screen_locked: false,
            privacy_lock: Default::default(),
            idle_lock: idle_lock::IdleLockCoordinator::new(cx),
            recent_activations: RecentActivationCache::default(),
            recent_connections: Default::default(),
            closing_workspaces: HashSet::new(),
            shutdown_windows: None,
            process_quitting: false,
            #[cfg(windows)]
            system_shutdown: system_shutdown::SystemShutdown::new(cx),
            restart: restart::DataDirectoryRestartState::default(),
            pending_bootstrap,
            bootstrap_in_flight: false,
            process_state: None,
            update_store: cx.new(|_| UpdateStore::new()),
            shared_refresh_generation: 0,
            applied_shared_refresh_generation: 0,
            auto_sync: AutoSyncCoordinator::new(mutation_generation),
        }
    }

    pub fn launch(
        &mut self,
        initial_activation: ActivationRequest,
        activation_rx: ActivationReceiver,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        self.recent_activations
            .remember(initial_activation.request_id);
        self.open_startup_workspaces(initial_activation.parse(), cx)?;
        self.launch_initial_bootstrap(cx);
        if !self.screen_locked
            && let Some(recent) = self.most_recent_workspace_id
            && let Some(entry) = self.windows.get(&recent)
        {
            let _ = entry.handle.update(cx, |_, window, cx| {
                window.activate_window();
                cx.activate(true);
            });
        }
        cx.spawn(async move |this, cx| {
            let mut activation_rx = activation_rx;
            while let Some(request) = activation_rx.recv().await {
                if this
                    .update(cx, |controller, cx| {
                        controller.route_activation(request, cx)
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        self.start_update_runtime(cx);
        self.start_auto_sync_runtime(cx);
        self.start_tray(cx);
        self.start_system_power_runtime(cx);
        self.start_quake_shortcut_runtime(cx);
        Ok(())
    }

    /// Forward OS suspend/resume transitions to every workspace, which owns
    /// remote-desktop recovery. A platform without a notification source simply
    /// has no observer and relies on the wall-clock fallback instead.
    fn start_system_power_runtime(&mut self, cx: &mut Context<Self>) {
        if self.system_power_observer.is_some() {
            return;
        }
        let Some((observer, mut receiver)) = crate::platform::observe_system_power() else {
            return;
        };
        self.system_power_observer = Some(observer);
        cx.spawn(async move |this, cx| {
            while let Some(event) = receiver.next().await {
                if this
                    .update(cx, |controller, cx| {
                        controller.broadcast_system_power(event, cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    fn broadcast_system_power(
        &mut self,
        event: crate::platform::SystemPowerEvent,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, crate::platform::SystemPowerEvent::Resumed) {
            // The display server can keep the native window mapped while its
            // swapchain/device is stale. Mark every GPUI window for recovery
            // before delivering the event to feature-owned session state.
            for entry in self.windows.values() {
                let _ = entry.handle.update(cx, |_, window, _| {
                    window.request_gpu_recovery();
                });
            }
        }
        for entry in self.windows.values() {
            let _ = entry.shell.update(cx, |shell, cx| {
                if let Some(app) = shell.app.as_ref() {
                    app.update(cx, |app, cx| app.handle_system_power_event(event, cx));
                }
            });
        }
    }

    fn open_startup_workspaces(
        &mut self,
        mut initial_activation: ParsedActivationRequest,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        if initial_activation.has_conflicting_window_options() {
            return Err(ActivationParseError::ConflictingWindowOptions.into());
        }
        let new_window = self.startup.startup_mode.restores_last_session()
            && initial_activation.open_behavior == ActivationOpenBehavior::NewWindow
            && self.startup.recovery.is_none()
            && !self.startup.saved_workspace_ids().is_empty();
        let mut ids = self.startup.restored_workspace_ids();
        if let Some(recent) = self.most_recent_workspace_id
            && let Some(index) = ids.iter().position(|id| *id == recent)
        {
            ids.swap(0, index);
        }
        for workspace_id in ids {
            let mut startup = self.startup.for_workspace(workspace_id);
            startup.run_specified_startup = startup.allows_specified_startup(&initial_activation);
            self.open_workspace_with_startup(startup, None, false, None, cx)?;
        }
        self.deduplicate_connections(&mut initial_activation);
        if new_window {
            self.open_workspace(
                OpenWorkspaceRequest {
                    activation: Some(initial_activation),
                    ..Default::default()
                },
                cx,
            )?;
        } else {
            // Startup windows were just created above; GPUI's deferred initial
            // show and `launch`'s window activation own their first presentation
            // and `STARTUPINFO` placement without bypassing `pending_show`.
            let _ = self.deliver_startup_activation(
                self.most_recent_workspace_id,
                initial_activation,
                cx,
            );
        }
        Ok(())
    }

    pub(crate) fn sync_operations(
        &self,
    ) -> crate::features::sync::operation::CloudSyncOperationRegistry {
        self.auto_sync.operations.clone()
    }

    pub(crate) fn update_store(&self) -> gpui::Entity<UpdateStore> {
        self.update_store.clone()
    }

    pub(crate) fn plugin_process(&self) -> gpui::Entity<crate::features::plugins::PluginProcess> {
        self.plugin_process.clone()
    }

    pub(crate) fn x11_service(
        &self,
    ) -> std::sync::Arc<crate::features::session::x11_service::X11Service> {
        self.x11_service.clone()
    }

    pub(crate) fn x11_prompt_app(
        &self,
        preferred: WorkspaceId,
        cx: &gpui::App,
    ) -> Option<gpui::WeakEntity<crate::features::NyaTermApp>> {
        std::iter::once(preferred)
            .chain(self.most_recent_workspace_id)
            .chain(self.windows.keys().copied())
            .filter(|id| !self.closing_workspaces.contains(id))
            .find_map(|id| {
                self.windows
                    .get(&id)?
                    .shell
                    .upgrade()?
                    .read(cx)
                    .app
                    .as_ref()
                    .map(|app| app.downgrade())
            })
    }

    pub(crate) fn shutdown_plugins(&self, cx: &mut gpui::App) -> Task<()> {
        let service = self.plugin_process.read(cx).service();
        let x11 = self.x11_service.clone();
        x11.manager.begin_shutdown();
        cx.background_executor().spawn(async move {
            x11.manager.shutdown();
            if let Some(service) = service {
                service.shutdown();
            }
        })
    }
    #[cfg(test)]
    pub(crate) fn restart_plugins(&mut self, cx: &mut gpui::App) {
        let runtime = self.runtime.clone();
        self.plugin_process
            .update(cx, |process, cx| process.restart(runtime, cx));
    }
}
