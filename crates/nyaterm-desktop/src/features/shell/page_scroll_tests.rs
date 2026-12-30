use gpui::{AppContext as _, EmptyView, PageScrollSettings, TestAppContext, px, size};
use nyaterm_core::{AppRuntime, RuntimeMode, WorkspaceId};
use nyaterm_store::ConnectionStore;

use crate::app_shell::{AppShellStartup, DesktopController, DesktopControllerGlobal};
use crate::features::test_support::app_with_visible_local_session;
use crate::models::NavItem;
use crate::test_support::{TestAppCleanup, TestConfigDir};

#[test]
fn page_scroll_overlap_bootstrap_restores_saved_zero_and_maximum() {
    for value in [0, 8] {
        let root = TestConfigDir::new("nyaterm-page-scroll-bootstrap");
        let store = ConnectionStore::open(root.join("config")).unwrap();
        let mut settings = store.load_app_settings_summary().unwrap();
        settings.interaction_page_scroll_overlap_lines = value;
        store.save_interaction_settings(&settings).unwrap();
        drop(store);
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "s1");
        cx.read(|cx| {
            assert_eq!(
                app.read(cx)
                    .settings
                    .summary()
                    .interaction_page_scroll_overlap_lines,
                value
            );
            assert_eq!(PageScrollSettings::overlap_lines(cx), value);
        });
    }
}

#[test]
fn page_scroll_overlap_preview_survives_other_windows_and_rolls_back() {
    let root = TestConfigDir::new("nyaterm-page-scroll-controller");
    let owner_root = TestConfigDir::new("nyaterm-page-scroll-owner");
    let other_root = TestConfigDir::new("nyaterm-page-scroll-other");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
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
    let owner = app_with_visible_local_session(&mut cx, owner_root.path(), "s1");
    let other = app_with_visible_local_session(&mut cx, other_root.path(), "s2");
    let shared = cx.read(|cx| owner.read(cx).process_state.clone());
    let owner_id = WorkspaceId::new();
    let other_id = WorkspaceId::new();
    let mut shells = Vec::new();
    let mut windows = Vec::new();
    for (id, app) in [(owner_id, owner.clone()), (other_id, other.clone())] {
        let window = cx.open_window(size(px(400.), px(300.)), |_, _| EmptyView);
        let shell = controller.update(&mut cx, |controller, cx| {
            controller.register_tab_drag_test_workspace(id, app, window.into(), cx)
        });
        shells.push(shell);
        windows.push(window);
    }
    controller.update(&mut cx, |controller, cx| {
        controller.set_decoration_test_process_state(shared);
        assert!(!controller.activate_or_claim_settings(owner_id, None, cx));
    });
    cx.update(|cx| cx.set_global(DesktopControllerGlobal(controller.clone())));
    for (id, app) in [(owner_id, &owner), (other_id, &other)] {
        app.update(&mut cx, |app, _| {
            app.set_workspace_identity(id, 0);
            app.set_desktop_controller(controller.downgrade());
        });
    }
    owner.update(&mut cx, |app, cx| {
        app.open_page(NavItem::Settings, cx);
        app.set_page_scroll_overlap_lines(0, cx);
    });
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(PageScrollSettings::overlap_lines(cx), 0));
    other.update(&mut cx, |app, cx| {
        app.apply_gpui_settings(app.settings.summary().clone(), cx)
    });
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(PageScrollSettings::overlap_lines(cx), 0));
    owner.update(&mut cx, |app, cx| app.cancel_settings(cx));
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(PageScrollSettings::overlap_lines(cx), 3));
    owner.update(&mut cx, |app, cx| {
        app.open_page(NavItem::Settings, cx);
        app.set_page_scroll_overlap_lines(8, cx);
    });
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(PageScrollSettings::overlap_lines(cx), 8));
    controller.update(&mut cx, |controller, cx| {
        controller.release_settings_owner(owner_id, cx)
    });
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(PageScrollSettings::overlap_lines(cx), 3));
    drop(windows);
    drop(shells);
}
