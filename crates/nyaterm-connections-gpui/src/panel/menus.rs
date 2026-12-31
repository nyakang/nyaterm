//! Menu presentation with frozen targets. The host revalidates them on activation.
use gpui::{App, ClickEvent, Window};
use nyaterm_core::session_export::SessionExportScope;
use nyaterm_core::{ConnectionType, Group, SavedConnection};
use nyaterm_i18n::t;
use nyaterm_ui::NyaMenuItem;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ConnectionMenuSource {
    Sidebar,
    Assets,
}

#[derive(Clone)]
pub enum ConnectionMenuAction {
    Connect(Vec<String>),
    FileManager(String),
    Edit(String),
    Rename(String, ConnectionMenuSource),
    Copy {
        ids: Vec<String>,
        clear_selection: bool,
    },
    MoveToGroup {
        ids: Vec<String>,
        parent: Option<String>,
    },
    MoveGroup {
        id: String,
        parent: Option<String>,
    },
    Delete(Vec<String>),
    NewConnection(Option<String>),
    EditGroup {
        id: Option<String>,
        parent: Option<String>,
    },
    OpenGroup(String),
    DeleteGroup(String),
    ExpandAll(bool),
    Export,
    Excel(SessionExportScope),
    Import,
    ClearAll,
}
pub type ConnectionMenuHandler = Rc<dyn Fn(ConnectionMenuAction, &mut Window, &mut App)>;

pub struct ConnectionMenus {
    groups: Vec<(Group, usize)>,
    handler: ConnectionMenuHandler,
}
impl ConnectionMenus {
    pub fn new(groups: Vec<(Group, usize)>, handler: ConnectionMenuHandler) -> Self {
        Self { groups, handler }
    }
    fn excel(&self, scope: SessionExportScope) -> NyaMenuItem {
        NyaMenuItem::action(t!("excel.title"))
            .icon("icons/menu/export.svg")
            .on_click(self.listener(ConnectionMenuAction::Excel(scope)))
    }

