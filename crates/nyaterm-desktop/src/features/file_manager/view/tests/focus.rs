use super::{FileManagerLayoutFixture, draw_file_manager, workspace};
use crate::features::NyaTermApp;
use crate::features::file_manager::pane::PaneId;
use crate::features::file_manager::workspace::FileManagerWorkspace;
use crate::features::test_support::app_with_visible_local_session;
use gpui::TestBackgroundExecutorExt as _;
use gpui::{AppContext as _, Entity, MouseButton, TestAppContext, VisualTestContext, px};
use nyaterm_core::test_support::TestTempDir;

fn fixture(
    cx: &mut TestAppContext,
    root: &TestTempDir,
) -> (
    Entity<NyaTermApp>,
    Entity<FileManagerWorkspace>,
    VisualTestContext,
) {
    cx.executor().allow_parking();
    let app = app_with_visible_local_session(cx, root.path(), "file-manager-focus");
    cx.update(|cx| {
        nyaterm_ui::apply_component_theme(
            crate::theme::theme_palette("dark"),
            gpui::font("Segoe UI"),
            px(14.),
            cx,
        );
    });
    let workspace = workspace(cx, &app, &root.path().to_string_lossy());
    let fixture = cx.new(|_| FileManagerLayoutFixture {
        workspace: workspace.clone(),
        width: 900.,
    });
    let (_, mut cx) =
        cx.add_window_view(move |window, cx| nyaterm_ui::nya_root(fixture.clone(), window, cx));
    draw_file_manager(&mut cx);
    (app, workspace, cx)
}

#[gpui::test]
fn mouse_path_selection_survives_a_late_workspace_focus_request(cx: &mut TestAppContext) {
    let root = TestTempDir::new("nyaterm-path-pointer-focus");
    let (_app, workspace, ref mut cx) = fixture(cx, &root);
    for (pane, edit_selector) in [
        (PaneId::Left, "fm-path-edit-left"),
        (PaneId::Right, "fm-path-edit-right"),
    ] {
        let edit = cx.debug_bounds(edit_selector).unwrap();
        cx.simulate_click(edit.center(), Default::default());
        draw_file_manager(cx);
        let input = cx.read(|cx| workspace.read(cx).inputs(pane).path.clone());
        let component = cx.read(|cx| input.read(cx).component_state().unwrap());
        // Use a short value so selection coordinates do not depend on the temp path.
        cx.update(|window, cx| {
            input.update(cx, |input, cx| {
                input.set_content_silent("abcdefghij", cx);
                input.focus_with_cursor_at_end(window, cx);
            });
        });
        draw_file_manager(cx);
        let [start, end] = cx.read(|cx| {
            [2, 7].map(|offset| {
                component
                    .read(cx)
                    .range_to_bounds(&(offset..offset))
                    .unwrap()
                    .center()
            })
        });
        cx.simulate_mouse_down(start, MouseButton::Left, Default::default());
        cx.simulate_mouse_move(end, MouseButton::Left, Default::default());
        cx.simulate_mouse_up(end, MouseButton::Left, Default::default());
        draw_file_manager(cx);
        let range = cx.read(|cx| component.read(cx).selected_range());
        assert_eq!(range, 2..7, "dragging inside the path selects text");
        let mut expected = cx.read(|cx| input.read(cx).value(cx).to_string());
        expected.replace_range(range.clone(), "z");

        workspace.update(cx, |state, cx| state.request_focus(cx));
        draw_file_manager(cx);
        cx.update(|window, cx| {
            assert!(input.read(cx).component_focus_handle(cx).is_focused(window));
            assert_eq!(component.read(cx).selected_range(), range);
        });
        cx.simulate_keystrokes("z");
        draw_file_manager(cx);
        cx.read(|cx| {
            assert_eq!(input.read(cx).value(cx).as_str(), expected);
            let state = workspace.read(cx);
            assert!(state.pane(pane).path_editing);
            assert!(state.left.search.is_empty());
            assert!(state.right.search.is_empty());
        });
    }
}

