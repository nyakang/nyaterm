use gpui::Context;
use nyaterm_core::models::window_decoration::WindowDecoration;

use crate::features::NyaTermApp;
use crate::window_chrome::request_window_decoration_refresh;

impl NyaTermApp {
    #[cfg_attr(not(any(target_os = "linux", target_os = "freebsd")), allow(dead_code))]
    pub(crate) fn requires_client_decorations(&self, handle: gpui::AnyWindowHandle) -> bool {
        self.transfer.owns_external_sync_window(handle)
    }

    #[cfg_attr(not(any(target_os = "linux", target_os = "freebsd")), allow(dead_code))]
    pub(crate) fn window_decoration_preview(&self) -> Option<WindowDecoration> {
        self.settings
            .has_settings_draft()
            .then(|| self.settings.summary().window_decorations.clone())
    }

    pub(in crate::features) fn set_window_decorations(
        &mut self,
        decorations: WindowDecoration,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.set_window_decorations(decorations) {
            return;
        }
        request_window_decoration_refresh(cx);
        self.save_appearance_settings(cx);
    }
}

#[cfg(test)]
mod tests {
    use gpui::{
        AppContext as _, Context, IntoElement, Render, TestAppContext, Window, WindowDecorations,
        div, px, size,
    };
    use nyaterm_core::models::window_decoration::WindowDecoration;
    use nyaterm_core::{AppRuntime, RuntimeMode, WorkspaceId, test_support::TestTempDir};

    use crate::app_shell::{
        AppShellStartup, DesktopController, DesktopControllerGlobal, GlobalStateMutation,
    };
    use crate::features::test_support::app_with_visible_local_session;
    use crate::window_chrome::{request_window_decoration_refresh, requested_window_decorations};

    struct EmptyWindow;

