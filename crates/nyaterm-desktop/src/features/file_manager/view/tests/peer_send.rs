use super::{FileManagerLayoutFixture, draw_file_manager, menu_fixture, wait_for, workspace};
use crate::features::file_manager::pane::{PaneEndpoint, PaneId};
use crate::features::test_support::app_with_visible_local_session;
use crate::models::TransferJobStatus;
use gpui::TestBackgroundExecutorExt as _;
use gpui::{AppContext as _, Modifiers, MouseButton, TestAppContext};
use nyaterm_core::test_support::TestTempDir;
use nyaterm_files::file_browser::FileBrowserService;
use nyaterm_files::sftp::RemoteFilePath;
use std::sync::Arc;

#[gpui::test]
fn peer_send_rechecks_availability_and_keeps_the_selected_group(cx: &mut TestAppContext) {
    let root = TestTempDir::new("nyaterm-peer-send-intent");
    let app = app_with_visible_local_session(cx, root.path(), "peer-send");
    let workspace = workspace(cx, &app, &root.path().to_string_lossy());
    workspace.update(cx, |state, _| {
        let first = menu_fixture("first.txt", false);
        let second = menu_fixture("second.txt", false);
        let third = menu_fixture("folder", true);
        for pane in [PaneId::Left, PaneId::Right] {
            let source = state.pane_mut(pane);
            source.entries = Arc::new(vec![first.clone(), second.clone(), third.clone()]);
            source.selected_paths = [first.identity_key(), second.identity_key()].into();
            source.path = RemoteFilePath::new(format!("/{}", pane.as_str()));
        }
        for pane in [PaneId::Left, PaneId::Right] {
            state.active = pane.other();
            let intent = state
                .peer_transfer_intent(pane, &first.identity_key())
                .unwrap();
            assert_eq!(intent.entries.len(), 2);
            assert_eq!(intent.target_directory, state.pane(pane.other()).path);
            let single = state
                .peer_transfer_intent(pane, &third.identity_key())
                .unwrap();
            assert_eq!(single.entries.len(), 1);
            assert_eq!(single.entries[0].identity_key(), third.identity_key());
            assert_eq!(state.pane(pane).selected_paths.len(), 2);
            assert!(state.peer_transfer_intent(pane, "missing").is_none());
            state.pane_mut(pane.other()).disconnected = true;
            assert!(
                state
                    .peer_transfer_intent(pane, &first.identity_key())
                    .is_none()
            );
            state.pane_mut(pane.other()).disconnected = false;
            state.pane_mut(pane).loading = true;
            assert!(!state.can_send_to_peer(pane));
            state.pane_mut(pane).loading = false;
            state.pane_mut(pane.other()).loading = true;
            assert!(!state.can_send_to_peer(pane));
            state.pane_mut(pane.other()).loading = false;
        }
        state.right.endpoint = PaneEndpoint::OfflineConnection("offline".into());
        assert!(!state.can_send_to_peer(PaneId::Left));
        assert!(!state.can_send_to_peer(PaneId::Right));
        state.right.endpoint = PaneEndpoint::Mtp("device".into());
        assert!(state.can_send_to_peer(PaneId::Left));
        state.left.endpoint = PaneEndpoint::Session("ssh".into());
        assert!(!state.can_send_to_peer(PaneId::Left));
        assert!(!state.can_send_to_peer(PaneId::Right));
    });
}

#[gpui::test]
fn peer_send_buttons_copy_both_directions_without_changing_selection(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let root = TestTempDir::new("nyaterm-peer-send-buttons");
    for side in ["left", "right"] {
        let dir = root.path().join(side);
        std::fs::create_dir_all(dir.join(format!("{side}-folder"))).unwrap();
        std::fs::write(dir.join(format!("{side}.txt")), side).unwrap();
        std::fs::write(dir.join(format!("{side}-folder/child.txt")), side).unwrap();
    }
    let app = app_with_visible_local_session(cx, root.path(), "peer-send");
    cx.update(|cx| {
        nyaterm_ui::apply_component_theme(
            crate::theme::theme_palette("dark"),
            gpui::font("Segoe UI"),
            gpui::px(14.),
            cx,
        );
    });
    let workspace = workspace(cx, &app, &root.path().to_string_lossy());
    workspace.update(cx, |state, _| {
        for pane in [PaneId::Left, PaneId::Right] {
            let path = root
                .path()
                .join(pane.as_str())
                .to_string_lossy()
                .into_owned();
            let entries = FileBrowserService::local().list_dir(&path).unwrap();
            let source = state.pane_mut(pane);
            source.path = RemoteFilePath::new(path);
            // Sending left's selected row copies the group. Sending right's
            // unselected folder must not copy its separately selected text file.
            source.selected_paths = entries
                .iter()
                .filter(|entry| pane == PaneId::Left || !entry.is_directory())
                .map(|entry| entry.identity_key())
                .collect();
            source.entries = Arc::new(entries);
        }
        state.active = PaneId::Right;
    });
    let fixture = cx.new(|_| FileManagerLayoutFixture {
        workspace: workspace.clone(),
        width: 900.,
    });
    let (_, ref mut cx) =
        cx.add_window_view(move |window, cx| nyaterm_ui::nya_root(fixture.clone(), window, cx));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.shell
                .remember_main_window(window.window_handle().downcast().unwrap());
            app.start_transfer_event_drain(cx);
        });
    });
    for pane in [PaneId::Left, PaneId::Right] {
        draw_file_manager(cx);
        let selection = cx.read(|cx| workspace.read(cx).pane(pane).selected_paths.clone());
        let button = cx
            .debug_bounds(match pane {
                PaneId::Left => "file-manager-send-left-left-folder",
                PaneId::Right => "file-manager-send-right-right-folder",
            })
            .unwrap();
        cx.simulate_mouse_down(button.center(), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(button.center(), MouseButton::Left, Modifiers::none());
        draw_file_manager(cx);
        cx.read(|cx| {
            let state = workspace.read(cx);
            assert_eq!(state.active, pane);
            assert_eq!(state.pane(pane).selected_paths, selection);
        });
        let expected_jobs = if pane == PaneId::Left { 2 } else { 3 };
        wait_for(cx, "peer copy completion", |cx| {
            let jobs = app.read(cx).transfer.transfer_jobs();
            jobs.len() == expected_jobs
                && jobs
                    .iter()
                    .all(|job| job.status == TransferJobStatus::Completed)
        });
        let target = root.path().join(pane.other().as_str());
        assert_eq!(
            std::fs::read_to_string(target.join(format!("{}-folder/child.txt", pane.as_str())))
                .unwrap(),
            pane.as_str()
        );
    }
    assert_eq!(
        std::fs::read_to_string(root.path().join("right/left.txt")).unwrap(),
        "left"
    );
    assert!(!root.path().join("left/right.txt").exists());
    assert!(root.path().join("left/left.txt").exists());
    assert!(root.path().join("right/right-folder/child.txt").exists());
}
