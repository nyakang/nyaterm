use crate::features::view_widgets::dialogs::ConfirmationOptions;
use nyaterm_i18n::t;

use gpui::{Context, Window};
use nyaterm_core::models::ssh_runtime::SshRuntimeMode;
use nyaterm_core::{ConnectionType, SavedConnection};

use crate::features::{NyaTermApp, session::SavedConnectionStartOptions};

// Keep ordinary selections quick while making large accidental launches reviewable.
const BULK_CONNECTION_CONFIRM_THRESHOLD: usize = 20;

impl NyaTermApp {
    pub(in crate::features) fn prepare_connection_context_menu(
        &mut self,
        connection_id: String,
        cx: &mut Context<Self>,
    ) {
        self.connection_state
            .prepare_list_connection_context_menu(connection_id);
        cx.notify();
    }

    pub(in crate::features) fn resolve_saved_connection_targets(
        &mut self,
        connection_ids: &[String],
        cx: &mut Context<Self>,
    ) -> Option<Vec<SavedConnection>> {
        let connections = connection_ids
            .iter()
            .map(|id| self.connection_state.connection_by_id(id).cloned())
            .collect::<Option<Vec<_>>>();
        match connections {
            Some(connections) if !connections.is_empty() => Some(connections),
            _ => {
                self.shell
                    .set_status("connection is no longer available".to_string());
                cx.notify();
                None
            }
        }
    }

    pub(in crate::features) fn edit_saved_connection_by_id(
        &mut self,
        connection_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .resolve_saved_connection_targets(&[connection_id.to_string()], cx)
            .is_some()
        {
            self.open_connection_editor(Some(connection_id.to_string()), None, false, window, cx);
        }
    }

    pub(in crate::features) fn copy_connections_by_ids(
        &mut self,
        connection_ids: &[String],
        clear_selection: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(connections) = self.resolve_saved_connection_targets(connection_ids, cx) {
            if clear_selection {
                self.submit_connection_copies(connections, cx);
            } else {
                self.submit_connection_copies_preserving_selection(connections, cx);
            }
        }
    }

    pub(in crate::features) fn start_saved_connections_by_ids(
        &mut self,
        connection_ids: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(connections) = self.resolve_saved_connection_targets(connection_ids, cx) else {
            return;
        };
        if connections.len() > BULK_CONNECTION_CONFIRM_THRESHOLD {
            let ids = connection_ids.to_vec();
            self.open_confirm_dialog(
                (
                    t!("savedConnections.connectSelected").to_string(),
                    t!(
                        "savedConnections.connectSelectedConfirm",
                        count = connections.len()
                    )
                    .to_string(),
                    t!("savedConnections.connectSelected").to_string(),
                    ConfirmationOptions::default_action(false),
                    move |app, window, cx| {
                        // Resolve again after confirmation; never start a deleted or stale record.
                        if let Some(connections) = app.resolve_saved_connection_targets(&ids, cx) {
                            app.start_resolved_saved_connections(connections, window, cx);
                        }
                        true
                    },
                ),
                window,
                cx,
            );
            return;
        }
        self.start_resolved_saved_connections(connections, window, cx);
    }

    pub(in crate::features) fn open_saved_connection_file_manager_by_id(
        &mut self,
        connection_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Resolve at activation time: an open menu must not retain an old endpoint
        // or bypass a file-access policy changed since the menu was opened.
        let connection = self
            .connection_state
            .connection_by_id(connection_id)
            .cloned();
        let error = match connection.as_ref() {
            None => Some(t!("savedConnections.fileManagerConnectionUnavailable")),
            Some(connection) if !matches!(connection.config, ConnectionType::Ssh { .. }) => {
                Some(t!("savedConnections.fileManagerRequiresSsh"))
            }
            Some(connection) if !connection.sftp.enabled => {
                Some(t!("savedConnections.fileManagerSftpDisabled"))
            }
            Some(_) => None,
        };
        if let Some(error) = error {
            self.shell.set_status(error.to_string());
            cx.notify();
            return;
        }
        if let Some(connection) = connection {
            self.start_saved_connection_with_options(
                connection,
                SavedConnectionStartOptions {
                    ssh_runtime_mode: Some(SshRuntimeMode::Sftp),
                    ..Default::default()
                },
                window,
                cx,
            );
        }
    }

    fn start_resolved_saved_connections(
        &mut self,
        mut connections: Vec<SavedConnection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if connections.len() == 1 {
            self.start_saved_connection(connections.remove(0), window, cx);
        } else {
            let started = self.start_saved_connection_starts(connections, window, cx);
            self.shell
                .set_status(format!("starting {started} connection(s)"));
        }
    }

    pub(in crate::features) fn start_group_connections(
        &mut self,
        group_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let connections = self
            .connection_state
            .saved_connections_in_group_tree(&group_id);
        if connections.is_empty() {
            self.shell
                .set_status("group has no connections".to_string());
            cx.notify();
            return;
        }
        let started = self.start_saved_connection_starts(connections, window, cx);
        self.shell
            .set_status(format!("starting {started} connection(s) from group"));
    }

    pub(in crate::features) fn open_connection_group_open_confirm(
        &mut self,
        group_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(group) = self
            .connection_state
            .groups()
            .iter()
            .find(|group| group.id == group_id)
        else {
            return;
        };
        let connection_count = self
            .connection_state
            .saved_connections_in_group_tree(&group_id)
            .len();
        if connection_count == 0 {
            return;
        }
        let label = group.name.clone();
        let description = t!(
            "savedConnections.openAllConnectionsConfirm",
            name = label,
            count = connection_count
        )
        .to_string();
        self.open_confirm_dialog(
            (
                t!("savedConnections.openAllConnections").to_string(),
                description,
                t!("savedConnections.openAllConnections").to_string(),
                ConfirmationOptions::default_action(false),
                move |app, window, cx| {
                    app.start_group_connections(group_id.clone(), window, cx);
                    true
                },
            ),
            window,
            cx,
        );
    }

    fn start_saved_connection_starts(
        &mut self,
        connections: Vec<SavedConnection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> usize {
        let mut started = 0usize;
        for connection in connections {
            self.start_saved_connection_with_options(
                connection,
                SavedConnectionStartOptions::default(),
                window,
                cx,
            );
            started = started.saturating_add(1);
        }
        started
    }
}

#[cfg(test)]
mod tests;