    impl Render for EmptyWindow {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[test]
    fn one_settings_owner_drives_the_preview_and_blocks_a_second_draft() {
        let root = TestTempDir::new("nyaterm-window-decoration-controller");
        let app_root = TestTempDir::new("nyaterm-window-decoration-app");
        let second_root = TestTempDir::new("nyaterm-window-decoration-second");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let runtime = AppRuntime::from_parts_for_test(
            RuntimeMode::Portable,
            root.path().into(),
            root.join("config"),
            root.join("logs"),
            root.join("cache"),
            None,
        );
        let startup = AppShellStartup::prepare(&runtime);
        let controller = cx.new(|cx| DesktopController::new(runtime, startup, cx));
        let owner = app_with_visible_local_session(&mut cx, app_root.path(), "first");
        let other = app_with_visible_local_session(&mut cx, second_root.path(), "second");
        let process_state = cx.read(|cx| owner.read(cx).process_state.clone());
        let mut shells = Vec::new();
        let mut handles = Vec::new();
        let owner_id = WorkspaceId::new();
        let other_id = WorkspaceId::new();
        for (id, app) in [(owner_id, owner.clone()), (other_id, other.clone())] {
            let handle = cx.open_window(size(px(800.), px(600.)), |_, _| EmptyWindow);
            let shell = controller.update(&mut cx, |controller, cx| {
                controller.register_tab_drag_test_workspace(id, app, handle.into(), cx)
            });
            handles.push(handle);
            shells.push(shell);
        }
        controller.update(&mut cx, |controller, cx| {
            controller.set_decoration_test_process_state(process_state.clone());
            assert!(!controller.activate_or_claim_settings(owner_id, None, cx));
            // A second window is brought to the existing editor instead of
            // claiming a draft of its own.
            assert!(controller.activate_or_claim_settings(other_id, None, cx));
            assert!(!controller.activate_or_claim_settings(owner_id, None, cx));
        });
        cx.update(|cx| cx.set_global(DesktopControllerGlobal(controller.clone())));
        owner.update(&mut cx, |app, _| {
            app.set_workspace_identity(owner_id, 0);
            app.set_desktop_controller(controller.downgrade())
        });
        other.update(&mut cx, |app, _| {
            app.set_workspace_identity(other_id, 0);
            app.set_desktop_controller(controller.downgrade())
        });
        owner.update(&mut cx, |app, cx| {
            app.open_page(crate::models::NavItem::Settings, cx);
            assert!(app.settings.has_settings_draft());
            assert!(app.settings_tab_is_open());
            app.set_window_decorations(WindowDecoration::Server, cx);
        });
        other.update(&mut cx, |app, cx| {
            app.open_page(crate::models::NavItem::Settings, cx);
            assert!(
                !app.settings.has_settings_draft(),
                "a second window must not start another draft"
            );
            assert!(
                !app.settings_tab_is_open(),
                "a second window must not add a settings tab"
            );
            assert_eq!(
                app.shell.status(),
                nyaterm_i18n::t!("settings.alreadyOpenInAnotherWindow").to_string()
            );
        });
        // Opening a child during the preview reads the same process preference.
        let child = cx.update(|cx| {
            let spec = crate::features::view_widgets::ChildWindowSpec::document(
                "Child".into(),
                400.,
                300.,
            );
            let options = crate::features::view_widgets::child_window_options(&spec, None, cx);
            #[cfg(target_os = "linux")]
            assert_eq!(options.window_decorations, Some(WindowDecorations::Server));
            #[cfg(not(target_os = "linux"))]
            assert!(options.window_decorations.is_none());
            let prompt = crate::features::view_widgets::ChildWindowSpec::topmost_prompt(
                "Prompt".into(),
                400.,
                300.,
            );
            let prompt_options =
                crate::features::view_widgets::child_window_options(&prompt, None, cx);
            #[cfg(target_os = "linux")]
            assert_eq!(
                prompt_options.window_decorations,
                Some(WindowDecorations::Client)
            );
            #[cfg(not(target_os = "linux"))]
            assert!(prompt_options.window_decorations.is_none());
            cx.open_window_sync(options, |_, cx| cx.new(|_| EmptyWindow))
                .unwrap()
        });
        handles.push(child);
        for handle in &handles {
            handle
                .update(&mut cx, |_, _, cx| {
                    assert_eq!(requested_window_decorations(cx), WindowDecorations::Server);
                })
                .unwrap();
        }
        // A different workspace's stale committed projection cannot undo the preview.
        other.update(&mut cx, |app, cx| {
            app.apply_gpui_settings(app.settings.summary().clone(), cx);
        });
        owner.update(&mut cx, |app, cx| {
            app.set_window_decorations(WindowDecoration::Client, cx);
            app.set_window_decorations(WindowDecoration::Server, cx);
        });
        cx.update(|cx| {
            request_window_decoration_refresh(cx);
            cx.defer(|cx| {
                assert_eq!(requested_window_decorations(cx), WindowDecorations::Server);
            });
        });
        cx.run_until_parked();
        owner.update(&mut cx, |app, cx| app.cancel_settings(cx));
        cx.update(|cx| {
            assert_eq!(requested_window_decorations(cx), WindowDecorations::Client);
        });
        // A restored committed value applies when the draft no longer exists.
        process_state.update(&mut cx, |state, cx| {
            let mut settings = state.snapshot().settings.clone();
            settings.window_decorations = WindowDecoration::Server;
            state.mutate(GlobalStateMutation::UpdateSettings(Box::new(settings)), cx);
        });
        cx.update(|cx| {
            assert_eq!(requested_window_decorations(cx), WindowDecorations::Server);
        });
        process_state.update(&mut cx, |state, cx| {
            let mut settings = state.snapshot().settings.clone();
            settings.window_decorations = WindowDecoration::Unknown("future".into());
            state.mutate(GlobalStateMutation::UpdateSettings(Box::new(settings)), cx);
        });
        cx.update(|cx| {
            assert_eq!(requested_window_decorations(cx), WindowDecorations::Client);
        });
        controller.update(&mut cx, |controller, cx| {
            controller.release_settings_owner(owner_id, cx);
            // Releasing the editor allows the next window to claim it.
            assert!(!controller.activate_or_claim_settings(other_id, None, cx));
        });
        drop(shells);
        cx.run_until_parked();
    }
}
