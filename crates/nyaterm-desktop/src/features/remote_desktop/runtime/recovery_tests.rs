use gpui::{
    AppContext as _, Context, Entity, IntoElement, Modifiers, Render, TestAppContext,
    VisualTestContext, Window, div,
};
use nyaterm_core::SavedConnection;
use nyaterm_remote_desktop::{
    RdpBackend, RdpError, RdpErrorKind, RdpRuntimeEvent, RemoteDesktopViewState,
};
use nyaterm_ui::{NyaDialogWindowExt as _, nya_root};

use super::lifecycle::RemoteDesktopRecovery;
use crate::features::NyaTermApp;
use crate::features::test_support::app_with_visible_local_session;
use crate::models::SessionLaunchConfig;
use crate::test_support::{TestAppCleanup, TestConfigDir};

struct RecoveryView(Entity<NyaTermApp>);

impl Render for RecoveryView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.0.update(cx, |app, cx| {
            // Keep successful starts waiting for layout so these tests never dial a host.
            if app
                .remote_desktop
                .sessions
                .get("rdp")
                .is_some_and(|session| session.state == RemoteDesktopViewState::Failed)
            {
                app.remote_desktop_view_content("rdp".into(), cx)
            } else {
                div().into_any_element()
            }
        })
    }
}

fn saved(backend: &str, auth: &str) -> SavedConnection {
    serde_json::from_value(serde_json::json!({
        "id":"saved", "name":"RDP fixture", "type":"rdp", "host":"127.0.0.2", "port":9,
        "backend":backend, "username":"test-user", "display":{"mode":"fit-window"},
        "security":{"use_nla":true}, "auth":{"mode":auth, "password":"rejected-fixture"}
    }))
    .unwrap()
}

fn install(app: &mut NyaTermApp, connection: SavedConnection, error: &str) {
    let config = app
        .saved_remote_desktop_launch_config(&connection, None)
        .unwrap();
    let metadata = app.session.metadata_mut("rdp").unwrap();
    metadata.launch_config = config;
    metadata.source_connection_id = Some(connection.id.clone());
    app.connection_state
        .replace_loaded(vec![connection], vec![]);
    app.remote_desktop.insert_failed_session(
        "rdp".into(),
        RdpErrorKind::Authentication,
        error.into(),
    );
}

fn window(cx: &mut TestAppContext, app: &Entity<NyaTermApp>) -> VisualTestContext {
    let fixture_app = app.clone();
    app.update(cx, |app, cx| app.sync_component_theme(cx));
    let (_, mut cx) = cx.add_window_view(move |window, cx| {
        let view = cx.new(|_| RecoveryView(fixture_app));
        nya_root(view, window, cx)
    });
    cx.update(|window, cx| {
        app.update(cx, |app, _| {
            app.shell
                .remember_main_window(window.window_handle().downcast().unwrap());
        });
        let _ = window.draw(cx);
    });
    cx
}

#[test]
fn failure_button_replaces_rejected_password_only_for_the_prepared_launch() {
    crate::preload_i18n().unwrap();
    let root = TestConfigDir::new("nyaterm-rdp-recovery-password");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
    app.update(&mut cx, |app, _| {
        install(app, saved("builtin", "password"), "STATUS_LOGON_FAILURE")
    });
    let cx = &mut window(&mut cx, &app);
    let button = cx.debug_bounds("rdp-retry-rdp").unwrap();
    cx.simulate_click(button.center(), Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(window.has_active_nya_dialog(cx));
        assert!(app.read(cx).remote_desktop.helper_launches.is_empty());
        let _ = window.draw(cx);
    });
    cx.simulate_keystrokes("n e w");
    let confirm = cx.debug_bounds("nya-dialog-action-button").unwrap();
    cx.simulate_click(confirm.center(), Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(!window.has_active_nya_dialog(cx));
        let app = app.read(cx);
        let session = &app.remote_desktop.sessions["rdp"];
        let (config, _) = session
            .deferred_start
            .as_ref()
            .expect("replacement must reach start planning");
        assert_eq!(config.session.password.as_deref(), Some("new"));
        assert_eq!(config.session.host, "127.0.0.2");
        assert!(session.error.is_none());
        assert_eq!(
            app.connection_state
                .connection_by_id("saved")
                .unwrap()
                .auth
                .as_ref()
                .unwrap()
                .password
                .as_deref(),
            Some("rejected-fixture")
        );
    });
}

