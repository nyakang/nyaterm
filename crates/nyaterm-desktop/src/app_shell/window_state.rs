use gpui::{App, Bounds, DisplayId, Pixels, WindowBounds, point, px, size};
use nyaterm_core::{
    AppRuntime, DeviceWindowManifest, MainWindowState, WorkspaceId, WorkspaceRestoreManifest,
    WorkspaceRestoreState,
};
use nyaterm_store::{
    BootstrapSnapshot, LoadBootstrapWithLanguage, LoadDeviceWindowManifest, LoadMainWindowState,
    LoadWorkspaceStartupRestore, StoreConfig, StoreRuntime, StoreTask,
};

const DEFAULT_MAIN_WINDOW_WIDTH: f32 = 1280.;
const DEFAULT_MAIN_WINDOW_HEIGHT: f32 = 800.;

pub struct AppShellStartup {
    pub(super) store_runtime: Option<StoreRuntime>,
    pub(super) pending_bootstrap: Option<StoreTask<BootstrapSnapshot>>,
    pub(super) recovery: Option<StartupRecovery>,
    main_window_state: Option<MainWindowState>,
    pub(super) workspace_id: WorkspaceId,
    pub(super) workspace_restore: WorkspaceRestoreManifest,
    is_default_workspace: bool,
    pub(super) startup_mode: nyaterm_core::models::startup::StartupMode,
    pub(super) run_specified_startup: bool,
    pub(super) device_windows: DeviceWindowManifest,
    pub(super) workspace_seed: Option<WorkspaceRestoreState>,
}

#[derive(Clone)]
pub(super) struct StartupRecovery {
    pub data_directory: Option<nyaterm_core::data_directory::DataDirectoryRecovery>,
    pub category: String,
    pub message: String,
}

#[derive(Debug, Clone, Copy)]
pub struct MainWindowPlacement {
    pub display_id: Option<DisplayId>,
    pub window_bounds: WindowBounds,
}

#[derive(Debug, Clone)]
struct DisplayGeometry {
    id: DisplayId,
    uuid: Option<String>,
    visible_bounds: Bounds<Pixels>,
}

impl AppShellStartup {
    pub fn prepare(runtime: &AppRuntime) -> Self {
        Self::prepare_input(runtime, None)
    }

    pub fn prepare_opened(runtime: &AppRuntime, store: nyaterm_store::ConnectionStore) -> Self {
        Self::prepare_input(runtime, Some(store))
    }

    pub fn prepare_failed(message: String) -> Self {
        let workspace_id = WorkspaceId::new();
        Self {
            store_runtime: None,
            pending_bootstrap: None,
            recovery: Some(StartupRecovery {
                data_directory: None,
                category: "data_directory".into(),
                message,
            }),
            main_window_state: None,
            workspace_id,
            workspace_restore: WorkspaceRestoreManifest::single(WorkspaceRestoreState::empty(
                workspace_id,
            )),
            is_default_workspace: true,
            device_windows: DeviceWindowManifest::empty(),
            workspace_seed: None,
            startup_mode: Default::default(),
            run_specified_startup: false,
        }
    }

    pub fn prepare_data_directory_failed(
        context: nyaterm_core::data_directory::DataDirectoryRecovery,
    ) -> Self {
        let mut startup = Self::prepare_failed(context.message.clone());
        startup
            .recovery
            .as_mut()
            .expect("failed startup")
            .data_directory = Some(context);
        startup
    }

