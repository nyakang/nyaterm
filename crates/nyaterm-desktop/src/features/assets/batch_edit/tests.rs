use super::basis::compute_batch_basis;
use super::draft::{AssetBatchEditDraft, BatchEditMode};
use super::fields::{BatchFieldKey, FieldBasis};
use nyaterm_core::models::connection_batch::{
    BatchField, ConnectionBatchKind, apply_connection_batch_edit,
};
use nyaterm_core::models::{ConnectionType, SavedConnection};
use std::collections::HashMap;

fn connection(id: &str, kind: &str) -> SavedConnection {
    serde_json::from_value(
        serde_json::json!({"id": id, "name": id, "type": kind, "host": "host", "username": "user"}),
    )
    .unwrap()
}
fn started(connections: &[SavedConnection]) -> AssetBatchEditDraft {
    let mut draft = started_lazy(connections);
    for (kind, _) in draft.counts().to_vec() {
        draft.prepare_scope(Some(kind), connections);
    }
    draft
}
fn started_lazy(connections: &[SavedConnection]) -> AssetBatchEditDraft {
    let ids = connections.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
    let (basis, values, bools) = compute_batch_basis(connections, &ids, None);
    let mut draft = AssetBatchEditDraft::default();
    draft.start(ids, basis, values, bools, None);
    draft.initialize_scopes(connections);
    draft
}

#[test]
fn spice_batch_draft_separates_ports_and_clipboard_directions() {
    let connections: [SavedConnection; 1] = [serde_json::from_value(serde_json::json!({
        "id":"s", "name":"SPICE", "type":"spice",
        "endpoint":{"host":"guest", "port":5900,"tls_port":5901},
        "settings":{"clipboard":"bidirectional"}
    }))
    .unwrap()];
    let mut draft = started(&connections);
    assert_eq!(draft.display_kind(), Some(ConnectionBatchKind::Spice));
    draft.set_mode(BatchFieldKey::SpiceTcpPort, BatchEditMode::Clear);
    draft.set_bool_value(BatchFieldKey::SpiceClipboardToGuest, false);
    draft.set_mode(BatchFieldKey::SpiceReconnectAttempts, BatchEditMode::Set);
    draft.set_value(BatchFieldKey::SpiceReconnectAttempts, "8".into());
    let edits = draft.build_edits().unwrap();
    let edit = &edits[&Some(ConnectionBatchKind::Spice)];
    assert_eq!(edit.spice.tcp_port, BatchField::Clear);
    assert_eq!(edit.spice.tls_port, BatchField::Unchanged);
    assert_eq!(edit.spice.clipboard_to_guest, BatchField::Set(false));
    assert_eq!(edit.spice.clipboard_from_guest, BatchField::Unchanged);
    assert_eq!(edit.spice.reconnect_attempts, BatchField::Set(8));
}
#[test]
fn scopes_preserve_drafts_and_only_apply_to_original_protocols() {
    let connections = [
        connection("a", "ssh"),
        connection("b", "rdp"),
        connection("c", "ssh"),
    ];
    let mut draft = started(&connections);
    assert_eq!(draft.display_kind(), Some(ConnectionBatchKind::Ssh));
    assert_eq!(draft.counts().len(), 2);
    draft.set_mode(BatchFieldKey::Description, BatchEditMode::Set);
    draft.set_value(BatchFieldKey::Description, "common".into());
    draft.set_kind(ConnectionBatchKind::Ssh);
    draft.set_mode(BatchFieldKey::Port, BatchEditMode::Set);
    draft.set_value(BatchFieldKey::Port, "2222".into());
    draft.set_kind(ConnectionBatchKind::Rdp);
    draft.set_mode(BatchFieldKey::Username, BatchEditMode::Set);
    draft.set_value(BatchFieldKey::Username, "rdp-user".into());
    draft.set_kind(ConnectionBatchKind::Ssh);
    assert_eq!(draft.value(BatchFieldKey::Port), "2222");
    assert_eq!(draft.summary(), (3, 3));
    let edits = draft.build_edits().unwrap();
    for original in connections {
        let mut value = original.clone();
        let kind = ConnectionBatchKind::from_config(&value.config);
        apply_connection_batch_edit(&mut value, &edits[&Some(kind)]);
        assert_eq!(ConnectionBatchKind::from_config(&value.config), kind);
        match value.config {
            ConnectionType::Ssh { port, username, .. } => {
                assert_eq!(port, 2222);
                assert_eq!(username, "user");
                assert_eq!(value.description.as_deref(), Some("common"));
            }
            ConnectionType::Rdp { port, username, .. } => {
                assert_eq!(port, 3389);
                assert_eq!(username, "rdp-user");
            }
            _ => unreachable!(),
        }
    }
}
#[test]
fn three_states_require_explicit_clear_and_keep_removes_patch() {
    let mut draft = started(&[connection("a", "ssh")]);
    assert!(draft.build_edits().is_err());
    draft.set_mode(BatchFieldKey::Description, BatchEditMode::Set);
    assert!(draft.build_edits().is_err());
    draft.set_value(BatchFieldKey::Description, "value".into());
    assert!(draft.build_edits().is_ok());
    draft.set_value(BatchFieldKey::Description, "  ".into());
    assert!(draft.build_edits().is_err());
    draft.set_mode(BatchFieldKey::Description, BatchEditMode::Clear);
    assert_eq!(
        draft.build_edits().unwrap()[&Some(ConnectionBatchKind::Ssh)].description,
        BatchField::Clear
    );
    draft.set_mode(BatchFieldKey::Description, BatchEditMode::Keep);
    assert!(!draft.has_edits());
    assert!(draft.build_edits().is_err());
}
#[test]
fn mixed_booleans_require_choice_and_secret_drafts_are_discarded() {
    run_patch_builder_test(mixed_booleans_require_choice_and_secret_drafts_are_discarded_case);
}

