use super::inputs::FileManagerPaneInputs;
use super::pane::{BrowserPaneState, PaneEndpoint, PaneId, PaneNavigationSnapshot};
use crate::features::NyaTermApp;
use gpui::{Context, Entity, EventEmitter, FocusHandle, Focusable, Subscription, WeakEntity};
use nyaterm_core::FileManagerPaneSide;
use nyaterm_files::sftp::{RemoteFilePath, SftpFileEntry};

pub(in crate::features) struct FileManagerSeed {
    pub left: PaneEndpoint,
    pub left_path: Option<RemoteFilePath>,
    pub right: PaneEndpoint,
    pub right_path: Option<RemoteFilePath>,
}

/// Derived queue rows and viewport; transfer jobs remain owned by the app.
pub(super) struct FileManagerQueuePresentation {
    pub rows: Vec<nyaterm_file_browser_gpui::queue::QueueRow>,
    pub visible: Vec<usize>,
    pub positions: std::collections::HashMap<String, usize>,
    pub scroll: gpui::ListState,
    pub dirty: bool,
    pub active_count: usize,
    pub failed_count: usize,
    pub completed_count: usize,
}

impl Default for FileManagerQueuePresentation {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            visible: Vec::new(),
            positions: Default::default(),
            scroll: gpui::ListState::new(0, gpui::ListAlignment::Top, gpui::px(100.)),
            dirty: true,
            active_count: 0,
            failed_count: 0,
            completed_count: 0,
        }
    }
}

pub(in crate::features) struct FileManagerWorkspace {
    pub(in crate::features) app: WeakEntity<NyaTermApp>,
    pub id: String,
    pub(in crate::features) left: BrowserPaneState,
    pub(in crate::features) right: BrowserPaneState,
    pub active: PaneId,
    pub split_percent: u8,
    pub queue_expanded: bool,
    pub(super) queue_presentation: FileManagerQueuePresentation,
    pub(super) ui_metrics: nyaterm_ui::sizing::UiMetrics,
    pub queue_height: f32,
    pub queue_filter: FileManagerQueueFilter,
    pub show_all_jobs: bool,
    pub single_pane: bool,
    pub dragging_split: bool,
    pub(super) focus_pending: bool,
    pub(in crate::features) focus: FocusHandle,
    _app_observation: Subscription,
    pub(super) pane_inputs: [FileManagerPaneInputs; 2],
    pub(super) input_subscriptions: Vec<Subscription>,
    pub(super) bounds: Option<gpui::Bounds<gpui::Pixels>>,
    pub(super) pane_bounds: [Option<gpui::Bounds<gpui::Pixels>>; 2],
    pub(super) column_resize: Option<(
        PaneId,
        nyaterm_files::file_browser::listing::FileBrowserSortColumn,
        f32,
        crate::models::TransferBrowserColumnWidths,
    )>,
    pub(super) queue_resize: Option<(f32, f32)>,
}

pub(in crate::features) use nyaterm_file_browser_gpui::queue::FileManagerQueueFilter;

pub(in crate::features) struct FileManagerListResult {
    pub pane: PaneId,
    pub generation: u64,
    pub endpoint: PaneEndpoint,
    pub path: RemoteFilePath,
    pub snapshot: PaneNavigationSnapshot,
    pub result: Result<Vec<SftpFileEntry>, String>,
}