#[test]
fn passwordless_network_failure_button_retries_without_a_password_dialog() {
    let root = TestConfigDir::new("nyaterm-rdp-recovery-no-auth");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
    app.update(&mut cx, |app, _| {
        install(app, saved("builtin", "none"), "connection refused")
    });
    let cx = &mut window(&mut cx, &app);
    let button = cx.debug_bounds("rdp-retry-rdp").unwrap();
    cx.simulate_click(button.center(), Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(!window.has_active_nya_dialog(cx));
        let app = app.read(cx);
        let (config, _) = app.remote_desktop.sessions["rdp"]
            .deferred_start
            .as_ref()
            .expect("retry must start");
        assert!(config.session.password.is_none());
        assert!(!config.session.use_nla);
    });
}

#[test]
fn backend_button_applies_override_after_resolving_the_saved_target() {
    let root = TestConfigDir::new("nyaterm-rdp-recovery-backend");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
    app.update(&mut cx, |app, _| {
        install(app, saved("windows", "password"), "native failure")
    });
    let cx = &mut window(&mut cx, &app);
    let button = cx.debug_bounds("rdp-builtin-rdp").unwrap();
    cx.simulate_click(button.center(), Modifiers::default());
    cx.run_until_parked();
    cx.update(|_, cx| {
        let app = app.read(cx);
        let session = &app.remote_desktop.sessions["rdp"];
        let (config, _) = session.deferred_start.as_ref().expect("backend switch must start");
        assert_eq!(config.session.backend, RdpBackend::Builtin);
        assert_eq!(config.session.host, "127.0.0.2");
        assert!(session.error.is_none());
        let original = app.saved_remote_desktop_launch_config(app.connection_state.connection_by_id("saved").unwrap(), None).unwrap();
        assert!(matches!(original, SessionLaunchConfig::Rdp(config) if config.session.backend == RdpBackend::Windows));
    });
}

#[cfg(windows)]
#[test]
fn native_backend_button_preserves_system_authentication_without_a_password_prompt() {
    let root = TestConfigDir::new("nyaterm-rdp-recovery-native");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
    app.update(&mut cx, |app, _| {
        let mut connection = saved("builtin", "none");
        if let nyaterm_core::ConnectionType::Rdp { security, .. } = &mut connection.config {
            security.use_nla = false;
        }
        install(app, connection, "HYBRID_REQUIRED_BY_SERVER");
    });
    let cx = &mut window(&mut cx, &app);
    let button = cx.debug_bounds("rdp-native-rdp").unwrap();
    cx.simulate_click(button.center(), Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(!window.has_active_nya_dialog(cx));
        let app = app.read(cx);
        let (config, _) = app.remote_desktop.sessions["rdp"]
            .deferred_start
            .as_ref()
            .expect("native start must be planned");
        assert_eq!(config.session.backend, RdpBackend::Windows);
        assert_eq!(
            config.session.windows_authentication.as_deref(),
            Some("system")
        );
        assert!(config.session.use_nla);
        assert!(config.session.password.is_none());
    });
}

