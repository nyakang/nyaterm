pub mod actions;
mod drag;
pub mod interaction;
pub mod menus;
mod view;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::{Context, Entity, FocusHandle, IntoElement, Render, Rgba, Window};
use nyaterm_core::SavedConnection;
use nyaterm_ui::NyaInputState;

use crate::panel::actions::{
    ConnectionMenuProvider, ConnectionPanelAction, ConnectionPanelHandler,
};
use nyaterm_core::connection_list::{
    ConnectionGroupEditorMode, ConnectionGroupEditorState, ConnectionSortMode,
};
use nyaterm_core::connection_list::{ConnectionImportReportView, ConnectionListRowsKey};
use nyaterm_ui::ThemePalette;

use crate::panel::interaction::{ConnectionDragKind, ConnectionDropPosition, ConnectionDropTarget};
use nyaterm_core::connection_list::ConnectionListRow;

/// Colours the list needs that are not on the palette itself.
///
/// Both are wallpaper-dependent, so they cannot be derived from the palette
/// alone and have to be resolved where the shell settings live.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConnectionChrome {
    pub metrics: nyaterm_ui::sizing::UiMetrics,
    pub palette: ThemePalette,
    pub transparent_surface: Rgba,
    pub transparent_section_header: Rgba,
    pub panel_width: f32,
}

/// What has to differ before the panel is worth rebuilding.
///
/// Most of it is already maintained: `ConnectionListRowsKey` has keyed the
/// flat-row cache for a long time and is complete by construction, because the
/// catalog keeps its vectors private behind two mutators that both bump.
///
/// The rest is what that key never covered, because it keys the *row list* and
/// these change *row content*: which rows are selected, which one the arrow keys
/// are on, which folder is hovered, and where a drag is currently pointing. None
/// of them gets a counter. The two collections carry their own signal in their
/// representation (see the `PartialEq` impl below) and the rest are small enough
/// to compare as values, so no mutator anywhere has to remember to mark them.
///
/// **This is a safety net for a flush that runs, not a replacement for the
/// boundaries.** A boundary that is never reached never compares anything, so a
/// missed boundary is still a stale panel. The freshness tests drive the
/// boundaries rather than trusting this.
#[derive(Clone, Debug)]
pub struct ConnectionListKey {
    pub current_connection: Option<String>,
    pub dependency_revisions: (u64, u64),
    rename: Option<(gpui::EntityId, bool)>,
    toolbar_layout: nyaterm_core::models::settings::action_layout::ActionLayout,
    rows: ConnectionListRowsKey,
    selection: Arc<HashSet<String>>,
    keyboard_active: Option<String>,
    hovered_group: Option<String>,
    drop_target: Option<ConnectionDropTarget>,
    search_expanded: bool,
    import_report: Option<ConnectionImportReportView>,
    chrome: ConnectionChrome,
}

impl ConnectionListKey {
    pub fn with_rename(mut self, rename: Option<&ConnectionRenameField>) -> Self {
        self.rename = rename.map(|edit| (edit.field.entity_id(), edit.invalid));
        self
    }

    pub fn with_toolbar_layout(
        mut self,
        layout: nyaterm_core::models::settings::action_layout::ActionLayout,
    ) -> Self {
        self.toolbar_layout = layout;
        self
    }
    pub fn toolbar_layout(&self) -> &nyaterm_core::models::settings::action_layout::ActionLayout {
        &self.toolbar_layout
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        rows: ConnectionListRowsKey,
        selection: Arc<HashSet<String>>,
        keyboard_active: Option<String>,
        hovered_group: Option<String>,
        drop_target: Option<ConnectionDropTarget>,
        search_expanded: bool,
        import_report: Option<ConnectionImportReportView>,
        chrome: ConnectionChrome,
    ) -> Self {
        Self {
            current_connection: None,
            dependency_revisions: (0, 0),
            rename: None,
            toolbar_layout: Default::default(),
            rows,
            selection,
            keyboard_active,
            hovered_group,
            drop_target,
            search_expanded,
            import_report,
            chrome,
        }
    }

    pub fn chrome(&self) -> ConnectionChrome {
        self.chrome
    }
}

