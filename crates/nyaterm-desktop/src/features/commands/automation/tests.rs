use gpui::TestBackgroundExecutorExt as _;
use gpui::{
    AppContext as _, Context, Entity, FocusHandle, Focusable as _, IntoElement, Modifiers, Render,
    ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, Window, div, point, prelude::*,
    px, size,
};
use nyaterm_core::{
    terminal_macro::{MacroStep, TerminalMacro},
    test_support::TestTempDir,
};
use nyaterm_ui::{NyaDialogWindowExt as _, NyaWindowHandle, nya_root};

use super::{AutomationKind, AutomationPage};
use crate::features::NyaTermApp;
use crate::features::commands::terminal_scripts::ScriptBindings;
use crate::features::test_support::app_with_visible_local_session;
use crate::features::view_widgets::init_child_window_key_bindings;

struct ParentHost(FocusHandle);

impl Render for ParentHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().track_focus(&self.0)
    }
}

pub(super) fn parent_window(cx: &mut TestAppContext, app: &Entity<NyaTermApp>) -> NyaWindowHandle {
    cx.update(init_child_window_key_bindings);
    app.update(cx, |app, cx| app.sync_component_theme(cx));
    let focus = app.read_with(cx, |app, _| app.terminal.input_focus().clone());
    let handle = cx.add_window(move |window, cx| {
        window.focus(&focus, cx);
        let host = cx.new(|_| ParentHost(focus));
        nya_root(host, window, cx)
    });
    app.update(cx, |app, _| app.shell.remember_main_window(handle));
    handle
}

pub(super) fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    cx.run_until_parked();
}

pub(super) fn child_window(cx: &mut TestAppContext, app: &Entity<NyaTermApp>) -> VisualTestContext {
    cx.run_until_parked();
    let handle = app.read_with(cx, |app, _| {
        app.commands
            .automation
            .window
            .handle()
            .expect("automation window")
    });
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    draw(&mut visual);
    visual
}

pub(super) fn macro_document(id: &str) -> TerminalMacro {
    let mut document = TerminalMacro::new(id.into(), "Example macro".into());
    document
        .steps
        .push(MacroStep::Delay { milliseconds: 1000 }.value());
    document
}

fn click(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect("visible action");
    visual.simulate_click(bounds.center(), Modifiers::default());
    draw(visual);
}

#[gpui::test]
fn repeated_open_uses_one_modal_window_and_closing_restores_parent_focus(cx: &mut TestAppContext) {
    // The application store and automation runtime wake futures from owned OS threads.
    cx.executor().allow_parking();
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let dir = TestTempDir::new("nyaterm-automation-window-lifecycle");
    let app = app_with_visible_local_session(cx, dir.path(), "session");
    let parent = parent_window(cx, &app);
    cx.update_window(parent.into(), |_, window, cx| {
        let menu_focus = cx.focus_handle();
        window.focus(&menu_focus, cx);
        app.update(cx, |app, cx| {
            app.open_automation_page(AutomationPage::Library, cx);
            app.open_automation_page(AutomationPage::Library, cx);
            assert!(app.commands.automation.window.is_pending());
            assert!(app.modal_child_window_is_open_or_pending());
        });
        // Menus restore focus after invoking an action, before the deferred open.
        let focus = app.read(cx).terminal.input_focus().clone();
        window.focus(&focus, cx);
    })
    .unwrap();
    let mut visual = child_window(cx, &app);
    let first = app.read_with(cx, |app, _| {
        app.commands.automation.window.handle().unwrap()
    });
    assert_eq!(cx.windows().len(), 2);
    app.update(cx, |app, cx| {
        app.open_automation_page(AutomationPage::Runs, cx)
    });
    draw(&mut visual);
    assert_eq!(
        app.read_with(cx, |app, _| app.commands.automation.window.handle()),
        Some(first)
    );
    assert_eq!(cx.windows().len(), 2);
    visual.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!app.read_with(cx, |app, _| app.modal_child_window_is_open_or_pending()));
    assert_eq!(cx.windows().len(), 1);
    cx.update_window(parent.into(), |_, window, cx| {
        assert!(app.read(cx).terminal.input_focus().is_focused(window));
    })
    .unwrap();

    app.update(cx, |app, cx| app.open_automation_window(cx));
    visual = child_window(cx, &app);
    assert_ne!(
        app.read_with(cx, |app, _| app.commands.automation.window.handle()),
        Some(first)
    );
    assert!(visual.simulate_close());
    // The test platform evaluates should_close; the native OS then removes the window.
    visual.update(|window, _| window.remove_window());
    cx.run_until_parked();
    assert!(!app.read_with(cx, |app, _| {
        app.commands.automation.window.is_open_or_pending()
    }));
    assert_eq!(cx.windows().len(), 1);
}

