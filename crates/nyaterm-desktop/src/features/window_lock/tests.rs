use std::{cell::RefCell, path::Path, rc::Rc};

use gpui::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Styled as _, TestAppContext, VisualTestContext, Window, div, px,
};
use nyaterm_core::test_support::TestTempDir;
use nyaterm_ui::{NyaInput, NyaInputState, nya_root};

use super::{UnlockTicket, WindowLock};
use crate::{
    features::{NyaTermApp, test_support::app_with_visible_local_session},
    test_support::TestAppCleanup,
};

struct DraftView(Entity<NyaInputState>);
impl Render for DraftView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .debug_selector(|| "unlocked-draft".into())
            .child(div().w(px(300.)).h(px(40.)).child(NyaInput::new(&self.0)))
    }
}

fn hosted<'a>(
    cx: &'a mut TestAppContext,
    path: &Path,
    password: bool,
) -> (
    Entity<NyaTermApp>,
    Entity<WindowLock>,
    Entity<NyaInputState>,
    &'a mut VisualTestContext,
) {
    cx.update(nyaterm_ui::init_components);
    let app = app_with_visible_local_session(cx, path, "lock-fixture");
    app.update(cx, |app, cx| {
        let mut settings = app.settings.summary().clone();
        settings.has_master_password = password;
        app.settings.replace_summary(settings);
        app.sync_component_theme(cx);
    });
    let draft = cx.new(|cx| NyaInputState::new(cx, "retained draft"));
    let content = draft.clone();
    let owner = app.clone();
    let slot = Rc::new(RefCell::new(None));
    let captured = slot.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        window.set_window_title("private filename");
        let content = cx.new(|_| DraftView(content));
        let guard = cx.new(|cx| WindowLock::new(owner, window, cx));
        let root = nya_root(content, window, cx);
        nyaterm_ui::root::replacement::install(&root, guard.clone(), cx);
        *captured.borrow_mut() = Some(guard);
        root
    });
    let guard = slot.borrow_mut().take().unwrap();
    draw(cx);
    (app, guard, draft, cx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
}

#[test]
fn manual_and_idle_lock_keep_the_draft_and_unlock_in_the_same_window() {
    let temp = TestTempDir::new("nyaterm-window-lock-preserve");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, guard, draft, cx) = hosted(&mut cx, temp.path(), false);
    for idle in [false, true, false] {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                if idle {
                    app.lock_screen_for_idle(window, cx);
                } else {
                    app.lock_app(window, cx);
                }
            })
        });
        draw(cx);
        assert!(cx.debug_bounds("unlocked-draft").is_none());
        assert!(cx.debug_bounds("window-lock").is_some());
        cx.update(|window, cx| {
            assert!(
                guard
                    .read(cx)
                    .previous_title
                    .as_ref()
                    .is_some_and(|title| !title.is_empty())
            );
            assert_eq!(draft.read(cx).value(cx), "retained draft");
            assert_eq!(app.read(cx).security.screen_lock_is_idle(), idle);
            guard.update(cx, |guard, cx| guard.submit(window, cx));
        });
        draw(cx);
        assert!(cx.debug_bounds("unlocked-draft").is_some());
        assert!(cx.debug_bounds("window-lock").is_none());
        cx.update(|_, cx| {
            // The test backend also lacks get_title; native titles are covered
            // by the platform acceptance checklist.
            assert!(guard.read(cx).previous_title.is_none());
            assert_eq!(draft.read(cx).value(cx), "retained draft");
            assert_eq!(guard.read(cx).input.read(cx).value(cx), "");
        });
    }
}

fn ticket(guard: &Entity<WindowLock>, cx: &mut VisualTestContext) -> UnlockTicket {
    guard.update(cx, |guard, cx| {
        guard.request += 1;
        let ticket = UnlockTicket {
            epoch: guard.epoch(cx).unwrap(),
            request: guard.request,
            input: guard.input_revision,
        };
        guard.pending = Some(ticket);
        ticket
    })
}

