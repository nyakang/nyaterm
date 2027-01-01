use super::NyaTermApp;
use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
use crate::models::{SessionLaunchConfig, SessionRuntimeMetadata};
use gpui::{
    AppContext as _, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Styled as _, TestAppContext, VisualTestContext, div,
};
use nyaterm_core::{AiExecutionProfile, AppRuntime, RuntimeMode};
use nyaterm_transport::{
    LocalSessionConfig, SerialSessionConfig, SshSessionConfig, TelnetSessionConfig,
};
use std::net::{TcpListener, TcpStream};
use std::path::Path;

struct SessionFocusHost {
    app: Entity<NyaTermApp>,
}

impl Render for SessionFocusHost {
    fn render(
        &mut self,
        _window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl IntoElement {
        let app = self.app.read(cx);
        div()
            .size_full()
            .child(div().track_focus(app.terminal.input_focus()))
            .child(div().track_focus(app.remote_desktop.focus()))
            .child(div().track_focus(app.session.prompt_credential_focus()))
            .child(div().track_focus(app.session.dialog_tab_actions_focus()))
    }
}

pub(crate) fn session_focus_test_window(
    cx: &mut TestAppContext,
    app: &Entity<NyaTermApp>,
) -> VisualTestContext {
    let app = app.clone();
    let (_, mut cx) = cx.add_window_view(move |_, _| SessionFocusHost { app });
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    cx
}

/// Build a visible local terminal session for GPUI tests.
pub(crate) fn app_with_visible_local_session(
    cx: &mut gpui::TestAppContext,
    root: &Path,
    session_id: &str,
) -> gpui::Entity<NyaTermApp> {
    app_with_visible_session(
        cx,
        root,
        session_id,
        SessionLaunchConfig::Local(LocalSessionConfig {
            name: "Local session".to_string(),
            ..LocalSessionConfig::default()
        }),
        None,
    )
}

/// A raw TCP byte sink exercises the actual queued writer on every OS. Only
/// desktop metadata is serial; attached hardware and serial drivers are unused.
pub(crate) fn loopback_serial_backend(
    app: &Entity<NyaTermApp>,
    cx: &mut TestAppContext,
) -> (String, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let manager = app.read_with(cx, |app, _| app.session.manager_handle());
    let info = manager
        .create_telnet_session(TelnetSessionConfig {
            host: "127.0.0.1".into(),
            port: listener.local_addr().unwrap().port(),
            raw_tcp: true,
            ..Default::default()
        })
        .unwrap();
    let (peer, _) = listener.accept().unwrap();
    app.update(cx, |app, _| {
        let mut metadata = app
            .session
            .metadata(app.session.active_id().unwrap())
            .unwrap()
            .clone();
        metadata.launch_config = SessionLaunchConfig::Serial(SerialSessionConfig {
            port_name: "/nyaterm-test-missing-serial-device".into(),
            ..Default::default()
        });
        metadata.source_connection_id = None;
        metadata.disconnected = false;
        app.session.register_session_metadata(&info.id, metadata);
    });
    (info.id, peer)
}

pub(crate) fn android_session_config_for_test(
    directory: &str,
) -> crate::models::session::AndroidSessionConfig {
    crate::models::session::AndroidSessionConfig {
        temporary: false,
        access: crate::models::session::AndroidSessionAccess::Adb(Box::new(
            crate::models::session::AdbSessionAccess {
                binding: nyaterm_android::adb::client::DeviceBinding {
                    server: "127.0.0.1:1".parse().unwrap(),
                    serial: "synthetic".into(),
                    transport_id: Some(7),
                    generation: 1,
                },
                client: nyaterm_android::adb::client::AdbClient::new(
                    "unused".into(),
                    "127.0.0.1:1".parse().unwrap(),
                ),
            },
        )),
        name: "Android fixture".into(),
        device_key: "android-device".into(),
        device: nyaterm_core::models::android::AdbDeviceSelector::Usb {
            serial: "synthetic".into(),
        },
        directory: directory.into(),
        screen: Default::default(),

        cols: 80,
        rows: 24,
    }
}

pub(crate) fn app_with_visible_android_session(
    cx: &mut TestAppContext,
    root: &Path,
    session_id: &str,
    directory: &str,
) -> Entity<NyaTermApp> {
    let config = android_session_config_for_test(directory);
    let app = app_with_visible_session(
        cx,
        root,
        session_id,
        SessionLaunchConfig::AdbShell(config.clone()),
        None,
    );
    app.update(cx, |app, _| {
        app.android.devices.insert(
            config.device_key.clone(),
            crate::features::android::DeviceLease {
                files: std::sync::Arc::new(nyaterm_files::adb::AdbFileService::new(
                    config.adb().expect("ADB session").binding.clone(),
                )),
                config: config.clone(),
                observed: true,
                owners: std::sync::Arc::new(()),
            },
        );
        app.android.views.insert(
            session_id.into(),
            crate::features::android::AndroidView {
                device_key: config.device_key,
                kind: nyaterm_core::models::android::AndroidViewKind::Shell,
            },
        );
    });
    app
}

/// Build a visible SSH terminal session for GPUI tests.
///
/// Unlike a local shell this session holds a backend, so tests that need a
/// session which configuration replacement must not disturb use this one.
pub(crate) fn app_with_visible_ssh_session(
    cx: &mut gpui::TestAppContext,
    root: &Path,
    session_id: &str,
) -> gpui::Entity<NyaTermApp> {
    let config = SshSessionConfig {
        name: session_id.to_string(),
        host: "example.test".to_string(),
        username: "tester".to_string(),
        ..SshSessionConfig::default()
    };
    app_with_visible_session(
        cx,
        root,
        session_id,
        SessionLaunchConfig::Ssh(Box::new(config.clone())),
        Some(config),
    )
}

/// A test application with no session at all.
///
/// Workspace fixtures that only care about tabs (browser, notes, editors) start
/// here and add exactly the tabs they need, so no session tab is implied by the
/// fixture itself.
pub(crate) fn app_without_sessions(
    cx: &mut gpui::TestAppContext,
    root: &Path,
) -> gpui::Entity<NyaTermApp> {
    let runtime = AppRuntime::from_parts_for_test(
        RuntimeMode::Portable,
        root.to_path_buf(),
        root.join("config"),
        root.join("logs"),
        root.join("cache"),
        None,
    );
    let stores = UiStoreHandles {
        startup_restore: cx.new(|_| StartupRestoreStore::default()),
        overlays: cx.new(|_| OverlayStore::default()),
    };
    let app = cx.new(|cx| NyaTermApp::new(runtime, stores, cx));
    cx.update_entity(&app, |app, _| {
        // Session lifecycle fixtures model an already acquired component. The
        // nonexistent helper prevents network/process work if a job escapes its gate.
        app.plugins.native_launch_fixture = Some(nyaterm_core::plugins::native::NativeLaunch {
            executable: root.join("fixture-helper-does-not-exist"),
            root: root.to_path_buf(),
            lease: std::sync::Arc::new(()),
        });
        let mut summary = app.settings.summary().clone();
        summary.cursor_blink = true;
        app.settings.replace_summary(summary);
        app.shell.show_workspace();
    });
    app
}

fn app_with_visible_session(
    cx: &mut gpui::TestAppContext,
    root: &Path,
    session_id: &str,
    launch_config: SessionLaunchConfig,
    ssh_config: Option<SshSessionConfig>,
) -> gpui::Entity<NyaTermApp> {
    let app = app_without_sessions(cx, root);
    cx.update_entity(&app, |app, _| {
        app.session.register_session_metadata(
            session_id,
            SessionRuntimeMetadata {
                temporary_encoding: None,
                confirmed_ssh_runtime_mode: None,
                pending_ssh_startup_command: None,
                ssh_config,
                ssh_multiplex_key: None,
                source_connection_id: None,
                ai_execution_profile: AiExecutionProfile::Posix,
                launch_config,
                disconnected: false,
            },
        );
        app.session.select_active_session(session_id);
        app.terminal
            .seed_session_view(session_id.to_string(), String::new(), "UTF-8");
        app.shell.show_workspace();
        assert!(
            !app.visible_terminal_session_ids().is_empty(),
            "the fixture must have a visible session"
        );
    });
    app
}

/// A loaded editor document without starting file I/O.
pub(crate) fn editor_document(
    session: &str,
    path: &str,
    display: nyaterm_core::InternalEditorDisplay,
) -> crate::models::TransferEditorState {
    crate::models::TransferEditorState {
        encoding: Default::default(),
        display,
        id: crate::models::TransferEditorState::tab_id(Some(session), path),
        session_id: Some(session.to_string()),
        remote_path: path.to_string(),
        raw_path_token: None,
        name: path.rsplit(['/', '\\']).next().unwrap_or(path).to_string(),
        content: "original".into(),
        search_query: String::new(),
        active_match: 0,
        revision: Some(nyaterm_files::remote_file::RemoteTextRevision::from_bytes(
            b"original",
            nyaterm_files::remote_file::RemoteTextMetadata {
                size: 8,
                modified_at: Some(1),
            },
        )),
        generation: nyaterm_files::remote_file::RemoteTextGeneration::next(),
        loading: false,
        saving: false,
        dirty: false,
        conflict: false,
        close_after_save: false,
        reload_confirm: false,
        error: None,
        backup_warning_path: None,
        focused_field: crate::models::TransferEditorField::Content,
    }
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext as _, TestAppContext};

    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::{TestAppCleanup, TestConfigDir};

