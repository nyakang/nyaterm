use std::collections::HashMap;

use gpui::{AppContext as _, EmptyView, Entity, TestAppContext, VisualTestContext, px, size};
use nyaterm_core::{
    AiModelConfigItem, AiModelSource, AiProviderKind, AppRuntime, RuntimeMode, WorkspaceId,
    test_support::TestTempDir,
};

use crate::app_shell::{AppShellStartup, DesktopController, DesktopControllerGlobal};
use crate::features::NyaTermApp;
use crate::features::test_support::app_with_visible_local_session;
use crate::models::{NavItem, PanelOpenMode, PanelSide, SettingsTab, WorkspaceTabId};
use crate::shortcuts::{ShortcutId, ShortcutInvocation, rebuild_keymap};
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

fn enable_test_ai_model(app: &mut NyaTermApp, cx: &mut gpui::Context<NyaTermApp>) {
    let mut settings = app.ai.settings_config_cloned();
    settings.enabled = true;
    settings.models = vec![AiModelConfigItem {
        id: "fixture".into(),
        name: "Fixture model".into(),
        provider_kind: Some(AiProviderKind::OpenaiCompatible),
        credential_id: None,
        enabled: true,
        source: AiModelSource::Manual,
        backend: Default::default(),
        last_seen_at: None,
        supported_reasoning_efforts: None,
    }];
    settings.default_model_id = Some("fixture".into());
    app.ai.replace_settings_config(settings, false);
    app.flush_ai_panel_snapshot(cx);
}

fn open_ai_toggle_window(
    cx: &mut TestAppContext,
    app: &Entity<NyaTermApp>,
    viewport: (f32, f32),
) -> VisualTestContext {
    let (_, mut vcx) = cx.add_window_view({
        let app = app.clone();
        move |window, cx| {
            let root = nyaterm_ui::nya_root(app.clone(), window, cx);
            app.update(cx, |app, cx| {
                if let Some(handle) = window.window_handle().downcast::<nyaterm_ui::NyaRoot>() {
                    app.shell.remember_main_window(handle);
                }
                app.sync_component_theme(cx);
                app.ensure_shortcut_interceptor(cx);
            });
            root
        }
    });
    vcx.update(|_, cx| rebuild_keymap(&HashMap::new(), cx));
    vcx.simulate_resize(size(px(viewport.0), px(viewport.1)));
    draw_window(app, &mut vcx, viewport);
    vcx
}

fn draw_window(app: &Entity<NyaTermApp>, cx: &mut VisualTestContext, viewport: (f32, f32)) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.shell.set_viewport_size_for_test(viewport);
            cx.notify();
        });
        _ = window.draw(cx);
    });
    cx.run_until_parked();
}

fn open_chat_shortcut_stroke() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-alt-i"
    } else {
        "ctrl-alt-i"
    }
}

#[test]
fn open_chat_hotkey_toggles_docked_ai_panel_and_restores_focus() {
    let root = TestTempDir::new("nyaterm-ai-hotkey-docked");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        enable_test_ai_model(app, cx);
        app.shell.panels.open_mode = PanelOpenMode::Docked;
        app.shell.panels.multi_open = false;
        app.shell.panels.active_right = None;
        app.shell.panels.right_collapsed = true;
    });
    let viewport = (1200., 800.);
    let cx = &mut open_ai_toggle_window(&mut cx, &app, viewport);
    cx.update(|window, cx| {
        let focus = app.read(cx).terminal.input_focus().clone();
        window.focus(&focus, cx);
    });
    draw_window(&app, cx, viewport);

    cx.simulate_keystrokes(open_chat_shortcut_stroke());
    draw_window(&app, cx, viewport);
    cx.update(|window, cx| {
        let app_ref = app.read(cx);
        assert!(app_ref.panel_is_rendered(NavItem::AiAssistant));
        let prompt = app_ref
            .existing_text_input("ai.chat.prompt")
            .expect("AI prompt input exists");
        assert!(
            prompt
                .read(cx)
                .component_focus_handle(cx)
                .is_focused(window)
        );
    });

    cx.simulate_input("hello ai");
    draw_window(&app, cx, viewport);
    cx.read(|cx| assert_eq!(app.read(cx).ai.chat_prompt_draft(), "hello ai"));

    // Pressing the same hotkey while the prompt box is focused hides AI and returns to terminal.
    cx.simulate_keystrokes(open_chat_shortcut_stroke());
    draw_window(&app, cx, viewport);
    cx.update(|window, cx| {
        let app_ref = app.read(cx);
        assert!(!app_ref.panel_is_rendered(NavItem::AiAssistant));
        assert!(app_ref.shell.panels.right_collapsed);
        assert_eq!(app_ref.shell.panels.active_right, None);
        assert!(app_ref.terminal.input_focus().is_focused(window));
    });

    // Pressing again reopens AI with the existing draft preserved.
    cx.simulate_keystrokes(open_chat_shortcut_stroke());
    draw_window(&app, cx, viewport);
    cx.read(|cx| {
        let app_ref = app.read(cx);
        assert!(app_ref.panel_is_rendered(NavItem::AiAssistant));
        assert_eq!(app_ref.ai.chat_prompt_draft(), "hello ai");
    });
}

