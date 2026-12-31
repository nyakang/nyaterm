//! Authoritative saved-connection catalog and runtime discovery results.
//!
//! Persistence remains implemented by `nyaterm-core::ConnectionStore`; this
//! state only owns the validated values currently presented by the desktop.

use nyaterm_core::connection_list::IndexedConnections;
use nyaterm_core::{Group, SavedConnection};
use nyaterm_transport::SerialPortInfo;

pub(super) struct ConnectionCatalogState {
    connections: IndexedConnections,
    groups: Vec<Group>,
    serial_ports: Vec<SerialPortInfo>,
    serial_ports_loading: bool,
    serial_ports_error: Option<String>,
    connections_revision: u64,
    groups_revision: u64,
}

impl ConnectionCatalogState {
    pub(super) fn new(connections: Vec<SavedConnection>, groups: Vec<Group>) -> Self {
        Self {
            connections: IndexedConnections::new(connections),
            groups,
            serial_ports: Vec::new(),
            serial_ports_loading: false,
            serial_ports_error: None,
            connections_revision: 0,
            groups_revision: 0,
        }
    }

    pub(super) fn connections(&self) -> &[SavedConnection] {
        self.connections.as_slice()
    }

    pub(super) fn connection_by_id(&self, id: &str) -> Option<&SavedConnection> {
        self.connections.get(id)
    }

    pub(super) fn groups(&self) -> &[Group] {
        &self.groups
    }

    pub(super) fn serial_ports(&self) -> &[SerialPortInfo] {
        &self.serial_ports
    }

    pub(super) fn serial_ports_loading(&self) -> bool {
        self.serial_ports_loading
    }

    pub(super) fn serial_ports_error(&self) -> Option<&str> {
        self.serial_ports_error.as_deref()
    }

    pub(super) fn connections_revision(&self) -> u64 {
        self.connections_revision
    }

    pub(super) fn groups_revision(&self) -> u64 {
        self.groups_revision
    }

    pub(super) fn replace_loaded(&mut self, connections: Vec<SavedConnection>, groups: Vec<Group>) {
        self.connections = IndexedConnections::new(connections);
        self.groups = groups;
        self.connections_revision = self.connections_revision.wrapping_add(1);
        self.groups_revision = self.groups_revision.wrapping_add(1);
    }

    pub(super) fn replace_serial_ports(&mut self, serial_ports: Vec<SerialPortInfo>) {
        self.serial_ports = serial_ports;
        self.serial_ports_loading = false;
        self.serial_ports_error = None;
    }

    pub(super) fn begin_serial_ports_refresh(&mut self) -> bool {
        if self.serial_ports_loading {
            return false;
        }
        self.serial_ports_loading = true;
        self.serial_ports_error = None;
        true
    }

    pub(super) fn fail_serial_ports_refresh(&mut self, error: String) {
        self.serial_ports_loading = false;
        self.serial_ports_error = Some(error);
    }

    pub(super) fn update_connection(&mut self, updated: SavedConnection) -> bool {
        if !self.connections.update(updated) {
            return false;
        }
        self.connections_revision = self.connections_revision.wrapping_add(1);
        true
    }

    #[cfg(test)]
    pub(super) fn connections_reordered_into_group(
        &self,
        source_ids: &[String],
        group_id: &Option<String>,
    ) -> Vec<SavedConnection> {
        let mut staying = self
            .connections()
            .iter()
            .filter(|connection| {
                &connection.group_id == group_id && !source_ids.contains(&connection.id)
            })
            .cloned()
            .collect::<Vec<_>>();
        staying.sort_by_key(|connection| connection.sort_order);

        for connection in self
            .connections()
            .iter()
            .filter(|connection| source_ids.contains(&connection.id))
        {
            let mut moved = connection.clone();
            moved.group_id = group_id.clone();
            staying.push(moved);
        }
        staying
    }

