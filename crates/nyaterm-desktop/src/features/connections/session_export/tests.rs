use super::{
    job::{Failure, Pending},
    workbook,
};
use crate::features::test_support::app_with_visible_local_session;
use gpui::{AppContext as _, Context, IntoElement, Render, TestAppContext, Window, div};
use nyaterm_connections_gpui::session_export::ExportAction;
use nyaterm_core::{
    SavedConnection,
    session_export::{
        ExportReferences, SessionExportOptions, SessionExportRow, SessionExportScope,
        SessionExportSecretOptions,
    },
    test_support::TestTempDir,
};
use nyaterm_store::{
    ConnectionStore, StoreRuntime,
    session_export::{ExportData, ExportKey, ExportRow},
};
use nyaterm_ui::nya_root;
use serde_json::json;
use std::{
    io::{Cursor, Read},
    sync::atomic::Ordering,
};
use zip::ZipArchive;

fn fixture() -> SavedConnection {
    serde_json::from_value(json!({"id":"hidden-id","type":"ssh","host":"2001:db8::a","port":2022,"name":"=1+1",
      "username":"00123","description":"https://example.com","tags":["中文"],"future":"opaque-secret",
      "auth":{"mode":"password","password":"synthetic-secret","otp_id":"hidden-otp"},
      "post_login":{"command":"login-script"}})).unwrap()
}

fn xml(bytes: Vec<u8>) -> String {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut result = String::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).unwrap();
        if entry.name().ends_with(".xml") || entry.name().ends_with(".rels") {
            entry.read_to_string(&mut result).unwrap();
        }
    }
    result
}