fn run_patch_builder_test(test: fn()) {
    // The patch builder is a large generated match. In debug builds its stack
    // frame can exceed the default 2 MiB test-thread stack after the SPICE
    // fields were added, so give this case enough headroom.
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(test)
        .expect("spawn test thread")
        .join()
        .expect("test thread should not panic");
}

fn mixed_booleans_require_choice_and_secret_drafts_are_discarded_case() {
    let mut draft = AssetBatchEditDraft::default();
    draft.start(
        vec!["a".into()],
        HashMap::from([(BatchFieldKey::IconAutoDetect, FieldBasis::Mixed)]),
        HashMap::new(),
        HashMap::new(),
        None,
    );
    draft.set_mode(BatchFieldKey::IconAutoDetect, BatchEditMode::Set);
    assert!(draft.build_edits().is_err());
    draft.set_bool_value(BatchFieldKey::IconAutoDetect, false);
    assert!(draft.build_edits().is_ok());
    draft.set_mode(BatchFieldKey::Password, BatchEditMode::Set);
    draft.set_value(BatchFieldKey::Password, "  secret  ".into());
    assert_eq!(draft.replacement_password(), "  secret  ");
    assert_eq!(draft.value(BatchFieldKey::Password), "");
    draft.set_mode(BatchFieldKey::Password, BatchEditMode::Keep);
    assert_eq!(draft.replacement_password(), "");
    draft.set_value(BatchFieldKey::Password, "replacement".into());
    draft.start(vec![], HashMap::new(), HashMap::new(), HashMap::new(), None);
    assert_eq!(draft.replacement_password(), "");
}
#[test]
fn protocol_counts_deduplicate_nonadjacent_protocols() {
    let draft = started(&[
        connection("a", "ssh"),
        connection("b", "rdp"),
        connection("c", "ssh"),
    ]);
    assert_eq!(
        draft.counts(),
        &[(ConnectionBatchKind::Ssh, 2), (ConnectionBatchKind::Rdp, 1)]
    );
}

#[test]
fn selectable_enum_values_are_accepted_by_the_patch_builder() {
    use super::options;
    use nyaterm_core::models::SshProfile;
    for (field, options) in [
        (
            BatchFieldKey::SshProfile,
            options::ssh_profile_select_options(),
        ),
        (
            BatchFieldKey::TerminalType,
            options::terminal_type_select_options(SshProfile::Standard),
        ),
        (
            BatchFieldKey::SftpCwdFollow,
            options::sftp_cwd_follow_select_options(),
        ),
        (
            BatchFieldKey::SshAlgorithmMode,
            options::ssh_algorithm_mode_select_options(),
        ),
        (
            BatchFieldKey::FlowControl,
            options::flow_control_select_options(""),
        ),
        (
            BatchFieldKey::RecordingMode,
            options::recording_mode_select_options(""),
        ),
    ] {
        for option in options {
            let mut draft = AssetBatchEditDraft::default();
            draft.start(
                vec!["selected".into()],
                HashMap::from([(field, FieldBasis::Uniform)]),
                HashMap::new(),
                HashMap::new(),
                None,
            );
            draft.set_mode(field, BatchEditMode::Set);
            draft.set_value(field, option.value().to_string());
            assert!(draft.build_edits().is_ok(), "{field:?}: {}", option.value());
        }
    }
}