impl PartialEq for ConnectionListKey {
    fn eq(&self, other: &Self) -> bool {
        // `selection` compares by pointer, not contents. Every write goes through
        // `Arc::make_mut` or replaces the whole set, and the live snapshot always
        // holds a clone, so a mutation cannot leave the pointer alone. That makes
        // this O(1) and, more to the point, impossible for a new mutator to get
        // wrong -- there is no counter to forget. A pointer that moved without the
        // contents changing costs one redundant rebuild, which is the safe direction
        // to be wrong in.
        Arc::ptr_eq(&self.selection, &other.selection)
            && self.current_connection == other.current_connection
            && self.dependency_revisions == other.dependency_revisions
            && self.rename == other.rename
            && self.toolbar_layout == other.toolbar_layout
            && self.rows == other.rows
            && self.keyboard_active == other.keyboard_active
            && self.hovered_group == other.hovered_group
            && self.drop_target == other.drop_target
            && self.search_expanded == other.search_expanded
            && self.import_report == other.import_report
            && self.chrome == other.chrome
    }
}

#[derive(Clone)]
pub struct ConnectionRenameField {
    pub id: String,
    pub field: Entity<NyaInputState>,
    pub invalid: bool,
}

/// Everything the panel draws from: data, never elements.
///
/// The list is virtualised, so this deliberately stops at what a row is built
/// *from*. Prebuilding rows here would materialise the whole catalog in order to
/// draw the twenty rows actually on screen.
pub struct ConnectionListSnapshot {
    pub warnings: HashMap<String, String>,
    pub custom_icons: Arc<HashMap<String, Arc<gpui::RenderImage>>>,
    pub key: ConnectionListKey,
    pub chrome: ConnectionChrome,
    pub rows: Arc<[ConnectionListRow]>,
    pub widest_row: Option<usize>,
    /// Keyed, because the row builder used to reach for `connection_by_id`, which
    /// scans the catalog. Twenty visible rows meant twenty scans per frame.
    pub connections_by_id: Arc<HashMap<String, SavedConnection>>,
    pub selection: Arc<HashSet<String>>,
    pub expanded_groups: Arc<HashSet<String>>,
    pub keyboard_active: Option<String>,
    pub hovered_group: Option<String>,
    pub drop_target: Option<ConnectionDropTarget>,
    pub rename: Option<ConnectionRenameField>,
    pub group_editor: Option<ConnectionGroupEditorState>,
    pub group_editor_field: Option<Entity<NyaInputState>>,
    pub search_field: Entity<NyaInputState>,
    #[cfg_attr(not(test), allow(dead_code))]
    pub search_is_empty: bool,
    pub search_expanded: bool,
    pub sort_mode: ConnectionSortMode,
    pub store_is_empty: bool,
    pub tree_nodes: Vec<nyaterm_core::connection_tree::Node>,
    /// Outcome of the last import, shown as an inline banner above the list.
    pub import_report: Option<ConnectionImportReportView>,
}

impl ConnectionListSnapshot {
    pub fn connection(&self, connection_id: &str) -> Option<&SavedConnection> {
        self.connections_by_id.get(connection_id)
    }

    pub fn is_selected(&self, connection_id: &str) -> bool {
        self.selection.contains(connection_id)
    }

    pub fn is_keyboard_active(&self, connection_id: &str) -> bool {
        self.keyboard_active.as_deref() == Some(connection_id)
    }

    pub fn group_is_expanded(&self, group_id: Option<&str>) -> bool {
        group_id.is_none_or(|id| self.expanded_groups.contains(id))
    }

    pub fn group_is_hovered(&self, group_id: Option<&str>) -> bool {
        group_id.is_some() && self.hovered_group.as_deref() == group_id
    }

    pub fn drop_position_for_kind_target(
        &self,
        kind: ConnectionDragKind,
        target_id: Option<&str>,
    ) -> Option<ConnectionDropPosition> {
        self.drop_target.as_ref().and_then(|target| {
            (target.kind == kind && target.id.as_deref() == target_id).then_some(target.position)
        })
    }

    pub fn group_editor_is_renaming(&self, group_id: &str) -> bool {
        self.group_editor.as_ref().is_some_and(|draft| {
            draft.mode == ConnectionGroupEditorMode::Rename && draft.id.as_deref() == Some(group_id)
        })
    }
}