    fn prepare_input(runtime: &AppRuntime, store: Option<nyaterm_store::ConnectionStore>) -> Self {
        let spawned = match store {
            Some(store) => StoreRuntime::spawn_opened(store),
            None => StoreRuntime::spawn(StoreConfig {
                config_dir: runtime.config_dir().to_path_buf(),
                portable_key_path: runtime.portable_key_path().map(ToOwned::to_owned),
            }),
        };
        let store_runtime = match spawned {
            Ok(runtime) => runtime,
            Err(error) => {
                let workspace_id = WorkspaceId::new();
                return Self {
                    store_runtime: None,
                    pending_bootstrap: None,
                    recovery: Some(StartupRecovery {
                        data_directory: None,
                        category: "worker_start".to_string(),
                        message: error.to_string(),
                    }),
                    main_window_state: None,
                    workspace_id,
                    workspace_restore: WorkspaceRestoreManifest::single(
                        WorkspaceRestoreState::empty(workspace_id),
                    ),
                    is_default_workspace: true,
                    device_windows: DeviceWindowManifest::empty(),
                    workspace_seed: None,
                    startup_mode: Default::default(),
                    run_specified_startup: false,
                };
            }
        };

        let restore = match store_runtime
            .blocking_client()
            .request(0, LoadWorkspaceStartupRestore)
        {
            Ok(event) => match event.outcome {
                Ok(manifest) => manifest,
                Err(error) => {
                    return Self::recovery_with_runtime(
                        store_runtime,
                        error.category(),
                        error.user_message(),
                    );
                }
            },
            Err(error) => {
                return Self::recovery_with_runtime(
                    store_runtime,
                    "request_submit",
                    &error.to_string(),
                );
            }
        };
        let startup_mode = restore.startup_mode;
        let is_default_workspace = restore.is_default_workspace;
        let workspace_restore = restore.manifest;
        let workspace_id = workspace_restore
            .most_recent()
            .map(|workspace| workspace.id)
            .unwrap_or_default();
        let device_windows = match store_runtime
            .blocking_client()
            .request(0, LoadDeviceWindowManifest(workspace_id))
        {
            Ok(event) => event.outcome.unwrap_or_else(|error| {
                tracing::warn!(
                    category = error.category(),
                    "window manifest could not be restored"
                );
                DeviceWindowManifest::empty()
            }),
            Err(error) => {
                tracing::warn!(category = %error, "window manifest request failed");
                DeviceWindowManifest::empty()
            }
        };

        let main_window_state = match store_runtime
            .blocking_client()
            .request(0, LoadMainWindowState)
        {
            Ok(event) => match event.outcome {
                Ok(state) => state,
                Err(error) => {
                    tracing::warn!(
                        category = error.category(),
                        "main window state could not be restored"
                    );
                    None
                }
            },
            Err(error) => {
                tracing::warn!(category = %error, "main window state request failed");
                None
            }
        };

        match store_runtime.ui_client().try_submit(
            0,
            LoadBootstrapWithLanguage(crate::i18n::detect_system_locale()),
        ) {
            Ok(task) => Self {
                store_runtime: Some(store_runtime),
                pending_bootstrap: Some(task),
                recovery: None,
                main_window_state,
                workspace_id,
                workspace_restore,
                is_default_workspace,
                device_windows,
                workspace_seed: None,
                startup_mode,
                run_specified_startup: false,
            },
            Err(error) => Self {
                store_runtime: None,
                pending_bootstrap: None,
                recovery: Some(StartupRecovery {
                    data_directory: None,
                    category: "request_submit".to_string(),
                    message: error.to_string(),
                }),
                main_window_state,
                workspace_id,
                workspace_restore,
                is_default_workspace,
                device_windows,
                workspace_seed: None,
                startup_mode,
                run_specified_startup: false,
            },
        }
    }

    fn recovery_with_runtime(store_runtime: StoreRuntime, category: &str, message: &str) -> Self {
        let workspace_id = WorkspaceId::new();
        Self {
            store_runtime: Some(store_runtime),
            pending_bootstrap: None,
            recovery: Some(StartupRecovery {
                data_directory: None,
                category: category.to_string(),
                message: message.to_string(),
            }),
            main_window_state: None,
            workspace_id,
            workspace_restore: WorkspaceRestoreManifest::single(WorkspaceRestoreState::empty(
                workspace_id,
            )),
            is_default_workspace: true,
            device_windows: DeviceWindowManifest::empty(),
            workspace_seed: None,
            startup_mode: Default::default(),
            run_specified_startup: false,
        }
    }

    pub fn workspace_id(&self) -> WorkspaceId {
        self.workspace_id
    }

    pub(super) fn saved_workspace_ids(&self) -> Vec<WorkspaceId> {
        if self.is_default_workspace {
            return Vec::new();
        }
        let mut ids = self.device_windows.window_order.clone();
        for workspace in &self.workspace_restore.workspaces {
            if !ids.contains(&workspace.id) {
                ids.push(workspace.id);
            }
        }
        ids
    }

    pub(super) fn allows_specified_startup(
        &self,
        activation: &nyaterm_core::activation::ParsedActivationRequest,
    ) -> bool {
        matches!(
            self.startup_mode,
            nyaterm_core::models::startup::StartupMode::Specified
        ) && !activation
            .actions
            .iter()
            .any(|action| matches!(action, Ok(nyaterm_core::ActivationAction::Connect(_))))
    }

    pub fn restored_workspace_ids(&self) -> Vec<WorkspaceId> {
        if !self.startup_mode.restores_last_session() {
            return vec![
                self.device_windows
                    .most_recent_workspace_id
                    .unwrap_or(self.workspace_id),
            ];
        }
        let mut ids = self.saved_workspace_ids();
        if ids.is_empty() {
            ids.push(self.workspace_id);
        }
        ids
    }

    pub fn shared_store_runtime(&self) -> Option<StoreRuntime> {
        self.store_runtime.clone()
    }

    pub(super) fn take_pending_bootstrap(&mut self) -> Option<StoreTask<BootstrapSnapshot>> {
        self.pending_bootstrap.take()
    }