#[test]
fn nla_recovery_restarts_once_and_does_not_restore_the_old_failure() {
    let root = TestConfigDir::new("nyaterm-rdp-recovery-nla-once");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
    app.update(&mut cx, |app, _| {
        install(app, saved("builtin", "password"), "initial failure");
        let SessionLaunchConfig::Rdp(config) =
            &mut app.session.metadata_mut("rdp").unwrap().launch_config
        else {
            panic!("RDP");
        };
        config.session.use_nla = false;
    });
    let cx = &mut window(&mut cx, &app);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let event = || RdpRuntimeEvent::Error {
                session_id: "rdp".into(),
                fatal: true,
                error: RdpError::new(RdpErrorKind::Negotiation, "HYBRID_REQUIRED_BY_SERVER"),
            };
            app.apply_rdp_control_event("rdp", event(), window, cx);
            let session = &app.remote_desktop.sessions["rdp"];
            assert!(session.deferred_start.as_ref().unwrap().0.session.use_nla);
            assert!(session.error.is_none());
            // Simulate rejection of the replacement, after its deferred launch was consumed.
            app.remote_desktop
                .sessions
                .get_mut("rdp")
                .unwrap()
                .deferred_start = None;
            app.apply_rdp_control_event("rdp", event(), window, cx);
            assert_eq!(
                app.remote_desktop.sessions["rdp"].state,
                RemoteDesktopViewState::Failed
            );
            assert!(app.remote_desktop.sessions["rdp"].deferred_start.is_none());
        })
    });
}

#[test]
fn recovery_rejects_deleted_targets_and_preserves_no_auth_nla_policy() {
    let root = TestConfigDir::new("nyaterm-rdp-recovery-invalid-target");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
    app.update(&mut cx, |app, cx| {
        install(app, saved("builtin", "none"), "HYBRID_REQUIRED_BY_SERVER");
        assert!(!app.retry_rdp_with_nla("rdp", cx));
        assert!(app.remote_desktop.sessions["rdp"].deferred_start.is_none());
        app.connection_state.replace_loaded(vec![], vec![]);
        assert!(!app.retry_rdp_with_nla("rdp", cx));
        app.recover_remote_desktop("rdp", RemoteDesktopRecovery::RdpPassword, cx);
        assert_eq!(
            app.remote_desktop.sessions["rdp"].state,
            RemoteDesktopViewState::Failed
        );
        assert_eq!(
            app.remote_desktop.sessions["rdp"]
                .error
                .as_ref()
                .unwrap()
                .message,
            nyaterm_i18n::t!("terminal.savedConnectionDeleted").to_string(),
        );
        assert!(app.remote_desktop.helper_launches.is_empty());
    });
}

#[test]
fn logon_failure_never_automatically_retries_or_prompts() {
    let root = TestConfigDir::new("nyaterm-rdp-recovery-logon-failure");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
    app.update(&mut cx, |app, _| {
        install(app, saved("builtin", "password"), "initial")
    });
    let cx = &mut window(&mut cx, &app);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.apply_rdp_control_event(
                "rdp",
                RdpRuntimeEvent::Error {
                    session_id: "rdp".into(),
                    fatal: true,
                    error: RdpError::new(
                        RdpErrorKind::Authentication,
                        "NLA negotiation: STATUS_LOGON_FAILURE",
                    ),
                },
                window,
                cx,
            );
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(!window.has_active_nya_dialog(cx));
        let app = app.read(cx);
        let session = &app.remote_desktop.sessions["rdp"];
        assert_eq!(session.state, RemoteDesktopViewState::Failed);
        assert!(session.reconnect_at.is_none());
        assert!(session.deferred_start.is_none());
        assert!(app.remote_desktop.helper_launches.is_empty());
    });
}

