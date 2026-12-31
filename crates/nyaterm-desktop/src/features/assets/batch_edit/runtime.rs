use super::{
    AssetBatchEditDraft,
    basis::{batch_skip_reasons_label, compute_batch_basis},
    panel::{AssetBatchEditEvent, AssetBatchEditPanel},
    snapshot::AssetBatchEditSnapshot,
};
use crate::features::NyaTermApp;
use crate::features::local_form::{AppearanceChanged, FormAppearance};
use gpui::{
    App, AppContext as _, Context, Entity, EntityId, PathPromptOptions, SharedString, Window,
};
use nyaterm_core::models::connection_batch::{
    ConnectionBatchKind, ConnectionBatchSkipCounts, apply_connection_batch_edit,
    validate_connection_batch_edit,
};
use nyaterm_i18n::t;
use nyaterm_store::StoreDomain;
use nyaterm_ui::notification::NyaNotificationKind;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::features) struct AssetBatchSaveSummary {
    pub updated_connections: usize,
    pub unchanged_connections: usize,
    pub skipped_fields: usize,
    pub skipped_reasons: ConnectionBatchSkipCounts,
}

impl AssetBatchSaveSummary {
    fn message(&self) -> String {
        let summary = t!(
            "assets.batch.saved",
            updated = self.updated_connections,
            unchanged = self.unchanged_connections,
            skippedFields = self.skipped_fields
        )
        .to_string();
        let reasons = batch_skip_reasons_label(self.skipped_reasons);
        if reasons.is_empty() {
            summary
        } else {
            format!("{summary} {reasons}")
        }
    }
}

struct PreparedAssetBatchUpdates {
    connections: Vec<nyaterm_core::models::SavedConnection>,
    summary: AssetBatchSaveSummary,
}

impl NyaTermApp {
    pub(in crate::features) fn open_asset_batch_edit(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.start_workspace.batch_panel().is_some() {
            self.activate_asset_batch_edit_window(cx);
            return;
        }
        let ids = self.start_workspace.selected_asset_ids();
        if ids.is_empty() || !self.start_workspace.batch_window.begin_open() {
            return;
        }
        let panel = self.start_batch_panel(ids, cx);
        let app = cx.entity();
        cx.defer(move |cx| super::window::open(app, panel, cx));
        cx.notify();
    }

    pub(super) fn start_batch_panel(
        &mut self,
        ids: Vec<String>,
        cx: &mut Context<Self>,
    ) -> Entity<AssetBatchEditPanel> {
        let connections = self.connection_state.connections();
        let (basis, values, bools) = compute_batch_basis(connections, &ids, None);
        let mut draft = AssetBatchEditDraft::default();
        draft.start(ids, basis, values, bools, Some(cx.focus_handle()));
        draft.initialize_scopes(connections);
        let snapshot = AssetBatchEditSnapshot::project(self, &draft);
        let appearance = FormAppearance::from_app(self);
        let panel = cx.new(|cx| AssetBatchEditPanel::new(draft, appearance, snapshot, cx));
        let events = cx.subscribe(&panel, Self::on_asset_batch_event);
        self.start_workspace.asset_batch = Some(super::super::ActiveBatch {
            panel: panel.clone(),
            _events: events,
        });
        panel
    }

    pub(in crate::features) fn sync_batch_appearance(&self, cx: &mut App) {
        if let Some(panel) = self.start_workspace.batch_panel() {
            let appearance = FormAppearance::from_app(self);
            if panel.read(cx).appearance != appearance {
                panel.update(cx, |panel, cx| {
                    panel.appearance = appearance;
                    cx.emit(AppearanceChanged);
                    panel.seed_asset_batch_inputs(
                        AssetBatchEditSnapshot::project(self, &panel.draft),
                        cx,
                    );
                    cx.notify();
                });
            }
        }
    }