    pub fn for_workspace(&self, workspace_id: WorkspaceId) -> Self {
        let main_window_state = self.device_windows.state_for(workspace_id).cloned();
        let Some(store_runtime) = self.store_runtime.clone() else {
            return Self {
                store_runtime: None,
                pending_bootstrap: None,
                recovery: self.recovery.clone().or_else(|| {
                    Some(StartupRecovery {
                        data_directory: None,
                        category: "runtime_missing".to_string(),
                        message: "storage runtime is unavailable".to_string(),
                    })
                }),
                main_window_state,
                workspace_id,
                workspace_restore: self.workspace_restore.clone(),
                is_default_workspace: self.is_default_workspace,
                device_windows: self.device_windows.clone(),
                workspace_seed: None,
                startup_mode: self.startup_mode.clone(),
                run_specified_startup: false,
            };
        };
        Self {
            store_runtime: Some(store_runtime),
            pending_bootstrap: None,
            recovery: self.recovery.clone(),
            main_window_state,
            workspace_id,
            workspace_restore: self.workspace_restore.clone(),
            is_default_workspace: self.is_default_workspace,
            device_windows: self.device_windows.clone(),
            workspace_seed: None,
            startup_mode: self.startup_mode.clone(),
            run_specified_startup: false,
        }
    }

    pub fn for_new_workspace(
        &self,
        workspace_id: WorkspaceId,
        ui: nyaterm_core::WorkspaceUiState,
    ) -> Self {
        let mut startup = self.for_workspace(workspace_id);
        let mut workspace = WorkspaceRestoreState::empty(workspace_id);
        workspace.ui = ui;
        startup.workspace_restore.workspaces.push(workspace.clone());
        startup.workspace_restore.most_recent_workspace_id = Some(workspace_id);
        startup.main_window_state = None;
        startup.workspace_seed = Some(workspace);
        startup.is_default_workspace = false;
        startup
    }

    pub fn main_window_placement(&self, cx: &App) -> MainWindowPlacement {
        let displays = cx
            .displays()
            .into_iter()
            .map(|display| DisplayGeometry {
                id: display.id(),
                uuid: display.uuid().ok().map(|uuid| uuid.to_string()),
                visible_bounds: display.visible_bounds(),
            })
            .collect::<Vec<_>>();
        let primary_id = cx.primary_display().map(|display| display.id());
        resolve_main_window_placement(self.main_window_state.as_ref(), &displays, primary_id)
    }
}

fn resolve_main_window_placement(
    state: Option<&MainWindowState>,
    displays: &[DisplayGeometry],
    primary_id: Option<DisplayId>,
) -> MainWindowPlacement {
    if displays.iter().any(|display| !display.has_usable_bounds()) {
        tracing::warn!(
            category = "invalid_display_geometry",
            "ignoring unusable display geometry during window placement"
        );
    }
    if let Some(placement) = resolve_saved_window_placement(state, displays, primary_id) {
        return placement;
    }
    if state.is_some() {
        tracing::warn!(
            category = "window_restore_fallback",
            "saved window placement unavailable; using default window bounds"
        );
    }
    let default_bounds = Bounds {
        origin: point(px(0.), px(0.)),
        size: size(
            px(DEFAULT_MAIN_WINDOW_WIDTH),
            px(DEFAULT_MAIN_WINDOW_HEIGHT),
        ),
    };
    if let Some(display) = primary_usable_display(displays, primary_id)
        && let Some(bounds) = clamp_window_bounds(default_bounds, display.visible_bounds, false)
    {
        return MainWindowPlacement {
            display_id: Some(display.id),
            window_bounds: WindowBounds::Windowed(bounds),
        };
    }
    // Do not query GPUI's centering helper here: it would reuse the same invalid
    // display geometry that prevented restoration.
    tracing::warn!(
        category = "no_usable_display",
        "using fixed window bounds because no usable display is available"
    );
    MainWindowPlacement {
        display_id: None,
        window_bounds: WindowBounds::Windowed(default_bounds),
    }
}

impl DisplayGeometry {
    fn has_usable_bounds(&self) -> bool {
        valid_window_geometry(self.visible_bounds)
            && f32::from(self.visible_bounds.size.width) >= 1.
            && f32::from(self.visible_bounds.size.height) >= 1.
    }
}

fn primary_usable_display(
    displays: &[DisplayGeometry],
    primary_id: Option<DisplayId>,
) -> Option<&DisplayGeometry> {
    primary_id
        .and_then(|id| {
            displays
                .iter()
                .find(|display| display.id == id && display.has_usable_bounds())
        })
        .or_else(|| displays.iter().find(|display| display.has_usable_bounds()))
}