#[test]
fn ssh_compatibility_mode_builds_a_boolean_patch() {
    let connections = [connection("a", "ssh")];
    let mut draft = started(&connections);
    draft.set_bool_value(BatchFieldKey::SshCompatibility, true);

    let edits = draft.build_edits().unwrap();

    assert_eq!(
        edits[&Some(ConnectionBatchKind::Ssh)].ssh_compatibility_mode,
        BatchField::Set(true)
    );
}

#[test]
fn allow_short_rsa_host_keys_builds_a_boolean_patch() {
    let connections = [connection("a", "ssh")];
    let mut draft = started(&connections);
    draft.set_bool_value(BatchFieldKey::AllowShortRsaHostKeys, true);

    let edits = draft.build_edits().unwrap();

    assert_eq!(
        edits[&Some(ConnectionBatchKind::Ssh)].allow_short_rsa_host_keys,
        BatchField::Set(true)
    );
}

#[test]
fn batch_field_table_covers_every_editable_field_once() {
    use super::basis::batch_field_in_kind;
    use super::fields::{BatchFieldKey, DISPLAY_FIELDS, EDITABLE_FIELDS, batch_rows};
    use crate::models::ConnectionEditorSection;

    let mut covered: Vec<BatchFieldKey> = Vec::new();
    // Browser is excluded on purpose: one address per connection is not a field
    // a selection shares.
    for tab in super::batch_editable_kinds() {
        for section in ConnectionEditorSection::for_kind(tab, false) {
            let rows = batch_rows(tab, *section);
            assert!(!rows.is_empty(), "{tab:?} {section:?} has no batch rows");
            let mut seen: Vec<BatchFieldKey> = Vec::new();
            for row in rows {
                for spec in row.fields {
                    assert_eq!(
                        spec.action,
                        spec.key.action(),
                        "action mismatch for {:?} in {tab:?} {section:?}",
                        spec.key
                    );
                    assert!(
                        !seen.contains(&spec.key),
                        "{:?} appears twice in {tab:?} {section:?}",
                        spec.key
                    );
                    assert!(
                        batch_field_in_kind(tab.batch_kind(), spec.key),
                        "{:?} is not applicable to {tab:?}",
                        spec.key
                    );
                    seen.push(spec.key);
                    if !covered.contains(&spec.key) {
                        covered.push(spec.key);
                    }
                }
            }
        }
    }

    let mut expected = EDITABLE_FIELDS.to_vec();
    expected.extend(DISPLAY_FIELDS);
    for field in &expected {
        assert!(
            covered.contains(field),
            "{field:?} is missing from every row"
        );
    }
    for field in &covered {
        assert!(
            expected.contains(field),
            "{field:?} is not an exposed field"
        );
    }
}

#[test]
fn every_batch_field_section_is_reachable_for_its_kind() {
    use super::basis::batch_field_in_kind;
    use super::fields::{DISPLAY_FIELDS, EDITABLE_FIELDS};
    use crate::models::{ConnectionEditorSection, ConnectionKindTab};

    for field in DISPLAY_FIELDS.into_iter().chain(EDITABLE_FIELDS) {
        let mut reachable = false;
        for tab in ConnectionKindTab::ALL {
            if !batch_field_in_kind(tab.batch_kind(), field) {
                continue;
            }
            let sections: Vec<ConnectionEditorSection> =
                ConnectionEditorSection::for_kind(tab, false).to_vec();
            assert!(
                sections.contains(&field.section()),
                "{field:?} sits in {:?}, which {tab:?} does not render",
                field.section()
            );
            reachable = true;
        }
        assert!(
            reachable,
            "{field:?} is not reachable from any protocol tab"
        );
    }
}

#[test]
fn editor_surface_parity() {
    batch_field_table_covers_every_editable_field_once();
    every_batch_field_section_is_reachable_for_its_kind();
    connection_tab_and_batch_kind_round_trip();
    reset_actions_expose_the_same_default_that_clear_writes();
}

#[test]
fn connection_tab_and_batch_kind_round_trip() {
    use crate::models::ConnectionKindTab;

    for tab in ConnectionKindTab::ALL {
        assert_eq!(ConnectionKindTab::from_batch_kind(tab.batch_kind()), tab);
    }
}