    fn on_asset_batch_event(
        &mut self,
        panel: Entity<AssetBatchEditPanel>,
        event: &AssetBatchEditEvent,
        cx: &mut Context<Self>,
    ) {
        if self.start_workspace.batch_panel() != Some(&panel) {
            return;
        }
        match *event {
            AssetBatchEditEvent::Close => self.close_asset_batch_edit(cx),
            _ if panel.read(cx).closed || panel.read(cx).draft.saving() => {}
            AssetBatchEditEvent::Browse(ticket) => {
                self.prompt_asset_batch_custom_drive_path(panel.entity_id(), ticket, cx)
            }
            AssetBatchEditEvent::Save => self.save_asset_batch_edit(&panel, cx),
            AssetBatchEditEvent::Scope(kind) => {
                panel.update(cx, |panel, cx| {
                    panel
                        .draft
                        .prepare_scope(kind, self.connection_state.connections());
                    if panel.change_scope(kind, cx) {
                        panel.reseed_asset_batch_inputs(
                            AssetBatchEditSnapshot::project(self, &panel.draft),
                            cx,
                        );
                    }
                });
            }
            AssetBatchEditEvent::RefreshRdp => {
                panel.update(cx, |panel, cx| {
                    panel
                        .draft
                        .refresh_rdp_basis(self.connection_state.connections());
                    panel.reseed_asset_batch_inputs(
                        AssetBatchEditSnapshot::project(self, &panel.draft),
                        cx,
                    );
                });
            }
        }
    }