#[test]
fn forced_password_recovery_rejects_a_lost_route_before_prompting() {
    let root = TestConfigDir::new("nyaterm-rdp-recovery-stale-route");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
    app.update(&mut cx, |app, _| {
        install(app, saved("builtin", "password"), "STATUS_LOGON_FAILURE");
        let metadata = app.session.metadata_mut("rdp").unwrap();
        metadata.source_connection_id = None;
        let SessionLaunchConfig::Rdp(config) = &mut metadata.launch_config else {
            panic!("RDP");
        };
        config.session.relay = Some(
            nyaterm_core::connection_route::RelayEndpoint {
                address: "127.0.0.1:9".parse().unwrap(),
                token: "0123456789abcdef0123456789abcdef".into(),
            }
            .into(),
        );
    });
    let cx = &mut window(&mut cx, &app);
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.recover_remote_desktop("rdp", RemoteDesktopRecovery::RdpPassword, cx);
        })
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(!window.has_active_nya_dialog(cx));
        let app = app.read(cx);
        let session = &app.remote_desktop.sessions["rdp"];
        assert_eq!(session.state, RemoteDesktopViewState::Failed);
        assert!(
            session
                .error
                .as_ref()
                .unwrap()
                .message
                .contains("original RDP route")
        );
        assert!(session.deferred_start.is_none());
        assert!(app.remote_desktop.helper_launches.is_empty());
    });
}

#[test]
fn no_auth_nla_suppression_applies_only_to_builtin_configuration() {
    let root = TestConfigDir::new("nyaterm-rdp-recovery-backend-auth-policy");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
    app.update(&mut cx, |app, _| {
        for backend in ["builtin", "windows"] {
            let connection = saved(backend, "none");
            let SessionLaunchConfig::Rdp(config) = app
                .saved_remote_desktop_launch_config(&connection, None)
                .unwrap()
            else {
                panic!("RDP");
            };
            assert_eq!(config.session.use_nla, backend == "windows");
            assert!(config.session.password.is_none());
        }
    });
}

#[test]
fn first_nla_start_waits_for_password_and_rejects_cancelled_or_closed_prompts() {
    use gpui::{AppContext as _, Context, IntoElement, Modifiers, Render, Window};
    use nyaterm_remote_desktop::RemoteDesktopViewState;
    use nyaterm_ui::{NyaDialogWindowExt as _, nya_root};

    struct EmptyView;
    impl Render for EmptyView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            gpui::div()
        }
    }

    for outcome in ["confirm", "cancel", "close"] {
        let root = TestConfigDir::new("nyaterm-rdp-initial-password");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "existing");
        app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
        let (_, ref mut cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|_| EmptyView);
            nya_root(view, window, cx)
        });
        let id = cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.shell
                    .remember_main_window(window.window_handle().downcast().unwrap());
                let connection: SavedConnection = serde_json::from_value(serde_json::json!({
                    "id":"saved", "name":"RDP", "type":"rdp", "host":"127.0.0.1", "port":9,
                    "backend":"builtin", "security":{"use_nla":true},
                    "display":{"mode":"fit-window"}, "auth":{"mode":"password"}
                }))
                .unwrap();
                app.connection_state
                    .replace_loaded(vec![connection.clone()], vec![]);
                app.continue_saved_connection_start(connection, Default::default(), cx);
                let id = app.remote_desktop.sessions.keys().next().unwrap().clone();
                let session = &app.remote_desktop.sessions[&id];
                assert!(session.deferred_start.is_none());
                assert!(app.remote_desktop.helper_launches.is_empty());
                id
            })
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(window.has_active_nya_dialog(cx));
            let _ = window.draw(cx);
        });
        if outcome == "cancel" {
            cx.simulate_keystrokes("escape");
        } else {
            cx.simulate_keystrokes("n e w");
            if outcome == "close" {
                cx.update(|_, cx| {
                    app.update(cx, |app, cx| {
                        app.close_remote_desktop_runtime(&id, cx).unwrap();
                    })
                });
            }
            let confirm = cx.debug_bounds("nya-dialog-action-button").unwrap();
            cx.simulate_click(confirm.center(), Modifiers::default());
        }
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(!window.has_active_nya_dialog(cx));
            let app = app.read(cx);
            assert!(app.remote_desktop.helper_launches.is_empty());
            match outcome {
                "confirm" => {
                    let (config, _) = app.remote_desktop.sessions[&id]
                        .deferred_start
                        .as_ref()
                        .unwrap();
                    assert_eq!(config.session.password.as_deref(), Some("new"));
                    assert!(config.session.use_nla);
                }
                "cancel" => {
                    let session = &app.remote_desktop.sessions[&id];
                    assert_eq!(session.state, RemoteDesktopViewState::Disconnected);
                    assert!(session.start_attempt.is_cancelled());
                    assert!(session.deferred_start.is_none());
                }
                "close" => assert!(!app.remote_desktop.sessions.contains_key(&id)),
                _ => unreachable!(),
            }
        });
    }
}