#[test]
fn reset_actions_expose_the_same_default_that_clear_writes() {
    use super::basis::field_display_value;
    use super::fields::{BatchFieldAction, BatchFieldKey};
    use crate::models::ConnectionKindTab;

    let cases = [
        (ConnectionKindTab::Ssh, BatchFieldKey::Port),
        (ConnectionKindTab::Ssh, BatchFieldKey::Backspace),
        (ConnectionKindTab::Rdp, BatchFieldKey::RdpWidth),
        (ConnectionKindTab::Rdp, BatchFieldKey::RdpDisplayMode),
        (ConnectionKindTab::Ftp, BatchFieldKey::FtpPassiveMode),
        (ConnectionKindTab::Ftp, BatchFieldKey::FtpConnectTimeout),
        (ConnectionKindTab::Adb, BatchFieldKey::AdbScreenMaxSize),
        (ConnectionKindTab::Adb, BatchFieldKey::AdbScreenQuality),
    ];
    for (tab, field) in cases {
        assert_eq!(field.action(), BatchFieldAction::ResetDefault);
        let connection = fixture(tab);
        let default = crate::features::assets::batch_edit::field_policy::batch_field_default_value(
            field, tab,
        )
        .expect("default");
        let edit = clear_for(field);
        let mut value = connection.clone();
        apply_connection_batch_edit(&mut value, &edit);
        assert_eq!(
            field_display_value(&value, field).as_deref(),
            Some(default.as_str()),
            "clear/default mismatch for {field:?}"
        );
    }
}

fn clear_for(field: BatchFieldKey) -> nyaterm_core::models::connection_batch::ConnectionBatchEdit {
    use nyaterm_core::models::connection_batch::ConnectionBatchEdit;

    let mut edit = ConnectionBatchEdit::default();
    match field {
        BatchFieldKey::Port => edit.port = BatchField::Clear,
        BatchFieldKey::Backspace => edit.backspace_mode = BatchField::Clear,
        BatchFieldKey::RdpWidth => edit.rdp_display_width = BatchField::Clear,
        BatchFieldKey::RdpDisplayMode => edit.rdp_display_mode = BatchField::Clear,
        BatchFieldKey::FtpPassiveMode => edit.ftp_passive_mode = BatchField::Clear,
        BatchFieldKey::FtpConnectTimeout => edit.ftp_connect_timeout_ms = BatchField::Clear,
        BatchFieldKey::AdbScreenMaxSize => edit.adb_screen_max_size = BatchField::Clear,
        BatchFieldKey::AdbScreenQuality => edit.adb_screen_quality = BatchField::Clear,
        _ => unreachable!("no clear fixture for {field:?}"),
    }
    edit
}

fn fixture(tab: crate::models::ConnectionKindTab) -> SavedConnection {
    let mut value = serde_json::json!({
        "id": "fixture",
        "name": "fixture",
        "type": kind_id(tab),
        "host": "host",
        "username": "user",
    });
    if tab == crate::models::ConnectionKindTab::Adb {
        value["device"] = serde_json::json!({"kind": "usb", "serial": "device"});
    }
    serde_json::from_value(value).unwrap()
}

fn kind_id(tab: crate::models::ConnectionKindTab) -> &'static str {
    match tab {
        crate::models::ConnectionKindTab::Ssh => "ssh",
        crate::models::ConnectionKindTab::Rdp => "rdp",
        crate::models::ConnectionKindTab::Adb => "adb",
        crate::models::ConnectionKindTab::Ftp => "ftp",
        _ => "ssh",
    }
}

fn rdp_connection(id: &str, backend: &str, mode: &str, nla: bool) -> SavedConnection {
    serde_json::from_value(serde_json::json!({
        "id": id, "name": id, "type": "rdp", "host": "example.test", "username": "user",
        "backend": backend, "display": { "mode": mode }, "security": { "use_nla": nla }
    }))
    .unwrap()
}