#[test]
fn open_chat_hotkey_restores_multi_open_stack_and_collapses_when_empty() {
    let root = TestTempDir::new("nyaterm-ai-hotkey-multi-open");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        enable_test_ai_model(app, cx);
        app.shell.panels.open_mode = PanelOpenMode::Docked;
        app.shell.panels.multi_open = true;
        app.shell.panels.right_open = vec![NavItem::Stats.persistence_id().to_string()];
        app.shell.panels.active_right = Some(NavItem::Stats);
        app.shell.panels.right_collapsed = false;
    });
    let viewport = (1200., 800.);
    let cx = &mut open_ai_toggle_window(&mut cx, &app, viewport);

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.execute_shortcut_invocation(
                ShortcutInvocation {
                    id: ShortcutId::OpenChat,
                    tab_index: None,
                },
                window,
                cx,
            );
        });
    });
    draw_window(&app, cx, viewport);
    cx.read(|cx| {
        let app_ref = app.read(cx);
        assert!(app_ref.panel_is_rendered(NavItem::AiAssistant));
        assert!(!app_ref.panel_is_rendered(NavItem::Stats));
    });

    // Hiding AI restores the underlying multi-open stack and returns focus to the terminal.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.execute_shortcut_invocation(
                ShortcutInvocation {
                    id: ShortcutId::OpenChat,
                    tab_index: None,
                },
                window,
                cx,
            );
        });
    });
    draw_window(&app, cx, viewport);
    cx.update(|window, cx| {
        let app_ref = app.read(cx);
        assert!(!app_ref.panel_is_rendered(NavItem::AiAssistant));
        assert!(app_ref.panel_is_rendered(NavItem::Stats));
        assert!(app_ref.terminal.input_focus().is_focused(window));
    });

    // Without stacked panels, hiding collapses the side; a collapsed active AI still reopens.
    app.update(cx, |app, _| {
        app.shell.panels.right_open.clear();
        app.shell.panels.active_right = Some(NavItem::AiAssistant);
        app.shell.panels.right_collapsed = true;
    });
    app.update(cx, |app, cx| {
        app.open_or_toggle_panel(NavItem::AiAssistant, cx);
    });
    cx.read(|cx| assert!(app.read(cx).panel_is_rendered(NavItem::AiAssistant)));

    cx.update(|window, cx| {
        app.update(cx, |app, cx| app.toggle_ai_panel(window, cx));
    });
    cx.read(|cx| {
        let app_ref = app.read(cx);
        assert!(!app_ref.panel_is_rendered(NavItem::AiAssistant));
        assert!(app_ref.shell.panels.right_collapsed);
        assert_eq!(app_ref.shell.panels.active_right, None);
    });
}

#[test]
fn open_chat_hotkey_toggles_floating_and_pinned_workspace_focus_ai_panel() {
    let root = TestTempDir::new("nyaterm-ai-hotkey-floating");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        enable_test_ai_model(app, cx);
        app.set_panel_open_mode(PanelOpenMode::Floating, cx);
        app.shell
            .panels
            .set_floating_panel(PanelSide::Left, Some(NavItem::Connections));
    });
    let viewport = (1200., 800.);
    let cx = &mut open_ai_toggle_window(&mut cx, &app, viewport);

    cx.update(|window, cx| {
        app.update(cx, |app, cx| app.toggle_ai_panel(window, cx));
    });
    draw_window(&app, cx, viewport);
    cx.read(|cx| {
        let app_ref = app.read(cx);
        assert!(app_ref.panel_is_rendered(NavItem::AiAssistant));
        assert_eq!(
            app_ref.shell.floating_panel(PanelSide::Left),
            Some(NavItem::Connections)
        );
    });

    cx.update(|window, cx| {
        app.update(cx, |app, cx| app.toggle_ai_panel(window, cx));
    });
    draw_window(&app, cx, viewport);
    cx.update(|window, cx| {
        let app_ref = app.read(cx);
        assert!(!app_ref.panel_is_rendered(NavItem::AiAssistant));
        assert_eq!(
            app_ref.shell.floating_panel(PanelSide::Left),
            Some(NavItem::Connections)
        );
        assert!(app_ref.terminal.input_focus().is_focused(window));
    });

    // In Workspace Focus Mode, the same hotkey opens and hides AI even when pinned.
    app.update(cx, |app, cx| app.toggle_workspace_focus(cx));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| app.toggle_ai_panel(window, cx));
    });
    let ai_side = app.read_with(cx, |app, _| {
        app.panel_side_for_item(NavItem::AiAssistant).unwrap()
    });
    app.update(cx, |app, cx| {
        app.toggle_workspace_focus_panel_pin(ai_side, cx);
    });
    cx.read(|cx| {
        assert!(app.read(cx).panel_is_rendered(NavItem::AiAssistant));
        assert!(app.read(cx).workspace_focus_panel_pinned(ai_side));
    });
    cx.update(|window, cx| {
        app.update(cx, |app, cx| app.toggle_ai_panel(window, cx));
    });
    cx.update(|window, cx| {
        let app_ref = app.read(cx);
        assert!(!app_ref.panel_is_rendered(NavItem::AiAssistant));
        assert!(app_ref.terminal.input_focus().is_focused(window));
    });
}

