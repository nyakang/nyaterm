//! Typed interactions; the desktop validates targets and owns all effects.
use crate::panel::ConnectionPanel;
use gpui::{App, FocusHandle, KeyDownEvent, WeakEntity, Window};
use nyaterm_core::connection_tree::MoveRequest;
use nyaterm_ui::NyaMenuItem;
use std::{collections::HashSet, rc::Rc};

pub type ConnectionPanelHandler = Rc<dyn Fn(ConnectionPanelAction, Option<&mut Window>, &mut App)>;
pub type ConnectionMenuProvider = Rc<dyn Fn(ConnectionMenuKind, &mut App) -> Vec<NyaMenuItem>>;
#[derive(Clone, Copy)]
pub enum ConnectionMenuKind {
    Context,
    More,
}
pub enum ConnectionPanelAction {
    ClearSelection,
    PrepareListMenu,
    PrepareGroupMenu(String),
    PrepareConnectionMenu(String),
    HoverGroup(String, bool),
    ToggleGroup(String),
    CancelRename(gpui::EntityId),
    GroupEditorKey(KeyDownEvent),
    Select {
        id: String,
        additive: bool,
        range: bool,
    },
    Connect(String),
    Edit(String),
    ToggleImportReport,
    DismissImportReport,
    SearchKey {
        event: KeyDownEvent,
        restore_focus: FocusHandle,
    },
    ClearSearch(FocusHandle),
    FocusSearch,
    CycleSort,
    TemporarySsh,
    NewGroup,
    NewConnection,
    ExpandGroup(String),
    RestoreExpandedGroups {
        opened: HashSet<String>,
        keep: HashSet<String>,
    },
    MoveTree {
        request: MoveRequest,
        panel: WeakEntity<ConnectionPanel>,
    },
}