#[test]
fn rdp_scope_compares_applicable_members_and_preserves_dormant_patches() {
    let connections = [
        rdp_connection("a", "builtin", "fixed", true),
        rdp_connection("b", "mstsc", "fixed", false),
        rdp_connection("c", "windows", "fixed", true),
    ];
    let mut draft = started(&connections);
    draft.set_kind(ConnectionBatchKind::Rdp);
    let state = draft.rdp_applicability(BatchFieldKey::RdpUseNla).unwrap();
    assert_eq!((state.applicable, state.total), (2, 3));
    assert_eq!(draft.basis(BatchFieldKey::RdpUseNla), FieldBasis::Uniform);
    assert!(draft.bool_value(BatchFieldKey::RdpUseNla));
    draft.set_mode(BatchFieldKey::RdpUseNla, BatchEditMode::Set);
    draft.set_bool_value(BatchFieldKey::RdpUseNla, false);
    draft.set_mode(BatchFieldKey::RdpBackend, BatchEditMode::Set);
    draft.set_value(BatchFieldKey::RdpBackend, "mstsc".into());
    draft.refresh_rdp_basis(&connections);
    assert_eq!(
        draft
            .rdp_applicability(BatchFieldKey::RdpUseNla)
            .unwrap()
            .applicable,
        0
    );
    assert!(!draft.field_available(BatchFieldKey::RdpUseNla));
    draft.set_mode(BatchFieldKey::RdpUseNla, BatchEditMode::Clear);
    draft.set_bool_value(BatchFieldKey::RdpUseNla, true);
    assert_eq!(draft.mode(BatchFieldKey::RdpUseNla), BatchEditMode::Set);
    assert!(!draft.bool_value(BatchFieldKey::RdpUseNla));
    assert_eq!(
        draft.build_edits().unwrap()[&Some(ConnectionBatchKind::Rdp)].rdp_use_nla,
        BatchField::Set(false)
    );
    assert!(!draft.bool_value(BatchFieldKey::RdpUseNla));
    draft.set_mode(BatchFieldKey::RdpBackend, BatchEditMode::Clear);
    draft.refresh_rdp_basis(&connections);
    assert_eq!(
        draft
            .rdp_applicability(BatchFieldKey::RdpUseNla)
            .unwrap()
            .applicable,
        3
    );
    assert!(draft.field_available(BatchFieldKey::RdpUseNla));
    assert_eq!(draft.basis(BatchFieldKey::RdpUseNla), FieldBasis::Mixed);
    assert!(!draft.bool_value(BatchFieldKey::RdpUseNla));
    draft.set_mode(BatchFieldKey::RdpUseNla, BatchEditMode::Keep);
    assert!(!draft.current_bool_is_set(BatchFieldKey::RdpUseNla));
    assert_eq!(
        draft.build_edits().unwrap()[&Some(ConnectionBatchKind::Rdp)].rdp_use_nla,
        BatchField::Unchanged
    );
}

#[test]
fn rdp_dimensions_follow_native_fixed_and_cleared_display_dependencies() {
    let connections = [
        rdp_connection("a", "builtin", "native", true),
        rdp_connection("b", "windows", "fit-window", true),
        rdp_connection("c", "mstsc", "fixed", true),
    ];
    let mut draft = started(&connections);
    draft.set_kind(ConnectionBatchKind::Rdp);
    assert_eq!(
        draft
            .rdp_applicability(BatchFieldKey::RdpWidth)
            .unwrap()
            .applicable,
        1
    );
    draft.set_mode(BatchFieldKey::RdpWidth, BatchEditMode::Set);
    draft.set_value(BatchFieldKey::RdpWidth, "1600".into());
    draft.set_mode(BatchFieldKey::RdpDisplayMode, BatchEditMode::Clear);
    draft.refresh_rdp_basis(&connections);
    assert_eq!(
        draft
            .rdp_applicability(BatchFieldKey::RdpWidth)
            .unwrap()
            .applicable,
        0
    );
    assert!(!draft.field_available(BatchFieldKey::RdpWidth));
    assert_eq!(draft.value(BatchFieldKey::RdpWidth), "1600");
    draft.set_mode(BatchFieldKey::RdpDisplayMode, BatchEditMode::Set);
    draft.set_value(BatchFieldKey::RdpDisplayMode, "fixed".into());
    draft.refresh_rdp_basis(&connections);
    assert_eq!(
        draft
            .rdp_applicability(BatchFieldKey::RdpWidth)
            .unwrap()
            .applicable,
        2
    );
    assert_eq!(draft.value(BatchFieldKey::RdpWidth), "1600");
    draft.set_mode(BatchFieldKey::RdpBackend, BatchEditMode::Set);
    draft.set_value(BatchFieldKey::RdpBackend, "builtin".into());
    draft.refresh_rdp_basis(&connections);
    assert_eq!(
        draft
            .rdp_applicability(BatchFieldKey::RdpWidth)
            .unwrap()
            .applicable,
        3
    );
    let patch = draft
        .build_edits()
        .unwrap()
        .remove(&Some(ConnectionBatchKind::Rdp))
        .unwrap();
    assert_eq!(patch.rdp_display_width, BatchField::Set(1600));
}