#[gpui::test]
fn reactivating_workspace_restores_the_path_draft_and_selection(cx: &mut TestAppContext) {
    let root = TestTempDir::new("nyaterm-path-restore-focus");
    let (_app, workspace, ref mut cx) = fixture(cx, &root);
    cx.update(|window, cx| {
        workspace.update(cx, |state, cx| {
            state.begin_path_edit(PaneId::Right, window, cx)
        });
    });
    draw_file_manager(cx);
    cx.simulate_input("draft");
    cx.simulate_keystrokes("shift-left shift-left");
    let input = cx.read(|cx| workspace.read(cx).inputs(PaneId::Right).path.clone());
    let component = cx.read(|cx| input.read(cx).component_state().unwrap());
    let range = cx.read(|cx| component.read(cx).selected_range());
    assert!(!range.is_empty());
    cx.update(|window, cx| window.blur(cx));
    workspace.update(cx, |state, cx| state.request_focus(cx));
    draw_file_manager(cx);
    cx.update(|window, cx| {
        assert!(input.read(cx).component_focus_handle(cx).is_focused(window));
        assert_eq!(input.read(cx).value(cx).as_str(), "draft");
        assert_eq!(component.read(cx).selected_range(), range);
    });
    cx.simulate_keystrokes("z");
    draw_file_manager(cx);
    cx.read(|cx| {
        assert_eq!(input.read(cx).value(cx).as_str(), "draz");
        assert!(workspace.read(cx).right.search.is_empty());
    });
}

#[gpui::test]
fn workspace_focus_request_preserves_search_input_and_list_typing(cx: &mut TestAppContext) {
    let root = TestTempDir::new("nyaterm-search-restore-focus");
    let (_app, workspace, ref mut cx) = fixture(cx, &root);
    cx.update(|window, cx| {
        workspace.update(cx, |state, cx| {
            state.focus_search(PaneId::Left, Some("ab".into()), window, cx);
            state.request_focus(cx);
        });
    });
    draw_file_manager(cx);
    cx.simulate_keystrokes("c");
    draw_file_manager(cx);
    cx.read(|cx| assert_eq!(workspace.read(cx).left.search, "abc"));
    cx.simulate_keystrokes("escape escape");
    workspace.update(cx, |state, cx| state.request_focus(cx));
    draw_file_manager(cx);
    cx.update(|window, cx| assert!(workspace.read(cx).left.focus.is_focused(window)));
    cx.simulate_keystrokes("z");
    draw_file_manager(cx);
    cx.read(|cx| assert_eq!(workspace.read(cx).left.search, "z"));
}

#[gpui::test]
fn delete_then_enter_confirms_the_selected_file_and_shift_tab_can_cancel(cx: &mut TestAppContext) {
    use gpui::{KeyDownEvent, KeyUpEvent, Keystroke};
    use nyaterm_ui::NyaDialogWindowExt as _;

    let root = TestTempDir::new("nyaterm-delete-default-action");
    std::fs::create_dir_all(root.path()).unwrap();
    let file = root.join("selected.txt");
    std::fs::write(&file, b"fixture").unwrap();
    let (_app, workspace, ref mut cx) = fixture(cx, &root);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let entries = nyaterm_files::file_browser::FileBrowserService::local()
        .list_dir(root.path().to_string_lossy())
        .unwrap();
    let selected = entries
        .iter()
        .find(|entry| entry.name == "selected.txt")
        .unwrap()
        .identity_key();
    workspace.update(cx, |workspace, cx| {
        workspace.left.entries = std::sync::Arc::new(entries);
        workspace.left.select_entry(selected);
        workspace.active = PaneId::Left;
        cx.notify();
    });
    for cancel in [true, false] {
        cx.update(|window, cx| {
            let focus = workspace.read(cx).left.focus.clone();
            window.focus(&focus, cx);
        });
        draw_file_manager(cx);
        cx.simulate_keystrokes("delete");
        draw_file_manager(cx);
        cx.update(|window, cx| assert!(window.has_active_nya_dialog(cx)));
        assert!(
            file.exists(),
            "opening confirmation must not delete the target"
        );
        if cancel {
            cx.simulate_keystrokes("shift-tab");
            draw_file_manager(cx);
        }
        let keystroke = Keystroke::parse("enter").unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(KeyUpEvent { keystroke });
        draw_file_manager(cx);
        cx.update(|window, cx| assert!(!window.has_active_nya_dialog(cx)));
        if cancel {
            assert!(
                file.exists(),
                "the focused Cancel button must preserve the file"
            );
        } else {
            super::wait_for(cx, "confirmed file deletion", |_| !file.exists());
        }
    }
}

