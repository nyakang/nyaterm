use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
use crate::features::NyaTermApp;
use crate::features::session::session_runtime::SessionStartFocusTarget;
use crate::features::session::session_runtime::start::dispatch::session_start_focus_target;
use crate::test_support::TestConfigDir;
use gpui::{
    AppContext as _, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Styled as _, TestAppContext, div,
};
use nyaterm_core::{AppRuntime, ConnectionType, RuntimeMode};

struct FocusHost {
    app: Entity<NyaTermApp>,
}

impl Render for FocusHost {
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
    }
}

fn unique_temp_dir(name: &str) -> TestConfigDir {
    TestConfigDir::new(&format!("nyaterm-desktop-{name}"))
}
#[test]
fn session_start_focus_target_matches_protocol_surface() {
    let config = |json| serde_json::from_value::<ConnectionType>(json).unwrap();

    for terminal in [
        config(serde_json::json!({"type": "ssh", "host": "host"})),
        config(serde_json::json!({"type": "local_terminal"})),
        config(serde_json::json!({"type": "telnet", "host": "host"})),
        config(serde_json::json!({"type": "serial", "port_name": "COM1"})),
    ] {
        assert_eq!(
            session_start_focus_target(&terminal),
            SessionStartFocusTarget::Terminal
        );
    }
    for remote in [
        config(serde_json::json!({"type": "rdp", "host": "host"})),
        config(serde_json::json!({"type": "vnc", "host": "host"})),
    ] {
        assert_eq!(
            session_start_focus_target(&remote),
            SessionStartFocusTarget::RemoteDesktop
        );
    }
}
#[test]
fn user_started_session_focus_handoff_targets_the_requested_surface() {
    let dir = unique_temp_dir("session-start-focus");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let runtime = AppRuntime::from_parts_for_test(
        RuntimeMode::Portable,
        dir.path().to_path_buf(),
        dir.path().join("config"),
        dir.path().join("logs"),
        dir.path().join("cache"),
        None,
    );
    let stores = UiStoreHandles {
        startup_restore: cx.new(|_| StartupRestoreStore::default()),
        overlays: cx.new(|_| OverlayStore::default()),
    };
    let app = cx.new(|cx| NyaTermApp::new(runtime, stores, cx));
    let host_app = app.clone();
    let (_, ref mut cx) = cx.add_window_view(move |_, _| FocusHost { app: host_app });

    cx.update(|window, cx| {
        let _ = window.draw(cx);
        app.update(cx, |app, cx| {
            app.focus_user_started_session_surface(SessionStartFocusTarget::Terminal, window, cx);
            // Model a menu restoring its old focus after its action returns.
            window.focus(app.remote_desktop.focus(), cx);
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(app.read(cx).terminal.input_focus().is_focused(window));
        app.update(cx, |app, cx| {
            app.focus_user_started_session_surface(
                SessionStartFocusTarget::RemoteDesktop,
                window,
                cx,
            );
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(app.read(cx).remote_desktop.focus().is_focused(window));
        let focus = app.read(cx).terminal.input_focus().clone();
        window.focus(&focus, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(app.read(cx).terminal.input_focus().is_focused(window));
    });
}