#[gpui::test]
fn macro_metadata_and_invalid_step_text_survive_close_and_reopen(cx: &mut TestAppContext) {
    // The application store and automation runtime wake futures from owned OS threads.
    cx.executor().allow_parking();
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let dir = TestTempDir::new("nyaterm-automation-macro-draft");
    let app = app_with_visible_local_session(cx, dir.path(), "session");
    parent_window(cx, &app);
    let document = macro_document("draft");
    app.update(cx, |app, cx| {
        app.edit_terminal_macro(document.clone(), Some(document), cx);
        app.apply_macro_input("name", "Renamed draft".into(), cx);
        app.apply_macro_input("description", "Description kept in memory".into(), cx);
        app.apply_macro_input("step.number", "invalid duration".into(), cx);
        assert!(!app.commit_macro_step(cx));
    });
    let mut visual = child_window(cx, &app);
    visual.simulate_keystrokes("escape");
    draw(&mut visual);
    assert!(app.read_with(cx, |app, _| app.commands.automation.window.is_open()));
    visual.simulate_keystrokes("ctrl-w");
    cx.run_until_parked();
    app.update(cx, |app, _| {
        let editor = app.commands.macros.editor.as_ref().unwrap();
        assert_eq!(editor.document().name, "Renamed draft");
        assert_eq!(editor.document().description, "Description kept in memory");
        assert_eq!(
            editor.displayed_number(editor.displayed_step().as_ref()),
            "invalid duration"
        );
        assert!(editor.step_draft().is_some());
        assert_eq!(
            editor.document().steps,
            [MacroStep::Delay { milliseconds: 1000 }.value()]
        );
        assert!(app.commands.macros.editor_is_dirty());
        assert!(app.existing_text_input("macro.name").is_none());
        assert!(
            !app.number_input_fields_snapshot()
                .contains_key("macro.step.number")
        );
    });
    app.update(cx, |app, cx| app.open_automation_window(cx));
    visual = child_window(cx, &app);
    visual.update(|_, cx| {
        let app = app.read(cx);
        assert!(app.commands.automation.page == AutomationPage::MacroEditor);
        let fields = app.number_input_fields_snapshot();
        let field = fields.get("macro.step.number").unwrap();
        assert_eq!(field.read(cx).value(cx).as_str(), "invalid duration");
        let field = app.existing_text_input("macro.name").unwrap();
        assert_eq!(field.read(cx).value(cx).as_str(), "Renamed draft");
    });
}

#[gpui::test]
fn automation_filters_do_not_modify_quick_command_filters(cx: &mut TestAppContext) {
    // The application store and automation runtime wake futures from owned OS threads.
    cx.executor().allow_parking();
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let dir = TestTempDir::new("nyaterm-automation-filter-isolation");
    let app = app_with_visible_local_session(cx, dir.path(), "session");
    parent_window(cx, &app);
    app.update(cx, |app, cx| {
        app.commands
            .set_quick_search_draft("quick command query".into());
        app.commands.select_quick_category("uncategorized".into());
        app.apply_macro_input("search", "script query".into(), cx);
        app.apply_macro_select("kind", "scripts", cx);
        app.commands.automation.category = "all".into();
        app.show_automation_library(cx);
    });
    let mut visual = child_window(cx, &app);
    visual.simulate_keystrokes("ctrl-w");
    cx.run_until_parked();
    app.update(cx, |app, cx| app.open_automation_window(cx));
    child_window(cx, &app);
    app.update(cx, |app, _| {
        assert_eq!(app.commands.quick_search_draft(), "quick command query");
        assert_eq!(app.commands.quick_selected_category(), "uncategorized");
        assert_eq!(app.commands.automation.search, "script query");
        assert_eq!(app.commands.automation.category, "all");
        assert!(app.commands.automation.kind == AutomationKind::Scripts);
    });
}