    fn listener(
        &self,
        action: ConnectionMenuAction,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + use<> {
        let handler = self.handler.clone();
        move |_, window, cx| handler(action.clone(), window, cx)
    }
    fn connection_move_to_group_menu_items(&mut self, move_ids: Vec<String>) -> Vec<NyaMenuItem> {
        let ungrouped_ids = move_ids.clone();
        let mut items = vec![
            NyaMenuItem::action(t!("savedConnections.ungroupedConnections"))
                .icon("icons/conn/connect.svg")
                .on_click(self.listener(ConnectionMenuAction::MoveToGroup {
                    ids: ungrouped_ids.clone(),
                    parent: None,
                })),
        ];

        let groups = self.groups.clone();
        if !groups.is_empty() {
            items.push(NyaMenuItem::separator());
        }
        for (group, depth) in groups {
            let group_id = group.id.clone();
            let ids = move_ids.clone();
            let label = format!("{:indent$}{}", "", group.name, indent = depth * 2);
            items.push(
                NyaMenuItem::action(label)
                    .icon("icons/conn/folder.svg")
                    .on_click(self.listener(ConnectionMenuAction::MoveToGroup {
                        ids: ids.clone(),
                        parent: Some(group_id.clone()),
                    })),
            );
        }
        items
    }

    pub fn build_connection_target_menu_items(
        &mut self,
        connection: &SavedConnection,
        target_ids: Vec<String>,
        source: ConnectionMenuSource,
    ) -> Vec<NyaMenuItem> {
        let connection_id = connection.id.clone();
        let selected_count = target_ids.len();
        let file_manager_enabled = (selected_count == 1
            && target_ids.first() == Some(&connection_id)
            && matches!(connection.config, ConnectionType::Ssh { .. }))
        .then_some(connection.sftp.enabled);
        let connect_label = if selected_count > 1 {
            format!(
                "{} ({selected_count})",
                t!("savedConnections.connectSelected")
            )
        } else {
            t!("savedConnections.connect").to_string()
        };
        let copy_label = if selected_count > 1 {
            t!("savedConnections.copySelected")
        } else {
            t!("savedConnections.duplicate")
        };
        let connect_ids = target_ids.clone();
        let copy_ids = target_ids.clone();
        let edit_id = connection_id.clone();
        let rename_id = connection_id.clone();
        let move_items = self.connection_move_to_group_menu_items(target_ids.clone());

        let mut items = vec![
            NyaMenuItem::action(connect_label)
                .icon("icons/conn/connect.svg")
                .on_click(self.listener(ConnectionMenuAction::Connect(connect_ids.clone()))),
        ];
        if let Some(enabled) = file_manager_enabled {
            let label = if enabled {
                t!("savedConnections.openFileManager")
            } else {
                t!("savedConnections.openFileManagerSftpDisabled")
            };
            items.push(
                NyaMenuItem::action(label)
                    .icon("icons/file-manager.svg")
                    .disabled(!enabled)
                    .on_click(
                        self.listener(ConnectionMenuAction::FileManager(connection_id.clone())),
                    ),
            );
        }
        items.extend([
            NyaMenuItem::action(t!("savedConnections.edit"))
                .icon("icons/net/edit.svg")
                .on_click(self.listener(ConnectionMenuAction::Edit(edit_id.clone()))),
            NyaMenuItem::separator(),
            NyaMenuItem::action(t!("savedConnections.rename"))
                .icon("icons/session/rename.svg")
                .on_click(self.listener(ConnectionMenuAction::Rename(rename_id, source))),
            NyaMenuItem::action(copy_label)
                .icon("icons/copy.svg")
                .on_click(self.listener(ConnectionMenuAction::Copy {
                    ids: copy_ids.clone(),
                    clear_selection: source == ConnectionMenuSource::Sidebar,
                })),
            NyaMenuItem::submenu(t!("savedConnections.moveToGroup"), move_items)
                .icon("icons/net/move.svg"),
            self.excel(SessionExportScope::Selected(target_ids.clone())),
            NyaMenuItem::separator(),
            NyaMenuItem::action(t!("savedConnections.delete"))
                .icon("icons/net/delete.svg")
                .danger()
                .on_click(self.listener(ConnectionMenuAction::Delete(target_ids.clone()))),
        ]);
        items
    }

    pub fn connection_group_context_menu_items(
        &mut self,
        group_id: String,
        total_in_group: usize,
    ) -> Vec<NyaMenuItem> {
        let group_id_new = group_id.clone();
        let group_id_folder = group_id.clone();
        let group_id_open = group_id.clone();
        let group_id_edit = group_id.clone();
        let group_id_delete = group_id.clone();

        let mut items = vec![
            NyaMenuItem::action(t!("savedConnections.newConnection"))
                .icon("icons/conn/add.svg")
                .on_click(self.listener(ConnectionMenuAction::NewConnection(Some(
                    group_id_new.clone(),
                )))),
            NyaMenuItem::action(t!("savedConnections.newFolder"))
                .icon("icons/fe/new-folder.svg")
                .on_click(self.listener(ConnectionMenuAction::EditGroup {
                    id: None,
                    parent: Some(group_id_folder.clone()),
                })),
        ];
        if total_in_group > 0 {
            items.extend([
                NyaMenuItem::separator(),
                NyaMenuItem::action(t!("savedConnections.openAllConnections"))
                    .icon("icons/fe/forward.svg")
                    .on_click(
                        self.listener(ConnectionMenuAction::OpenGroup(group_id_open.clone())),
                    ),
            ]);
        }
        items.push(self.excel(SessionExportScope::Group(group_id.clone())));
        let mut destinations = Vec::new();
        let move_to = |parent| {
            self.listener(ConnectionMenuAction::MoveGroup {
                id: group_id.clone(),
                parent,
            })
        };
        if self
            .groups
            .iter()
            .any(|(g, _)| g.id == group_id && g.parent_id.is_some())
        {
            destinations.push(
                NyaMenuItem::action(t!("savedConnections.dropRoot"))
                    .icon("icons/conn/folder.svg")
                    .on_click(move_to(None)),
            );
        }
        for (group, depth) in group_destinations(&self.groups, &group_id) {
            let label = format!("{:indent$}{}", "", group.name, indent = depth * 2);
            destinations.push(
                NyaMenuItem::action(label)
                    .icon("icons/conn/folder.svg")
                    .on_click(move_to(Some(group.id.clone()))),
            );
        }
        if !destinations.is_empty() {
            items.push(
                NyaMenuItem::submenu(t!("savedConnections.moveToGroup"), destinations)
                    .icon("icons/net/move.svg"),
            );
        }
        items.extend([
            NyaMenuItem::separator(),
            NyaMenuItem::action(t!("savedConnections.renameFolder"))
                .icon("icons/session/rename.svg")
                .on_click(self.listener(ConnectionMenuAction::EditGroup {
                    id: Some(group_id_edit.clone()),
                    parent: None,
                })),
            NyaMenuItem::action(t!("savedConnections.deleteFolder"))
                .icon("icons/net/delete.svg")
                .danger()
                .on_click(
                    self.listener(ConnectionMenuAction::DeleteGroup(group_id_delete.clone())),
                ),
        ]);
        items
    }

    fn connection_selected_menu_items(&mut self, selected: Vec<String>) -> Vec<NyaMenuItem> {
        let selected_count = selected.len();
        let move_ids = selected;
        let connect_label = if selected_count > 1 {
            format!(
                "{} ({selected_count})",
                t!("savedConnections.connectSelected")
            )
        } else {
            t!("savedConnections.connect").to_string()
        };
        let connect_ids = move_ids.clone();
        let copy_ids = move_ids.clone();
        let delete_ids = move_ids.clone();
        let move_items = self.connection_move_to_group_menu_items(move_ids);

        vec![
            NyaMenuItem::action(connect_label)
                .icon("icons/conn/connect.svg")
                .on_click(self.listener(ConnectionMenuAction::Connect(connect_ids.clone()))),
            NyaMenuItem::action(t!("savedConnections.copySelected"))
                .icon("icons/copy.svg")
                .on_click(self.listener(ConnectionMenuAction::Copy {
                    ids: copy_ids.clone(),
                    clear_selection: true,
                })),
            NyaMenuItem::submenu(t!("savedConnections.moveToGroup"), move_items)
                .icon("icons/net/move.svg"),
            NyaMenuItem::action(t!("savedConnections.delete"))
                .icon("icons/net/delete.svg")
                .danger()
                .on_click(self.listener(ConnectionMenuAction::Delete(delete_ids.clone()))),
        ]
    }

    pub fn connection_list_context_menu_items(
        &mut self,
        selected: Vec<String>,
    ) -> Vec<NyaMenuItem> {
        let mut items = if selected.is_empty() {
            Vec::new()
        } else {
            let mut items = self.connection_selected_menu_items(selected.clone());
            items.push(self.excel(SessionExportScope::Selected(selected)));
            items.push(NyaMenuItem::separator());
            items
        };
        items.extend([
            NyaMenuItem::action(t!("savedConnections.newConnection"))
                .icon("icons/conn/add.svg")
                .on_click(self.listener(ConnectionMenuAction::NewConnection(None))),
            NyaMenuItem::action(t!("savedConnections.newFolder"))
                .icon("icons/fe/new-folder.svg")
                .on_click(self.listener(ConnectionMenuAction::EditGroup {
                    id: None,
                    parent: None,
                })),
            NyaMenuItem::separator(),
            NyaMenuItem::action(t!("settings.importConfig"))
                .icon("icons/import.svg")
                .on_click(self.listener(ConnectionMenuAction::Import)),
        ]);
        items
    }

    pub fn connection_more_menu_items(
        &mut self,
        selected: Vec<String>,
        has_connections: bool,
    ) -> Vec<NyaMenuItem> {
        self.connection_more_menu_items_with_toolbar(selected, has_connections, Vec::new(), None)
    }

    pub fn connection_more_menu_items_with_toolbar(
        &mut self,
        selected: Vec<String>,
        has_connections: bool,
        toolbar: Vec<NyaMenuItem>,
        customize: Option<NyaMenuItem>,
    ) -> Vec<NyaMenuItem> {
        let mut items = toolbar;
        if !items.is_empty() {
            items.push(NyaMenuItem::separator());
        }
        if !&self.groups.is_empty() {
            items.extend([
                NyaMenuItem::action(t!("savedConnections.expandAllFolders"))
                    .icon("icons/conn/unfold-more.svg")
                    .on_click(self.listener(ConnectionMenuAction::ExpandAll(true))),
                NyaMenuItem::action(t!("savedConnections.collapseAllFolders"))
                    .icon("icons/conn/unfold-less.svg")
                    .on_click(self.listener(ConnectionMenuAction::ExpandAll(false))),
                NyaMenuItem::separator(),
            ]);
        }
        items.extend([
            NyaMenuItem::action(t!("settings.importConfig"))
                .icon("icons/import.svg")
                .on_click(self.listener(ConnectionMenuAction::Import)),
            NyaMenuItem::action(t!("settings.exportConfig"))
                .icon("icons/menu/export.svg")
                .on_click(self.listener(ConnectionMenuAction::Export)),
        ]);
        if !selected.is_empty() {
            items.push(NyaMenuItem::separator());
            items.extend(self.connection_selected_menu_items(selected));
        }
        if let Some(customize) = customize {
            items.push(NyaMenuItem::separator());
            items.push(customize);
        }
        if has_connections {
            items.extend([
                NyaMenuItem::separator(),
                NyaMenuItem::action(t!("savedConnections.clearAll"))
                    .icon("icons/transfer/clear-all.svg")
                    .danger()
                    .on_click(self.listener(ConnectionMenuAction::ClearAll)),
            ]);
        }
        items
    }
}

// The editor supplies a depth-first list. Skip the entire dragged subtree and
// its current parent, since selecting the latter would silently reorder siblings.
fn group_destinations<'a>(
    groups: &'a [(Group, usize)],
    source: &str,
) -> impl Iterator<Item = &'a (Group, usize)> {
    let mut skip_depth = None;
    let parent = groups
        .iter()
        .find(|(g, _)| g.id == source)
        .and_then(|(g, _)| g.parent_id.as_deref());
    groups.iter().filter(move |(group, depth)| {
        if skip_depth.is_some_and(|d| *depth > d) {
            return false;
        }
        skip_depth = (group.id == source).then_some(*depth);
        skip_depth.is_none() && Some(group.id.as_str()) != parent
    })
}