#[test]
fn mstsc_only_fields_start_disabled_and_recover_after_backend_change() {
    let connections = [rdp_connection("a", "mstsc", "native", true)];
    let mut draft = started(&connections);
    draft.set_kind(ConnectionBatchKind::Rdp);
    assert!(!draft.field_available(BatchFieldKey::RdpUseNla));
    assert!(!draft.field_available(BatchFieldKey::RdpWidth));
    assert!(draft.field_available(BatchFieldKey::RdpBackend));
    draft.set_mode(BatchFieldKey::RdpUseNla, BatchEditMode::Set);
    assert_eq!(draft.mode(BatchFieldKey::RdpUseNla), BatchEditMode::Keep);
    draft.set_mode(BatchFieldKey::RdpBackend, BatchEditMode::Set);
    draft.set_value(BatchFieldKey::RdpBackend, "builtin".into());
    draft.refresh_rdp_basis(&connections);
    assert!(draft.field_available(BatchFieldKey::RdpUseNla));
    assert!(draft.field_available(BatchFieldKey::RdpWidth));
    assert!(draft.bool_value(BatchFieldKey::RdpUseNla));
    draft.set_mode(BatchFieldKey::RdpUseNla, BatchEditMode::Set);
    assert!(draft.build_edits().is_ok());
}

// Regressions for session isolation and batch patch semantics.
#[test]
fn regression_common_scope_keeps_common_fields_editable() {
    let mut draft = started(&[connection("review", "ssh")]);
    assert!(draft.set_scope(None));
    assert_ne!(
        draft.basis(BatchFieldKey::Description),
        FieldBasis::Inapplicable
    );
    assert_ne!(draft.basis(BatchFieldKey::Group), FieldBasis::Inapplicable);
}

#[test]
fn regression_ftp_endpoint_fields_are_available() {
    let draft = started(&[connection("review", "ftp")]);
    assert_ne!(draft.basis(BatchFieldKey::Port), FieldBasis::Inapplicable);
    assert_ne!(
        draft.basis(BatchFieldKey::Username),
        FieldBasis::Inapplicable
    );
}

#[test]
fn regression_ftp_account_selection_is_applied() {
    let mut connection = connection("review", "ftp");
    let mut draft = started(std::slice::from_ref(&connection));
    draft.set_value(BatchFieldKey::Account, "review-account".into());
    let edits = draft.build_edits().unwrap();
    let report =
        apply_connection_batch_edit(&mut connection, &edits[&Some(ConnectionBatchKind::Ftp)]);
    assert_eq!(report.skipped_fields, 0);
    assert_eq!(
        connection
            .auth
            .as_ref()
            .and_then(|auth| auth.saved_account_id()),
        Some("review-account")
    );
}

#[test]
fn regression_reset_port_updates_visible_value() {
    let mut connection = connection("review", "ssh");
    if let ConnectionType::Ssh { port, .. } = &mut connection.config {
        *port = 2222;
    }
    let mut draft = started(&[connection]);
    draft.reset_field(BatchFieldKey::Port);
    assert_eq!(draft.value(BatchFieldKey::Port), "22");
}

#[test]
fn regression_batch_validation_and_summary_invalidate_after_edit_and_undo() {
    let mut draft = started(&[connection("a", "ssh"), connection("b", "ftp")]);
    assert!(!draft.valid_for_save());
    assert_eq!(draft.summary(), (0, 0));
    draft.set_value(BatchFieldKey::Port, "2222".into());
    assert!(draft.valid_for_save());
    assert_eq!(draft.summary(), (1, 1));
    draft.undo_field(BatchFieldKey::Port);
    assert!(!draft.valid_for_save());
    assert_eq!(draft.summary(), (0, 0));
    assert!(draft.set_scope(None));
    draft.set_value(BatchFieldKey::Description, "common".into());
    assert!(draft.valid_for_save());
    assert_eq!(draft.summary(), (2, 1));
    assert_eq!(draft.scope_summaries(), vec![(None, 2, 1)]);
}

