use gpui::TestBackgroundExecutorExt as _;
use gpui::{AppContext as _, TestAppContext, div, prelude::*};
use nyaterm_core::{
    terminal_macro::{MacroStep, TerminalMacro},
    test_support::TestTempDir,
};
use nyaterm_ui::NyaDialogWindowExt as _;

use super::tests::{child_window, draw, macro_document, parent_window};
use super::{AutomationPage, InputPresentation};
use crate::features::test_support::app_with_visible_local_session;

fn input_document(id: &str) -> TerminalMacro {
    let mut document = TerminalMacro::new(id.into(), "Input request".into());
    document.steps.push(
        MacroStep::RequestInput {
            prompt: "Enter a value".into(),
            sensitive: true,
            enter: true,
        }
        .value(),
    );
    document
}

#[gpui::test]
fn macro_input_waits_for_inner_dialog_and_cancel_returns_to_the_previous_page(
    cx: &mut TestAppContext,
) {
    // The application store and automation runtime wake futures from owned OS threads.
    cx.executor().allow_parking();
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let dir = TestTempDir::new("nyaterm-automation-input-modal");
    let app = app_with_visible_local_session(cx, dir.path(), "session");
    parent_window(cx, &app);
    app.update(cx, |app, cx| {
        app.request_macro_run(input_document("input"), cx);
        app.commands.macros.ticker = None;
    });
    cx.run_until_parked();
    app.update(cx, |app, cx| app.show_automation_library(cx));
    let mut visual = child_window(cx, &app);
    visual.update(|window, cx| {
        window.open_nya_dialog(cx, |dialog, _, _| {
            dialog
                .title("Existing confirmation")
                .content(div().child("Finish this first"))
        });
    });
    draw(&mut visual);
    app.update(cx, |app, cx| {
        app.tick_terminal_macro_for_test(cx);
    });
    draw(&mut visual);
    app.update(cx, |app, _| {
        assert!(app.macro_prompt_identity().is_some());
        assert!(app.commands.automation.input.is_none());
        assert!(app.commands.automation.page == AutomationPage::Library);
    });
    visual.update(|window, cx| window.close_nya_dialog(cx));
    app.update(cx, |app, cx| app.reconcile_automation_input(cx));
    draw(&mut visual);
    let identity = app.read_with(cx, |app, _| app.macro_prompt_identity().unwrap());
    app.update(cx, |app, cx| {
        assert!(app.commands.automation.page == AutomationPage::MacroInput);
        assert!(app.commands.automation.input.is_some());
        app.apply_macro_input("input", "transient test input".into(), cx);
        app.cancel_macro_input(identity, cx);
        assert!(app.commands.macros.running.is_none());
        assert!(app.commands.macros.input.is_empty());
        assert!(!app.commands.macros.input_ready);
        assert!(app.commands.automation.input.is_none());
        assert!(app.commands.automation.page == AutomationPage::Library);
        assert!(app.commands.automation.window.is_open());
        assert!(!app.commands.staged.has_owner("session"));
    });
    draw(&mut visual);
}

#[gpui::test]
fn stale_input_callbacks_cannot_submit_or_cancel_a_new_run(cx: &mut TestAppContext) {
    // The application store and automation runtime wake futures from owned OS threads.
    cx.executor().allow_parking();
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let dir = TestTempDir::new("nyaterm-automation-input-stale");
    let app = app_with_visible_local_session(cx, dir.path(), "session");
    parent_window(cx, &app);
    app.update(cx, |app, cx| {
        app.request_macro_run(input_document("old"), cx);
        app.commands.macros.ticker = None;
        app.tick_terminal_macro_for_test(cx);
    });
    child_window(cx, &app);
    let old = app.read_with(cx, |app, _| app.macro_prompt_identity().unwrap());
    app.update(cx, |app, cx| app.cancel_macro_input(old.clone(), cx));
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        app.request_macro_run(input_document("new"), cx);
        app.commands.macros.ticker = None;
        app.tick_terminal_macro_for_test(cx);
    });
    let mut visual = child_window(cx, &app);
    let current = app.read_with(cx, |app, _| app.macro_prompt_identity().unwrap());
    assert!(old != current);
    app.update(cx, |app, cx| {
        app.submit_macro_input(old.clone(), cx);
        assert!(!app.commands.macros.input_ready);
        app.cancel_macro_input(old, cx);
        assert!(app.macro_prompt_identity().as_ref() == Some(&current));
        app.apply_macro_input("input", "transient test input".into(), cx);
        app.submit_macro_input(current, cx);
        assert!(app.commands.macros.input_ready);
    });
    // Closing a currently displayed input request is an explicit cancellation.
    visual.simulate_keystrokes("ctrl-w");
    cx.run_until_parked();
    app.update(cx, |app, _| {
        assert!(app.commands.macros.running.is_none());
        assert!(app.commands.macros.input.is_empty());
        assert!(!app.commands.macros.input_ready);
        assert!(app.existing_text_input("macro.input").is_none());
        assert!(!app.commands.automation.window.is_open_or_pending());
    });
}