#[test]
fn old_unlock_results_cannot_unlock_a_new_lock_or_a_changed_input() {
    let temp = TestTempDir::new("nyaterm-window-lock-stale");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, guard, _, cx) = hosted(&mut cx, temp.path(), true);
    cx.update(|window, cx| app.update(cx, |app, cx| app.lock_app(window, cx)));
    draw(cx);
    let old = ticket(&guard, cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.lock_app(window, cx)));
    draw(cx);
    let current = ticket(&guard, cx);
    cx.update(|window, cx| guard.update(cx, |guard, cx| guard.finish(old, Ok(true), window, cx)));
    assert!(app.read_with(cx, |app, _| app.security.screen_locked()));
    guard.update(cx, |guard, _| guard.input_revision += 1);
    cx.update(|window, cx| {
        guard.update(cx, |guard, cx| guard.finish(current, Ok(true), window, cx))
    });
    assert!(app.read_with(cx, |app, _| app.security.screen_locked()));
    let current = ticket(&guard, cx);
    cx.update(|window, cx| {
        guard.update(cx, |guard, cx| guard.finish(current, Ok(false), window, cx))
    });
    assert!(app.read_with(cx, |app, _| app.security.screen_locked()));
    assert!(guard.read_with(cx, |guard, _| !guard.status.is_empty()
        && guard.pending.is_none()));
    let current = ticket(&guard, cx);
    cx.update(|window, cx| {
        guard.update(cx, |guard, cx| guard.finish(current, Ok(true), window, cx))
    });
    draw(cx);
    assert!(!app.read_with(cx, |app, _| app.security.screen_locked()));
}

#[test]
fn locking_does_not_save_or_connect_an_open_connection_draft() {
    use crate::models::{ConnectionEditorField, ConnectionKindTab};
    let temp = TestTempDir::new("nyaterm-window-lock-connection");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, _, _, cx) = hosted(&mut cx, temp.path(), false);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_connection_editor(None, None, false, window, cx)
        })
    });
    draw(cx);
    app.update(cx, |app, cx| {
        app.connection_state
            .set_editor_field_text(ConnectionEditorField::Name, "unsaved name".into());
        app.connection_state
            .set_editor_field_text(ConnectionEditorField::Password, "ssh draft".into());
        app.set_connection_editor_kind(ConnectionKindTab::Telnet, cx);
        app.connection_state
            .set_editor_field_text(ConnectionEditorField::Password, "telnet draft".into());
    });
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.lock_screen_for_idle(window, cx);
            app.save_connection_editor(window, cx);
            assert!(!app.connection_state.editor_save_in_flight());
            assert!(app.connection_state.active_editor_draft().is_some());
        })
    });
    app.update(cx, |app, cx| {
        app.unlock_app(cx);
        for kind in [ConnectionKindTab::Ssh, ConnectionKindTab::Telnet] {
            app.set_connection_editor_kind(kind, cx);
            let draft = app.connection_state.active_editor_draft().unwrap();
            assert!(draft.password.expose_secret().is_empty());
            assert_eq!(draft.name, "unsaved name");
        }
    });
}

#[test]
fn two_windows_have_independent_passwords_and_success_clears_both_forms() {
    let temp = TestTempDir::new("nyaterm-window-lock-independent");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, first, _, cx) = hosted(&mut cx, temp.path(), true);
    let first_window = cx.update(|window, _| window.window_handle());
    let mut first_cx = VisualTestContext::from_window(first_window, &cx.cx);
    let owner = app.clone();
    let slot = Rc::new(RefCell::new(None));
    let captured = slot.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let content = cx.new(|_| gpui::EmptyView);
        let form = cx.new(|cx| WindowLock::new(owner, window, cx));
        let root = nya_root(content, window, cx);
        nyaterm_ui::root::replacement::install(&root, form.clone(), cx);
        *captured.borrow_mut() = Some(form);
        root
    });
    let second = slot.borrow_mut().take().unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.lock_app(window, cx)));
    draw(cx);
    draw(&mut first_cx);
    for (form, value) in [(&first, "first password"), (&second, "second password")] {
        form.update(cx, |form, cx| {
            form.input
                .update(cx, |input, cx| input.set_content_silent(value, cx))
        });
    }
    let first_ticket = ticket(&first, cx);
    let second_ticket = ticket(&second, cx);
    first_window
        .update(cx, |_, window, cx| {
            first.update(cx, |form, cx| {
                form.finish(first_ticket, Ok(false), window, cx)
            });
        })
        .unwrap();
    second.read_with(cx, |form, cx| {
        assert!(form.status.is_empty());
        assert!(form.pending.is_some());
        assert_eq!(form.input.read(cx).value(cx), "second password");
    });
    cx.update(|window, cx| {
        second.update(cx, |form, cx| {
            form.finish(second_ticket, Ok(true), window, cx)
        })
    });
    draw(cx);
    draw(&mut first_cx);
    for form in [&first, &second] {
        form.read_with(cx, |form, cx| {
            assert!(form.input.read(cx).value(cx).is_empty());
            assert!(form.pending.is_none());
            assert!(form.status.is_empty());
        });
    }
}