pub struct ConnectionPanel {
    /// Caller-supplied effects must not retain a strong handle to the panel owner.
    handler: ConnectionPanelHandler,
    menu_provider: ConnectionMenuProvider,
    snapshot: Option<ConnectionListSnapshot>,
    list_scroll: gpui::UniformListScrollHandle,
    focus: FocusHandle,
    tree_drag: drag::TreeDragState,
    #[cfg(any(test, feature = "test-support"))]
    paint_count: usize,
    #[cfg(any(test, feature = "test-support"))]
    rows_built: std::cell::Cell<usize>,
}

impl ConnectionPanel {
    pub fn new(
        handler: ConnectionPanelHandler,
        menu_provider: ConnectionMenuProvider,
        focus: FocusHandle,
    ) -> Self {
        Self {
            handler,
            menu_provider,
            tree_drag: Default::default(),
            snapshot: None,
            list_scroll: gpui::UniformListScrollHandle::new(),
            focus,
            #[cfg(any(test, feature = "test-support"))]
            paint_count: 0,
            #[cfg(any(test, feature = "test-support"))]
            rows_built: std::cell::Cell::new(0),
        }
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn paint_count(&self) -> usize {
        self.paint_count
    }

    /// How many rows the virtualised list has actually materialised.
    #[cfg(any(test, feature = "test-support"))]
    pub fn note_rows_built(&self, count: usize) {
        self.rows_built.set(self.rows_built.get() + count);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn rows_built(&self) -> usize {
        self.rows_built.get()
    }

    pub fn snapshot(&self) -> Option<&ConnectionListSnapshot> {
        self.snapshot.as_ref()
    }

    pub fn snapshot_key(&self) -> Option<&ConnectionListKey> {
        self.snapshot.as_ref().map(|snapshot| &snapshot.key)
    }

    pub fn icon_images_are_current(
        &self,
        images: &Arc<HashMap<String, Arc<gpui::RenderImage>>>,
    ) -> bool {
        self.snapshot
            .as_ref()
            .is_some_and(|snapshot| Arc::ptr_eq(&snapshot.custom_icons, images))
    }

    pub fn set_snapshot(&mut self, snapshot: ConnectionListSnapshot, cx: &mut Context<Self>) {
        if let Some(previous) = &self.snapshot {
            let old_height = previous.chrome.metrics.connection_row_height();
            let new_height = snapshot.chrome.metrics.connection_row_height();
            if old_height != new_height {
                let scroll = self.list_scroll.0.borrow().base_handle.clone();
                let mut offset = scroll.offset();
                offset.y *= new_height / old_height;
                scroll.set_offset(offset);
                self.cancel_tree_drag(cx);
            }
        }
        self.snapshot = Some(snapshot);
        cx.notify();
    }

    /// Dispatch synchronously; the host defers snapshot publication until this lease ends.
    pub fn dispatch(
        &self,
        action: ConnectionPanelAction,
        window: Option<&mut Window>,
        cx: &mut gpui::App,
    ) {
        (self.handler)(action, window, cx);
    }

    pub(super) fn menu_provider(&self) -> ConnectionMenuProvider {
        self.menu_provider.clone()
    }
}

impl Render for ConnectionPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.paint_count += 1;
        }
        // Renders with **zero** `NyaTermApp` access, diagnostics included: GPUI
        // records every entity read during a draw, so one app read here would put
        // this panel back on the app's invalidation path.
        view::page::connections_panel(self, window, cx)
    }
}

pub use nyaterm_ui::key_context::SAVED_CONNECTIONS_KEY_CONTEXT;

#[cfg(any(test, feature = "test-support"))]
impl ConnectionPanel {
    pub fn test_drag_row_key(&self, index: usize) -> Option<nyaterm_core::connection_tree::NodeId> {
        self.pending_rows()?.get(index)?.tree_key()
    }
    pub fn test_drag_busy(&self) -> bool {
        self.tree_drag.busy
    }
    pub fn test_drag_active(&self) -> bool {
        self.tree_drag.active()
    }
    pub fn test_drag_has_preview(&self) -> bool {
        self.tree_drag.has_preview()
    }
    pub fn test_release_tree_drag(
        &mut self,
        pointer: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.release_tree_drag(pointer, cx);
    }
    pub fn test_cancel_tree_drag(&mut self, cx: &mut Context<Self>) {
        self.cancel_tree_drag(cx);
    }
}