#[gpui::test]
fn closing_a_stale_input_presentation_does_not_stop_the_newer_run(cx: &mut TestAppContext) {
    // The application store and automation runtime wake futures from owned OS threads.
    cx.executor().allow_parking();
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let dir = TestTempDir::new("nyaterm-automation-stale-input-close");
    let app = app_with_visible_local_session(cx, dir.path(), "session");
    parent_window(cx, &app);
    app.update(cx, |app, cx| {
        app.request_macro_run(input_document("old"), cx);
        app.commands.macros.ticker = None;
        app.tick_terminal_macro_for_test(cx);
    });
    child_window(cx, &app);
    let old = app.read_with(cx, |app, _| app.macro_prompt_identity().unwrap());
    app.update(cx, |app, cx| app.cancel_macro_input(old.clone(), cx));
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        app.request_macro_run(input_document("new"), cx);
        app.commands.macros.ticker = None;
        app.tick_terminal_macro_for_test(cx);
    });
    child_window(cx, &app);
    let current = app.read_with(cx, |app, _| app.macro_prompt_identity().unwrap());
    app.update(cx, |app, cx| {
        app.commands.automation.input = Some(InputPresentation {
            identity: old,
            return_page: Some(AutomationPage::Library),
        });
        app.close_automation_window(cx);
        assert!(app.macro_prompt_identity().as_ref() == Some(&current));
        app.stop_macro_run(cx);
    });
    cx.run_until_parked();
}

#[gpui::test]
fn screen_lock_closes_the_native_editor_without_losing_draft_or_stealing_lock_focus(
    cx: &mut TestAppContext,
) {
    // The application store and automation runtime wake futures from owned OS threads.
    cx.executor().allow_parking();
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let dir = TestTempDir::new("nyaterm-automation-screen-lock");
    let app = app_with_visible_local_session(cx, dir.path(), "session");
    let parent = parent_window(cx, &app);
    app.update(cx, |app, cx| {
        app.edit_terminal_macro(macro_document("locked-draft"), None, cx);
        app.apply_macro_input("name", "Retained while locked".into(), cx);
    });
    child_window(cx, &app);
    cx.update_window(parent.into(), |_, window, cx| {
        app.update(cx, |app, cx| app.apply_shared_screen_lock(true, window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 1);
    cx.update_window(parent.into(), |_, window, cx| {
        let app = app.read(cx);
        assert!(app.security.screen_locked());
        assert!(app.security.screen_lock_focus().is_focused(window));
        assert!(!app.commands.automation.window.is_open_or_pending());
        assert_eq!(
            app.commands.macros.editor.as_ref().unwrap().document().name,
            "Retained while locked"
        );
    })
    .unwrap();
    cx.update_window(parent.into(), |_, window, cx| {
        app.update(cx, |app, cx| {
            app.apply_shared_screen_lock(false, window, cx)
        });
    })
    .unwrap();
    cx.run_until_parked();
    assert!(!app.read_with(cx, |app, _| {
        app.commands.automation.window.is_open_or_pending()
    }));
    app.update(cx, |app, cx| app.open_automation_window(cx));
    child_window(cx, &app);
    app.update(cx, |app, _| {
        assert!(!app.security.screen_locked());
        assert!(app.commands.automation.page == AutomationPage::MacroEditor);
        assert_eq!(
            app.commands.macros.editor.as_ref().unwrap().document().name,
            "Retained while locked"
        );
    });
}