#[test]
fn regression_reset_preserves_unrelated_input_entity_and_uncommitted_text() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::{TestAppCleanup, TestConfigDir};
    use gpui::TestAppContext;
    let dir = TestConfigDir::new("nyaterm-batch-stable-input");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, dir.path(), "local");
    app.update(&mut cx, |app, cx| {
        let connections = [connection("a", "ssh")];
        let ids = vec!["a".to_string()];
        app.connection_state
            .replace_loaded(connections.to_vec(), Vec::new());
        app.start_batch_panel(ids, cx)
    })
    .update(&mut cx, |panel, cx| {
        let field = |field| super::field_policy::batch_field_text_input_id(field);
        let port = panel.controls.field(&field(BatchFieldKey::Port)).unwrap();
        let username = field(BatchFieldKey::Username);
        let other = panel.controls.field(&username).unwrap();
        port.update(cx, |input, cx| input.set_content_silent("2222", cx));
        other.update(cx, |input, cx| input.set_content_silent("uncommitted", cx));
        panel.reset_asset_batch_field(BatchFieldKey::Port, cx);
        assert_eq!(port.read(cx).value(cx), "22");
        assert_eq!(panel.controls.field(&username).unwrap(), other);
        assert_eq!(other.read(cx).value(cx), "uncommitted");
        panel.undo_asset_batch_field(BatchFieldKey::Port, cx);
        assert_eq!(other.read(cx).value(cx), "uncommitted");
    });
}

#[test]
#[ignore = "synthetic batch preparation and cached render-state cost probe"]
fn batch_preparation_cost_probe() {
    use std::time::Instant;
    for count in [10, 1000, 10000] {
        let connections = (0..count)
            .map(|index| {
                connection(
                    &format!("synthetic-{index}"),
                    ["ssh", "rdp", "ftp"][index % 3],
                )
            })
            .collect::<Vec<_>>();
        let start = Instant::now();
        let mut draft = started_lazy(&connections);
        let prepare_us = start.elapsed().as_micros();
        draft.set_value(BatchFieldKey::Port, "2222".into());
        std::hint::black_box(draft.summary());
        std::hint::black_box(draft.valid_for_save());
        let start = Instant::now();
        for _ in 0..1000 {
            std::hint::black_box(draft.summary());
            std::hint::black_box(draft.valid_for_save());
        }
        let cached_us = start.elapsed().as_micros();
        let start = Instant::now();
        draft.prepare_scope(Some(ConnectionBatchKind::Ftp), &connections);
        let first_scope_us = start.elapsed().as_micros();
        let start = Instant::now();
        for _ in 0..100 {
            draft.set_scope(Some(ConnectionBatchKind::Ftp));
            draft.set_scope(Some(ConnectionBatchKind::Ssh));
        }
        println!(
            "batch count={count} prepare_us={prepare_us} cached_state_1000_us={cached_us} first_ftp_scope_us={first_scope_us} switch_scope_200_us={}",
            start.elapsed().as_micros()
        );
    }
}

#[test]
fn regression_inactive_batch_scopes_prepare_once_without_losing_common_edits() {
    let connections = [connection("a", "ssh"), connection("b", "rdp")];
    let mut draft = started_lazy(&connections);
    assert!(!draft.set_scope(Some(ConnectionBatchKind::Rdp)));
    assert!(draft.set_scope(None));
    draft.set_value(BatchFieldKey::Description, "common edit".into());
    draft.prepare_scope(Some(ConnectionBatchKind::Rdp), &connections);
    assert!(draft.set_scope(Some(ConnectionBatchKind::Rdp)));
    draft.set_value(BatchFieldKey::Port, "3390".into());
    assert!(draft.set_scope(None));
    assert_eq!(draft.value(BatchFieldKey::Description), "common edit");
    draft.prepare_scope(Some(ConnectionBatchKind::Rdp), &connections);
    assert!(draft.set_scope(Some(ConnectionBatchKind::Rdp)));
    assert_eq!(draft.value(BatchFieldKey::Port), "3390");
    assert_eq!(draft.summary(), (2, 2));
}

use nyaterm_connections_gpui::batch_editor::fields::BatchFieldSection as _;

