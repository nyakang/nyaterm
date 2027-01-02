use super::{wait_for_listings, workspace};
use crate::features::NyaTermApp;
use crate::features::file_manager::pane::{PaneEndpoint, PaneId};
use crate::features::file_manager::workspace::FileManagerWorkspace;
use crate::features::test_support::{
    app_with_visible_local_session, app_with_visible_ssh_session, session_focus_test_window,
};
use crate::models::SessionLaunchConfig;
use gpui::TestBackgroundExecutorExt as _;
use gpui::{Entity, TestAppContext};
use nyaterm_core::models::ssh_runtime::SshRuntimeMode;
use nyaterm_core::test_support::TestTempDir;
use nyaterm_files::sftp::RemoteFilePath;
use nyaterm_transport::LocalSessionConfig;
use std::time::{Duration, Instant};

fn waiting_sftp(
    cx: &mut TestAppContext,
    app: &Entity<NyaTermApp>,
    session_id: &str,
) -> Entity<FileManagerWorkspace> {
    app.update(cx, |app, cx| {
        let mut ssh = app
            .session
            .metadata(session_id)
            .unwrap()
            .ssh_config
            .clone()
            .unwrap();
        ssh.runtime_mode = nyaterm_core::models::ssh_runtime::SshRuntimeMode::Sftp;
        let metadata = app.session.metadata_mut(session_id).unwrap();
        metadata.ssh_config = Some(ssh.clone());
        metadata.launch_config =
            crate::models::SessionLaunchConfig::Sftp(Box::new(crate::models::SftpLaunchConfig {
                ssh: Box::new(ssh),
                initial_directory: "/srv/data".into(),
                local_initial_directory: String::new(),
            }));
        app.ensure_sftp_session_view(session_id, cx);
        app.file_manager
            .workspace(&format!("sftp-{session_id}"))
            .unwrap()
    })
}

#[gpui::test]
fn a_stopped_readiness_watch_does_not_retry_a_permanent_failure(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let root = TestTempDir::new("nyaterm-review-stale-watch");
    let session_id = "review-stale-watch";
    let app = app_with_visible_ssh_session(cx, root.path(), session_id);
    let workspace = waiting_sftp(cx, &app, session_id);
    let cx = &mut session_focus_test_window(cx, &app);
    app.update(cx, |app, cx| {
        app.session
            .metadata_mut(session_id)
            .unwrap()
            .confirmed_ssh_runtime_mode =
            Some(nyaterm_core::models::ssh_runtime::SshRuntimeMode::Sftp);
        // Model a listing already requested by the readiness event. The poll
        // observes it in flight and must hand off to normal listing recovery.
        workspace.update(cx, |workspace, _| {
            workspace
                .pane_mut(PaneId::Left)
                .begin_load(RemoteFilePath::new("/srv/data"));
            // Keep the local pane out of the fixture's blocking work.
            workspace.pane_mut(PaneId::Right).last_successful_path =
                Some(RemoteFilePath::new("/tmp"));
        });
        app.reload_unloaded_sftp_panes(session_id, cx);
        assert!(
            !app.file_manager
                .initial_listing_watches
                .contains_key(session_id)
        );
        // The in-flight listing then fails permanently, before the old timer
        // wakes up. No retry should be authorized for this error.
        workspace.update(cx, |workspace, _| {
            let pane = workspace.pane_mut(PaneId::Left);
            pane.loading = false;
            pane.error = Some("Permission denied".into());
        });
        app.session.metadata_mut(session_id).unwrap().ssh_config = None;
    });
    cx.advance_clock(Duration::from_millis(260));
    cx.run_until_parked();
    cx.read(|cx| {
        assert_eq!(
            workspace.read(cx).pane(PaneId::Left).generation,
            1,
            "a stopped poll must not launch another listing after a permanent failure"
        )
    });
}

#[gpui::test]
fn disconnecting_cancels_the_readiness_watch(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let root = TestTempDir::new("nyaterm-review-disconnect-watch");
    let session_id = "review-disconnect-watch";
    let app = app_with_visible_ssh_session(cx, root.path(), session_id);
    let workspace = waiting_sftp(cx, &app, session_id);
    let cx = &mut session_focus_test_window(cx, &app);
    app.update(cx, |app, cx| {
        app.session.metadata_mut(session_id).unwrap().disconnected = true;
        app.mark_file_manager_session_disconnected(session_id, true, cx);
    });
    cx.advance_clock(Duration::from_millis(260));
    cx.run_until_parked();
    cx.read(|cx| {
        assert!(
            !workspace.read(cx).pane(PaneId::Left).waiting_for_backend,
            "an already disconnected pane must not restart waiting for the backend"
        )
    });
    app.update(cx, |app, _| {
        assert!(
            !app.file_manager
                .initial_listing_watches
                .contains_key(session_id)
        )
    });
}