#[cfg(test)]
mod tests {
    use crate::panel::menus::{
        ConnectionMenuAction, ConnectionMenuSource, ConnectionMenus, group_destinations,
    };
    use gpui::{Context, IntoElement, Render, TestAppContext, Window, div};
    use nyaterm_core::{SavedConnection, session_export::SessionExportScope};
    use std::{cell::RefCell, rc::Rc};

    fn connection(kind: &str, sftp: bool) -> SavedConnection {
        serde_json::from_value(serde_json::json!({
            "id": "first", "name": "First", "type": kind, "host": "localhost",
            "sftp": { "enabled": sftp }
        }))
        .unwrap()
    }

    #[test]
    fn file_manager_menu_is_only_offered_for_single_ssh_targets() {
        let mut menus = ConnectionMenus::new(Vec::new(), Rc::new(|_, _, _| {}));
        for (kind, enabled, ids, present) in [
            ("ssh", true, vec!["first"], true),
            ("ssh", false, vec!["first"], true),
            ("local_terminal", true, vec!["first"], false),
            ("ssh", true, vec!["first", "second"], false),
            ("ssh", true, vec!["second"], false),
        ] {
            let items = menus.build_connection_target_menu_items(
                &connection(kind, enabled),
                ids.into_iter().map(str::to_string).collect(),
                ConnectionMenuSource::Sidebar,
            );
            let item = items.iter().find(|item| {
                item.test_label() == nyaterm_i18n::t!("savedConnections.openFileManager")
                    || item.test_label()
                        == nyaterm_i18n::t!("savedConnections.openFileManagerSftpDisabled")
            });
            assert_eq!(item.is_some(), present);
            if let Some(item) = item {
                assert_eq!(item.test_presentation().3, !enabled);
            }
        }
    }