fn resolve_saved_window_placement(
    state: Option<&MainWindowState>,
    displays: &[DisplayGeometry],
    primary_id: Option<DisplayId>,
) -> Option<MainWindowPlacement> {
    let state = state.filter(|state| state.validate().is_ok())?;
    let saved = Bounds {
        origin: point(
            px(state.restore_bounds.x as f32),
            px(state.restore_bounds.y as f32),
        ),
        size: size(
            px(state.restore_bounds.width as f32),
            px(state.restore_bounds.height as f32),
        ),
    };

    let primary = primary_usable_display(displays, primary_id);
    let (target, preserve_origin) = if let Some(uuid) = state.display_uuid {
        let uuid = uuid.to_string();
        match displays.iter().find(|display| {
            display.has_usable_bounds() && display.uuid.as_deref() == Some(uuid.as_str())
        }) {
            Some(display) => (Some(display), true),
            None => (primary, false),
        }
    } else if let Some(display) = displays
        .iter()
        .filter(|display| display.has_usable_bounds())
        .filter_map(|display| {
            let area = intersection_area(saved, display.visible_bounds);
            (area > 0.).then_some((display, area))
        })
        .max_by(|(_, left), (_, right)| left.total_cmp(right))
        .map(|(display, _)| display)
    {
        (Some(display), true)
    } else {
        (primary, false)
    };
    let target = target?;

    let bounds = clamp_window_bounds(saved, target.visible_bounds, preserve_origin)?;
    let window_bounds = if state.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    };
    Some(MainWindowPlacement {
        display_id: Some(target.id),
        window_bounds,
    })
}

fn intersection_area(left: Bounds<Pixels>, right: Bounds<Pixels>) -> f32 {
    let x1 = f32::from(left.origin.x).max(f32::from(right.origin.x));
    let y1 = f32::from(left.origin.y).max(f32::from(right.origin.y));
    let x2 = (f32::from(left.origin.x) + f32::from(left.size.width))
        .min(f32::from(right.origin.x) + f32::from(right.size.width));
    let y2 = (f32::from(left.origin.y) + f32::from(left.size.height))
        .min(f32::from(right.origin.y) + f32::from(right.size.height));
    (x2 - x1).max(0.) * (y2 - y1).max(0.)
}

pub(super) fn clamp_window_bounds(
    saved: Bounds<Pixels>,
    visible: Bounds<Pixels>,
    preserve_origin: bool,
) -> Option<Bounds<Pixels>> {
    if !valid_window_geometry(saved) || !valid_window_geometry(visible) {
        return None;
    }
    let visible_width = f32::from(visible.size.width);
    let visible_height = f32::from(visible.size.height);
    if visible_width < 1. || visible_height < 1. {
        return None;
    }
    let width = f32::from(saved.size.width).clamp(1., visible_width);
    let height = f32::from(saved.size.height).clamp(1., visible_height);
    let visible_x = f32::from(visible.origin.x);
    let visible_y = f32::from(visible.origin.y);
    // Subtract sizes before adding the origin. (origin + extent) - extent can
    // round below origin on mixed-DPI displays, making f32::clamp panic.
    let remaining_width = (visible_width - width).max(0.);
    let remaining_height = (visible_height - height).max(0.);
    let (x, y) = if preserve_origin {
        (
            f32::from(saved.origin.x).clamp(visible_x, visible_x + remaining_width),
            f32::from(saved.origin.y).clamp(visible_y, visible_y + remaining_height),
        )
    } else {
        (
            visible_x + remaining_width / 2.,
            visible_y + remaining_height / 2.,
        )
    };
    let bounds = Bounds {
        origin: point(px(x), px(y)),
        size: size(px(width), px(height)),
    };
    valid_window_geometry(bounds).then_some(bounds)
}

fn valid_window_geometry(bounds: Bounds<Pixels>) -> bool {
    let x = f32::from(bounds.origin.x);
    let y = f32::from(bounds.origin.y);
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    [x, y, width, height, x + width, y + height]
        .into_iter()
        .all(f32::is_finite)
        && width > 0.
        && height > 0.
}

pub(super) const MAIN_WINDOW_STATE_SAVE_DEBOUNCE: std::time::Duration =
    std::time::Duration::from_millis(100);

#[derive(Default)]
pub(super) struct MainWindowStateController {
    latest: Option<MainWindowState>,
    latest_generation: u64,
    persisted_generation: u64,
    timer_armed: bool,
}

impl MainWindowStateController {
    pub(super) fn record(&mut self, state: MainWindowState) -> u64 {
        if self.latest.as_ref() == Some(&state) {
            return self.latest_generation;
        }
        self.latest_generation = self.latest_generation.saturating_add(1);
        self.latest = Some(state);
        self.latest_generation
    }

    pub(super) fn arm_timer(&mut self) -> bool {
        if self.timer_armed || !self.is_dirty() {
            return false;
        }
        self.timer_armed = true;
        true
    }

    pub(super) fn take_debounced_save(&mut self) -> Option<(u64, MainWindowState)> {
        self.timer_armed = false;
        self.latest
            .clone()
            .map(|state| (self.latest_generation, state))
            .filter(|(generation, _)| *generation > self.persisted_generation)
    }