#[gpui::test]
fn script_source_becomes_a_snapshot_and_reopens_in_a_new_editor_entity(cx: &mut TestAppContext) {
    // The application store and automation runtime wake futures from owned OS threads.
    cx.executor().allow_parking();
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let dir = TestTempDir::new("nyaterm-automation-script-draft");
    let app = app_with_visible_local_session(cx, dir.path(), "session");
    parent_window(cx, &app);
    let original = "log(\"original\");\n";
    let addition = "log(\"draft\");\n";
    let expected = format!("{original}{addition}");
    let document =
        TerminalMacro::new_script("script".into(), "Script draft".into(), original.into());
    app.update(cx, |app, cx| {
        app.edit_terminal_script(document.clone(), Some(document), cx)
    });
    let mut visual = child_window(cx, &app);
    let first = app.read_with(cx, |app, cx| {
        app.commands
            .scripts
            .ui
            .editor
            .as_ref()
            .unwrap()
            .panel
            .read(cx)
            .source_entity()
            .unwrap()
    });
    let observation =
        visual.update(|_, cx| cx.observe(&app, |_, _| panic!("script typing notified workspace")));
    visual.update(|window, cx| {
        first.update(cx, |editor, cx| {
            editor.move_cursor_to_end(cx);
            editor.apply_edit(addition.into(), expected.len()..expected.len(), window, cx);
        });
    });
    draw(&mut visual);
    cx.advance_clock(std::time::Duration::from_millis(500));
    draw(&mut visual);
    drop(observation);
    app.update(cx, |app, cx| {
        assert!(app.commands.scripts.ui.editor_is_dirty(cx));
        assert_eq!(
            app.commands
                .scripts
                .ui
                .editor
                .as_ref()
                .unwrap()
                .panel
                .read(cx)
                .snapshot(cx)
                .unwrap()
                .script_source()
                .unwrap()
                .source,
            expected
        );
    });
    visual.simulate_keystrokes("ctrl-w");
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        assert!(
            app.commands
                .scripts
                .ui
                .editor
                .as_ref()
                .unwrap()
                .panel
                .read(cx)
                .source_entity()
                .is_none()
        );
        assert_eq!(
            app.commands
                .scripts
                .ui
                .editor
                .as_ref()
                .unwrap()
                .panel
                .read(cx)
                .snapshot(cx)
                .unwrap()
                .script_source()
                .unwrap()
                .source,
            expected
        );
        assert!(app.commands.scripts.ui.editor_is_dirty(cx));
        app.open_automation_window(cx);
    });
    visual = child_window(cx, &app);
    let reopened = app.read_with(cx, |app, cx| {
        app.commands
            .scripts
            .ui
            .editor
            .as_ref()
            .unwrap()
            .panel
            .read(cx)
            .source_entity()
            .unwrap()
    });
    assert_ne!(first.entity_id(), reopened.entity_id());
    visual.update(|window, cx| {
        assert_eq!(reopened.read(cx).value(cx), expected);
        assert!(reopened.read(cx).focus_handle(cx).is_focused(window));
    });
}

// First activation writes the sync selection and asynchronously refreshes the
// workspace. Observe typing in a workspace where commands are already enabled.
fn enable_commands(app: &Entity<NyaTermApp>, cx: &mut TestAppContext) {
    app.update(cx, |app, _| {
        let mut settings = app.cloud_sync.settings().clone();
        settings.selection.set(
            nyaterm_core::sync_schema::selection::CloudSyncCategory::Commands,
            true,
        );
        app.cloud_sync
            .replace_settings(settings, Default::default());
    });
}