    #[cfg(test)]
    pub(super) fn group_is_descendant(&self, candidate_id: &str, ancestor_id: &str) -> bool {
        let mut current = Some(candidate_id);
        for _ in 0..=64 {
            let Some(id) = current else {
                return false;
            };
            if id == ancestor_id {
                return true;
            }
            current = self
                .groups
                .iter()
                .find(|group| group.id == id)
                .and_then(|group| group.parent_id.as_deref());
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use nyaterm_core::{AiExecutionProfile, ConnectionType, Group, SavedConnection};

    use super::ConnectionCatalogState;

    fn connection(id: &str, group_id: Option<&str>, sort_order: i32) -> SavedConnection {
        SavedConnection {
            extensions: Default::default(),
            tags: Vec::new(),
            id: id.to_string(),
            name: id.to_string(),
            config: ConnectionType::LocalTerminal {
                shell_path: String::new(),
                shell_args: String::new(),
                working_dir: None,
                ai_execution_profile: AiExecutionProfile::Auto,
                encoding: String::new(),
                dynamic_tab_title: false,
            },
            group_id: group_id.map(ToOwned::to_owned),
            description: None,
            tree_order: None,
            sort_order,
            icon: None,
            icon_auto_detect: None,
            auth: None,
            recording: None,
            ssh_algorithms: None,
            allow_short_rsa_host_keys: false,
            ssh_compatibility_mode: false,
            ssh_profile: Default::default(),
            terminal_type: None,
            sftp: Default::default(),
            network: None,
            post_login: None,
            asset: None,
            created_at_ms: None,
            updated_at_ms: None,
            last_used_at_ms: None,
        }
    }

    #[test]
    fn replacing_the_catalog_rebuilds_lookup_and_keeps_item_updates_visible() {
        let records = (0..128)
            .map(|n| connection(&format!("host-{n}"), None, n))
            .collect();
        let mut catalog = ConnectionCatalogState::new(records, vec![]);
        assert_eq!(catalog.connection_by_id("host-77").unwrap().sort_order, 77);
        assert!(catalog.update_connection(connection("host-77", None, 1)));
        assert_eq!(catalog.connection_by_id("host-77").unwrap().sort_order, 1);
        assert_eq!(catalog.connections_revision(), 1);
        catalog.replace_loaded(vec![connection("other", None, 5)], vec![]);
        assert!(catalog.connection_by_id("host-77").is_none());
        assert_eq!(catalog.connection_by_id("other").unwrap().sort_order, 5);
        assert!(!catalog.update_connection(connection("host-77", None, 2)));
        assert_eq!(catalog.connections_revision(), 2);
    }

    #[test]
    fn connection_updates_replace_only_loaded_entries() {
        let mut catalog =
            ConnectionCatalogState::new(vec![connection("connection-1", None, 0)], Vec::new());
        let mut updated = connection("connection-1", Some("group-1"), 3);
        updated.name = "Updated".to_string();

        assert!(catalog.update_connection(updated));
        assert_eq!(catalog.connections()[0].name, "Updated");
        assert_eq!(
            catalog.connections()[0].group_id.as_deref(),
            Some("group-1")
        );
        assert!(!catalog.update_connection(connection("missing", None, 0)));
    }

    #[test]
    fn connection_move_candidates_preserve_catalog_until_persisted() {
        let catalog = ConnectionCatalogState::new(
            vec![
                connection("a", None, 0),
                connection("target-1", Some("target"), 1),
                connection("b", None, 2),
                connection("target-0", Some("target"), 0),
            ],
            Vec::new(),
        );

        let ordered = catalog.connections_reordered_into_group(
            &["b".to_string(), "a".to_string()],
            &Some("target".to_string()),
        );

        assert_eq!(
            ordered
                .iter()
                .map(|connection| connection.id.as_str())
                .collect::<Vec<_>>(),
            ["target-0", "target-1", "a", "b"]
        );
        assert!(catalog.connections()[0].group_id.is_none());
    }

    #[test]
    fn serial_port_refresh_tracks_loading_success_and_error() {
        let mut catalog = ConnectionCatalogState::new(Vec::new(), Vec::new());

        assert!(catalog.begin_serial_ports_refresh());
        assert!(catalog.serial_ports_loading());
        assert!(!catalog.begin_serial_ports_refresh());

        catalog.fail_serial_ports_refresh("enumeration failed".to_string());
        assert!(!catalog.serial_ports_loading());
        assert_eq!(catalog.serial_ports_error(), Some("enumeration failed"));

        catalog.replace_serial_ports(vec![
            nyaterm_transport::SerialPortInfo {
                port_name: "COM3".to_string(),
                product: Some("USB-SERIAL CH340".to_string()),
                ..Default::default()
            },
            nyaterm_transport::SerialPortInfo {
                port_name: "COM4".to_string(),
                ..Default::default()
            },
        ]);
        assert_eq!(
            catalog
                .serial_ports()
                .iter()
                .map(|port| port.port_name.as_str())
                .collect::<Vec<_>>(),
            ["COM3", "COM4"]
        );
        assert_eq!(catalog.serial_ports_error(), None);
    }

    #[test]
    fn descendant_checks_stop_at_cycles_and_find_real_ancestors() {
        let catalog = ConnectionCatalogState::new(
            Vec::new(),
            vec![
                Group {
                    id: "parent".to_string(),
                    name: "Parent".to_string(),
                    parent_id: None,
                    tree_order: None,
                    sort_order: 0,
                    created_at_ms: None,
                    updated_at_ms: None,
                },
                Group {
                    id: "child".to_string(),
                    name: "Child".to_string(),
                    parent_id: Some("parent".to_string()),
                    tree_order: None,
                    sort_order: 0,
                    created_at_ms: None,
                    updated_at_ms: None,
                },
                Group {
                    id: "cycle-a".to_string(),
                    name: "Cycle A".to_string(),
                    parent_id: Some("cycle-b".to_string()),
                    tree_order: None,
                    sort_order: 0,
                    created_at_ms: None,
                    updated_at_ms: None,
                },
                Group {
                    id: "cycle-b".to_string(),
                    name: "Cycle B".to_string(),
                    parent_id: Some("cycle-a".to_string()),
                    tree_order: None,
                    sort_order: 0,
                    created_at_ms: None,
                    updated_at_ms: None,
                },
            ],
        );

        assert!(catalog.group_is_descendant("child", "parent"));
        assert!(!catalog.group_is_descendant("parent", "child"));
        assert!(!catalog.group_is_descendant("cycle-a", "missing"));
    }
}