    pub(super) fn complete_save(&mut self, generation: u64, succeeded: bool) {
        if succeeded {
            self.persisted_generation = self.persisted_generation.max(generation);
        }
    }

    pub(super) fn latest_for_shutdown(&self) -> Option<MainWindowState> {
        self.latest.clone()
    }

    fn is_dirty(&self) -> bool {
        self.latest.is_some() && self.latest_generation > self.persisted_generation
    }
}

pub(super) fn capture_main_window_state(
    window: &gpui::Window,
    cx: &gpui::App,
) -> Option<MainWindowState> {
    let display_uuid = window.display(cx).and_then(|display| display.uuid().ok());
    main_window_state_from_bounds(window.inner_window_bounds(), display_uuid)
}

fn main_window_state_from_bounds(
    bounds: WindowBounds,
    display_uuid: Option<uuid::Uuid>,
) -> Option<MainWindowState> {
    let (bounds, maximized) = match bounds {
        WindowBounds::Windowed(bounds) => (bounds, false),
        WindowBounds::Maximized(bounds) => (bounds, true),
        WindowBounds::Fullscreen(bounds) => (bounds, false),
    };
    // Validate before float-to-integer casts can turn NaN into zero or saturate
    // infinity, otherwise an invalid platform snapshot can look persistable.
    if !valid_window_geometry(bounds) {
        return None;
    }
    let state = MainWindowState::new(
        display_uuid,
        nyaterm_core::MainWindowBounds {
            x: f32::from(bounds.origin.x).round() as i32,
            y: f32::from(bounds.origin.y).round() as i32,
            width: f32::from(bounds.size.width).round() as i32,
            height: f32::from(bounds.size.height).round() as i32,
        },
        maximized,
    );
    state.validate().is_ok().then_some(state)
}

#[cfg(test)]
mod tests {
    use gpui::{Bounds, DisplayId, WindowBounds, point, px, size};
    use nyaterm_core::{
        DeviceWindowManifest, MainWindowBounds, MainWindowState, WorkspaceId,
        WorkspaceRestoreManifest, WorkspaceRestoreState, WorkspaceUiState,
    };

    use super::{
        AppShellStartup, DisplayGeometry, MainWindowStateController, clamp_window_bounds,
        intersection_area, main_window_state_from_bounds, resolve_main_window_placement,
        resolve_saved_window_placement,
    };

    fn display(id: u64, x: f32, y: f32, width: f32, height: f32) -> DisplayGeometry {
        DisplayGeometry {
            id: DisplayId::new(id),
            uuid: Some(format!("display-{id}")),
            visible_bounds: Bounds {
                origin: point(px(x), px(y)),
                size: size(px(width), px(height)),
            },
        }
    }

    #[test]
    fn explicit_connection_activation_takes_precedence_over_the_startup_list() {
        use nyaterm_core::activation::{
            ActivationAction, ExternalConnectionRequest, ParsedActivationRequest,
        };
        let mut startup = AppShellStartup::prepare_failed("test".into());
        startup.startup_mode = nyaterm_core::models::startup::StartupMode::Specified;
        let mut request = ParsedActivationRequest {
            request_id: [0; 16],
            actions: vec![Ok(ActivationAction::Activate)],
            open_behavior: Default::default(),
        };
        assert!(startup.allows_specified_startup(&request));
        request.actions.push(Ok(ActivationAction::Connect(
            ExternalConnectionRequest::Local {
                shell: None,
                cwd: None,
            },
        )));
        assert!(!startup.allows_specified_startup(&request));
    }

    #[test]
    fn startup_modes_choose_one_recent_window_or_all_saved_workspaces() {
        use nyaterm_core::models::startup::StartupMode;
        let mut startup = AppShellStartup::prepare_failed("test".into());
        let first = startup.workspace_id;
        let second = WorkspaceId::new();
        startup
            .workspace_restore
            .workspaces
            .push(WorkspaceRestoreState::empty(second));
        startup.device_windows.most_recent_workspace_id = Some(second);
        startup.is_default_workspace = false;
        for mode in [StartupMode::None, StartupMode::Specified] {
            startup.startup_mode = mode;
            assert_eq!(startup.restored_workspace_ids(), [second]);
            assert!(!startup.for_workspace(second).run_specified_startup);
        }
        startup.startup_mode = StartupMode::LastSession;
        assert_eq!(startup.restored_workspace_ids(), [first, second]);
    }