#[gpui::test]
fn cancelling_run_parameters_returns_to_editor_without_starting_a_macro(cx: &mut TestAppContext) {
    // The application store and automation runtime wake futures from owned OS threads.
    cx.executor().allow_parking();
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let dir = TestTempDir::new("nyaterm-automation-cancel-parameters");
    let app = app_with_visible_local_session(cx, dir.path(), "session");
    enable_commands(&app, cx);
    parent_window(cx, &app);
    let mut document = TerminalMacro::new("parameters".into(), "Parameters".into());
    document.steps.push(
        MacroStep::SendText {
            text_mode: nyaterm_core::terminal_macro::MacroTextMode::Template,
            text: "{{value}}".into(),
            enter: true,
        }
        .value(),
    );
    app.update(cx, |app, cx| {
        app.edit_terminal_macro(document.clone(), Some(document.clone()), cx)
    });
    let mut visual = child_window(cx, &app);
    app.update(cx, |app, cx| app.request_macro_run(document, cx));
    draw(&mut visual);
    let (panel, field) = app.read_with(cx, |app, cx| {
        assert!(app.commands.automation.page == AutomationPage::MacroVariables);
        assert!(app.existing_text_input("macro.variable.0").is_none());
        let pending = app
            .commands
            .macros
            .pending_run
            .as_ref()
            .expect("pending document and target");
        let panel = pending.panel().unwrap().clone();
        let field = panel.read(cx).first_field().unwrap();
        (panel, field)
    });
    let observation = visual.update(|window, cx| {
        assert!(field.read(cx).component_focus_handle(cx).is_focused(window));
        cx.observe(&app, |_, _| panic!("macro parameters notified workspace"))
    });
    visual.simulate_input("do not send");
    draw(&mut visual);
    assert_eq!(
        field.read_with(cx, |field, cx| field.value(cx)),
        "do not send"
    );
    drop(observation);
    app.update(cx, |app, cx| {
        let pending = app.commands.macros.pending_run.as_ref().unwrap();
        assert_eq!(pending.panel(), Some(&panel));
        assert_eq!(panel.read(cx).first_field().as_ref(), Some(&field));
        app.cancel_automation_prompt(cx);
        assert!(app.commands.automation.page == AutomationPage::MacroEditor);
        assert!(app.commands.macros.editor.is_some());
        assert!(app.commands.macros.pending_run.is_none());
        assert!(panel.read(cx).first_field().is_none());
        assert!(field.read(cx).value(cx).is_empty());
        assert!(app.commands.macros.running.is_none());
        assert!(!app.commands.staged.has_owner("session"));
    });
    draw(&mut visual);
    assert!(app.read_with(cx, |app, _| app.commands.automation.window.is_open()));
}

#[gpui::test]
fn closing_run_monitor_keeps_active_script_cancellable(cx: &mut TestAppContext) {
    // The application store and automation runtime wake futures from owned OS threads.
    cx.executor().allow_parking();
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let dir = TestTempDir::new("nyaterm-automation-monitor-close");
    let app = app_with_visible_local_session(cx, dir.path(), "session");
    parent_window(cx, &app);
    let run = app.update(cx, |app, cx| {
        let document =
            TerminalMacro::new_script("waiting".into(), "Waiting".into(), "sleep(60000);".into());
        let run = app
            .run_terminal_script(document, ScriptBindings::default(), cx)
            .unwrap();
        app.open_terminal_scripts(cx);
        run
    });
    let mut visual = child_window(cx, &app);
    visual.simulate_keystrokes("ctrl-w");
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        assert!(!app.commands.automation.window.is_open_or_pending());
        assert!(
            !app.commands
                .scripts
                .runs
                .iter()
                .find(|view| view.id == run)
                .unwrap()
                .finished
        );
        // Pause only succeeds while the run still has its active control owner.
        app.pause_terminal_script(run, true, cx);
        assert!(
            app.commands
                .scripts
                .runs
                .iter()
                .find(|view| view.id == run)
                .unwrap()
                .paused
        );
        app.stop_terminal_script(run, cx);
        let view = app
            .commands
            .scripts
            .runs
            .iter()
            .find(|view| view.id == run)
            .unwrap();
        assert!(view.finished);
        assert_eq!(view.status, "cancelled");
    });
    cx.run_until_parked();
}

#[gpui::test]
fn inner_dialog_dismissal_does_not_close_the_automation_window(cx: &mut TestAppContext) {
    // The application store and automation runtime wake futures from owned OS threads.
    cx.executor().allow_parking();
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let dir = TestTempDir::new("nyaterm-automation-nested-dialog");
    let app = app_with_visible_local_session(cx, dir.path(), "session");
    parent_window(cx, &app);
    app.update(cx, |app, cx| app.show_automation_library(cx));
    let mut visual = child_window(cx, &app);
    visual.update(|window, cx| {
        window.open_nya_dialog(cx, |dialog, _, _| {
            dialog
                .title("Confirmation")
                .content(div().child("Keep this window open"))
        });
    });
    draw(&mut visual);
    assert!(!visual.simulate_close());
    visual.simulate_keystrokes("escape");
    draw(&mut visual);
    visual.update(|window, cx| assert!(!window.has_active_nya_dialog(cx)));
    assert!(app.read_with(cx, |app, _| app.commands.automation.window.is_open()));
    visual.simulate_keystrokes("ctrl-w");
    cx.run_until_parked();
    assert!(!app.read_with(cx, |app, _| {
        app.commands.automation.window.is_open_or_pending()
    }));
}