#[gpui::test]
fn a_successful_local_listing_retires_its_accounting(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let root = TestTempDir::new("nyaterm-review-local-accounting");
    let app = app_with_visible_local_session(cx, root.path(), "review-local-accounting");
    let workspace = workspace(cx, &app, &root.path().to_string_lossy());
    app.update(cx, |app, cx| {
        app.refresh_file_manager_pane("file-manager-reentrancy".into(), PaneId::Left, cx);
        app.refresh_file_manager_pane("file-manager-reentrancy".into(), PaneId::Right, cx);
    });
    let cx = &mut session_focus_test_window(cx, &app);
    wait_for_listings(cx, &workspace);
    app.update(cx, |app, _| {
        assert!(
            app.file_manager.initial_listing_started.is_empty(),
            "a successful listing must not retain its first-listing timestamp"
        );
    });
}

#[gpui::test]
fn closing_a_waiting_session_does_not_recreate_watch_state(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let root = TestTempDir::new("nyaterm-sftp-close-watch");
    let session_id = "close-watch";
    let app = app_with_visible_ssh_session(cx, root.path(), session_id);
    let _workspace = waiting_sftp(cx, &app, session_id);
    let cx = &mut session_focus_test_window(cx, &app);
    app.update(cx, |app, _| {
        app.file_manager.remove_sftp_session(session_id)
    });
    cx.advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    app.update(cx, |app, _| {
        assert!(app.file_manager.initial_listing_watches.is_empty())
    });
}

#[gpui::test]
fn reconnecting_cancels_the_previous_timer_without_consuming_the_new_budget(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let root = TestTempDir::new("nyaterm-sftp-reconnect-watch");
    let session_id = "reconnect-watch";
    let app = app_with_visible_ssh_session(cx, root.path(), session_id);
    let _workspace = waiting_sftp(cx, &app, session_id);
    let cx = &mut session_focus_test_window(cx, &app);
    cx.advance_clock(Duration::from_millis(100));
    app.update(cx, |app, cx| {
        app.mark_file_manager_session_disconnected(session_id, true, cx);
        app.ensure_sftp_session_view(session_id, cx);
    });
    cx.advance_clock(Duration::from_millis(160));
    cx.run_until_parked();
    app.update(cx, |app, _| {
        assert_eq!(
            app.file_manager.initial_listing_watches[session_id].checks, 0,
            "the cancelled timer must not consume a check from its replacement"
        );
    });
    cx.advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    app.update(cx, |app, _| {
        assert_eq!(
            app.file_manager.initial_listing_watches[session_id].checks,
            1
        );
    });
}

#[gpui::test]
fn readiness_checks_are_deduplicated_and_stop_at_the_budget(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let root = TestTempDir::new("nyaterm-sftp-watch-budget");
    let session_id = "watch-budget";
    let app = app_with_visible_ssh_session(cx, root.path(), session_id);
    let _workspace = waiting_sftp(cx, &app, session_id);
    let cx = &mut session_focus_test_window(cx, &app);
    app.update(cx, |app, cx| {
        for _ in 0..20 {
            app.watch_file_manager_initial_listing(session_id, cx);
        }
    });
    cx.advance_clock(Duration::from_millis(260));
    cx.run_until_parked();
    app.update(cx, |app, _| {
        assert_eq!(
            app.file_manager.initial_listing_watches[session_id].checks,
            1
        )
    });
    cx.advance_clock(Duration::from_secs(31));
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        app.ensure_sftp_session_view(session_id, cx);
        let watch = &app.file_manager.initial_listing_watches[session_id];
        assert_eq!(watch.checks, 120);
        assert!(watch.task.is_none(), "an exhausted watch must stay stopped");
    });
}

#[gpui::test]
fn closing_a_workspace_clears_failed_listing_accounting(cx: &mut TestAppContext) {
    let root = TestTempDir::new("nyaterm-file-manager-close-accounting");
    let app = app_with_visible_local_session(cx, root.path(), "close-accounting");
    let workspace = workspace(cx, &app, &root.path().to_string_lossy());
    app.update(cx, |app, cx| {
        let id = workspace.read(cx).id.clone();
        app.file_manager
            .start_initial_listing(&id, PaneId::Left, true);
        app.file_manager
            .initial_reloads
            .insert(format!("{id}/left"), 4);
        app.file_manager.remove(&id);
        assert!(app.file_manager.initial_listing_started.is_empty());
        assert!(app.file_manager.initial_reloads.is_empty());
    });
}