    struct MenuHost;
    impl Render for MenuHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[gpui::test]
    fn menu_click_keeps_its_original_targets_and_copy_selection_policy(cx: &mut TestAppContext) {
        let received = Rc::new(RefCell::new(Vec::new()));
        let sink = received.clone();
        let mut menus = ConnectionMenus::new(
            Vec::new(),
            Rc::new(move |action, _, _| sink.borrow_mut().push(action)),
        );
        let original = menus.build_connection_target_menu_items(
            &connection("ssh", true),
            vec!["first".into()],
            ConnectionMenuSource::Assets,
        );
        // Opening another menu must not retarget a callback already handed to GPUI.
        let later = menus.build_connection_target_menu_items(
            &connection("ssh", true),
            vec!["first".into(), "second".into()],
            ConnectionMenuSource::Sidebar,
        );
        let copy = original
            .iter()
            .find(|item| item.test_label() == nyaterm_i18n::t!("savedConnections.duplicate"))
            .unwrap();
        let (_, ref mut vcx) = cx.add_window_view(|_, _| MenuHost);
        vcx.update(|window, cx| {
            original[0].test_on_click().unwrap()(&Default::default(), window, cx);
            copy.test_on_click().unwrap()(&Default::default(), window, cx);
            for (items, label) in [
                (&original, "savedConnections.edit"),
                (&original, "savedConnections.rename"),
                (&later, "savedConnections.rename"),
            ] {
                items
                    .iter()
                    .find(|item| item.test_label() == nyaterm_i18n::t!(label))
                    .unwrap()
                    .test_on_click()
                    .unwrap()(&Default::default(), window, cx);
            }
        });
        let received = received.borrow();
        assert!(matches!(&received[2], ConnectionMenuAction::Edit(id) if id=="first"));
        assert!(
            matches!(&received[3], ConnectionMenuAction::Rename(id, ConnectionMenuSource::Assets) if id=="first")
        );
        assert!(
            matches!(&received[4], ConnectionMenuAction::Rename(id, ConnectionMenuSource::Sidebar) if id=="first")
        );
        assert!(matches!(&received[0], ConnectionMenuAction::Connect(ids) if ids == &["first"]));
        assert!(
            matches!(&received[1], ConnectionMenuAction::Copy { ids, clear_selection: false } if ids == &["first"])
        );
    }