    #[test]
    fn new_workspace_seed_inherits_layout_without_sessions_or_window_geometry() {
        let source_id = WorkspaceId::new();
        let target_id = WorkspaceId::new();
        let source = WorkspaceRestoreState::empty(source_id);
        let startup = AppShellStartup {
            store_runtime: None,
            pending_bootstrap: None,
            recovery: None,
            main_window_state: Some(MainWindowState::new(
                None,
                MainWindowBounds {
                    x: 40,
                    y: 60,
                    width: 1280,
                    height: 800,
                },
                false,
            )),
            workspace_id: source_id,
            workspace_restore: WorkspaceRestoreManifest::single(source),
            is_default_workspace: false,
            device_windows: DeviceWindowManifest::empty(),
            workspace_seed: None,
            startup_mode: Default::default(),
            run_specified_startup: false,
        };
        let ui = WorkspaceUiState {
            left_panel_width: 360,
            right_panel_width: 420,
            bottom_panel_mode: "command_send".to_string(),
            ..WorkspaceUiState::default()
        };

        let opened = startup.for_new_workspace(target_id, ui.clone());
        let seed = opened.workspace_seed.as_ref().expect("workspace seed");

        assert_eq!(seed.id, target_id);
        assert_eq!(seed.ui, ui);
        assert!(seed.sessions.open_tabs.is_empty());
        assert!(seed.sessions.terminal_window_layout.is_none());
        assert!(seed.sessions.workspace_pane_layout.is_none());
        assert!(opened.main_window_state.is_none());
    }

    #[test]
    fn clamp_preserves_visible_negative_monitor_coordinates() {
        let saved = Bounds {
            origin: point(px(-1400.), px(100.)),
            size: size(px(1200.), px(800.)),
        };
        let visible = display(1, -1920., 0., 1920., 1080.).visible_bounds;
        assert_eq!(clamp_window_bounds(saved, visible, true), Some(saved));
    }

    #[test]
    fn clamp_shrinks_and_moves_offscreen_bounds_into_visible_area() {
        let saved = Bounds {
            origin: point(px(2200.), px(900.)),
            size: size(px(2400.), px(1400.)),
        };
        let visible = display(1, 0., 0., 1920., 1040.).visible_bounds;
        assert_eq!(
            clamp_window_bounds(saved, visible, true),
            Some(Bounds {
                origin: point(px(0.), px(0.)),
                size: size(px(1920.), px(1040.)),
            })
        );
    }

    #[test]
    fn missing_display_fallback_centers_the_saved_size() {
        let saved = Bounds {
            origin: point(px(2400.), px(100.)),
            size: size(px(1200.), px(800.)),
        };
        let visible = display(1, 0., 0., 1920., 1040.).visible_bounds;
        assert_eq!(
            clamp_window_bounds(saved, visible, false).unwrap().origin,
            point(px(360.), px(120.))
        );
    }

    #[test]
    fn full_size_windows_restore_at_fractional_work_area_origins_without_panicking() {
        let saved = Bounds::new(point(px(2100.), px(100.)), size(px(4000.), px(3000.)));
        for visible in [
            display(1, 1920.4, 1920.4, 1920., 1920.),
            display(1, 1920. / 1.5, 0., 2560. / 1.5, 1440. / 1.5),
            display(1, 1920. / 1.75, 0., 2880. / 1.75, 1800. / 1.75),
            display(1, -1920.4, -1080.4, 1920., 1080.),
        ] {
            for preserve_origin in [true, false] {
                let restored =
                    clamp_window_bounds(saved, visible.visible_bounds, preserve_origin).unwrap();
                assert_eq!(restored, visible.visible_bounds);
                // Equality, not just oversize windows, must also be safe.
                assert_eq!(
                    clamp_window_bounds(restored, visible.visible_bounds, preserve_origin),
                    Some(restored)
                );
            }
        }
    }

    #[test]
    fn invalid_geometry_is_rejected_before_clamping_or_persisting() {
        let valid = display(1, 0., 0., 1920., 1080.).visible_bounds;
        for invalid in [
            display(1, f32::NAN, 0., 800., 600.),
            display(1, 0., f32::INFINITY, 800., 600.),
            display(1, f32::NEG_INFINITY, 0., 800., 600.),
            display(1, 0., 0., f32::NAN, 600.),
            display(1, 0., 0., 800., f32::INFINITY),
            display(1, 0., 0., 0., 600.),
            display(1, 0., 0., 800., -1.),
            display(1, f32::MAX, 0., f32::MAX, 600.),
        ] {
            for preserve_origin in [true, false] {
                assert!(
                    clamp_window_bounds(valid, invalid.visible_bounds, preserve_origin).is_none()
                );
                assert!(
                    clamp_window_bounds(invalid.visible_bounds, valid, preserve_origin).is_none()
                );
            }
            for bounds in [
                WindowBounds::Windowed(invalid.visible_bounds),
                WindowBounds::Maximized(invalid.visible_bounds),
                WindowBounds::Fullscreen(invalid.visible_bounds),
            ] {
                assert!(main_window_state_from_bounds(bounds, None).is_none());
            }
        }
        let subpixel_display = display(1, 0., 0., 0.5, 600.);
        assert!(clamp_window_bounds(valid, subpixel_display.visible_bounds, true).is_none());
    }