    pub(in crate::features) fn close_asset_batch_edit(&mut self, cx: &mut Context<Self>) {
        let handle = self.start_workspace.batch_window.handle();
        self.start_workspace.batch_window.clear();
        if let Some(session) = self.start_workspace.asset_batch.take() {
            session.panel.update(cx, |panel, cx| panel.discard(cx));
        }
        if let Some(handle) = handle {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            });
        }
        cx.notify();
    }

    fn prompt_asset_batch_custom_drive_path(
        &mut self,
        origin: EntityId,
        ticket: u64,
        cx: &mut Context<Self>,
    ) {
        let options = PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(SharedString::from(
                t!("dialog.rdpCustomDrivePickPrompt").to_string(),
            )),
        };
        let receiver = cx.prompt_for_paths(options);
        self.shell
            .set_status(t!("dialog.rdpCustomDriveSelecting").to_string());
        cx.spawn(async move |this, cx| {
            let selected = receiver
                .await
                .ok()
                .and_then(Result::ok)
                .flatten()
                .and_then(|paths| paths.into_iter().next());
            let _ = this.update(cx, |app, cx| {
                let Some(panel) = app.start_workspace.batch_panel() else {
                    return;
                };
                if panel.entity_id() != origin || !panel.read(cx).accepts_directory(ticket) {
                    return;
                }
                if let Some(path) = selected {
                    let path = path.display().to_string();
                    panel.update(cx, |panel, cx| panel.apply_directory(path.clone(), cx));
                    app.shell
                        .set_status(t!("dialog.rdpCustomDriveSelected", path = path).to_string());
                } else {
                    app.shell
                        .set_status(t!("dialog.rdpCustomDriveSelectionCancelled").to_string());
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn save_asset_batch_edit(
        &mut self,
        panel: &Entity<AssetBatchEditPanel>,
        cx: &mut Context<Self>,
    ) {
        let Some(edits) = panel.update(cx, |panel, cx| {
            let edits = panel.prepare_save(cx)?;
            panel
                .reseed_asset_batch_inputs(AssetBatchEditSnapshot::project(self, &panel.draft), cx);
            Some(edits)
        }) else {
            return;
        };
        let targets = panel.read(cx).draft.targets().to_vec();
        let origin = panel.entity_id();
        let request = nyaterm_store::store_mutation(StoreDomain::Connections, move |store| {
            let prepared = prepare_asset_batch_updates(store, &targets, &edits)?;
            store.save_connections_atomic(&prepared.connections)?;
            Ok(prepared.summary)
        });
        let queued = self.submit_store_request(
            0,
            request,
            move |app, event, cx| app.finish_asset_batch_save(origin, event.outcome, cx),
            cx,
        );
        if !queued {
            panel.update(cx, |panel, cx| {
                panel.draft.set_saving(false);
                panel.reseed_asset_batch_inputs(
                    AssetBatchEditSnapshot::project(self, &panel.draft),
                    cx,
                );
            });
        }
    }

    pub(in crate::features) fn finish_asset_batch_save(
        &mut self,
        origin: EntityId,
        outcome: Result<AssetBatchSaveSummary, nyaterm_store::StoreOperationError>,
        cx: &mut Context<Self>,
    ) {
        let current = self
            .start_workspace
            .batch_panel()
            .filter(|panel| panel.entity_id() == origin)
            .cloned();
        match outcome {
            Ok(summary) => {
                if current.is_some() {
                    self.close_asset_batch_edit(cx);
                }
                self.report_asset_batch_result(summary, false, cx);
                let reload = nyaterm_store::store_request(StoreDomain::Connections, |store| {
                    store.load_sessions()
                });
                let queued = self.submit_store_request(
                    0,
                    reload,
                    move |app, event, cx| {
                        app.finish_asset_batch_refresh(summary, event.outcome, cx);
                    },
                    cx,
                );
                if !queued {
                    self.report_asset_batch_result(summary, true, cx);
                }
            }
            Err(error) => {
                let message = t!("assets.batch.saveFailed", error = error.to_string()).to_string();
                if let Some(panel) = current {
                    panel.update(cx, |panel, cx| {
                        panel.draft.set_saving(false);
                        panel.draft.set_error(Some(message.into()));
                        panel.reseed_asset_batch_inputs(
                            AssetBatchEditSnapshot::project(self, &panel.draft),
                            cx,
                        );
                    });
                } else {
                    self.shell.set_status(message.clone());
                    self.notify_background_operation(
                        "asset-batch-save",
                        NyaNotificationKind::Error,
                        message,
                        cx,
                    );
                }
            }
        }
        cx.notify();
    }

    pub(in crate::features) fn finish_asset_batch_refresh(
        &mut self,
        summary: AssetBatchSaveSummary,
        outcome: Result<nyaterm_core::SessionsConfig, nyaterm_store::StoreOperationError>,
        cx: &mut Context<Self>,
    ) {
        match outcome {
            Ok(sessions) => {
                self.apply_loaded_sessions(sessions, cx);
                self.report_asset_batch_result(summary, false, cx);
            }
            Err(_) => self.report_asset_batch_result(summary, true, cx),
        }
        cx.notify();
    }

    fn report_asset_batch_result(
        &mut self,
        summary: AssetBatchSaveSummary,
        refresh_failed: bool,
        cx: &mut Context<Self>,
    ) {
        let message = if refresh_failed {
            format!("{} {}", summary.message(), t!("assets.batch.refreshFailed"))
        } else {
            summary.message()
        };
        self.shell.set_status(message.clone());
        // The asset list has no terminal status bar. Keep partial-result feedback
        // visible on the main window, including when a newer editor is open.
        self.notify_background_operation(
            "asset-batch-save",
            if refresh_failed || summary.skipped_fields > 0 {
                NyaNotificationKind::Warning
            } else {
                NyaNotificationKind::Success
            },
            message,
            cx,
        );
    }
}

fn prepare_asset_batch_updates(
    store: &nyaterm_store::ConnectionStore,
    targets: &[(String, ConnectionBatchKind)],
    edits: &std::collections::HashMap<
        Option<ConnectionBatchKind>,
        nyaterm_core::models::connection_batch::ConnectionBatchEdit,
    >,
) -> Result<PreparedAssetBatchUpdates, nyaterm_store::StorageError> {
    let mut latest = Vec::with_capacity(targets.len());
    for (id, kind) in targets {
        let connection = store.get_connection(id)?.ok_or_else(|| {
            nyaterm_store::StorageError::InvalidData(t!("assets.batch.conflict").to_string())
        })?;
        if ConnectionBatchKind::from_config(&connection.config) != *kind {
            return Err(nyaterm_store::StorageError::InvalidData(
                t!("assets.batch.conflict").to_string(),
            ));
        }
        latest.push((connection, *kind));
    }
    for edit in edits.values() {
        validate_connection_batch_edit(edit).map_err(nyaterm_store::StorageError::InvalidData)?;
        store.validate_connection_batch_references(edit)?;
    }
    let mut changed = Vec::new();
    let mut summary = AssetBatchSaveSummary::default();
    for (mut connection, kind) in latest {
        let original = connection.clone();
        for edit in [edits.get(&None), edits.get(&Some(kind))]
            .into_iter()
            .flatten()
        {
            let report = apply_connection_batch_edit(&mut connection, edit);
            summary.skipped_fields += report.skipped_fields;
            summary.skipped_reasons.merge(report.skipped_reasons);
        }
        if connection != original {
            if let nyaterm_core::models::ConnectionType::Et { et, .. } = &connection.config {
                et.validate()
                    .map_err(|error| nyaterm_store::StorageError::InvalidData(error.into()))?;
            }
            if let nyaterm_core::models::ConnectionType::Spice {
                endpoint, settings, ..
            } = &connection.config
            {
                settings.security.validate(endpoint).map_err(|_| {
                    nyaterm_store::StorageError::InvalidData(
                        t!("spice.validation.security").to_string(),
                    )
                })?;
                endpoint.validate_persistent_identity().map_err(|_| {
                    nyaterm_store::StorageError::InvalidData(
                        t!("spice.validation.identity").to_string(),
                    )
                })?;
            }
            changed.push(connection);
            summary.updated_connections += 1;
        } else {
            summary.unchanged_connections += 1;
        }
    }
    Ok(PreparedAssetBatchUpdates {
        connections: changed,
        summary,
    })
}

#[cfg(test)]
mod tests {
    use super::prepare_asset_batch_updates;
    use nyaterm_core::models::SavedConnection;
    use nyaterm_core::models::connection_batch::{
        BatchField, ConnectionBatchEdit, ConnectionBatchKind, ConnectionBatchSkipReason,
    };
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_store::ConnectionStore;
    use std::collections::HashMap;

    #[test]
    fn spice_batch_open_seeds_editable_connection_fields_and_reseeds_after_undo() {
        use crate::features::assets::batch_edit::basis::parse_batch_kind;
        use crate::features::assets::batch_edit::field_policy::batch_field_text_input_id;
        use crate::features::assets::batch_edit::fields::BatchFieldKey;
        use crate::features::test_support::app_with_visible_local_session;
        use crate::test_support::{TestAppCleanup, TestConfigDir};
        use gpui::TestAppContext;

        let dir = TestConfigDir::new("nyaterm-spice-batch-inputs");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "local");
        let connections: Vec<SavedConnection> = vec![serde_json::from_value(serde_json::json!({
            "id":"spice", "name":"SPICE", "type":"spice",
            "endpoint":{"host":"guest","port":5900,"tls_port":5901},
            "settings":{"security":{"ca_pem":"certificate\nsecond line","certificate_subject":"CN=guest"}}
        })).unwrap()];
        app.update(&mut cx, |app, cx| {
            let ids = vec!["spice".into()];
            app.connection_state.replace_loaded(connections, Vec::new());
            app.start_batch_panel(ids, cx)
        })
        .update(&mut cx, |panel, cx| {
            for field in [
                BatchFieldKey::SpiceTcpPort,
                BatchFieldKey::SpiceTlsPort,
                BatchFieldKey::SpiceHttpProxy,
                BatchFieldKey::SpiceCaPem,
                BatchFieldKey::SpiceCertificateSubject,
                BatchFieldKey::SpiceReconnectAttempts,
            ] {
                assert!(
                    panel
                        .controls
                        .field(&batch_field_text_input_id(field))
                        .is_some(),
                    "{field:?}"
                );
            }
            let field = BatchFieldKey::SpiceTlsPort;
            let input = panel
                .controls
                .field(&batch_field_text_input_id(field))
                .unwrap();
            assert_eq!(input.read(cx).value(cx), "5901");
            input.update(cx, |state, cx| state.set_content_silent("5999", cx));
            panel.draft.set_value(field, "5999".into());
            panel.undo_asset_batch_field(field, cx);
            assert_eq!(input.read(cx).value(cx), "5901");
            let ca = panel
                .controls
                .field(&batch_field_text_input_id(BatchFieldKey::SpiceCaPem))
                .unwrap();
            assert_eq!(ca.read(cx).value(cx), "certificate\nsecond line");
        });
        assert_eq!(parse_batch_kind("spice"), Some(ConnectionBatchKind::Spice));
    }

    fn rdp(id: &str, backend: &str) -> SavedConnection {
        serde_json::from_value(serde_json::json!({
            "id": id, "name": id, "type": "rdp", "host": "example.test", "username": "user",
            "backend": backend, "description": "original", "future-option": { "enabled": true }
        }))
        .unwrap()
    }

    #[test]
    fn spice_batch_preparation_rejects_invalid_port_tls_combinations_before_any_write() {
        let dir = TestTempDir::new("nyaterm-batch-spice-tls");
        let store = ConnectionStore::open(dir.path()).unwrap();
        let original: SavedConnection = serde_json::from_value(serde_json::json!({
            "id":"spice", "name":"SPICE", "type":"spice",
            "endpoint":{"host":"guest","port":5900,"tls_port":5901}
        }))
        .unwrap();
        store.save_connections_atomic(&[original]).unwrap();
        let before = store.get_connection("spice").unwrap().unwrap();
        let targets = vec![("spice".into(), ConnectionBatchKind::Spice)];
        let edit = ConnectionBatchEdit {
            spice: nyaterm_core::models::connection_batch::spice::SpiceBatchEdit {
                tls_port: BatchField::Clear,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut edits = HashMap::from([(Some(ConnectionBatchKind::Spice), edit)]);
        assert!(prepare_asset_batch_updates(&store, &targets, &edits).is_err());
        assert_eq!(store.get_connection("spice").unwrap().unwrap(), before);
        edits
            .get_mut(&Some(ConnectionBatchKind::Spice))
            .unwrap()
            .spice
            .require_tls = BatchField::Set(false);
        let prepared = prepare_asset_batch_updates(&store, &targets, &edits).unwrap();
        assert_eq!(prepared.connections.len(), 1);
        assert_eq!(store.get_connection("spice").unwrap().unwrap(), before);
    }

    #[test]
    fn partial_field_skips_are_reported_when_every_connection_updates() {
        let dir = TestTempDir::new("nyaterm-batch-partial-fields");
        let store = ConnectionStore::open(dir.path()).unwrap();
        let originals = [rdp("a", "builtin"), rdp("b", "mstsc")];
        store.save_connections_atomic(&originals).unwrap();
        let originals =
            originals.map(|connection| store.get_connection(&connection.id).unwrap().unwrap());
        let targets = vec![
            ("a".into(), ConnectionBatchKind::Rdp),
            ("b".into(), ConnectionBatchKind::Rdp),
        ];
        let edits = HashMap::from([
            (
                None,
                ConnectionBatchEdit {
                    description: BatchField::Set("updated".into()),
                    ..Default::default()
                },
            ),
            (
                Some(ConnectionBatchKind::Rdp),
                ConnectionBatchEdit {
                    rdp_use_nla: BatchField::Set(false),
                    ..Default::default()
                },
            ),
        ]);
        let prepared = prepare_asset_batch_updates(&store, &targets, &edits).unwrap();
        assert_eq!(prepared.summary.updated_connections, 2);
        assert_eq!(prepared.summary.unchanged_connections, 0);
        assert_eq!(prepared.summary.skipped_fields, 1);
        assert_eq!(
            prepared
                .summary
                .skipped_reasons
                .count(ConnectionBatchSkipReason::MstscBackend),
            1
        );
        store
            .save_connections_atomic(&prepared.connections)
            .unwrap();
        for (original, expected_nla) in originals.iter().zip([false, true]) {
            let actual = store.get_connection(&original.id).unwrap().unwrap();
            let mut expected = original.clone();
            expected.description = Some("updated".into());
            assert_eq!(actual.created_at_ms, original.created_at_ms);
            assert!(actual.updated_at_ms >= original.updated_at_ms);
            expected.updated_at_ms = actual.updated_at_ms;
            if let nyaterm_core::models::ConnectionType::Rdp { security, .. } = &mut expected.config
            {
                security.use_nla = expected_nla;
            }
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn identical_values_and_all_skipped_fields_preserve_data_and_report_no_changes() {
        let dir = TestTempDir::new("nyaterm-batch-no-change");
        let store = ConnectionStore::open(dir.path()).unwrap();
        let originals = [rdp("a", "mstsc"), rdp("b", "mstsc")];
        store.save_connections_atomic(&originals).unwrap();
        let originals =
            originals.map(|connection| store.get_connection(&connection.id).unwrap().unwrap());
        let targets = vec![
            ("a".into(), ConnectionBatchKind::Rdp),
            ("b".into(), ConnectionBatchKind::Rdp),
        ];
        for (scope, edit, skipped) in [
            (
                None,
                ConnectionBatchEdit {
                    description: BatchField::Set("original".into()),
                    ..Default::default()
                },
                0,
            ),
            (
                Some(ConnectionBatchKind::Rdp),
                ConnectionBatchEdit {
                    rdp_use_nla: BatchField::Set(false),
                    ..Default::default()
                },
                2,
            ),
        ] {
            let prepared =
                prepare_asset_batch_updates(&store, &targets, &HashMap::from([(scope, edit)]))
                    .unwrap();
            assert!(prepared.connections.is_empty());
            assert_eq!(prepared.summary.updated_connections, 0);
            assert_eq!(prepared.summary.unchanged_connections, 2);
            assert_eq!(prepared.summary.skipped_fields, skipped);
            assert_eq!(
                prepared
                    .summary
                    .skipped_reasons
                    .count(ConnectionBatchSkipReason::MstscBackend),
                skipped
            );
            store
                .save_connections_atomic(&prepared.connections)
                .unwrap();
            for original in &originals {
                assert_eq!(
                    store.get_connection(&original.id).unwrap().unwrap(),
                    *original
                );
            }
        }
    }

    #[test]
    fn invalid_reference_rejects_all_updates_before_persistence() {
        let dir = TestTempDir::new("nyaterm-batch-reference-conflict");
        let store = ConnectionStore::open(dir.path()).unwrap();
        let original: SavedConnection = serde_json::from_value(serde_json::json!({
            "id": "a", "name": "a", "type": "ssh", "host": "example.test", "username": "user"
        }))
        .unwrap();
        store
            .save_connections_atomic(std::slice::from_ref(&original))
            .unwrap();
        let original = store.get_connection(&original.id).unwrap().unwrap();
        let edits = HashMap::from([
            (
                None,
                ConnectionBatchEdit {
                    description: BatchField::Set("updated".into()),
                    ..Default::default()
                },
            ),
            (
                Some(ConnectionBatchKind::Ssh),
                ConnectionBatchEdit {
                    account_id: BatchField::Set("missing-account".into()),
                    ..Default::default()
                },
            ),
        ]);
        assert!(
            prepare_asset_batch_updates(&store, &[("a".into(), ConnectionBatchKind::Ssh)], &edits)
                .is_err()
        );
        assert_eq!(store.get_connection("a").unwrap().unwrap(), original);
    }

    #[test]
    fn changed_protocol_or_deleted_target_rejects_the_whole_batch_without_writes() {
        let dir = TestTempDir::new("nyaterm-batch-conflict");
        let store = ConnectionStore::open(dir.path()).unwrap();
        let connection = |id, kind| {
            serde_json::from_value::<SavedConnection>(serde_json::json!({"id": id, "name": id, "type": kind, "host": "host", "username": "user"})).unwrap()
        };
        let a = connection("a", "ssh");
        let b = connection("b", "rdp");
        store.save_connections_atomic(&[a, b]).unwrap();
        let targets = vec![
            ("a".into(), ConnectionBatchKind::Ssh),
            ("b".into(), ConnectionBatchKind::Ssh),
        ];
        let edits = HashMap::from([(
            None,
            ConnectionBatchEdit {
                description: BatchField::Set("changed".into()),
                ..Default::default()
            },
        )]);
        assert!(prepare_asset_batch_updates(&store, &targets, &edits).is_err());
        assert!(
            store
                .get_connection("a")
                .unwrap()
                .unwrap()
                .description
                .is_none()
        );
        store.delete_connection("b").unwrap();
        assert!(prepare_asset_batch_updates(&store, &targets, &edits).is_err());
        assert!(
            store
                .get_connection("a")
                .unwrap()
                .unwrap()
                .description
                .is_none()
        );
    }
}