    #[gpui::test]
    fn more_opens_export_wizard_and_context_menus_keep_frozen_excel_scopes(
        cx: &mut TestAppContext,
    ) {
        let received = Rc::new(RefCell::new(Vec::new()));
        let sink = received.clone();
        let mut menus = ConnectionMenus::new(
            Vec::new(),
            Rc::new(move |action, _, _| sink.borrow_mut().push(action)),
        );
        let items = [
            menus.connection_more_menu_items(vec!["first".into()], true),
            menus.connection_group_context_menu_items("folder".into(), 2),
            menus.build_connection_target_menu_items(
                &connection("ssh", true),
                vec!["first".into(), "second".into()],
                ConnectionMenuSource::Assets,
            ),
        ];
        let (_, ref mut vcx) = cx.add_window_view(|_, _| MenuHost);
        vcx.update(|window, cx| {
            for (index, menu) in items.iter().enumerate() {
                let mut actions = menu.iter().filter(|item| {
                    item.test_label() == nyaterm_i18n::t!("excel.title")
                        || item.test_label() == nyaterm_i18n::t!("settings.exportConfig")
                        || item.test_label() == nyaterm_i18n::t!("excel.backup")
                });
                let action = actions.next().unwrap();
                if index == 0 {
                    assert_eq!(
                        action.test_label(),
                        nyaterm_i18n::t!("settings.exportConfig")
                    );
                }
                action.test_on_click().unwrap()(&Default::default(), window, cx);
                assert!(actions.next().is_none());
            }
        });
        let received = received.borrow();
        assert!(matches!(&received[0], ConnectionMenuAction::Export));
        assert!(
            matches!(&received[1],ConnectionMenuAction::Excel(SessionExportScope::Group(id)) if id=="folder")
        );
        assert!(
            matches!(&received[2],ConnectionMenuAction::Excel(SessionExportScope::Selected(ids)) if ids==&["first","second"])
        );
    }

    #[test]
    fn group_menu_excludes_current_parent_and_entire_source_subtree() {
        let groups = [
            ("a", 0, None),
            ("b", 1, Some("a")),
            ("c", 2, Some("b")),
            ("d", 3, Some("c")),
            ("e", 1, Some("a")),
            ("f", 0, None),
        ]
        .map(|(id, depth, parent)| {
            (
                nyaterm_core::Group {
                    id: id.into(),
                    parent_id: parent.map(String::from),
                    ..Default::default()
                },
                depth,
            )
        });
        let ids: Vec<_> = group_destinations(&groups, "b")
            .map(|(group, _)| group.id.as_str())
            .collect();
        assert_eq!(ids, ["e", "f"]);
    }
}