    #[test]
    fn mixed_dpi_restore_preserves_maximization_and_can_be_saved_and_restored_again() {
        let uuid = uuid::Uuid::from_u128(1);
        let mut monitor = display(1, 1920. / 1.5, 0., 2560. / 1.5, 1440. / 1.5);
        monitor.uuid = Some(uuid.to_string());
        for display_uuid in [Some(uuid), None] {
            for maximized in [true, false] {
                let state = MainWindowState::new(
                    display_uuid,
                    MainWindowBounds {
                        x: 1300,
                        y: 100,
                        width: 1800,
                        height: 900,
                    },
                    maximized,
                );
                let placement = resolve_main_window_placement(
                    Some(&state),
                    std::slice::from_ref(&monitor),
                    Some(monitor.id),
                );
                assert_eq!(placement.display_id, Some(monitor.id));
                assert_eq!(
                    matches!(placement.window_bounds, WindowBounds::Maximized(_)),
                    maximized
                );
                assert_eq!(
                    placement.window_bounds.get_bounds(),
                    Bounds::new(point(px(1280.), px(60.)), size(px(2560. / 1.5), px(900.)),)
                );
                let captured =
                    main_window_state_from_bounds(placement.window_bounds, Some(uuid)).unwrap();
                assert!(captured.validate().is_ok());
                let next = resolve_main_window_placement(
                    Some(&captured),
                    std::slice::from_ref(&monitor),
                    Some(monitor.id),
                );
                assert_eq!(next.window_bounds, placement.window_bounds);
            }
        }
    }

    #[test]
    fn unusable_saved_display_falls_back_to_a_usable_display_and_centers() {
        let uuid = uuid::Uuid::from_u128(1);
        let mut invalid = display(1, f32::NAN, 0., 1920., 1080.);
        invalid.uuid = Some(uuid.to_string());
        let valid = display(2, -1920., 0., 1920., 1080.);
        let state = MainWindowState::new(
            Some(uuid),
            MainWindowBounds {
                x: 2200,
                y: 100,
                width: 1200,
                height: 800,
            },
            true,
        );
        let placement =
            resolve_main_window_placement(Some(&state), &[invalid, valid], Some(DisplayId::new(1)));
        assert_eq!(placement.display_id, Some(DisplayId::new(2)));
        assert_eq!(
            placement.window_bounds,
            WindowBounds::Maximized(Bounds::new(
                point(px(-1560.), px(140.)),
                size(px(1200.), px(800.)),
            ))
        );
    }

    #[test]
    fn invalid_saved_state_uses_a_default_window_fitted_to_the_usable_display() {
        let state = MainWindowState::new(
            None,
            MainWindowBounds {
                x: 0,
                y: 0,
                width: 0,
                height: 800,
            },
            true,
        );
        let displays = [
            display(1, f32::NAN, 0., 1920., 1080.),
            display(2, -960.4, 10.5, 960., 600.),
        ];
        for state in [Some(&state), None] {
            let placement =
                resolve_main_window_placement(state, &displays, Some(DisplayId::new(1)));
            assert_eq!(placement.display_id, Some(DisplayId::new(2)));
            assert_eq!(
                placement.window_bounds,
                WindowBounds::Windowed(displays[1].visible_bounds)
            );
        }
    }

