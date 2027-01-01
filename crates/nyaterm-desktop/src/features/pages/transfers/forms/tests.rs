use gpui::{
    AppContext as _, Context, FocusHandle, InteractiveElement as _, IntoElement, Render,
    Styled as _, TestAppContext, VisualTestContext, Window, div, px,
};
use nyaterm_ui::{NyaDialogWindowExt as _, init_components, nya_root};

use crate::features::{NyaTermApp, test_support::app_with_visible_local_session};
use crate::test_support::{TestAppCleanup, TestConfigDir};

struct Host {
    focus: FocusHandle,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().track_focus(&self.focus)
    }
}

fn open_creation_dialog(
    app: &mut NyaTermApp,
    folder: bool,
    window: &mut Window,
    cx: &mut Context<NyaTermApp>,
) {
    use nyaterm_files::file_browser::creation::Kind;
    app.open_transfer_creation(
        if folder { Kind::Folder } else { Kind::File },
        Some("/test".into()),
        window,
        cx,
    );
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        _ = window.draw(cx);
    });
    cx.run_until_parked();
}

#[test]
fn creation_dialogs_focus_names_once_restore_focus_and_reopen_empty() {
    for folder in [false, true] {
        let root = TestConfigDir::new("nyaterm-create-dialog-focus");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        cx.update(init_components);
        let app = app_with_visible_local_session(&mut cx, root.path(), "create-focus");
        app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
        let host = cx.new(|cx| Host {
            focus: cx.focus_handle(),
        });
        let previous_focus = cx.update(|cx| host.read(cx).focus.clone());
        let (_, ref mut cx) = cx.add_window_view(move |window, cx| nya_root(host, window, cx));
        let input_id = if folder {
            "transfer.new-folder.name"
        } else {
            "transfer.new-file.name"
        };

        cx.update(|window, cx| {
            window.focus(&previous_focus, cx);
            app.update(cx, |app, cx| open_creation_dialog(app, folder, window, cx));
        });
        draw(cx);
        cx.update(|window, cx| {
            let input = app
                .read(cx)
                .transfer
                .creation_panel()
                .unwrap()
                .read(cx)
                .field(input_id)
                .unwrap();
            assert!(input.read(cx).component_focus_handle(cx).is_focused(window));
        });
        let edits = std::rc::Rc::new(std::cell::Cell::new(0));
        let _subscription = cx.update(|_, cx| {
            let edits = edits.clone();
            cx.observe(&app, move |_, _| edits.set(edits.get() + 1))
        });
        cx.simulate_input("中文 config.yaml");
        draw(cx);
        assert_eq!(edits.get(), 0, "creation typing must stay local");
        cx.update(|_, cx| {
            let state = app.read(cx);
            assert!(state.existing_text_input(input_id).is_none());
            let panel = state.transfer.creation_panel().unwrap();
            assert_eq!(panel.read(cx).draft.name(), "中文 config.yaml");
        });

        // Tab must move to another control, and subsequent app updates must not
        // pull the caret back into the name field.
        cx.simulate_keystrokes("tab");
        let moved_focus = cx.update(|window, cx| {
            let input = app
                .read(cx)
                .transfer
                .creation_panel()
                .unwrap()
                .read(cx)
                .field(input_id)
                .unwrap();
            assert!(!input.read(cx).component_focus_handle(cx).is_focused(window));
            let focus = window.focused(cx).unwrap();
            app.update(cx, |_, cx| cx.notify());
            focus
        });
        draw(cx);
        cx.update(|window, _| assert!(moved_focus.is_focused(window)));
        cx.simulate_keystrokes("escape");
        draw(cx);
        cx.update(|window, cx| {
            assert!(!window.has_active_nya_dialog(cx));
            assert!(previous_focus.is_focused(window));
            assert!(app.read(cx).existing_text_input(input_id).is_none());
            assert!(app.read(cx).transfer.creation_panel().is_none());
            app.update(cx, |app, cx| open_creation_dialog(app, folder, window, cx));
        });
        draw(cx);
        cx.update(|window, cx| {
            let input = app
                .read(cx)
                .transfer
                .creation_panel()
                .unwrap()
                .read(cx)
                .field(input_id)
                .unwrap();
            assert_eq!(input.read(cx).value(cx), "");
            assert!(input.read(cx).component_focus_handle(cx).is_focused(window));
        });
        // An empty name must leave the dialog open rather than starting a job.
        cx.simulate_keystrokes("enter");
        draw(cx);
        cx.update(|window, cx| assert!(window.has_active_nya_dialog(cx)));
    }
}