#[test]
fn save_submitted_before_lock_completes_without_connecting_even_after_unlock() {
    use crate::models::{ConnectionEditorField, ConnectionKindTab};
    for unlock_before_result in [false, true] {
        let temp = TestTempDir::new("nyaterm-window-lock-save-in-flight");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let (app, _, _, cx) = hosted(&mut cx, temp.path(), false);
        let (store, sessions) = cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.open_connection_editor(None, None, true, window, cx);
                app.set_connection_editor_kind(ConnectionKindTab::Telnet, cx);
                app.connection_state.set_editor_field_text(
                    ConnectionEditorField::Name,
                    "saved while locked".into(),
                );
                app.connection_state
                    .set_editor_field_text(ConnectionEditorField::Host, "127.0.0.1".into());
                let sessions = app.session.ordered_sessions().len();
                app.save_connection_editor(window, cx);
                assert!(app.connection_state.editor_save_in_flight());
                app.lock_app(window, cx);
                if unlock_before_result {
                    app.unlock_app(cx);
                }
                (app.store_blocking_client(), sessions)
            })
        });
        let saved = store
            .request_fn(nyaterm_store::StoreDomain::Connections, |store| {
                store.list_connections()
            })
            .unwrap();
        assert!(saved.iter().any(|c| c.name == "saved while locked"));
        draw(cx);
        app.read_with(cx, |app, _| {
            assert!(!app.connection_state.editor_save_in_flight());
            assert_eq!(app.session.ordered_sessions().len(), sessions);
        });
    }
}

#[test]
fn idle_lock_broadcasts_to_other_workspaces_and_relock_invalidates_the_process_epoch() {
    use crate::app_shell::{AppShellStartup, DesktopController};
    use nyaterm_core::{AppRuntime, RuntimeMode, WorkspaceId};
    let temp = TestTempDir::new("nyaterm-window-lock-workspaces");
    let first_temp = TestTempDir::new("nyaterm-window-lock-first-workspace");
    let second_temp = TestTempDir::new("nyaterm-window-lock-second-workspace");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let runtime = AppRuntime::from_parts_for_test(
        RuntimeMode::Portable,
        temp.path().into(),
        temp.join("controller-config"),
        temp.join("logs"),
        temp.join("cache"),
        None,
    );
    let startup = AppShellStartup::prepare(&runtime);
    let controller = cx.new(|cx| DesktopController::new(runtime, startup, cx));
    let (first_app, _, _, cx) = hosted(&mut cx, first_temp.path(), false);
    let first_window = cx.update(|window, _| window.window_handle());
    let second_app = app_with_visible_local_session(&mut cx.cx, second_temp.path(), "second");
    let owner = second_app.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let content = cx.new(|_| gpui::EmptyView);
        super::window_root(content, owner, window, cx)
    });
    let second_window = cx.update(|window, _| window.window_handle());
    let first_id = WorkspaceId::new();
    let second_id = WorkspaceId::new();
    let mut shells = Vec::new();
    for (id, app, window) in [
        (first_id, &first_app, first_window),
        (second_id, &second_app, second_window),
    ] {
        let activity = controller.read_with(cx, |controller, _| controller.screen_lock_activity());
        app.update(cx, |app, _| {
            app.set_workspace_identity(id, 0);
            app.set_desktop_controller(controller.downgrade());
            app.set_screen_lock_activity(activity);
        });
        shells.push(controller.update(cx, |controller, cx| {
            controller.register_tab_drag_test_workspace(id, app.clone(), window, cx)
        }));
    }
    first_window
        .update(cx, |_, window, cx| {
            first_app.update(cx, |app, cx| {
                app.lock_screen_for_idle(window, cx);
            })
        })
        .unwrap();
    cx.run_until_parked();
    assert!(first_app.read_with(cx, |app, _| app.security.screen_locked()));
    assert!(second_app.read_with(cx, |app, _| app.security.screen_locked()));
    let epoch = controller.read_with(cx, |controller, _| controller.screen_lock_generation());
    cx.update(|window, cx| second_app.update(cx, |app, cx| app.lock_app(window, cx)));
    cx.run_until_parked();
    assert!(controller.read_with(cx, |controller, _| controller.screen_lock_generation()) > epoch);
    second_app.update(cx, |app, cx| app.unlock_app(cx));
    cx.run_until_parked();
    assert!(!controller.read_with(cx, |controller, _| controller.screen_locked()));
    assert!(!first_app.read_with(cx, |app, _| app.security.screen_locked()));
    assert!(!second_app.read_with(cx, |app, _| app.security.screen_locked()));
    drop(shells);
}