#[gpui::test]
fn a_late_backend_can_complete_a_previously_failed_first_listing(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let root = TestTempDir::new("nyaterm-sftp-late-backend");
    let session_id = "late-backend";
    let app = app_with_visible_ssh_session(cx, root.path(), session_id);
    std::fs::write(root.path().join("recovered.txt"), "fixture").unwrap();
    let workspace = waiting_sftp(cx, &app, session_id);
    app.update(cx, |app, cx| {
        let metadata = app.session.metadata_mut(session_id).unwrap();
        metadata.confirmed_ssh_runtime_mode = Some(SshRuntimeMode::Sftp);
        metadata.ssh_config = None;
        workspace.update(cx, |workspace, _| {
            workspace.pane_mut(PaneId::Left).path =
                RemoteFilePath::new(root.path().to_string_lossy());
        });
        app.ensure_sftp_session_view(session_id, cx);
    });
    let cx = &mut session_focus_test_window(cx, &app);
    cx.advance_clock(Duration::from_millis(500));
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(workspace.read(cx).pane(PaneId::Left).generation, 3));
    cx.advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    // Supply a usable local capability after the quick retry window. This tests
    // the UI driver against actual directory I/O without requiring an SSH peer.
    app.update(cx, |app, _| {
        app.session.metadata_mut(session_id).unwrap().launch_config =
            SessionLaunchConfig::Local(LocalSessionConfig::default());
    });
    cx.advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    wait_for_listings(cx, &workspace);
    cx.read(|cx| {
        let pane = workspace.read(cx).pane(PaneId::Left);
        assert!(pane.error.is_none());
        assert!(pane.last_successful_path.is_some());
        assert!(
            pane.entries
                .iter()
                .any(|entry| entry.name == "recovered.txt")
        );
    });
    app.update(cx, |app, _| {
        assert!(app.file_manager.initial_reloads.is_empty());
        assert!(app.file_manager.initial_listing_started.is_empty());
    });
}

#[gpui::test]
fn a_retry_for_an_older_navigation_does_not_restart_the_current_request(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let root = TestTempDir::new("nyaterm-sftp-stale-retry");
    let session_id = "stale-retry";
    let app = app_with_visible_ssh_session(cx, root.path(), session_id);
    let workspace = waiting_sftp(cx, &app, session_id);
    app.update(cx, |app, cx| {
        let metadata = app.session.metadata_mut(session_id).unwrap();
        metadata.confirmed_ssh_runtime_mode = Some(SshRuntimeMode::Sftp);
        metadata.ssh_config = None;
        app.ensure_sftp_session_view(session_id, cx);
        app.navigate_file_manager_pane(
            format!("sftp-{session_id}"),
            PaneId::Left,
            RemoteFilePath::new("/another-directory"),
            cx,
        );
    });
    let cx = &mut session_focus_test_window(cx, &app);
    cx.advance_clock(Duration::from_millis(150));
    cx.run_until_parked();
    cx.read(|cx| {
        assert_eq!(
            workspace.read(cx).pane(PaneId::Left).generation,
            2,
            "the previous navigation's timer must not issue another load"
        );
    });
    cx.advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    cx.read(|cx| {
        assert_eq!(workspace.read(cx).pane(PaneId::Left).generation, 3);
        assert_eq!(
            workspace.read(cx).pane(PaneId::Left).path.display_path,
            "/srv/data",
            "a failed navigation retains the restored path for its retry"
        );
    });
}

#[gpui::test]
fn changing_sources_starts_fresh_listing_accounting(cx: &mut TestAppContext) {
    let root = TestTempDir::new("nyaterm-file-manager-source-accounting");
    let app = app_with_visible_local_session(cx, root.path(), "source-accounting");
    let workspace = workspace(cx, &app, &root.path().to_string_lossy());
    app.update(cx, |app, cx| {
        let id = workspace.read(cx).id.clone();
        let key = format!("{id}/left");
        let old = Instant::now() - Duration::from_secs(60);
        app.file_manager
            .initial_listing_started
            .insert(key.clone(), old);
        app.file_manager.initial_reloads.insert(key.clone(), 4);
        app.switch_file_manager_source(
            id,
            PaneId::Left,
            PaneEndpoint::OfflineConnection("offline-source".into()),
            cx,
        );
        assert!(app.file_manager.initial_listing_started[&key] > old);
        assert_eq!(app.file_manager.initial_reloads[&key], 1);
    });
}
