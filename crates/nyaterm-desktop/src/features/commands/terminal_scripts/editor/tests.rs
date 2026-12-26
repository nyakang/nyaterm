use std::time::Duration;

use gpui::TestBackgroundExecutorExt as _;
use gpui::{Entity, TestAppContext};
use nyaterm_automation_runtime::syntax::DiagnosticSeverity;
use nyaterm_core::terminal_macro::TerminalMacro;
use nyaterm_ui::document_snapshot::NyaDocumentSnapshot;

use crate::features::commands::terminal_scripts::ui_state::{ScriptEditor, ScriptSource};
use crate::features::{NyaTermApp, test_support::app_with_visible_local_session};
use crate::test_support::{TestAppCleanup, TestConfigDir};

fn install_draft(app: &Entity<NyaTermApp>, cx: &mut TestAppContext, source: &str) {
    app.update(cx, |app, _| {
        app.commands.scripts.ui.editor_generation += 1;
        app.commands.scripts.ui.editor = Some(ScriptEditor {
            document: TerminalMacro::new_script("draft".into(), "Draft".into(), source.into()),
            expected: None,
            source: ScriptSource::Dormant(source.into()),
            diagnostics: Vec::new(),
            dirty: false,
            checks: Default::default(),
        });
    });
}

#[gpui::test]
fn automatic_check_debounces_and_keeps_only_the_latest_pending_snapshot(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let _cleanup = TestAppCleanup::new(cx);
    let dir = TestConfigDir::new("nyaterm-script-editor-debounce");
    let app = app_with_visible_local_session(cx, dir.path(), "session");
    install_draft(&app, cx, "sleep(0);");
    app.update(cx, |app, cx| {
        // Hold one compile in flight: typing must not enqueue more worker jobs.
        app.commands
            .scripts
            .ui
            .editor
            .as_mut()
            .unwrap()
            .checks
            .in_flight = Some(99);
        app.queue_script_editor_check(NyaDocumentSnapshot::from("sleep(1);"), None, false, cx);
        app.queue_script_editor_check(NyaDocumentSnapshot::from("sleep(2);"), None, false, cx);
    });
    cx.run_until_parked();
    cx.advance_clock(Duration::from_millis(499));
    cx.run_until_parked();
    app.read_with(cx, |app, _| {
        let pending = app
            .commands
            .scripts
            .ui
            .editor
            .as_ref()
            .unwrap()
            .checks
            .pending
            .as_ref()
            .unwrap();
        assert!(!pending.ready);
        assert_eq!(pending.snapshot, "sleep(2);");
    });
    cx.advance_clock(Duration::from_millis(1));
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        let checks = &app.commands.scripts.ui.editor.as_ref().unwrap().checks;
        assert!(checks.pending.as_ref().unwrap().ready);
        assert_eq!(checks.in_flight, Some(99));
        app.unmount_script_editor(cx);
        assert!(
            app.commands
                .scripts
                .ui
                .editor
                .as_ref()
                .unwrap()
                .checks
                .pending
                .is_none()
        );
    });
}

#[gpui::test]
async fn newer_check_wins_and_automatic_results_do_not_touch_library_run_requests(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let _cleanup = TestAppCleanup::new(cx);
    let dir = TestConfigDir::new("nyaterm-script-editor-latest");
    let app = app_with_visible_local_session(cx, dir.path(), "session");
    install_draft(&app, cx, "sleep(0);");
    app.update(cx, |app, cx| {
        app.commands.scripts.ui.generation = 17;
        app.commands.scripts.ui.busy = true;
        app.commands.scripts.ui.status = "library request".into();
        app.queue_script_editor_check(NyaDocumentSnapshot::from("sleep(-1);"), None, true, cx);
        app.commands
            .scripts
            .ui
            .editor
            .as_mut()
            .unwrap()
            .checks
            .revision += 1;
        app.queue_script_editor_check(
            NyaDocumentSnapshot::from("try { sleep(-1); } catch e { log(e.kind); }"),
            None,
            true,
            cx,
        );
    });
    cx.condition(&app, |app, _| {
        let checks = &app.commands.scripts.ui.editor.as_ref().unwrap().checks;
        checks.pending.is_none() && checks.in_flight.is_none()
    })
    .await;
    app.update(cx, |app, cx| {
        let editor = app.commands.scripts.ui.editor.as_ref().unwrap();
        assert_eq!(editor.diagnostics.len(), 1);
        assert_eq!(editor.diagnostics[0].severity, DiagnosticSeverity::Warning);
        assert_eq!(app.commands.scripts.ui.generation, 17);
        assert!(app.commands.scripts.ui.busy);
        assert_eq!(app.commands.scripts.ui.status, "library request");
        assert!(app.commands.scripts.ui.pending.is_none());
        app.unmount_script_editor(cx);
    });
}

#[gpui::test]
async fn warnings_allow_explicit_run_and_closed_editor_drops_pending_checks(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let _cleanup = TestAppCleanup::new(cx);
    let dir = TestConfigDir::new("nyaterm-script-editor-warning-run");
    let app = app_with_visible_local_session(cx, dir.path(), "session");
    let source = "try { sleep(-1); } catch e { log(e.kind); }";
    install_draft(&app, cx, source);
    app.update(cx, |app, cx| app.check_script_editor(true, cx));
    cx.condition(&app, |app, _| app.commands.scripts.ui.pending.is_some())
        .await;
    app.update(cx, |app, cx| {
        assert_eq!(
            app.commands.scripts.ui.editor.as_ref().unwrap().diagnostics[0].severity,
            DiagnosticSeverity::Warning
        );
        assert_eq!(
            app.commands
                .scripts
                .ui
                .pending
                .as_ref()
                .unwrap()
                .document
                .script_source()
                .unwrap()
                .source,
            source
        );
        app.commands.scripts.ui.pending = None;
        app.queue_script_editor_check(NyaDocumentSnapshot::from("sleep(-1);"), None, false, cx);
        app.unmount_script_editor(cx);
    });
    cx.advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    app.read_with(cx, |app, _| {
        assert!(app.commands.scripts.ui.pending.is_none());
        assert_eq!(
            app.commands.scripts.ui.editor.as_ref().unwrap().diagnostics[0].severity,
            DiagnosticSeverity::Warning
        );
    });
}