#[gpui::test]
fn switching_scope_detaches_old_controls_and_restores_only_the_local_replacement(
    cx: &mut gpui::TestAppContext,
) {
    use super::field_policy::batch_field_text_input_id;
    use crate::features::test_support::app_with_visible_local_session;
    use gpui::AppContext as _;
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_ui::{NyaInputEvent, NyaSelectEvent};

    let dir = TestTempDir::new("nyaterm-batch-scope");
    let app = app_with_visible_local_session(cx, dir.path(), "scope");
    let panel = cx.update_entity(&app, |app, cx| {
        app.sync_component_theme(cx);
        app.connection_state
            .replace_loaded(vec![connection("a", "ssh")], Vec::new());
        app.start_batch_panel(vec!["a".into()], cx)
    });
    let observation =
        cx.update(|cx| cx.observe(&app, |_, _| panic!("scope edit notified workspace")));
    let password_id = batch_field_text_input_id(BatchFieldKey::Password);
    let (password, scope) = cx.update_entity(&panel, |panel, _| {
        (
            panel.controls.field(&password_id).unwrap(),
            panel
                .controls
                .selects
                .field(&"asset-batch.select.kind".into())
                .unwrap(),
        )
    });
    cx.update_entity(&password, |input, cx| {
        assert!(input.is_masked());
        input.set_content_silent("fixture", cx);
        cx.emit(NyaInputEvent::Changed("fixture".into()));
    });
    cx.update_entity(&scope, |_, cx| {
        cx.emit(NyaSelectEvent::Changed(Some("common".into())))
    });
    cx.update_entity(&password, |input, cx| {
        assert!(input.value(cx).is_empty());
        cx.emit(NyaInputEvent::Changed("obsolete".into()));
    });
    cx.update_entity(&scope, |_, cx| {
        cx.emit(NyaSelectEvent::Changed(Some("ssh".into())))
    });
    cx.update_entity(&panel, |panel, cx| {
        assert_eq!(panel.draft.display_kind(), None);
        assert!(panel.draft.replacement_password().is_empty());
        panel.set_asset_batch_scope(Some(ConnectionBatchKind::Ssh), cx);
    });
    let restored = cx.update_entity(&panel, |panel, cx| {
        let restored = panel.controls.field(&password_id).unwrap();
        assert_ne!(restored, password);
        assert!(restored.read(cx).is_masked());
        assert_eq!(restored.read(cx).value(cx), "fixture");
        restored
    });
    drop(observation);
    cx.update_entity(&panel, |panel, cx| panel.close(cx));
    cx.update_entity(&app, |app, cx| {
        assert!(app.start_workspace.batch_panel().is_none());
        assert!(panel.read(cx).draft.replacement_password().is_empty());
        assert!(restored.read(cx).value(cx).is_empty());
        app.shutdown_blocking_jobs(cx).detach();
    });
    cx.run_until_parked();
}

#[test]
fn submitted_batch_refreshes_the_catalog_after_close_without_replacing_the_next_draft() {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::{TestAppCleanup, TestConfigDir};
    use gpui::TestAppContext;
    use nyaterm_store::StoreDomain;
    use std::time::{Duration, Instant};

    let dir = TestConfigDir::new("nyaterm-batch-background");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, dir.path(), "local");
    let connections = vec![connection("a", "ssh"), connection("b", "ssh")];
    let initial = connections.clone();
    app.read_with(&cx, |app, _| app.store_blocking_client())
        .request_mutation_fn(StoreDomain::Connections, move |store| {
            store.save_connections_atomic(&initial)
        })
        .unwrap();
    let first = app.update(&mut cx, |app, cx| {
        app.sync_component_theme(cx);
        app.connection_state.replace_loaded(connections, Vec::new());
        app.start_batch_panel(vec!["a".into()], cx)
    });
    first.update(&mut cx, |panel, cx| {
        panel
            .draft
            .set_value(BatchFieldKey::Description, "saved".into());
        panel.save(cx);
    });
    // Close and reopen before letting the GPUI executor deliver the store reply.
    let next = app.update(&mut cx, |app, cx| {
        assert!(first.read(cx).draft.saving());
        app.close_asset_batch_edit(cx);
        app.start_batch_panel(vec!["b".into()], cx)
    });
    next.update(&mut cx, |panel, _| {
        panel
            .draft
            .set_value(BatchFieldKey::Description, "pending".into());
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if app.read_with(&cx, |app, _| {
            assert_eq!(app.start_workspace.batch_panel(), Some(&next));
            app.connection_state
                .connections()
                .iter()
                .any(|c| c.id == "a" && c.description.as_deref() == Some("saved"))
        }) {
            break;
        }
        assert!(Instant::now() < deadline, "batch refresh timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
    next.read_with(&cx, |panel, _| {
        assert_eq!(panel.draft.value(BatchFieldKey::Description), "pending");
        assert!(!panel.draft.saving());
        assert!(panel.draft.error().is_none());
    });
    app.update(&mut cx, |app, cx| app.shutdown_blocking_jobs(cx))
        .detach();
    cx.run_until_parked();
}