#[test]
fn nla_recovery_never_borrows_credentials_from_a_retargeted_saved_connection() {
    let root = TestConfigDir::new("nyaterm-rdp-recovery-retargeted");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
    app.update(&mut cx, |app, cx| {
        install(
            app,
            saved("builtin", "password"),
            "HYBRID_REQUIRED_BY_SERVER",
        );
        let SessionLaunchConfig::Rdp(config) =
            &mut app.session.metadata_mut("rdp").unwrap().launch_config
        else {
            panic!("RDP");
        };
        config.session.use_nla = false;
        config.session.password = None;
        let mut edited = saved("builtin", "password");
        if let nyaterm_core::ConnectionType::Rdp { host, .. } = &mut edited.config {
            *host = "127.0.0.3".into();
        }
        app.connection_state.replace_loaded(vec![edited], vec![]);
        assert!(!app.retry_rdp_with_nla("rdp", cx));
        assert!(app.remote_desktop.sessions["rdp"].deferred_start.is_none());
        assert!(app.remote_desktop.helper_launches.is_empty());
        let SessionLaunchConfig::Rdp(config) = &app.session.metadata("rdp").unwrap().launch_config
        else {
            panic!("RDP");
        };
        assert_eq!(config.session.host, "127.0.0.2");
        assert!(config.session.password.is_none());
        assert!(!config.session.use_nla);
    });
}

#[test]
fn close_button_on_a_failed_session_returns_to_the_workspace() {
    crate::preload_i18n().unwrap();
    let root = TestConfigDir::new("nyaterm-rdp-recovery-close");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
    app.update(&mut cx, |app, _| {
        install(app, saved("builtin", "password"), "Negotiation failure");
    });
    let cx = &mut window(&mut cx, &app);
    let button = cx
        .debug_bounds("rdp-close-rdp")
        .expect("close button visible");
    cx.simulate_click(button.center(), Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        let app = app.read(cx);
        assert!(
            !app.remote_desktop.is_session("rdp"),
            "failed view state must be removed"
        );
        assert!(
            !app.session.has_session("rdp"),
            "session catalog must drop the closed session"
        );
        assert_ne!(
            app.session.active_id(),
            Some("rdp"),
            "active id must not stay on the closed session"
        );
        let stale_tab = app
            .shell
            .terminal_window_tree()
            .map(|tree| tree.collect_tab_ids().iter().any(|id| id == "rdp"))
            .unwrap_or(false);
        assert!(!stale_tab, "window tree must not keep the closed tab");
        let _ = window.draw(cx);
    });
}

struct WorkspaceViewHost(Entity<NyaTermApp>);

impl Render for WorkspaceViewHost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.0
            .update(cx, |app, cx| app.workspace_view(cx).into_any_element())
    }
}

fn workspace_window(cx: &mut TestAppContext, app: &Entity<NyaTermApp>) -> VisualTestContext {
    let fixture_app = app.clone();
    app.update(cx, |app, cx| app.sync_component_theme(cx));
    let (_, mut cx) = cx.add_window_view(move |window, cx| {
        cx.observe(&fixture_app, |_, _, cx| cx.notify()).detach();
        let host = cx.new(|_| WorkspaceViewHost(fixture_app.clone()));
        nya_root(host, window, cx)
    });
    let handle = cx.update(|window, _| window.window_handle().downcast().unwrap());
    app.update(&mut cx, |app, _| {
        app.shell.remember_main_window(handle);
    });
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    cx
}

