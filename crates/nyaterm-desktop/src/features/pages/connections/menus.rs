use super::editor::ordered_connection_groups;
use crate::features::NyaTermApp;
use crate::models::ConnectionListContextTarget;
use gpui::{Context, Window};
use nyaterm_connections_gpui::panel::menus::{
    ConnectionMenuAction as A, ConnectionMenuSource, ConnectionMenus,
};
use nyaterm_core::SavedConnection;
use nyaterm_core::connection_tree::NodeKind;
use nyaterm_ui::{NyaDialogWindowExt as _, NyaMenuItem};
use std::rc::Rc;

impl NyaTermApp {
    fn connection_menu_builder(&self, cx: &mut Context<Self>) -> ConnectionMenus {
        let app = cx.weak_entity();
        ConnectionMenus::new(
            ordered_connection_groups(self.connection_state.groups()),
            Rc::new(move |action, window, cx| {
                let _ = app.update(cx, |app, cx| {
                    app.handle_connection_menu_action(action, window, cx);
                    app.defer_connection_panel_snapshot_flush(cx);
                });
            }),
        )
    }
    fn handle_connection_menu_action(
        &mut self,
        action: A,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            A::Connect(ids) => self.start_saved_connections_by_ids(&ids, window, cx),
            A::FileManager(id) => self.open_saved_connection_file_manager_by_id(&id, window, cx),
            A::Edit(id) => self.edit_saved_connection_by_id(&id, window, cx),
            A::Rename(id, source) => self.begin_connection_rename(id, source, window, cx),
            A::Copy {
                ids,
                clear_selection,
            } => self.copy_connections_by_ids(&ids, clear_selection, cx),
            A::MoveToGroup { ids, parent } => {
                if self.resolve_saved_connection_targets(&ids, cx).is_some() {
                    self.move_tree_nodes_into_group(NodeKind::Connection, ids, parent, cx);
                }
            }
            A::MoveGroup { id, parent } => {
                self.move_tree_nodes_into_group(NodeKind::Group, vec![id], parent, cx);
            }
            A::Delete(ids) => self.delete_connections_by_ids(&ids, window, cx),
            A::NewConnection(parent) => {
                self.open_connection_editor(None, parent, false, window, cx)
            }
            A::EditGroup { id, parent } => {
                self.open_connection_group_editor(id, parent, window, cx)
            }
            A::OpenGroup(id) => self.open_connection_group_open_confirm(id, window, cx),
            A::DeleteGroup(id) => self.open_connection_group_delete_confirm(id, window, cx),
            A::ExpandAll(expanded) => self.set_all_connection_groups_expanded(expanded, cx),
            A::Excel(scope) => self.open_session_export(scope, window, cx),
            A::Export => {
                window.close_nya_dialog(cx);
                self.prompt_encrypted_portable_snapshot_export(window, cx);
            }
            A::Import => {
                window.close_nya_dialog(cx);
                self.open_session_import_wizard(window, cx);
            }
            A::ClearAll => self.open_connections_clear_all_confirm(window, cx),
        }
    }
    fn build_connection_target_menu_items(
        &mut self,
        connection_id: String,
        ids: Vec<String>,
        source: ConnectionMenuSource,
        cx: &mut Context<Self>,
    ) -> Vec<NyaMenuItem> {
        let Some(connection) = self
            .connection_state
            .connection_by_id(&connection_id)
            .cloned()
        else {
            self.shell.set_status("connection is no longer available");
            cx.notify();
            return Vec::new();
        };
        self.connection_menu_builder(cx)
            .build_connection_target_menu_items(&connection, ids, source)
    }
    pub(in crate::features::pages::connections) fn connection_group_context_menu_items(
        &mut self,
        id: String,
        cx: &mut Context<Self>,
    ) -> Vec<NyaMenuItem> {
        let count = self
            .connection_state
            .saved_connections_in_group_tree(&id)
            .len();
        self.connection_menu_builder(cx)
            .connection_group_context_menu_items(id, count)
    }
    fn selected_connection_menu_ids(&self) -> Vec<String> {
        self.connection_state
            .selected_connections()
            .into_iter()
            .map(|connection| connection.id)
            .collect()
    }
    pub(in crate::features::pages::connections) fn connection_list_context_menu_items(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Vec<NyaMenuItem> {
        let ids = self.selected_connection_menu_ids();
        self.connection_menu_builder(cx)
            .connection_list_context_menu_items(ids)
    }
    pub(in crate::features::pages::connections) fn connection_more_menu_items(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Vec<NyaMenuItem> {
        let ids = self.selected_connection_menu_ids();
        let has_connections = !self.connection_state.connections().is_empty();
        use nyaterm_connections_gpui::panel::actions::ConnectionPanelAction as A;
        use nyaterm_core::models::settings::action_layout::ActionSurface;
        let surface = ActionSurface::ConnectionsToolbar;
        let (_, overflow) = self
            .settings
            .summary()
            .action_layouts
            .connections_toolbar
            .toolbar(surface.catalog(), usize::MAX);
        let toolbar = overflow
            .into_iter()
            .map(|id| {
                let (label, icon) = match id {
                    "sort" => (
                        match self.connection_state.list_sort_mode() {
                            nyaterm_core::connection_list::ConnectionSortMode::Default => {
                                "savedConnections.sortDefault"
                            }
                            nyaterm_core::connection_list::ConnectionSortMode::NameAsc => {
                                "savedConnections.sortNameAsc"
                            }
                            nyaterm_core::connection_list::ConnectionSortMode::NameDesc => {
                                "savedConnections.sortNameDesc"
                            }
                        },
                        "icons/conn/sort.svg",
                    ),
                    "temporary_ssh" => ("temporarySsh.title", "icons/conn/flash.svg"),
                    "new_folder" => ("savedConnections.newFolder", "icons/fe/new-folder.svg"),
                    _ => ("savedConnections.newConnection", "icons/conn/add.svg"),
                };
                NyaMenuItem::action(nyaterm_i18n::t!(label))
                    .icon(icon)
                    .on_click(cx.listener(move |app, _, window, cx| {
                        let action = match id {
                            "sort" => A::CycleSort,
                            "temporary_ssh" => A::TemporarySsh,
                            "new_folder" => A::NewGroup,
                            _ => A::NewConnection,
                        };
                        app.handle_connection_panel_action(action, Some(window), cx);
                        app.defer_connection_panel_snapshot_flush(cx);
                    }))
            })
            .collect();
        let customize = NyaMenuItem::action(nyaterm_i18n::t!("settings.customizeActions"))
            .icon("icons/settings.svg")
            .on_click(
                cx.listener(move |app, _, _, cx| app.open_action_layout_settings(surface, cx)),
            );
        self.connection_menu_builder(cx)
            .connection_more_menu_items_with_toolbar(ids, has_connections, toolbar, Some(customize))
    }
    pub(in crate::features::pages::connections) fn connection_context_menu_items(
        &mut self,
        connection: SavedConnection,
        cx: &mut Context<Self>,
    ) -> Vec<NyaMenuItem> {
        let selected = self.connection_state.selected_connections();
        let target_ids = if selected.len() > 1
            && self
                .connection_state
                .list_contains_selected_id(&connection.id)
        {
            selected.into_iter().map(|item| item.id).collect()
        } else {
            vec![connection.id.clone()]
        };
        self.build_connection_target_menu_items(
            connection.id,
            target_ids,
            ConnectionMenuSource::Sidebar,
            cx,
        )
    }

    pub(in crate::features) fn connection_target_menu_items(
        &mut self,
        connection_id: String,
        target_ids: Vec<String>,
        cx: &mut Context<Self>,
    ) -> Vec<NyaMenuItem> {
        self.build_connection_target_menu_items(
            connection_id,
            target_ids,
            ConnectionMenuSource::Assets,
            cx,
        )
    }

    pub(in crate::features::pages::connections) fn connection_list_target_context_menu_items(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Vec<NyaMenuItem> {
        match self.connection_state.list_context_target().clone() {
            ConnectionListContextTarget::List => self.connection_list_context_menu_items(cx),
            ConnectionListContextTarget::Group(group_id) => {
                self.connection_group_context_menu_items(group_id, cx)
            }
            ConnectionListContextTarget::Connection(connection_id) => {
                let Some(connection) = self
                    .connection_state
                    .connection_by_id(&connection_id)
                    .cloned()
                else {
                    // The row went away between the press and the build.
                    return self.connection_list_context_menu_items(cx);
                };
                self.connection_context_menu_items(connection, cx)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext as _, TestAppContext};
    use nyaterm_core::{AppRuntime, RuntimeMode, SavedConnection, test_support::TestTempDir};
    use nyaterm_ui::NyaMenuItem;

    use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
    use crate::features::NyaTermApp;
    use crate::features::test_support::app_with_visible_local_session;

    #[test]
    fn action_layouts_move_unpinned_connection_buttons_to_more_and_keep_clear_last() {
        use nyaterm_core::models::settings::action_layout::{ActionSurface, LayoutEdit};
        let root = TestTempDir::new("nyaterm-connection-toolbar-menu");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "local");
        app.update(&mut cx, |app, cx| {
            let connection: SavedConnection = serde_json::from_value(
                serde_json::json!({"id":"saved", "name":"saved", "type":"ssh", "host":"localhost"}),
            )
            .unwrap();
            app.connection_state
                .replace_loaded(vec![connection], Vec::new());
            for id in ActionSurface::ConnectionsToolbar.catalog() {
                app.settings.edit_action_layout(
                    ActionSurface::ConnectionsToolbar,
                    LayoutEdit::Visibility {
                        id: (*id).into(),
                        visible: false,
                    },
                );
            }
            app.settings.edit_action_layout(
                ActionSurface::ConnectionsToolbar,
                LayoutEdit::Move {
                    id: "new_connection".into(),
                    index: 0,
                },
            );
            let items = app.connection_more_menu_items(cx);
            let labels: Vec<_> = items.iter().map(NyaMenuItem::test_label).collect();
            assert_eq!(
                labels[0],
                nyaterm_i18n::t!("savedConnections.newConnection")
            );
            for key in [
                "savedConnections.newConnection",
                "savedConnections.newFolder",
                "temporarySsh.title",
                "savedConnections.sortDefault",
                "settings.customizeActions",
            ] {
                assert_eq!(
                    labels
                        .iter()
                        .filter(|label| **label == nyaterm_i18n::t!(key))
                        .count(),
                    1
                );
            }
            assert_eq!(
                *labels.last().unwrap(),
                nyaterm_i18n::t!("savedConnections.clearAll")
            );
            assert!(items.last().unwrap().test_presentation().5);
        });
    }

    #[test]
    fn file_manager_menu_targets_only_single_ssh_connections_and_respects_sftp_policy() {
        let root = TestTempDir::new("nyaterm-file-manager-menu");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "existing");
        app.update(&mut cx, |app, cx| {
            let connections = [
                ("ssh", "ssh", true),
                ("disabled", "ssh", false),
                ("other-ssh", "ssh", true),
                ("local", "local_terminal", true),
                ("telnet", "telnet", true),
                ("serial", "serial", true),
                ("rdp", "rdp", true),
                ("vnc", "vnc", true),
                ("adb", "adb", true),
            ]
            .map(|(id, kind, enabled)| {
                serde_json::from_value::<SavedConnection>(serde_json::json!({
                    "id": id, "name": id, "type": kind, "host": "localhost",
                    "port_name": "COM1",
                    "device": { "kind": "usb", "serial": "fixture" },
                    "sftp": { "enabled": enabled },
                }))
                .unwrap()
            });
            app.connection_state
                .replace_loaded(connections.to_vec(), Vec::new());
            let enabled_label = nyaterm_i18n::t!("savedConnections.openFileManager");
            let disabled_label = nyaterm_i18n::t!("savedConnections.openFileManagerSftpDisabled");
            for connection in &connections {
                for menu in [
                    app.connection_context_menu_items(connection.clone(), cx),
                    app.connection_target_menu_items(
                        connection.id.clone(),
                        vec![connection.id.clone()],
                        cx,
                    ),
                ] {
                    let item = menu.iter().find(|item| {
                        item.test_label() == enabled_label || item.test_label() == disabled_label
                    });
                    if matches!(connection.config, nyaterm_core::ConnectionType::Ssh { .. }) {
                        let item = item.expect("SSH has a file manager action");
                        assert_eq!(item.test_presentation().3, !connection.sftp.enabled);
                        assert_eq!(menu[1].test_label(), item.test_label());
                        assert_eq!(
                            item.test_label(),
                            if connection.sftp.enabled {
                                enabled_label.as_ref()
                            } else {
                                disabled_label.as_ref()
                            }
                        );
                    } else {
                        assert!(item.is_none());
                    }
                }
            }
            let ids: Vec<_> = connections.iter().map(|item| item.id.clone()).collect();
            app.connection_state
                .select_list_connection("ssh".into(), &ids, false, false);
            app.connection_state
                .select_list_connection("disabled".into(), &ids, true, false);
            let bulk = app.connection_context_menu_items(connections[0].clone(), cx);
            assert!(bulk.iter().all(|item| {
                item.test_label() != enabled_label && item.test_label() != disabled_label
            }));
            let unselected = app.connection_context_menu_items(connections[2].clone(), cx);
            assert_eq!(unselected[1].test_label(), enabled_label);
            let explicit = app.connection_target_menu_items("ssh".into(), vec!["ssh".into()], cx);
            assert_eq!(explicit[1].test_label(), enabled_label);
            assert_eq!(app.connection_state.selected_connections().len(), 2);
        });
    }

    #[test]
    fn connection_menus_preserve_selection_scope_and_assets_use_explicit_single_targets() {
        let root = TestTempDir::new("nyaterm-connection-menu-targets");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let runtime = AppRuntime::from_parts_for_test(
            RuntimeMode::Portable,
            root.path().to_path_buf(),
            root.path().join("config"),
            root.path().join("logs"),
            root.path().join("cache"),
            None,
        );
        let stores = UiStoreHandles {
            startup_restore: cx.new(|_| StartupRestoreStore::default()),
            overlays: cx.new(|_| OverlayStore::default()),
        };
        let app = cx.new(|cx| NyaTermApp::new(runtime, stores, cx));
        app.update(&mut cx, |app, cx| {
            let connections = ["first", "second", "third"].map(|id| {
                serde_json::from_value::<SavedConnection>(serde_json::json!({
                    "id": id, "name": id, "type": "local_terminal",
                }))
                .unwrap()
            });
            app.connection_state
                .replace_loaded(connections.to_vec(), Vec::new());
            let ids = connections
                .iter()
                .map(|item| item.id.clone())
                .collect::<Vec<_>>();
            app.connection_state
                .select_list_connection("first".into(), &ids, false, false);
            app.connection_state
                .select_list_connection("second".into(), &ids, true, false);
            let menu_labels = |items: &[NyaMenuItem]| {
                items
                    .iter()
                    .map(|item| item.test_label().to_string())
                    .collect::<Vec<_>>()
            };
            let mut expected_labels = vec![
                format!(
                    "{} (2)",
                    nyaterm_i18n::t!("savedConnections.connectSelected")
                ),
                nyaterm_i18n::t!("savedConnections.edit").to_string(),
                String::new(),
                nyaterm_i18n::t!("savedConnections.rename").to_string(),
                nyaterm_i18n::t!("savedConnections.copySelected").to_string(),
                nyaterm_i18n::t!("savedConnections.moveToGroup").to_string(),
                nyaterm_i18n::t!("excel.title").to_string(),
                String::new(),
                nyaterm_i18n::t!("savedConnections.delete").to_string(),
            ];
            let selected = app.connection_context_menu_items(connections[0].clone(), cx);
            assert_eq!(menu_labels(&selected), expected_labels);
            expected_labels[0] = nyaterm_i18n::t!("savedConnections.connect").to_string();
            expected_labels[4] = nyaterm_i18n::t!("savedConnections.duplicate").to_string();
            let unselected = app.connection_context_menu_items(connections[2].clone(), cx);
            assert_eq!(menu_labels(&unselected), expected_labels);
            let asset = app.connection_target_menu_items("first".into(), vec!["first".into()], cx);
            assert_eq!(menu_labels(&asset), expected_labels);
            assert_eq!(app.connection_state.selected_connections().len(), 2);

            let mut changed = connections[0].clone();
            changed.name = "Latest connection".into();
            app.connection_state
                .replace_loaded(vec![changed], Vec::new());
            let latest = app
                .resolve_saved_connection_targets(&["first".into()], cx)
                .unwrap();
            assert_eq!(latest[0].name, "Latest connection");
            assert!(
                app.resolve_saved_connection_targets(&["first".into(), "second".into()], cx)
                    .is_none()
            );
            assert_eq!(app.shell.status(), "connection is no longer available");
            assert!(
                app.connection_target_menu_items("second".into(), vec!["second".into()], cx)
                    .is_empty()
            );
        });
    }
}