#[gpui::test]
fn replacing_a_dirty_draft_requires_cancel_discard_or_successful_save(cx: &mut TestAppContext) {
    // The application store and automation runtime wake futures from owned OS threads.
    cx.executor().allow_parking();
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let dir = TestTempDir::new("nyaterm-automation-draft-replacement");
    let app = app_with_visible_local_session(cx, dir.path(), "session");
    parent_window(cx, &app);
    let first = macro_document("first");
    let next = macro_document("next");
    app.update(cx, |app, cx| {
        app.edit_terminal_macro(first, None, cx);
        app.apply_macro_input("step.number", "invalid duration".into(), cx);
    });
    let mut visual = child_window(cx, &app);
    app.update(cx, |app, cx| {
        app.edit_terminal_macro(next.clone(), None, cx)
    });
    draw(&mut visual);
    visual.update(|window, cx| assert!(window.has_active_nya_dialog(cx)));
    click(&mut visual, "automation-draft-cancel");
    app.update(cx, |app, _| {
        assert!(app.commands.automation.pending_action.is_none());
        let editor = app.commands.macros.editor.as_ref().unwrap();
        assert_eq!(editor.document().id, "first");
        assert_eq!(
            editor.displayed_number(editor.displayed_step().as_ref()),
            "invalid duration"
        );
    });

    app.update(cx, |app, cx| {
        app.edit_terminal_macro(next.clone(), None, cx)
    });
    draw(&mut visual);
    click(&mut visual, "automation-draft-save");
    visual.update(|window, cx| assert!(window.has_active_nya_dialog(cx)));
    app.update(cx, |app, _| {
        assert!(!app.commands.macros.busy);
        assert_eq!(
            app.commands.macros.editor.as_ref().unwrap().document().id,
            "first"
        );
        assert!(app.commands.automation.pending_action.is_some());
    });
    click(&mut visual, "automation-draft-discard");
    app.update(cx, |app, _| {
        assert!(app.commands.automation.pending_action.is_none());
        assert_eq!(
            app.commands.macros.editor.as_ref().unwrap().document().id,
            "next"
        );
        assert!(
            app.commands
                .macros
                .editor
                .as_ref()
                .unwrap()
                .step_draft()
                .is_none()
        );
    });

    // A valid save must persist the old draft before navigating to the requested item.
    let last = macro_document("last");
    app.update(cx, |app, cx| app.edit_terminal_macro(last, None, cx));
    draw(&mut visual);
    click(&mut visual, "automation-draft-save");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.read_with(cx, |app, _| app.commands.macros.busy) {
        cx.run_until_parked();
        assert!(
            std::time::Instant::now() < deadline,
            "macro save did not finish"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    draw(&mut visual);
    app.update(cx, |app, _| {
        assert!(
            app.commands
                .macros
                .catalog
                .macros
                .iter()
                .any(|document| document.id == "next")
        );
        assert_eq!(
            app.commands.macros.editor.as_ref().unwrap().document().id,
            "last"
        );
        assert!(app.commands.automation.pending_action.is_none());
    });
}

#[gpui::test]
fn an_old_close_callback_cannot_clear_the_replacement_window(cx: &mut TestAppContext) {
    // The application store and automation runtime wake futures from owned OS threads.
    cx.executor().allow_parking();
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let dir = TestTempDir::new("nyaterm-automation-stale-close");
    let app = app_with_visible_local_session(cx, dir.path(), "session");
    parent_window(cx, &app);
    app.update(cx, |app, cx| app.show_automation_library(cx));
    let mut first = child_window(cx, &app);
    let old = app.read_with(cx, |app, _| {
        app.commands.automation.window.handle().unwrap()
    });
    // Keep the old native window alive long enough to deliver its delayed callback.
    app.update(cx, |app, cx| {
        app.commands.automation.window.clear();
        app.open_automation_window(cx);
    });
    child_window(cx, &app);
    let replacement = app.read_with(cx, |app, _| {
        app.commands.automation.window.handle().unwrap()
    });
    assert_ne!(old, replacement);
    first.update(|window, cx| super::window::close_window(&app, window, cx));
    cx.run_until_parked();
    assert_eq!(
        app.read_with(cx, |app, _| app.commands.automation.window.handle()),
        Some(replacement)
    );
    first.update(|window, _| window.remove_window());
    app.update(cx, |app, cx| app.close_automation_window(cx));
    cx.run_until_parked();
}

#[gpui::test]
fn recording_releases_the_modal_and_stopping_opens_its_recorded_draft(cx: &mut TestAppContext) {
    // The application store and automation runtime wake futures from owned OS threads.
    cx.executor().allow_parking();
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let dir = TestTempDir::new("nyaterm-automation-recording-window");
    let app = app_with_visible_local_session(cx, dir.path(), "session");
    let parent = parent_window(cx, &app);
    app.update(cx, |app, cx| app.show_automation_library(cx));
    child_window(cx, &app);
    app.update(cx, |app, cx| app.request_macro_recording(cx));
    cx.run_until_parked();
    app.update(cx, |app, _| {
        assert!(app.commands.macros.recording.is_some());
        assert!(!app.modal_child_window_is_open_or_pending());
        app.record_macro_input("session", b"recorded input", None, false);
    });
    assert_eq!(cx.windows().len(), 1);
    cx.update_window(parent.into(), |_, window, cx| {
        assert!(app.read(cx).terminal.input_focus().is_focused(window));
    })
    .unwrap();
    app.update(cx, |app, cx| app.stop_macro_recording(cx));
    child_window(cx, &app);
    app.update(cx, |app, _| {
        assert!(app.commands.macros.recording.is_none());
        assert!(app.commands.automation.page == AutomationPage::MacroEditor);
        let editor = app.commands.macros.editor.as_ref().unwrap();
        assert!(editor.expected().is_none());
        assert!(!editor.document().steps.is_empty());
        assert!(app.commands.macros.editor_is_dirty());
    });
}

#[gpui::test]
fn macro_steps_scroll_with_metadata_and_footer_fixed_at_default_and_minimum_sizes(
    cx: &mut TestAppContext,
) {
    // The application store and automation runtime wake futures from owned OS threads.
    cx.executor().allow_parking();
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let dir = TestTempDir::new("nyaterm-automation-editor-layout");
    let app = app_with_visible_local_session(cx, dir.path(), "session");
    parent_window(cx, &app);
    let mut document = macro_document("many-steps");
    document.steps = (0..40)
        .map(|_| MacroStep::Delay { milliseconds: 1000 }.value())
        .collect();
    app.update(cx, |app, cx| app.edit_terminal_macro(document, None, cx));
    let mut visual = child_window(cx, &app);
    for dimensions in [size(px(1040.), px(720.)), size(px(760.), px(520.))] {
        visual.simulate_resize(dimensions);
        for scale in [1., 1.25] {
            visual.simulate_scale_factor_change(scale);
            draw(&mut visual);
            let metadata = visual.debug_bounds("macro-editor-metadata").unwrap();
            let footer = visual.debug_bounds("macro-editor-footer").unwrap();
            let viewport = visual.debug_bounds("macro-step-list").unwrap();
            let details = visual.debug_bounds("macro-step-details").unwrap();
            assert!(viewport.size.height > px(80.));
            assert!(viewport.top() >= metadata.bottom());
            assert!(viewport.bottom() <= footer.top());
            assert!(details.bottom() <= footer.top());
            assert!(details.right() <= dimensions.width);
            assert!(footer.bottom() <= dimensions.height);
            visual.simulate_mouse_move(viewport.center(), None, Modifiers::default());
            visual.simulate_event(ScrollEvent {
                position: viewport.center(),
                delta: ScrollDelta::Pixels(point(px(0.), px(-10000.))),
                ..Default::default()
            });
            draw(&mut visual);
            let last = visual.debug_bounds("macro-step-39").unwrap();
            assert!(last.top() >= viewport.top());
            assert!(last.bottom() <= viewport.bottom() + px(1.));
            assert_eq!(
                visual.debug_bounds("macro-editor-metadata").unwrap(),
                metadata
            );
            assert_eq!(visual.debug_bounds("macro-editor-footer").unwrap(), footer);
            click(&mut visual, "macro-step-39");
            assert_eq!(
                app.read_with(cx, |app, _| app
                    .commands
                    .macros
                    .editor
                    .as_ref()
                    .unwrap()
                    .selected()),
                39
            );
        }
    }
}

#[gpui::test]
fn page_navigation_moves_focus_out_of_the_hidden_editor(cx: &mut TestAppContext) {
    // The application store and automation runtime wake futures from owned OS threads.
    cx.executor().allow_parking();
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let dir = TestTempDir::new("nyaterm-automation-page-focus");
    let app = app_with_visible_local_session(cx, dir.path(), "session");
    parent_window(cx, &app);
    app.update(cx, |app, cx| {
        app.edit_terminal_macro(macro_document("focus"), None, cx)
    });
    let mut visual = child_window(cx, &app);
    let field = app.read_with(cx, |app, _| app.existing_text_input("macro.name").unwrap());
    visual.update(|window, cx| {
        let focus = field.read(cx).component_focus_handle(cx);
        window.focus(&focus, cx);
    });
    draw(&mut visual);
    app.update(cx, |app, cx| app.show_automation_library(cx));
    draw(&mut visual);
    visual.update(|window, cx| {
        assert!(!field.read(cx).component_focus_handle(cx).is_focused(window));
        assert!(window.focused(cx).is_some());
    });
    visual.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!app.read_with(cx, |app, _| {
        app.commands.automation.window.is_open_or_pending()
    }));
}

#[gpui::test]
fn trigger_edits_stay_local_and_reopen_with_fresh_controls(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let dir = TestTempDir::new("nyaterm-automation-trigger-editor");
    let app = app_with_visible_local_session(cx, dir.path(), "session");
    enable_commands(&app, cx);
    parent_window(cx, &app);
    let rule = nyaterm_core::terminal_macro::trigger::TriggerDocument::new(
        "Next".into(),
        nyaterm_core::terminal_macro::trigger::TriggerAction::SendKey {
            key: nyaterm_core::terminal_macro::trigger::TriggerKey::Space,
        },
    );
    let document = TerminalMacro::new_trigger("rule".into(), "Original".into(), rule);
    app.update(cx, |app, cx| {
        app.edit_terminal_trigger(document.clone(), Some(document), cx)
    });
    let mut visual = child_window(cx, &app);
    let panel = app.read_with(cx, |app, cx| {
        assert!(!app.commands.triggers.dirty(cx));
        assert!(app.existing_text_input("trigger.name").is_none());
        assert!(
            !app.number_input_fields_snapshot()
                .contains_key("trigger.cooldown")
        );
        app.commands.triggers.editor.as_ref().unwrap().panel.clone()
    });
    let name = panel.update(cx, |panel, cx| panel.mount_name(cx));
    let observation = visual.update(|window, cx| {
        assert!(name.read(cx).component_focus_handle(cx).is_focused(window));
        cx.observe(&app, |_, _| panic!("trigger input notified workspace"))
    });
    visual.simulate_input("changed");
    draw(&mut visual);
    drop(observation);
    let edited = name.read_with(cx, |input, cx| input.value(cx).to_string());
    assert!(edited.contains("changed"));
    assert!(panel.read_with(cx, |panel, _| panel.dirty()));
    visual.simulate_keystrokes("ctrl-w");
    cx.run_until_parked();
    assert!(name.read_with(cx, |input, cx| input.value(cx).is_empty()));
    app.update(cx, |app, cx| app.open_automation_window(cx));
    let mut visual = child_window(cx, &app);
    let reopened = panel.update(cx, |panel, cx| panel.mount_name(cx));
    assert_ne!(name.entity_id(), reopened.entity_id());
    assert_eq!(
        reopened.read_with(cx, |input, cx| input.value(cx).to_string()),
        edited
    );
    app.update(cx, |app, cx| app.new_terminal_macro(cx));
    draw(&mut visual);
    visual.update(|window, cx| assert!(window.has_active_nya_dialog(cx)));
    click(&mut visual, "automation-draft-discard");
    assert!(
        app.read_with(cx, |app, _| app.commands.triggers.editor.is_none()
            && app.commands.macros.editor.is_some())
    );
    assert!(reopened.read_with(cx, |input, cx| input.value(cx).is_empty()));
}