    #[test]
    fn missing_or_invalid_displays_use_finite_default_bounds_without_a_display_id() {
        let state = MainWindowState::new(
            None,
            MainWindowBounds {
                x: 0,
                y: 0,
                width: 1200,
                height: 800,
            },
            true,
        );
        for displays in [
            vec![],
            vec![display(1, f32::NAN, 0., 1920., 1080.)],
            vec![display(1, 0., 0., 0.5, 1080.)],
        ] {
            for state in [Some(&state), None] {
                let placement =
                    resolve_main_window_placement(state, &displays, Some(DisplayId::new(1)));
                assert_eq!(placement.display_id, None);
                assert_eq!(
                    placement.window_bounds,
                    WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(1280.), px(800.)),
                    ))
                );
            }
        }
    }

    #[test]
    fn intersection_area_selects_the_monitor_containing_most_of_the_window() {
        let saved = Bounds {
            origin: point(px(1700.), px(100.)),
            size: size(px(800.), px(600.)),
        };
        let first = display(1, 0., 0., 1920., 1080.);
        let second = display(2, 1920., 0., 1920., 1080.);
        assert!(
            intersection_area(saved, second.visible_bounds)
                > intersection_area(saved, first.visible_bounds)
        );
    }

    #[test]
    fn state_shape_supports_maximized_restore_bounds() {
        let state = MainWindowState::new(
            None,
            MainWindowBounds {
                x: 40,
                y: 60,
                width: 1280,
                height: 800,
            },
            true,
        );
        let bounds = Bounds {
            origin: point(
                px(state.restore_bounds.x as f32),
                px(state.restore_bounds.y as f32),
            ),
            size: size(
                px(state.restore_bounds.width as f32),
                px(state.restore_bounds.height as f32),
            ),
        };
        assert!(matches!(
            WindowBounds::Maximized(bounds),
            WindowBounds::Maximized(_)
        ));
    }

    #[test]
    fn saved_display_uuid_restores_on_that_display_and_preserves_maximized() {
        let uuid = uuid::Uuid::parse_str("12345678-1234-5678-1234-567812345678").expect("uuid");
        let primary = display(1, 0., 0., 1920., 1080.);
        let mut secondary = display(2, 1920., 0., 1920., 1080.);
        secondary.uuid = Some(uuid.to_string());
        let state = MainWindowState::new(
            Some(uuid),
            MainWindowBounds {
                x: 2100,
                y: 120,
                width: 1200,
                height: 800,
            },
            true,
        );

        let placement = resolve_saved_window_placement(
            Some(&state),
            &[primary, secondary],
            Some(DisplayId::new(1)),
        )
        .expect("placement");

        assert_eq!(placement.display_id, Some(DisplayId::new(2)));
        assert!(matches!(
            placement.window_bounds,
            WindowBounds::Maximized(_)
        ));
        assert_eq!(
            placement.window_bounds.get_bounds().origin,
            point(px(2100.), px(120.))
        );
    }

    #[test]
    fn removed_saved_display_centers_restore_bounds_on_primary() {
        let missing = uuid::Uuid::parse_str("12345678-1234-5678-1234-567812345678").expect("uuid");
        let primary = display(1, 0., 0., 1920., 1040.);
        let state = MainWindowState::new(
            Some(missing),
            MainWindowBounds {
                x: 2200,
                y: 50,
                width: 1200,
                height: 800,
            },
            false,
        );

        let placement =
            resolve_saved_window_placement(Some(&state), &[primary], Some(DisplayId::new(1)))
                .expect("placement");

        assert_eq!(placement.display_id, Some(DisplayId::new(1)));
        assert_eq!(
            placement.window_bounds.get_bounds().origin,
            point(px(360.), px(120.))
        );
    }

    #[test]
    fn controller_coalesces_changes_and_stale_completion_keeps_newer_state_dirty() {
        let first = MainWindowState::new(
            None,
            MainWindowBounds {
                x: 0,
                y: 0,
                width: 1000,
                height: 700,
            },
            false,
        );
        let second = MainWindowState::new(
            None,
            MainWindowBounds {
                x: 40,
                y: 60,
                width: 1200,
                height: 800,
            },
            false,
        );
        let mut controller = MainWindowStateController::default();
        let first_generation = controller.record(first);
        assert!(controller.arm_timer());
        assert!(!controller.arm_timer());
        let second_generation = controller.record(second.clone());
        let (saved_generation, saved) = controller.take_debounced_save().expect("save");
        assert_eq!(saved_generation, second_generation);
        assert_eq!(saved, second);

        let third = MainWindowState::new(
            None,
            MainWindowBounds {
                x: 80,
                y: 90,
                width: 1200,
                height: 800,
            },
            false,
        );
        controller.record(third);
        controller.complete_save(first_generation, true);
        assert!(controller.arm_timer());
    }

    #[test]
    fn fullscreen_is_saved_as_windowed_restore_bounds() {
        let bounds = Bounds {
            origin: point(px(40.), px(60.)),
            size: size(px(1280.), px(800.)),
        };
        let fullscreen = main_window_state_from_bounds(WindowBounds::Fullscreen(bounds), None)
            .expect("fullscreen restore state");
        let maximized = main_window_state_from_bounds(WindowBounds::Maximized(bounds), None)
            .expect("maximized restore state");

        assert!(!fullscreen.maximized);
        assert!(maximized.maximized);
        assert_eq!(fullscreen.restore_bounds.x, 40);
        assert_eq!(fullscreen.restore_bounds.height, 800);
    }
    #[test]
    fn directory_recovery_context_survives_window_creation_without_a_store() {
        let context = nyaterm_core::data_directory::DataDirectoryRecovery {
            configured: std::path::PathBuf::from("/missing"),
            default_dir: std::path::PathBuf::from("/default"),
            pending: None,
            can_select: true,
            can_rebuild: false,
            code: "recovery_required".into(),
            message: "unavailable".into(),
        };
        let startup = super::AppShellStartup::prepare_data_directory_failed(context);
        let window = startup.for_workspace(startup.workspace_id());
        assert!(window.shared_store_runtime().is_none());
        let recovery = window.recovery.unwrap();
        assert_eq!(recovery.category, "data_directory");
        assert_eq!(
            recovery.data_directory.unwrap().configured,
            std::path::PathBuf::from("/missing")
        );
    }
}