impl FileManagerWorkspace {
    pub(in crate::features) fn new(
        app: Entity<NyaTermApp>,
        id: String,
        seed: FileManagerSeed,
        cx: &mut Context<Self>,
    ) -> Self {
        let observation =
            cx.observe(&app, |this, app, cx| {
                this.update_ui_metrics(app.read(cx).effective_ui_metrics());
                this.queue_presentation.dirty = true;
                for pane in [&mut this.left, &mut this.right] {
                    if pane.completion.source.as_ref().is_some_and(
                        |(endpoint, access, generation)| {
                            endpoint != &pane.endpoint
                                || *generation != pane.generation
                                || !pane.path_editing
                                || endpoint
                                    .session_id()
                                    .is_some_and(|id| app.read(cx).session.is_disconnected(id))
                                || *access
                                    != endpoint
                                        .session_id()
                                        .and_then(|id| app.read(cx).file_access_generation(id))
                        },
                    ) {
                        pane.completion.reset();
                    }
                    if let Some(super::pane::PanePathMenu::Children {
                        access_generation, ..
                    }) = &pane.path_menu
                        && *access_generation
                            != pane
                                .endpoint
                                .session_id()
                                .and_then(|id| app.read(cx).file_access_generation(id))
                    {
                        pane.path_menu = None;
                    }
                }
                let can_bind = [&this.left, &this.right].into_iter().any(|pane| {
                    if let PaneEndpoint::OfflineConnection(id) = &pane.endpoint {
                        app.read(cx)
                            .session_id_for_connection(id)
                            .is_some_and(|session| !app.read(cx).session.is_disconnected(&session))
                    } else {
                        false
                    }
                });
                if can_bind {
                    let app = app.downgrade();
                    cx.defer(move |cx| {
                        let _ = app.update(cx, |app, cx| app.bind_file_manager_sources(cx));
                    });
                }
                cx.notify();
            });
        let mut workspace = Self {
            app: app.downgrade(),
            id,
            left: BrowserPaneState::new(seed.left, cx.focus_handle()),
            right: BrowserPaneState::new(seed.right, cx.focus_handle()),
            active: PaneId::Left,
            split_percent: 50,
            queue_expanded: false,
            queue_presentation: FileManagerQueuePresentation::default(),
            ui_metrics: Default::default(),
            queue_height: 160.,
            queue_filter: FileManagerQueueFilter::All,
            show_all_jobs: false,
            single_pane: false,
            dragging_split: false,
            focus_pending: false,
            focus: cx.focus_handle(),
            _app_observation: observation,
            pane_inputs: [
                FileManagerPaneInputs::new(cx),
                FileManagerPaneInputs::new(cx),
            ],
            input_subscriptions: Vec::new(),
            bounds: None,
            pane_bounds: [None, None],
            column_resize: None,
            queue_resize: None,
        };
        if let Some(path) = seed.left_path {
            workspace.left.path = path;
            workspace.left.home_dir_pending = false;
        }
        if let Some(path) = seed.right_path {
            workspace.right.path = path;
            workspace.right.home_dir_pending = false;
        }
        workspace.install_input_subscriptions(cx);
        workspace
    }

    pub(super) fn update_ui_metrics(&mut self, metrics: nyaterm_ui::sizing::UiMetrics) {
        if self.ui_metrics == metrics {
            return;
        }
        for pane in [&self.left, &self.right] {
            let old_height = self.ui_metrics.file_row_height()
                + self.ui_metrics.choose(pane.row_height as f32 - 30., 0.);
            let next_height =
                metrics.file_row_height() + metrics.choose(pane.row_height as f32 - 30., 0.);
            let scroll = pane.list_scroll.0.borrow().base_handle.clone();
            let offset = scroll.offset();
            scroll.set_offset(gpui::point(offset.x, offset.y * (next_height / old_height)));
            pane.list_scroll.0.borrow_mut().last_item_size = None;
        }
        self.queue_presentation.scroll.remeasure();
        self.ui_metrics = metrics;
    }

    pub(in crate::features) fn rebind_app(
        &mut self,
        app: Entity<NyaTermApp>,
        cx: &mut Context<Self>,
    ) {
        self.app = app.downgrade();
        self._app_observation = cx.observe(&app, |this, app, cx| {
            this.update_ui_metrics(app.read(cx).effective_ui_metrics());
            cx.notify();
        });
        self.left.generation = self.left.generation.wrapping_add(1);
        self.right.generation = self.right.generation.wrapping_add(1);
        self.left.loading = false;
        self.right.loading = false;
        self.left.path_menu = None;
        self.right.path_menu = None;
        cx.notify();
    }

    pub(in crate::features) fn pane(&self, id: PaneId) -> &BrowserPaneState {
        match id {
            PaneId::Left => &self.left,
            PaneId::Right => &self.right,
        }
    }