#[cfg(not(target_os = "macos"))]
#[test]
fn open_chat_hotkey_toggles_narrow_viewport_mobile_drawer() {
    let root = TestTempDir::new("nyaterm-ai-hotkey-narrow");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        enable_test_ai_model(app, cx);
        app.shell.panels.open_mode = PanelOpenMode::Docked;
        app.shell.panels.multi_open = false;
        // Simulate a window shrunk after AI was previously docked open.
        app.shell.panels.active_right = Some(NavItem::AiAssistant);
        app.shell.panels.right_collapsed = false;
        app.shell.panels.mobile_right_open = false;
    });
    let viewport = (640., 800.);
    let cx = &mut open_ai_toggle_window(&mut cx, &app, viewport);
    cx.read(|cx| assert!(!app.read(cx).panel_is_rendered(NavItem::AiAssistant)));

    // First toggle opens the mobile drawer instead of silently collapsing a hidden panel.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| app.toggle_ai_panel(window, cx));
    });
    draw_window(&app, cx, viewport);
    cx.read(|cx| {
        let app_ref = app.read(cx);
        assert!(app_ref.shell.mobile_right_panel_open());
        assert!(app_ref.panel_is_rendered(NavItem::AiAssistant));
    });

    // Second toggle closes the drawer, hides AI, and returns focus to the terminal.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| app.toggle_ai_panel(window, cx));
    });
    draw_window(&app, cx, viewport);
    cx.update(|window, cx| {
        let app_ref = app.read(cx);
        assert!(!app_ref.shell.mobile_right_panel_open());
        assert!(!app_ref.panel_is_rendered(NavItem::AiAssistant));
        assert!(app_ref.terminal.input_focus().is_focused(window));
    });
}

#[test]
fn hiding_ai_via_hotkey_dismisses_open_ai_popovers_before_restoring_terminal_focus() {
    let root = TestTempDir::new("nyaterm-ai-hotkey-popovers");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "local");
    app.update(&mut cx, |app, cx| {
        enable_test_ai_model(app, cx);
        app.shell.panels.open_mode = PanelOpenMode::Docked;
    });
    let viewport = (1200., 800.);
    let cx = &mut open_ai_toggle_window(&mut cx, &app, viewport);

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.toggle_ai_panel(window, cx);
            app.toggle_ai_history(window, cx);
        });
    });
    draw_window(&app, cx, viewport);
    cx.read(|cx| {
        let app_ref = app.read(cx);
        assert!(app_ref.panel_is_rendered(NavItem::AiAssistant));
        assert!(app_ref.ai.history_is_open());
        assert!(app_ref.existing_text_input("ai.history-search").is_some());
    });

    cx.update(|window, cx| {
        app.update(cx, |app, cx| app.toggle_ai_panel(window, cx));
    });
    draw_window(&app, cx, viewport);
    cx.update(|window, cx| {
        let app_ref = app.read(cx);
        assert!(!app_ref.panel_is_rendered(NavItem::AiAssistant));
        assert!(!app_ref.ai.history_is_open());
        assert!(app_ref.existing_text_input("ai.history-search").is_none());
        assert!(app_ref.terminal.input_focus().is_focused(window));
    });
}

#[test]
fn manual_sync_reveals_the_existing_settings_owner_without_overwriting_its_draft() {
    with_two_workspaces(|owner, other, cx| {
        owner.update(cx, |app, cx| {
            app.open_settings_page(Some(SettingsTab::Security), cx);
            app.set_terminal_scrollback_lines(
                app.settings.summary().terminal_scrollback_lines + 1,
                cx,
            );
        });
        other.update(cx, |app, cx| app.open_manual_sync(cx));
        cx.run_until_parked();
        cx.read(|cx| {
            assert_eq!(
                owner.read(cx).shell.settings_active_tab(),
                SettingsTab::SyncBackup
            );
            assert!(owner.read(cx).settings_draft_dirty());
            assert!(!other.read(cx).settings.has_settings_draft());
            assert!(!other.read(cx).manual_sync_active());
        });
    });
}
