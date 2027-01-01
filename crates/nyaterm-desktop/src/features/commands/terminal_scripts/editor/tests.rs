use std::time::Duration;

use gpui::TestBackgroundExecutorExt as _;
use gpui::{Entity, TestAppContext};
use nyaterm_automation_runtime::syntax::DiagnosticSeverity;
use nyaterm_core::terminal_macro::TerminalMacro;
use nyaterm_ui::document_snapshot::NyaDocumentSnapshot;

use super::panel::ScriptEditorPanel;
use crate::features::{NyaTermApp, test_support::app_with_visible_local_session};
use crate::test_support::{TestAppCleanup, TestConfigDir};

fn install_draft(
    app: &Entity<NyaTermApp>,
    cx: &mut TestAppContext,
    source: &str,
) -> Entity<ScriptEditorPanel> {
    app.update(cx, |app, cx| {
        app.edit_terminal_script_now(
            TerminalMacro::new_script("draft".into(), "Draft".into(), source.into()),
            None,
            cx,
        );
        app.commands
            .scripts
            .ui
            .editor
            .as_ref()
            .unwrap()
            .panel
            .clone()
    })
}

#[gpui::test]
fn automatic_check_debounces_and_keeps_only_the_latest_pending_snapshot(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let _cleanup = TestAppCleanup::new(cx);
    let dir = TestConfigDir::new("nyaterm-script-editor-debounce");
    let app = app_with_visible_local_session(cx, dir.path(), "session");
    let panel = install_draft(&app, cx, "sleep(0);");
    app.update(cx, |_, cx| {
        // Hold one compile in flight: typing must not enqueue more worker jobs.
        panel.update(cx, |p, _| p.checks.in_flight = Some(99));
        panel.update(cx, |panel, cx| {
            panel.queue(NyaDocumentSnapshot::from("sleep(1);"), None, false, cx)
        });
        panel.update(cx, |panel, cx| {
            panel.queue(NyaDocumentSnapshot::from("sleep(2);"), None, false, cx)
        });
    });
    cx.run_until_parked();
    cx.advance_clock(Duration::from_millis(499));
    cx.run_until_parked();
    app.read_with(cx, |_, cx| {
        let pending = panel.read(cx).checks.pending.as_ref().unwrap();
        assert!(!pending.ready);
        assert_eq!(pending.snapshot, "sleep(2);");
    });
    cx.advance_clock(Duration::from_millis(1));
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        let checks = &panel.read(cx).checks;
        assert!(checks.pending.as_ref().unwrap().ready);
        assert_eq!(checks.in_flight, Some(99));
        app.commands.scripts.ui.unmount_editor(cx);
        assert!(panel.read(cx).checks.pending.is_none());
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
    let panel = install_draft(&app, cx, "sleep(0);");
    app.update(cx, |app, cx| {
        app.commands.scripts.ui.generation = 17;
        app.commands.scripts.ui.busy = true;
        app.commands.scripts.ui.status = "library request".into();
        panel.update(cx, |panel, cx| {
            panel.queue(NyaDocumentSnapshot::from("sleep(-1);"), None, true, cx)
        });
        panel.update(cx, |p, _| p.checks.revision += 1);
        panel.update(cx, |panel, cx| {
            panel.queue(
                NyaDocumentSnapshot::from("try { sleep(-1); } catch e { log(e.kind); }"),
                None,
                true,
                cx,
            )
        });
    });
    cx.condition(&panel, |panel, _| {
        let checks = &panel.checks;
        checks.pending.is_none() && checks.in_flight.is_none()
    })
    .await;
    app.update(cx, |app, cx| {
        let editor = panel.read(cx);
        assert_eq!(editor.diagnostics.len(), 1);
        assert_eq!(editor.diagnostics[0].severity, DiagnosticSeverity::Warning);
        assert_eq!(app.commands.scripts.ui.generation, 17);
        assert!(app.commands.scripts.ui.busy);
        assert_eq!(app.commands.scripts.ui.status, "library request");
        assert!(app.commands.scripts.ui.pending.is_none());
        app.commands.scripts.ui.unmount_editor(cx);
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
    let panel = install_draft(&app, cx, source);
    app.update(cx, |app, cx| app.check_and_run_script(cx));
    cx.condition(&app, |app, _| app.commands.scripts.ui.pending.is_some())
        .await;
    app.update(cx, |app, cx| {
        assert_eq!(
            panel.read(cx).diagnostics[0].severity,
            DiagnosticSeverity::Warning
        );
        assert_eq!(
            app.commands
                .scripts
                .ui
                .pending
                .as_ref()
                .unwrap()
                .panel
                .read(cx)
                .prompt
                .document
                .script_source()
                .unwrap()
                .source,
            source
        );
        app.commands.scripts.ui.pending = None;
        panel.update(cx, |panel, cx| {
            panel.queue(NyaDocumentSnapshot::from("sleep(-1);"), None, false, cx)
        });
        app.commands.scripts.ui.unmount_editor(cx);
    });
    cx.advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    app.read_with(cx, |app, cx| {
        assert!(app.commands.scripts.ui.pending.is_none());
        assert_eq!(
            panel.read(cx).diagnostics[0].severity,
            DiagnosticSeverity::Warning
        );
    });
}
