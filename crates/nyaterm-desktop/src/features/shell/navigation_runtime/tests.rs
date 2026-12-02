use gpui::{AppContext as _, EmptyView, Entity, TestAppContext, px, size};
use nyaterm_core::{AppRuntime, RuntimeMode, WorkspaceId, test_support::TestTempDir};

use crate::app_shell::{AppShellStartup, DesktopController, DesktopControllerGlobal};
use crate::features::NyaTermApp;
use crate::features::test_support::app_with_visible_local_session;
use crate::models::{NavItem, SettingsTab, WorkspaceTabId};
use crate::test_support::TestAppCleanup;

fn with_two_workspaces(
    test: impl FnOnce(&Entity<NyaTermApp>, &Entity<NyaTermApp>, &mut TestAppContext),
) {
    let root = TestTempDir::new("nyaterm-settings-navigation-controller");
    let first_root = TestTempDir::new("nyaterm-settings-navigation-first");
    let second_root = TestTempDir::new("nyaterm-settings-navigation-second");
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
    cx.update(|cx| cx.set_global(DesktopControllerGlobal(controller.clone())));
    let owner = app_with_visible_local_session(&mut cx, first_root.path(), "first");
    let other = app_with_visible_local_session(&mut cx, second_root.path(), "second");
    let mut shells = Vec::new();
    for app in [&owner, &other] {
        let id = WorkspaceId::new();
        let handle = cx.open_window(size(px(800.), px(600.)), |_, _| EmptyView);
        let shell = controller.update(&mut cx, |controller, cx| {
            controller.register_tab_drag_test_workspace(id, app.clone(), handle.into(), cx)
        });
        app.update(&mut cx, |app, _| {
            app.set_workspace_identity(id, 0);
            app.set_desktop_controller(controller.downgrade());
        });
        shells.push(shell);
    }
    test(&owner, &other, &mut cx);
    drop(shells);
    cx.run_until_parked();
}

#[test]
fn cross_window_settings_request_reveals_existing_tab_without_replacing_its_draft() {
    with_two_workspaces(|owner, other, cx| {
        let scrollback = owner.update(cx, |app, cx| {
            app.open_settings_page(Some(SettingsTab::Security), cx);
            let scrollback = app.settings.summary().terminal_scrollback_lines + 1;
            app.set_terminal_scrollback_lines(scrollback, cx);
            app.activate_workspace_tab("first", cx);
            assert_eq!(app.active_workspace_tab().as_deref(), Some("first"));
            scrollback
        });
        other.update(cx, |app, cx| app.open_page(NavItem::Settings, cx));
        cx.run_until_parked();
        cx.read(|cx| {
            let owner = owner.read(cx);
            assert_eq!(
                owner.active_workspace_tab(),
                Some(WorkspaceTabId::settings_key())
            );
            assert_eq!(owner.shell.settings_active_tab(), SettingsTab::Security);
            assert_eq!(
                owner.settings.summary().terminal_scrollback_lines,
                scrollback
            );
            assert!(owner.settings_draft_dirty());
            assert!(!other.read(cx).settings.has_settings_draft());
            assert!(!other.read(cx).settings_tab_is_open());
        });
    });
}

#[test]
fn settings_shortcuts_forward_the_target_page_to_the_existing_editor() {
    with_two_workspaces(|owner, other, cx| {
        owner.update(cx, |app, cx| {
            app.open_settings_page(Some(SettingsTab::AiModels), cx);
            app.activate_workspace_tab("first", cx);
        });
        other.update(cx, |app, cx| app.open_security_settings_from_prompt(cx));
        cx.run_until_parked();
        cx.read(|cx| {
            assert_eq!(
                owner.read(cx).shell.settings_active_tab(),
                SettingsTab::Security
            );
            assert_eq!(
                owner.read(cx).active_workspace_tab(),
                Some(WorkspaceTabId::settings_key())
            );
            assert!(!other.read(cx).settings.has_settings_draft());
        });
        other.update(cx, |app, cx| {
            app.open_settings_page(Some(SettingsTab::TerminalGeneral), cx);
        });
        cx.run_until_parked();
        cx.read(|cx| {
            assert_eq!(
                owner.read(cx).shell.settings_active_tab(),
                SettingsTab::TerminalGeneral
            );
            assert!(!other.read(cx).settings_tab_is_open());
        });
    });
}

#[test]
fn deferred_settings_activation_does_not_reopen_a_released_editor() {
    with_two_workspaces(|owner, other, cx| {
        owner.update(cx, |app, cx| app.open_page(NavItem::Settings, cx));
        cx.update(|cx| {
            other.update(cx, |app, cx| app.open_page(NavItem::Settings, cx));
            owner.update(cx, |app, cx| app.cancel_settings(cx));
            other.update(cx, |app, cx| {
                app.open_settings_page(Some(SettingsTab::Security), cx);
            });
        });
        cx.run_until_parked();
        cx.read(|cx| {
            assert!(!owner.read(cx).settings.has_settings_draft());
            assert!(!owner.read(cx).settings_tab_is_open());
            assert_eq!(
                owner.read(cx).active_workspace_tab().as_deref(),
                Some("first")
            );
            assert!(other.read(cx).settings.has_settings_draft());
            assert_eq!(
                other.read(cx).active_workspace_tab(),
                Some(WorkspaceTabId::settings_key())
            );
            assert_eq!(
                other.read(cx).shell.settings_active_tab(),
                SettingsTab::Security
            );
        });
    });
}