#[test]
fn excel_job_writes_private_typed_workbooks_without_implicit_secrets_or_formulas() {
    let root = TestTempDir::new("nyaterm-session-export-xlsx");
    let db = ConnectionStore::open_with_portable_key_path(&root, Some(root.join("key"))).unwrap();
    db.save_master_password(Some("synthetic-master")).unwrap();
    db.save_connection(&fixture()).unwrap();
    let runtime = StoreRuntime::spawn_opened(db).unwrap();
    let store = runtime.blocking_client();
    let output = root.join("导出 Excel");
    std::fs::create_dir(&output).unwrap();
    #[cfg(windows)]
    crate::platform::windows_acl::grant_inheritable_modify_only(&output);
    let prepare = |name: &str, options| {
        Pending::prepare(
            store.clone(),
            output.join(name),
            vec!["hidden-id".into()],
            options,
        )
    };
    let public = prepare("public", Default::default()).unwrap();
    let cancelled = public.clone();
    let calls = std::cell::Cell::new(0);
    assert!(matches!(
        cancelled.write(&store, None, "en", || {
            calls.set(calls.get() + 1);
            calls.get() < 3
        }),
        Err(Failure::Stale)
    ));
    assert_eq!(std::fs::read_dir(&output).unwrap().count(), 0);
    let collision = public.clone();
    public.write(&store, None, "zh-CN", || true).unwrap();
    let path = output.join("public.xlsx");
    #[cfg(windows)]
    crate::platform::windows_acl::assert_current_user_only(&path, false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let file = std::fs::read(&path).unwrap();
    assert!(matches!(
        collision.write(&store, None, "en", || true),
        Err(Failure::Exists)
    ));
    assert!(std::fs::read(&path).unwrap() == file);
    let text = xml(file);
    for expected in [
        "连接总览",
        "中文",
        "=1+1",
        "00123",
        "2001:db8::a",
        "C0001",
        "<v>2022</v>",
        "<autoFilter",
        "state=\"frozen\"",
    ] {
        assert!(text.contains(expected), "missing {expected}");
    }
    for excluded in [
        "<f>",
        "<hyperlink",
        "synthetic-secret",
        "synthetic-master",
        "hidden-id",
        "hidden-otp",
        "opaque-secret",
        "login-script",
        "登录密码",
        "excel.",
    ] {
        assert!(!text.contains(excluded));
    }
    let private = prepare(
        "private.xlsx",
        SessionExportOptions {
            secrets: SessionExportSecretOptions {
                passwords: true,
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .unwrap();
    assert!(matches!(
        private
            .clone()
            .write(&store, Some("incorrect".into()), "en", || true),
        Err(Failure::Password)
    ));
    let private_path = output.join("private.xlsx");
    assert!(!private_path.exists());
    private
        .write(&store, Some("synthetic-master".into()), "en", || true)
        .unwrap();
    #[cfg(windows)]
    crate::platform::windows_acl::assert_current_user_only(&private_path, false);
    let text = xml(std::fs::read(private_path).unwrap());
    assert!(text.contains("synthetic-secret") && text.contains("Login password"));
    assert!(!text.contains("SSH private key") && !text.contains("synthetic-master"));
    runtime.close_blocking().unwrap();
}

fn make_row(connection: &SavedConnection) -> ExportRow {
    ExportRow {
        info: SessionExportRow::project(
            connection,
            String::new(),
            ExportReferences::default(),
            Default::default(),
        ),
        password: None,
        key_index: None,
    }
}

#[test]
fn localized_workbooks_only_write_explicitly_enabled_credential_columns() {
    let mut row = make_row(&fixture());
    row.password = Some("fixture-password".into());
    row.key_index = Some(0);
    let mut data = ExportData {
        rows: vec![row],
        keys: vec![ExportKey {
            name: "fixture".into(),
            key: Some("fixture-key\nsecond-line".into()),
            passphrase: Some("fixture-passphrase".into()),
        }],
        options: Default::default(),
    };
    for (mask, locale) in ["en", "zh-CN", "zh-TW", "fr", "ja", "ko", "pt-BR", "ru"]
        .iter()
        .enumerate()
    {
        let secrets = SessionExportSecretOptions {
            passwords: mask & 1 != 0,
            keys: mask & 2 != 0,
            passphrases: mask & 4 != 0,
        };
        data.options.secrets = secrets;
        let mut bytes = Vec::new();
        workbook::write(&data, locale, &mut bytes).unwrap();
        let text = xml(bytes);
        assert!(!text.contains("excel."));
        assert_eq!(text.contains("fixture-password"), secrets.passwords);
        assert_eq!(text.contains("fixture-key\nsecond-line"), secrets.keys);
        assert_eq!(text.contains("fixture-passphrase"), secrets.passphrases);
        assert_eq!(text.contains("K0001"), secrets.keys || secrets.passphrases);
    }
}

#[test]
fn oversize_text_is_rejected_even_when_the_excess_is_a_surrogate_pair() {
    let mut row = make_row(&fixture());
    row.info.name = "🌏".repeat(16384);
    let data = ExportData {
        rows: vec![row],
        keys: Vec::new(),
        options: Default::default(),
    };
    assert!(matches!(
        workbook::write(&data, "en", Vec::new()),
        Err(rust_xlsxwriter::XlsxError::MaxStringLengthExceeded)
    ));
}

#[test]
#[ignore = "large workbook smoke test"]
fn ten_thousand_connections() {
    let fixture = fixture();
    let data = ExportData {
        rows: (0..10000).map(|_| make_row(&fixture)).collect(),
        keys: Vec::new(),
        options: Default::default(),
    };
    let mut bytes = Vec::new();
    workbook::write(&data, "en", &mut bytes).unwrap();
    let text = xml(bytes);
    assert!(text.contains("C10000") && text.contains("A10001"));
}

struct Workspace;
impl Render for Workspace {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

#[gpui::test]
fn session_export_dialog_filters_and_revokes_on_lock(cx: &mut TestAppContext) {
    let root = TestTempDir::new("nyaterm-session-export-dialog");
    let app = app_with_visible_local_session(cx, &root, "excel");
    app.update(cx, |app, cx| {
        app.sync_component_theme(cx);
        app.connection_state
            .replace_loaded(vec![fixture()], Vec::new());
    });
    let (_, ref mut cx) = cx.add_window_view(|window, cx| {
        let workspace = cx.new(|_| Workspace);
        nya_root(workspace, window, cx)
    });
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_session_export(
                SessionExportScope::Selected(vec!["deleted".into()]),
                window,
                cx,
            );
            assert!(app.connection_state.export.is_none());
            app.open_session_export(SessionExportScope::All, window, cx)
        })
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        app.update(cx, |app, cx| app.submit_session_export(window, cx));
    });
    assert!(cx.platform().did_prompt_for_new_path());
    cx.platform().simulate_new_path_selection(|_| None);
    cx.run_until_parked();
    cx.update(|window, cx| {
        let _ = window.draw(cx);
        app.update(cx, |app, cx| {
            let state = app.connection_state.export.as_mut().unwrap();
            assert!(state.enabled() && !state.options.secrets.any());
            assert!(state.password.read(cx).is_masked());
            let active = state.active.clone();
            assert!(active.load(Ordering::Acquire));
            state.change(ExportAction::Invert, cx);
            app.refresh_session_export(cx);
            assert!(!app.connection_state.export.as_ref().unwrap().enabled());
            let state = app.connection_state.export.as_mut().unwrap();
            state.change(ExportAction::All, cx);
            state
                .scope
                .update(cx, |input, cx| input.set_selected_value(None, cx));
            app.refresh_session_export(cx);
            assert!(!app.connection_state.export.as_ref().unwrap().enabled());
            let state = app.connection_state.export.as_mut().unwrap();
            state.scope.update(cx, |input, cx| {
                input.set_selected_value(Some("all".into()), cx)
            });
            app.refresh_session_export(cx);
            app.submit_session_export(window, cx);
            app.lock_security_secrets(window, cx);
            assert!(app.connection_state.export.is_none());
            assert!(!active.load(Ordering::Acquire));
        });
    });
    let path = root.join("late.xlsx");
    cx.platform()
        .simulate_new_path_selection(|_| Some(path.clone()));
    cx.run_until_parked();
    assert!(!path.exists());
}