#[test]
fn orphaned_remote_desktop_tab_renders_the_workspace_empty_state() {
    crate::preload_i18n().unwrap();
    let root = TestConfigDir::new("nyaterm-rdp-orphan-fallback");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
    app.update(&mut cx, |app, _| {
        let config = app
            .saved_remote_desktop_launch_config(&saved("builtin", "password"), None)
            .unwrap();
        let metadata = app.session.metadata_mut("rdp").unwrap();
        metadata.launch_config = config;
        // Orphan state: remote-desktop launch kind whose view state is gone,
        // exactly what a close leaves behind when the backend release errors
        // after `remove_session` already dropped the view state.
        app.start_workspace
            .set_mode(nyaterm_core::StartWorkspaceMode::Workbench);
    });
    let cx = &mut workspace_window(&mut cx, &app);
    assert!(
        cx.debug_bounds("empty-workspace-quick-commands").is_some(),
        "orphaned remote-desktop tab must fall back to the workspace empty state"
    );
    assert!(
        cx.debug_bounds("terminal-canvas-rdp").is_none(),
        "orphaned remote-desktop tab must not render a blank terminal canvas"
    );
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
}

#[test]
fn single_failed_rdp_tab_close_returns_to_the_workbench() {
    crate::preload_i18n().unwrap();
    let root = TestConfigDir::new("nyaterm-rdp-single-tab-close");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
    app.update(&mut cx, |app, _| {
        install(app, saved("builtin", "password"), "Negotiation failure");
        app.start_workspace
            .set_mode(nyaterm_core::StartWorkspaceMode::Workbench);
        // A failed RDP start leaves the generic last-connect-failure behind.
        app.shell
            .set_last_connect_failure("RDP fixture".into(), "Negotiation failure".into());
        app.shell
            .restore_terminal_window_tree(Some(crate::models::TerminalWindowNode::leaf(
                vec!["rdp".into()],
                Some("rdp".into()),
            )));
    });
    let cx = &mut workspace_window(&mut cx, &app);
    assert!(
        cx.debug_bounds("rdp-close-rdp").is_some(),
        "close button must be rendered in the workspace"
    );
    let button = cx.debug_bounds("rdp-close-rdp").unwrap();
    cx.simulate_click(button.center(), Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        let _ = window.draw(cx);
        assert!(
            app.read(cx).shell.last_connect_failure_name().is_none(),
            "closing a failed RDP session must dismiss its failure banner"
        );
        let app = app.read(cx);
        assert!(
            app.session.active_id().is_none(),
            "the closed session must not stay active: it would pin the title bar on its id"
        );
        assert_eq!(
            app.title_context_label(),
            nyaterm_core::app_identity::AppFlavor::current().display_name(),
            "title bar must fall back to the app name after the failed session closes"
        );
    });
    assert!(
        cx.debug_bounds("empty-workspace-quick-commands").is_some(),
        "single failed RDP tab must fall back to the workbench after close"
    );
}

#[test]
fn copy_error_button_copies_guidance_and_protocol_reason() {
    crate::preload_i18n().unwrap();
    let root = TestConfigDir::new("nyaterm-rdp-copy-error");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
    const RAW: &str =
        "client advertised HYBRID | HYBRID_EX, but server selected STANDARD_RDP_SECURITY";
    app.update(&mut cx, |app, _| {
        install(app, saved("builtin", "password"), RAW)
    });
    let cx = &mut window(&mut cx, &app);
    let button = cx.debug_bounds("rdp-copy-error-rdp").unwrap();
    cx.simulate_click(button.center(), Modifiers::default());
    cx.run_until_parked();
    cx.update(|_, cx| {
        let copied = cx
            .read_clipboard(gpui::ClipboardKind::Standard)
            .and_then(|item| item.text())
            .unwrap();
        assert!(
            copied.contains(RAW),
            "copied text must include the raw protocol reason: {copied}"
        );
        assert!(
            copied.contains("TLS"),
            "copied text must include the actionable guidance: {copied}"
        );
    });
}

