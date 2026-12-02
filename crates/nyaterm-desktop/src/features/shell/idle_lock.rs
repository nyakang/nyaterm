//! Policy preview adapter; the process controller owns the only idle deadline.

use crate::app_shell::idle_lock::IdleLockPolicy;
use crate::features::NyaTermApp;
use gpui::Context;

impl NyaTermApp {
    pub(crate) fn idle_lock_preview(&self) -> Option<IdleLockPolicy> {
        self.settings
            .has_settings_draft()
            .then(|| IdleLockPolicy::from_settings(self.settings.summary()))
    }

    pub(in crate::features) fn request_idle_lock_refresh(&self, cx: &mut Context<Self>) {
        let Some(controller) = self.desktop_controller.clone() else {
            return;
        };
        cx.defer(move |cx| {
            let _ = controller.update(cx, |controller, cx| {
                controller.request_idle_lock_refresh(cx)
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::app_shell::{AppShellStartup, DesktopController, GlobalStateMutation};
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::{TestAppCleanup, TestConfigDir};
    use gpui::{AppContext as _, EmptyView, TestAppContext, px, size};
    use nyaterm_core::{AppRuntime, RuntimeMode, WorkspaceId};
    use std::time::Duration;

    #[test]
    fn settings_preview_and_cancel_update_the_global_policy_without_render_polling() {
        let root = TestConfigDir::new("nyaterm-idle-lock-preview");
        let workspace_root = TestConfigDir::new("nyaterm-idle-lock-preview-workspace");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        cx.update(nyaterm_ui::init_components);
        let runtime = AppRuntime::from_parts_for_test(
            RuntimeMode::Portable,
            root.path().into(),
            root.join("controller"),
            root.join("logs"),
            root.join("cache"),
            None,
        );
        let startup = AppShellStartup::prepare(&runtime);
        let controller = cx.new(|cx| DesktopController::new(runtime, startup, cx));
        let app = app_with_visible_local_session(&mut cx, workspace_root.path(), "idle-preview");
        let state = app.update(&mut cx, |app, cx| {
            let mut settings = app.settings.summary().clone();
            settings.enable_idle_lock = true;
            settings.idle_lock_minutes = 30;
            app.apply_gpui_settings(settings.clone(), cx);
            app.process_state.update(cx, |state, cx| {
                state.mutate(GlobalStateMutation::UpdateSettings(Box::new(settings)), cx)
            });
            app.process_state.clone()
        });
        let workspace = WorkspaceId::new();
        let window = cx.open_window(size(px(300.), px(200.)), |window, cx| {
            let content = cx.new(|_| EmptyView);
            nyaterm_ui::nya_root(content, window, cx)
        });
        let shell = controller.update(&mut cx, |controller, cx| {
            controller.set_decoration_test_process_state(state);
            controller.register_tab_drag_test_workspace(workspace, app.clone(), window.into(), cx)
        });
        app.update(&mut cx, |app, cx| {
            app.set_workspace_identity(workspace, 0);
            app.set_desktop_controller(controller.downgrade());
            app.begin_settings_draft(cx);
        });
        controller.update(&mut cx, |controller, cx| {
            controller.activate_or_claim_settings(workspace, None, cx);
        });
        cx.run_until_parked();
        app.update(&mut cx, |app, cx| app.set_idle_lock_minutes(1, cx));
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(60));
        cx.run_until_parked();
        assert!(cx.read(|cx| controller.read(cx).screen_locked()));
        assert!(cx.read(|cx| app.read(cx).security.screen_lock_is_idle()));
        app.update(&mut cx, |app, cx| app.unlock_app(cx));
        cx.run_until_parked();
        app.update(&mut cx, |app, cx| app.cancel_settings(cx));
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(60));
        cx.run_until_parked();
        assert!(!cx.read(|cx| controller.read(cx).screen_locked()));
        cx.executor().advance_clock(Duration::from_secs(1740));
        cx.run_until_parked();
        assert!(cx.read(|cx| controller.read(cx).screen_locked()));
        drop(shell);
    }
}