#[gpui::test]
fn pressing_the_breadcrumb_opens_the_path_editor(cx: &mut TestAppContext) {
    let root = TestTempDir::new("nyaterm-breadcrumb-press");
    std::fs::create_dir_all(root.path()).unwrap();
    let (_app, workspace, ref mut cx) = fixture(cx, &root);
    for (pane, selector) in [
        (PaneId::Left, "fm-left-path-display"),
        (PaneId::Right, "fm-right-path-display"),
    ] {
        let row = cx.debug_bounds(selector).expect("breadcrumb row");
        // Aim at the empty tail of the row so no segment label can take the
        // press instead.
        let press = gpui::point(row.origin.x + row.size.width - px(2.), row.center().y);
        cx.simulate_mouse_down(press, MouseButton::Left, Default::default());
        draw_file_manager(cx);
        cx.read(|cx| {
            let state = workspace.read(cx);
            assert!(
                state.pane(pane).path_editing,
                "a press on the path bar must open the editor"
            );
            assert_eq!(state.active, pane);
        });
        let input = cx.read(|cx| workspace.read(cx).inputs(pane).path.clone());
        cx.update(|window, cx| {
            assert!(input.read(cx).component_focus_handle(cx).is_focused(window));
        });
        cx.simulate_mouse_up(press, MouseButton::Left, Default::default());
        draw_file_manager(cx);
        cx.update(|window, cx| {
            workspace.update(cx, |state, cx| {
                state.escape_path_completion(pane, window, cx)
            });
        });
        draw_file_manager(cx);
    }
}

#[gpui::test]
fn typing_while_the_path_editor_is_open_never_reaches_the_search(cx: &mut TestAppContext) {
    let root = TestTempDir::new("nyaterm-breadcrumb-late-steal");
    std::fs::create_dir_all(root.path()).unwrap();
    let (_app, workspace, ref mut cx) = fixture(cx, &root);
    let row = cx
        .debug_bounds("fm-left-path-display")
        .expect("breadcrumb row");
    let press = gpui::point(row.origin.x + row.size.width - px(2.), row.center().y);
    cx.simulate_click(press, Default::default());
    draw_file_manager(cx);
    // A session surface can move focus to the workspace after the press.
    cx.update(|window, cx| {
        let focus = workspace.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    draw_file_manager(cx);
    cx.simulate_keystrokes("b");
    draw_file_manager(cx);
    cx.read(|cx| {
        let state = workspace.read(cx);
        assert!(
            state.pane(PaneId::Left).path_editing,
            "the editor stays open"
        );
        assert!(
            !state.pane(PaneId::Left).search_expanded,
            "typing must not open the search while the editor is open"
        );
    });
    let input = cx.read(|cx| workspace.read(cx).inputs(PaneId::Left).path.clone());
    cx.update(|window, cx| {
        assert!(
            input.read(cx).component_focus_handle(cx).is_focused(window),
            "the editor takes the keyboard back"
        );
    });
    cx.read(|cx| assert_eq!(input.read(cx).value(cx).as_str(), "b"));
}

#[gpui::test]
fn typing_after_pressing_the_breadcrumb_fills_the_path_not_the_search(cx: &mut TestAppContext) {
    let root = TestTempDir::new("nyaterm-breadcrumb-type");
    std::fs::create_dir_all(root.path()).unwrap();
    let (_app, workspace, ref mut cx) = fixture(cx, &root);
    let row = cx
        .debug_bounds("fm-left-path-display")
        .expect("breadcrumb row");
    let press = gpui::point(row.origin.x + row.size.width - px(2.), row.center().y);
    cx.simulate_click(press, Default::default());
    draw_file_manager(cx);
    cx.simulate_keystrokes("a");
    draw_file_manager(cx);
    cx.read(|cx| {
        let state = workspace.read(cx);
        assert!(
            state.pane(PaneId::Left).path_editing,
            "the editor stays open"
        );
        assert!(
            !state.pane(PaneId::Left).search_expanded,
            "typing must not fall through to the search"
        );
    });
    let input = cx.read(|cx| workspace.read(cx).inputs(PaneId::Left).path.clone());
    cx.read(|cx| assert_eq!(input.read(cx).value(cx).as_str(), "a"));
}