#[test]
fn standard_security_failure_offers_native_backend_only_on_windows() {
    let root = TestConfigDir::new("nyaterm-rdp-standard-security-native");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
    app.update(&mut cx, |app, _| {
        install(
            app,
            saved("builtin", "password"),
            STANDARD_SECURITY_MISMATCH,
        )
    });
    let cx = &mut window(&mut cx, &app);
    assert_eq!(cx.debug_bounds("rdp-native-rdp").is_some(), cfg!(windows));
    #[cfg(windows)]
    {
        let button = cx.debug_bounds("rdp-native-rdp").unwrap();
        cx.simulate_click(button.center(), Modifiers::default());
        cx.run_until_parked();
        cx.update(|_, cx| {
            let app = app.read(cx);
            let (config, _) = app.remote_desktop.sessions["rdp"].deferred_start.as_ref().expect("native retry planned");
            assert_eq!(config.session.backend, RdpBackend::Windows);
            assert_eq!(config.session.host, "127.0.0.2");
            let saved = app.saved_remote_desktop_launch_config(app.connection_state.connection_by_id("saved").unwrap(), None).unwrap();
            assert!(matches!(saved, SessionLaunchConfig::Rdp(config) if config.session.backend == RdpBackend::Builtin && config.session.use_nla));
        });
    }
}

#[test]
fn negotiation_failures_preserve_nla_and_never_automatically_downgrade() {
    for message in [
        STANDARD_SECURITY_MISMATCH,
        "client advertised HYBRID | HYBRID_EX, but server selected SSL",
    ] {
        let root = TestConfigDir::new("nyaterm-rdp-preserve-nla");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
        app.update(&mut cx, |app, _| {
            install(app, saved("builtin", "password"), message);
        });
        let cx = &mut window(&mut cx, &app);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.apply_rdp_control_event(
                    "rdp",
                    RdpRuntimeEvent::Error {
                        session_id: "rdp".into(),
                        fatal: true,
                        error: RdpError::new(RdpErrorKind::Negotiation, message),
                    },
                    window,
                    cx,
                );
                let session = &app.remote_desktop.sessions["rdp"];
                assert_eq!(session.state, RemoteDesktopViewState::Failed);
                assert!(session.deferred_start.is_none());
                assert!(app.remote_desktop.helper_launches.is_empty());
                let SessionLaunchConfig::Rdp(config) =
                    &app.session.metadata("rdp").unwrap().launch_config
                else {
                    panic!("RDP")
                };
                assert!(config.session.use_nla);
                // Explicit ordinary retry still uses the saved security policy.
                app.retry_rdp_runtime("rdp", cx);
                let (launch, _) = app.remote_desktop.sessions["rdp"]
                    .deferred_start
                    .as_ref()
                    .expect("ordinary retry planned");
                assert!(launch.session.use_nla, "the actual retry must preserve NLA");
                let saved = app
                    .saved_remote_desktop_launch_config(
                        app.connection_state.connection_by_id("saved").unwrap(),
                        None,
                    )
                    .unwrap();
                assert!(
                    matches!(saved, SessionLaunchConfig::Rdp(config) if config.session.use_nla)
                );
                let SessionLaunchConfig::Rdp(config) =
                    &app.session.metadata("rdp").unwrap().launch_config
                else {
                    panic!("RDP")
                };
                assert!(config.session.use_nla);
            });
        });
    }
}

const STANDARD_SECURITY_MISMATCH: &str = "Negotiation: [Initiation] reason: client advertised HYBRID | HYBRID_EX, but server selected STANDARD_RDP_SECURITY";

