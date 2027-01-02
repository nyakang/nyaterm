use std::time::{Duration, Instant};

use gpui::{AppContext as _, Entity, TestAppContext};
use nyaterm_core::test_support::TestTempDir;
use nyaterm_ui::NyaInputEvent;

use super::{ImportWizardEvent, ImportWizardPanel};
use crate::features::NyaTermApp;
use crate::features::connections::state::import_wizard::{WizardPhase, WizardSlot, WizardStep};
use crate::features::test_support::app_with_visible_local_session;
use crate::models::ConnectionImportSource;
use crate::test_support::TestAppCleanup;

fn open(
    cx: &mut TestAppContext,
    dir: &TestTempDir,
) -> (Entity<NyaTermApp>, Entity<ImportWizardPanel>) {
    let app = app_with_visible_local_session(cx, dir.path(), "import-test");
    let panel = cx.update_entity(&app, |app, cx| {
        app.sync_component_theme(cx);
        app.start_import_wizard(cx).unwrap()
    });
    (app, panel)
}

fn shutdown(cx: &mut TestAppContext, app: &Entity<NyaTermApp>) {
    cx.update_entity(app, |app, cx| app.shutdown_blocking_jobs(cx))
        .detach();
    cx.run_until_parked();
}

// These integration tests use standalone contexts because the real store and
// blocking executor wake GPUI futures from their own worker threads.
fn wait_for(cx: &mut TestAppContext, ready: impl Fn(&mut TestAppContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if ready(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "import operation timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[gpui::test]
fn closing_drops_the_only_draft_and_its_inputs(cx: &mut TestAppContext) {
    let dir = TestTempDir::new("nyaterm-import-single-window");
    let (app, panel) = open(cx, &dir);
    assert!(
        cx.update_entity(&app, |app, cx| app.start_import_wizard(cx))
            .is_none()
    );
    let search = cx.update_entity(&panel, |panel, cx| {
        panel
            .wizard
            .select_source(ConnectionImportSource::NyatermBackup);
        for input in [&panel.master, &panel.onekey] {
            assert!(input.read(cx).is_masked());
            input.update(cx, |field, cx| field.set_content("fixture", cx));
        }
        assert!(panel.has_master_password(cx));
        panel.search.clone()
    });
    let observation =
        cx.update(|cx| cx.observe(&app, |_, _| panic!("wizard search notified the workspace")));
    cx.update_entity(&search, |_, cx| {
        cx.emit(NyaInputEvent::Changed("needle".into()))
    });
    cx.update_entity(&panel, |panel, cx| {
        assert_eq!(panel.wizard.query, "needle");
        panel.clear_query(cx);
        assert!(panel.wizard.query.is_empty());
    });
    drop(observation);
    cx.update_entity(&panel, |panel, cx| {
        panel.close(cx);
        assert!(panel.parse_password(cx).is_none());
    });
    let next = cx.update_entity(&app, |app, cx| app.start_import_wizard(cx).unwrap());
    cx.update_entity(&panel, |_, cx| cx.emit(ImportWizardEvent::Close));
    cx.update_entity(&app, |app, cx| {
        assert_eq!(app.connection_state.import_wizard(), Some(&next));
        assert!(next.read(cx).wizard.draft.source.is_none());
        assert!(next.read(cx).parse_password(cx).is_none());
        assert!(app.existing_text_input("import-wizard.search").is_none());
    });
    shutdown(cx, &app);
}

#[test]
fn cancelled_parse_cannot_replace_a_new_source() {
    let dir = TestTempDir::new("nyaterm-import-cancel");
    let cx = &mut TestAppContext::single();
    let _cleanup = TestAppCleanup::new(cx);
    let (app, panel) = open(cx, &dir);
    cx.update_entity(&panel, |panel, cx| {
        panel
            .wizard
            .select_source(ConnectionImportSource::SshConfig);
        panel
            .wizard
            .set_slot(WizardSlot::Session, dir.path().join("missing"));
        cx.emit(ImportWizardEvent::Parse);
        cx.emit(ImportWizardEvent::CancelParse);
    });
    cx.update_entity(&panel, |panel, cx| {
        assert_eq!(panel.wizard.phase, WizardPhase::Idle);
        let stale = panel.next_generation();
        panel.invalidate_source_request();
        panel
            .wizard
            .select_source(ConnectionImportSource::NyatermBackup);
        assert!(!panel.accepts(stale));
        cx.notify();
    });
    shutdown(cx, &app);
    cx.update_entity(&panel, |panel, _| {
        assert!(panel.wizard.parse_error.is_none());
        assert_eq!(panel.wizard.phase, WizardPhase::Idle);
    });
}

fn review(
    cx: &mut TestAppContext,
    dir: &TestTempDir,
) -> (Entity<NyaTermApp>, Entity<ImportWizardPanel>) {
    let (app, panel) = open(cx, dir);
    let path = dir.path().join("config-ssh");
    std::fs::write(
        &path,
        "Host import-fixture\n  HostName example.test\n  User fixture\n",
    )
    .unwrap();
    cx.update_entity(&panel, |panel, cx| {
        panel
            .wizard
            .select_source(ConnectionImportSource::SshConfig);
        panel.wizard.set_slot(WizardSlot::Session, path);
        cx.emit(ImportWizardEvent::Parse);
    });
    wait_for(cx, |cx| {
        cx.update_entity(&panel, |panel, _| !panel.wizard.is_parsing())
    });
    cx.update_entity(&panel, |panel, _| {
        assert_eq!(panel.wizard.step, WizardStep::Sessions);
        assert_eq!(panel.wizard.session_count(), 1);
        while panel.wizard.step != WizardStep::Result {
            assert!(panel.wizard.advance());
        }
    });
    (app, panel)
}

fn change_catalog(cx: &mut TestAppContext, app: &Entity<NyaTermApp>) {
    let store = cx.update_entity(app, |app, _| app.store_blocking_client());
    store
        .request_mutation_fn(nyaterm_store::StoreDomain::Connections, |store| {
            store.save_group(&nyaterm_core::Group {
                id: "catalog-change".into(),
                name: "Catalog change".into(),
                parent_id: None,
                tree_order: None,
                sort_order: 0,
                created_at_ms: None,
                updated_at_ms: None,
            })
        })
        .unwrap();
}

#[test]
fn stale_plan_retry_preserves_the_users_decision() {
    use nyaterm_connections_gpui::import_wizard::ImportWizardAction;
    use nyaterm_core::ImportAction;
    let dir = TestTempDir::new("nyaterm-import-retry");
    let cx = &mut TestAppContext::single();
    let _cleanup = TestAppCleanup::new(cx);
    let (app, panel) = review(cx, &dir);
    change_catalog(cx, &app);
    cx.update_entity(&panel, |panel, cx| {
        panel.handle_action(ImportWizardAction::Session(0, ImportAction::Skip), cx);
        panel.handle_action(ImportWizardAction::Undo, cx);
        panel.handle_action(ImportWizardAction::Redo, cx);
        cx.emit(ImportWizardEvent::Submit);
    });
    wait_for(cx, |cx| {
        cx.update_entity(&panel, |panel, _| !panel.wizard.is_committing())
    });
    cx.update_entity(&panel, |panel, cx| {
        assert!(panel.wizard.is_failed());
        cx.emit(ImportWizardEvent::Retry);
    });
    wait_for(cx, |cx| {
        cx.update_entity(&panel, |panel, _| {
            matches!(
                panel.wizard.phase,
                WizardPhase::Done | WizardPhase::Failed(_)
            )
        })
    });
    cx.update_entity(&app, |app, _| {
        let report = app.connection_state.import_report().unwrap();
        assert_eq!(report.skipped, 1);
        assert_eq!(report.imported, 0);
    });
    shutdown(cx, &app);
}

#[test]
fn late_commit_failure_releases_the_closed_wizard() {
    let dir = TestTempDir::new("nyaterm-import-failure");
    let cx = &mut TestAppContext::single();
    let _cleanup = TestAppCleanup::new(cx);
    let (app, panel) = review(cx, &dir);
    change_catalog(cx, &app);
    cx.update_entity(&panel, |_, cx| cx.emit(ImportWizardEvent::Submit));
    cx.update_entity(&panel, |panel, cx| panel.close(cx));
    wait_for(cx, |cx| {
        cx.update_entity(&app, |app, _| {
            app.connection_state.import_wizard().is_none()
        })
    });
    cx.update_entity(&app, |app, cx| {
        assert!(app.connection_state.import_report().is_none());
        assert!(!app.settings.store_status().ready);
        assert!(app.start_import_wizard(cx).is_some());
    });
    shutdown(cx, &app);
}

#[test]
fn closing_during_commit_keeps_the_slot_until_completion_and_refreshes_the_catalog() {
    let dir = TestTempDir::new("nyaterm-import-background");
    let cx = &mut TestAppContext::single();
    let _cleanup = TestAppCleanup::new(cx);
    let (app, panel) = review(cx, &dir);
    cx.update_entity(&panel, |_, cx| {
        cx.emit(ImportWizardEvent::Submit);
        cx.emit(ImportWizardEvent::Submit);
    });
    cx.update_entity(&panel, |panel, cx| {
        assert!(panel.wizard.is_committing());
        panel.close(cx);
    });
    assert!(
        cx.update_entity(&app, |app, cx| app.start_import_wizard(cx))
            .is_none()
    );
    wait_for(cx, |cx| {
        cx.update_entity(&app, |app, _| {
            app.connection_state.import_wizard().is_none()
        })
    });
    cx.update_entity(&app, |app, _| {
        assert_eq!(app.connection_state.import_report().unwrap().imported, 1);
    });
    wait_for(cx, |cx| {
        cx.update_entity(&app, |app, _| app.connection_state.connections().len() == 1)
    });
    assert!(
        cx.update_entity(&app, |app, cx| app.start_import_wizard(cx))
            .is_some()
    );
    shutdown(cx, &app);
}

#[test]
fn open_in_assets_refreshes_new_ids_and_replaces_selection_and_hidden_filters() {
    use nyaterm_connections_gpui::import_wizard::ImportWizardAction;
    use nyaterm_core::AssetFilterKey;
    use nyaterm_ui::NyaSelectEvent;

    let dir = TestTempDir::new("nyaterm-import-assets-handoff");
    let cx = &mut TestAppContext::single();
    let _cleanup = TestAppCleanup::new(cx);
    let (app, panel) = review(cx, &dir);
    cx.update_entity(&panel, |_, cx| cx.emit(ImportWizardEvent::Submit));
    wait_for(cx, |cx| {
        cx.update_entity(&panel, |panel, _| panel.wizard.phase == WizardPhase::Done)
    });
    let id = cx.update_entity(&panel, |panel, cx| {
        let id = panel
            .wizard
            .result_rows()
            .into_iter()
            .find(|row| row.is_selectable())
            .unwrap()
            .record_id
            .unwrap();
        panel.handle_action(ImportWizardAction::ToggleResultRow(id.clone(), true), cx);
        id
    });
    // Force the state seen when the user clicks before the catalog refresh
    // completes, including an old selection hidden by the asset view controls.
    let (search, group) = cx.update_entity(&app, |app, _| {
        app.connection_state.replace_loaded(Vec::new(), Vec::new());
        app.start_workspace
            .toggle_asset_selection("previous-selection");
        app.start_workspace
            .toggle_filter(AssetFilterKey::Tag("other".into()));
        (
            app.start_workspace.search_field(),
            app.start_workspace.group_select(),
        )
    });
    cx.update_entity(&search, |search, cx| search.set_content("unrelated", cx));
    cx.update_entity(&group, |_, cx| {
        cx.emit(NyaSelectEvent::Changed(Some("another-group".into())));
    });
    cx.update_entity(&panel, |_, cx| cx.emit(ImportWizardEvent::OpenInAssets));
    wait_for(cx, |cx| {
        cx.update_entity(&app, |app, _| {
            app.connection_state.import_wizard().is_none()
        })
    });
    cx.update_entity(&app, |app, cx| {
        assert!(app.assets_tab_is_open());
        assert!(app.connection_state.connection_by_id(&id).is_some());
        assert_eq!(app.start_workspace.selected_asset_ids(), [id]);
        assert!(app.start_workspace.filters().is_empty());
        assert!(app.start_workspace.selected_group_id().is_none());
        assert!(search.read(cx).value(cx).is_empty());
        assert_eq!(group.read(cx).selected_value(), Some(""));
    });
    shutdown(cx, &app);
}

#[test]
fn open_in_assets_requires_completion_and_a_nonempty_selection() {
    let dir = TestTempDir::new("nyaterm-import-assets-guard");
    let cx = &mut TestAppContext::single();
    let _cleanup = TestAppCleanup::new(cx);
    let (app, panel) = review(cx, &dir);
    cx.update_entity(&panel, |_, cx| cx.emit(ImportWizardEvent::OpenInAssets));
    cx.update_entity(&app, |app, _| {
        assert_eq!(app.connection_state.import_wizard(), Some(&panel));
        assert!(!app.assets_tab_is_open());
    });
    cx.update_entity(&panel, |_, cx| cx.emit(ImportWizardEvent::Submit));
    wait_for(cx, |cx| {
        cx.update_entity(&panel, |panel, _| panel.wizard.phase == WizardPhase::Done)
    });
    cx.update_entity(&panel, |_, cx| cx.emit(ImportWizardEvent::OpenInAssets));
    cx.update_entity(&app, |app, _| {
        assert_eq!(app.connection_state.import_wizard(), Some(&panel));
        assert!(!app.assets_tab_is_open());
    });
    shutdown(cx, &app);
}

#[gpui::test]
fn unrelated_app_notifications_do_not_repaint_the_wizard(cx: &mut TestAppContext) {
    let dir = TestTempDir::new("nyaterm-import-panel-paint");
    let (app, panel) = open(cx, &dir);
    cx.update(|cx| super::window::open_import_wizard_window_now(app.clone(), panel.clone(), cx));
    let handle = cx.update_entity(&app, |app, _| {
        app.connection_state.import_wizard_window_handle().unwrap()
    });
    let draw = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
        })
        .unwrap();
        cx.update_entity(&panel, |panel, _| panel.renders)
    };
    let _ = draw(cx);
    let renders = draw(cx);
    assert!(renders > 0);
    for _ in 0..3 {
        cx.update_entity(&app, |_, cx| cx.notify());
        assert_eq!(draw(cx), renders);
    }
    cx.update_entity(&app, |app, cx| {
        let mut settings = app.settings.summary().clone();
        settings.ui_font_size = if settings.ui_font_size == 18 { 16 } else { 18 };
        app.settings.replace_summary(settings);
        app.sync_import_wizard_appearance(cx);
    });
    assert!(draw(cx) > renders);
    handle
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert!(cx.update_entity(&app, |app, _| {
        app.connection_state.import_wizard().is_none()
    }));
    shutdown(cx, &app);
}