#[test]
fn creation_dialogs_keep_permission_bits_independent_and_use_full_width_names() {
    for folder in [false, true] {
        let root = TestConfigDir::new("nyaterm-create-dialog-permissions");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        cx.update(init_components);
        let app = app_with_visible_local_session(&mut cx, root.path(), "create-permissions");
        app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
        let host = cx.new(|cx| Host {
            focus: cx.focus_handle(),
        });
        let (_, ref mut cx) = cx.add_window_view(move |window, cx| nya_root(host, window, cx));
        cx.update(|window, cx| {
            app.update(cx, |app, cx| open_creation_dialog(app, folder, window, cx))
        });
        draw(cx);
        let input = cx
            .debug_bounds(if folder {
                "transfer.new-folder.name"
            } else {
                "transfer.new-file.name"
            })
            .unwrap();
        assert!(input.size.width > px(400.));
        let octal = cx
            .debug_bounds("transfer-create-permissions-octal")
            .unwrap();
        assert!(octal.top() > input.bottom());
        assert!(octal.right() <= input.right());
        let mut expected = if folder { 0o755 } else { 0o644 };
        for (selector, mask) in [
            ("transfer-create-perm-user-r", 0o400),
            ("transfer-create-perm-user-w", 0o200),
            ("transfer-create-perm-user-x", 0o100),
            ("transfer-create-perm-group-r", 0o040),
            ("transfer-create-perm-group-w", 0o020),
            ("transfer-create-perm-group-x", 0o010),
            ("transfer-create-perm-other-r", 0o004),
            ("transfer-create-perm-other-w", 0o002),
            ("transfer-create-perm-other-x", 0o001),
            ("transfer-create-perm-setuid", 0o4000),
            ("transfer-create-perm-setgid", 0o2000),
            ("transfer-create-perm-sticky", 0o1000),
        ] {
            let bounds = cx
                .debug_bounds(selector)
                .expect("permission control must render");
            cx.simulate_click(bounds.center(), Default::default());
            draw(cx);
            expected ^= mask;
            cx.update(|_, cx| {
                let app = app.read(cx);
                let actual = app.transfer.creation_panel().unwrap().read(cx).draft.mode;
                assert_eq!(actual, expected, "{selector}");
            });
        }
        assert_eq!(
            expected & 0o7000,
            0o7000,
            "special permissions support multiple selections"
        );
    }
}

#[test]
fn symlink_submission_rejects_an_empty_target_and_an_expired_session() {
    use nyaterm_files::file_browser::creation::Kind;
    let root = TestConfigDir::new("nyaterm-create-dialog-origin");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    cx.update(init_components);
    let app = app_with_visible_local_session(&mut cx, root.path(), "create-origin");
    app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
    let host = cx.new(|cx| Host {
        focus: cx.focus_handle(),
    });
    let (_, ref mut cx) = cx.add_window_view(move |window, cx| nya_root(host, window, cx));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_transfer_creation(Kind::Symlink, Some("/test".into()), window, cx)
        })
    });
    draw(cx);
    let panel = cx.update(|window, cx| {
        let panel = app.read(cx).transfer.creation_panel().unwrap();
        assert_eq!(panel.read(cx).draft.name(), "new-link");
        app.update(cx, |app, cx| {
            assert!(!app.submit_transfer_creation(panel.entity_id(), window, cx));
        });
        let target = panel.read(cx).field("transfer.new-symlink.target").unwrap();
        window.focus(&target.read(cx).component_focus_handle(cx), cx);
        panel
    });
    cx.simulate_input("../target");
    draw(cx);
    cx.update(|window, cx| {
        assert_eq!(panel.read(cx).draft.target(), "../target");
        app.update(cx, |app, cx| {
            assert!(app.session.clear_active_session().is_some());
            assert!(app.submit_transfer_creation(panel.entity_id(), window, cx));
            assert!(app.transfer.creation_panel().is_none());
            assert!(app.transfer.transfer_jobs().is_empty());
        });
    });
}

#[test]
fn move_destination_edits_stay_local_and_only_the_original_session_can_submit() {
    use super::BrowserOrigin;
    use nyaterm_files::{file_browser::move_plan::Selection, sftp::RemoteFilePath};
    let root = TestConfigDir::new("nyaterm-move-origin");
    let source = root
        .path()
        .join("source.txt")
        .to_string_lossy()
        .into_owned();
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    cx.update(init_components);
    let app = app_with_visible_local_session(&mut cx, root.path(), "move-origin");
    app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
    let host = cx.new(|cx| Host {
        focus: cx.focus_handle(),
    });
    let (_, ref mut cx) = cx.add_window_view(move |window, cx| nya_root(host, window, cx));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let origin = BrowserOrigin::capture(&app.session);
            let sources =
                Selection::from_paths(origin.backend, [RemoteFilePath::new(source.clone())])
                    .unwrap();
            app.show_move_prompt(origin, sources, window, cx);
        });
    });
    draw(cx);
    let panel = cx.update(|_, cx| {
        let panel = app.read(cx).transfer.move_prompt().unwrap();
        let field = panel.read(cx).input();
        assert_eq!(field.read(cx).value(cx), source);
        field.update(cx, |state, cx| state.set_content("", cx));
        panel
    });
    // The mounted component applies a programmatic replacement on its next draw.
    draw(cx);
    cx.update(|window, cx| {
        let field = panel.read(cx).input();
        assert!(field.read(cx).value(cx).is_empty());
        app.update(cx, |app, cx| {
            assert!(!app.submit_transfer_move(panel.entity_id(), window, cx));
        });
        field.update(cx, |state, cx| state.focus_with_cursor_at_end(window, cx));
    });
    draw(cx);
    let observation =
        cx.update(|_, cx| cx.observe(&app, |_, _| panic!("move input notified workspace")));

    cx.simulate_input("new.txt");
    draw(cx);
    drop(observation);
    cx.update(|window, cx| {
        assert_eq!(panel.read(cx).input().read(cx).value(cx), "new.txt");
        assert!(
            app.read(cx)
                .existing_text_input("transfer.move.path")
                .is_none()
        );
        app.update(cx, |app, cx| {
            assert!(app.session.clear_active_session().is_some());
            assert!(app.submit_transfer_move(panel.entity_id(), window, cx));
            assert!(app.transfer.move_prompt().is_none());
            assert!(app.transfer.transfer_jobs().is_empty());
        });
    });
}