#[test]
fn only_a_server_nla_requirement_can_trigger_direct_upgrade() {
    for message in [
        STANDARD_SECURITY_MISMATCH,
        "client advertised HYBRID, but server selected SSL",
        "STATUS_LOGON_FAILURE",
    ] {
        let root = TestConfigDir::new("nyaterm-rdp-security-direct");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
        app.update(&mut cx, |app, cx| {
            install(app, saved("builtin", "password"), message);
            let SessionLaunchConfig::Rdp(config) =
                &mut app.session.metadata_mut("rdp").unwrap().launch_config
            else {
                panic!("RDP")
            };
            config.session.use_nla = false;
            assert!(!app.retry_rdp_with_nla("rdp", cx));
            assert!(app.remote_desktop.sessions["rdp"].deferred_start.is_none());
            let SessionLaunchConfig::Rdp(config) =
                &app.session.metadata("rdp").unwrap().launch_config
            else {
                panic!("RDP")
            };
            assert!(!config.session.use_nla);
        });
    }
}

#[test]
fn standard_security_error_event_fails_without_nla_restart() {
    let root = TestConfigDir::new("nyaterm-rdp-standard-security-event");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
    app.update(&mut cx, |app, _| {
        install(app, saved("builtin", "password"), "initial failure");
        let SessionLaunchConfig::Rdp(config) =
            &mut app.session.metadata_mut("rdp").unwrap().launch_config
        else {
            panic!("RDP");
        };
        config.session.use_nla = false;
    });
    let cx = &mut window(&mut cx, &app);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let event = || RdpRuntimeEvent::Error {
                session_id: "rdp".into(),
                fatal: true,
                error: RdpError::new(RdpErrorKind::Negotiation, STANDARD_SECURITY_MISMATCH),
            };
            app.apply_rdp_control_event("rdp", event(), window, cx);
            let session = &app.remote_desktop.sessions["rdp"];
            assert_eq!(session.state, RemoteDesktopViewState::Failed);
            assert!(
                session.deferred_start.is_none(),
                "must not restart with NLA turned on"
            );
            let SessionLaunchConfig::Rdp(config) =
                &app.session.metadata("rdp").unwrap().launch_config
            else {
                panic!("RDP");
            };
            assert!(
                !config.session.use_nla,
                "NLA must stay off for a standard-only server"
            );
        });
    });
}

#[test]
fn vnc_key_controls_hide_one_time_trust_after_a_change_and_reject_stale_clicks() {
    crate::preload_i18n().unwrap();
    let root = TestConfigDir::new("nyaterm-vnc-trust-controls");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "rdp");
    let request = nyaterm_remote_desktop::VncServerKeyRequest {
        session_id: "rdp".into(),
        generation: 1,
        request_id: "first".into(),
        host: "localhost".into(),
        port: 5900,
        key_bits: 2048,
        sha256_fingerprint: "first".into(),
    };
    app.update(&mut cx, |app, _| {
        install(app, saved("builtin", "password"), "fixture");
        app.remote_desktop
            .sessions
            .get_mut("rdp")
            .unwrap()
            .vnc_key_request = Some((request.clone(), None));
    });
    let first = &mut window(&mut cx, &app);
    let button = first.debug_bounds("vnc-key-once-rdp").unwrap();
    let mut replacement = request;
    replacement.generation += 1;
    replacement.request_id = "second".into();
    replacement.sha256_fingerprint = "second".into();
    app.update(first, |app, _| {
        app.remote_desktop
            .sessions
            .get_mut("rdp")
            .unwrap()
            .vnc_key_request = Some((replacement.clone(), Some("first".into())));
    });
    first.simulate_click(button.center(), Modifiers::default());
    first.run_until_parked();
    app.read_with(first, |app, _| {
        let pending = app.remote_desktop.sessions["rdp"]
            .vnc_key_request
            .as_ref()
            .unwrap();
        assert!(pending.0 == replacement);
    });
    let changed = &mut window(&mut cx, &app);
    assert!(changed.debug_bounds("vnc-key-once-rdp").is_none());
    let reject = changed.debug_bounds("vnc-key-reject-rdp").unwrap();
    changed.simulate_click(reject.center(), Modifiers::default());
    changed.run_until_parked();
    app.read_with(changed, |app, _| {
        assert!(app.remote_desktop.sessions["rdp"].vnc_key_request.is_none());
    });
}