    pub(in crate::features) fn pane_mut(&mut self, id: PaneId) -> &mut BrowserPaneState {
        match id {
            PaneId::Left => &mut self.left,
            PaneId::Right => &mut self.right,
        }
    }

    pub(in crate::features) fn active_pane(&self) -> &BrowserPaneState {
        self.pane(self.active)
    }

    #[cfg(test)]
    pub(in crate::features) fn set_active(&mut self, id: PaneId) {
        self.active = id;
    }

    pub(in crate::features) fn swap_panes(&mut self) {
        let generation = self
            .left
            .generation
            .max(self.right.generation)
            .wrapping_add(1);
        std::mem::swap(&mut self.left, &mut self.right);
        self.left.generation = generation;
        self.right.generation = generation;
        self.left.loading = false;
        self.right.loading = false;
        self.left.path_menu = None;
        self.right.path_menu = None;
        self.left.path_editing = false;
        self.left.completion.reset();
        self.right.path_editing = false;
        self.right.completion.reset();
        self.active = self.active.other();
    }

    pub(in crate::features) fn pane_ids_for_session(&self, session_id: &str) -> Vec<PaneId> {
        [PaneId::Left, PaneId::Right]
            .into_iter()
            .filter(|id| self.pane(*id).endpoint.session_id() == Some(session_id))
            .collect()
    }

    pub(in crate::features) fn references_session(&self, session_id: &str) -> bool {
        self.left.endpoint.session_id() == Some(session_id)
            || self.right.endpoint.session_id() == Some(session_id)
    }

    pub(in crate::features) fn replace_session_id(&mut self, old_id: &str, new_id: &str) {
        self.left.replace_session_id(old_id, new_id);
        self.right.replace_session_id(old_id, new_id);
    }

    pub(in crate::features) fn restore_settings(
        &mut self,
        settings: &nyaterm_core::FileManagerUiSettings,
    ) {
        if !settings.remember_layout {
            return;
        }
        self.split_percent = settings.split_percent.clamp(20, 80);
        self.active = match settings.active_pane {
            FileManagerPaneSide::Left => PaneId::Left,
            FileManagerPaneSide::Right => PaneId::Right,
        };
        self.queue_expanded = settings.queue_expanded;
        self.queue_height = settings.queue_height.clamp(80, 600) as f32;
        self.left.restore_view_settings(&settings.left_view);
        self.right.restore_view_settings(&settings.right_view);
    }

    pub(in crate::features) fn apply_list_result(
        &mut self,
        result: FileManagerListResult,
        show_hidden: bool,
    ) -> bool {
        let FileManagerListResult {
            pane,
            generation,
            endpoint,
            path,
            snapshot,
            result,
        } = result;
        let pane = self.pane_mut(pane);
        match result {
            Ok(entries) => pane.apply_listing(generation, &endpoint, &path, entries, show_hidden),
            Err(error) => pane.apply_error(generation, &endpoint, snapshot, error),
        }
    }

    pub(in crate::features) fn mark_disconnected(&mut self, session_id: &str, disconnected: bool) {
        for pane in [&mut self.left, &mut self.right] {
            if pane.endpoint.session_id() == Some(session_id) {
                pane.disconnected = disconnected;
                if disconnected {
                    pane.loading = false;
                    pane.waiting_for_backend = false;
                }
            }
        }
    }

    /// Show or clear the connecting hint on a session's unlisted panes.
    ///
    /// A pane that already listed something keeps its content: the hint only
    /// stands in for the empty directory of a pane that never loaded.
    pub(in crate::features) fn mark_waiting_for_backend(
        &mut self,
        session_id: &str,
        waiting: bool,
    ) {
        for pane in [&mut self.left, &mut self.right] {
            if pane.endpoint.session_id() == Some(session_id) {
                pane.waiting_for_backend = waiting && pane.needs_initial_listing();
            }
        }
    }
}

impl Focusable for FileManagerWorkspace {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EventEmitter<()> for FileManagerWorkspace {}