    #[test]
    fn default_test_app_uses_in_memory_store_while_live_and_honors_preseeded_redb() {
        let fresh = TestConfigDir::new("nyaterm-in-memory-app");
        {
            let mut cx = TestAppContext::single();
            let _cleanup = TestAppCleanup::new(&cx);
            let app = app_with_visible_local_session(&mut cx, fresh.path(), "s1");
            assert!(
                !fresh.path().join("config/nyaterm.redb").exists(),
                "fresh test app should keep its store in memory instead of writing redb"
            );
            let loaded = cx.read_entity(&app, |app, _| {
                app.store_blocking_client()
                    .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                        store.load_app_settings_summary()
                    })
                    .expect("query in-memory test store")
            });
            assert!(loaded.ui_font_size > 0);
        }

        let seeded = TestConfigDir::new("nyaterm-preseeded-app");
        {
            let store = nyaterm_store::ConnectionStore::open(seeded.path().join("config"))
                .expect("seed disk store");
            let mut settings = store.load_app_settings_summary().expect("load settings");
            settings.ui_font_size = 23;
            store
                .save_appearance_settings(&settings)
                .expect("persist seeded font size");
        }
        {
            let mut cx = TestAppContext::single();
            let _cleanup = TestAppCleanup::new(&cx);
            let app = app_with_visible_local_session(&mut cx, seeded.path(), "s2");
            let font_size = cx.read_entity(&app, |app, _| app.settings.summary().ui_font_size);
            assert_eq!(font_size, 23);
        }
    }
}
