use std::time::{Duration, Instant};

use gpui::{
    AppContext as _, Context, Entity, IntoElement, Modifiers, MouseButton, MouseDownEvent,
    MouseUpEvent, Pixels, Point, Render, ScrollStrategy, TestAppContext, VisualTestContext, Window,
    div, point, prelude::*, px,
};
use nyaterm_core::{
    AppRuntime, AssetSortKey, AssetViewMode, Group, RuntimeMode, SavedConnection, SessionsConfig,
    test_support::TestTempDir,
};
use nyaterm_store::{StoreDomain, store_mutation};
use nyaterm_ui::{NyaDialogWindowExt as _, NyaInputEvent, nya_root};

use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
use crate::features::NyaTermApp;
use crate::features::assets::AssetBatchSaveSummary;

use super::{
    asset_action_left_in_decoration, asset_row_fills, contrast_ratio, relative_luminance,
    responsive_asset_card_columns,
};

struct AssetFixture {
    app: Entity<NyaTermApp>,
}

struct AssetBatchFormFixture {
    app: Entity<NyaTermApp>,
}

impl Render for AssetBatchFormFixture {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = self
            .app
            .read(cx)
            .start_workspace
            .batch_panel()
            .unwrap()
            .clone();
        let body = panel.update(cx, |panel, cx| {
            panel.asset_batch_edit_window_view(px(620.), window.rem_size(), cx)
        });
        div().w(px(620.)).h(px(700.)).child(body)
    }
}

impl Render for AssetFixture {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = self.app.update(cx, |app, cx| app.asset_workspace_state(cx));
        div()
            .track_focus(self.app.read(cx).terminal.input_focus())
            .w(px(1000.))
            .max_w_full()
            .h(px(700.))
            .flex()
            .flex_col()
            .child(body)
    }
}

fn connection(id: &str) -> SavedConnection {
    // Invalid arguments fail before a PTY or network connection can be started.
    serde_json::from_value(serde_json::json!({
        "id": id, "name": id,
        "type": "local_terminal", "shell_args": "'",
    }))
    .unwrap()
}

fn app(cx: &mut TestAppContext, root: &TestTempDir, mode: AssetViewMode) -> Entity<NyaTermApp> {
    // Pointer assertions need stationary dialog bounds on every platform.
    cx.update(|cx| cx.set_reduce_motion(true));
    let runtime = AppRuntime::from_parts_for_test(
        RuntimeMode::Portable,
        root.path().to_path_buf(),
        root.path().join("config"),
        root.path().join("logs"),
        root.path().join("cache"),
        None,
    );
    let stores = UiStoreHandles {
        startup_restore: cx.new(|_| StartupRestoreStore::default()),
        overlays: cx.new(|_| OverlayStore::default()),
    };
    let app = cx.new(|cx| NyaTermApp::new(runtime, stores, cx));
    app.update(cx, |app, cx| {
        app.sync_component_theme(cx);
        app.start_workspace.set_view_mode(mode);
        app.connection_state.replace_loaded(
            vec![
                connection("first"),
                connection("second"),
                connection("third"),
            ],
            vec![Group {
                id: "destination".into(),
                name: "Destination".into(),
                parent_id: None,
                tree_order: None,
                sort_order: 0,
                created_at_ms: None,
                updated_at_ms: None,
            }],
        );
        let ids = vec!["first".into(), "second".into(), "third".into()];
        app.connection_state
            .select_list_connection("first".into(), &ids, false, false);
        app.connection_state
            .select_list_connection("second".into(), &ids, true, false);
    });
    let sessions = app.read_with(cx, |app, _| SessionsConfig {
        connections: app.connection_state.connections().to_vec(),
        groups: app.connection_state.groups().to_vec(),
        ..SessionsConfig::default()
    });
    let store = app.read_with(cx, |app, _| app.store_blocking_client());
    store
        .request(
            0,
            store_mutation(StoreDomain::Connections, move |store| {
                store.replace_sessions(&sessions)
            }),
        )
        .unwrap()
        .outcome
        .unwrap();
    app
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        _ = window.draw(cx);
    });
}

fn host(cx: &mut TestAppContext, app: &Entity<NyaTermApp>) -> VisualTestContext {
    let app = app.clone();
    let (_, mut cx) = cx.add_window_view(move |window, cx| {
        cx.observe(&app, |_, _, cx| cx.notify()).detach();
        let fixture = cx.new(|_| AssetFixture { app });
        nya_root(fixture, window, cx)
    });
    draw(&mut cx);
    cx
}

fn click(cx: &mut VisualTestContext, position: Point<Pixels>, button: MouseButton, count: usize) {
    cx.simulate_event(MouseDownEvent {
        button,
        position,
        modifiers: Modifiers::default(),
        click_count: count,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        button,
        position,
        modifiers: Modifiers::default(),
        click_count: count,
    });
    draw(cx);
}

fn item_position(cx: &mut VisualTestContext, mode: AssetViewMode, id: &str) -> Point<Pixels> {
    let kind = if mode == AssetViewMode::List {
        "row"
    } else {
        "card"
    };
    let bounds = cx
        .debug_bounds(Box::leak(format!("asset-{kind}-{id}").into_boxed_str()))
        .unwrap();
    point(bounds.left() + px(80.), bounds.top() + px(30.))
}

fn wait_for(
    cx: &mut VisualTestContext,
    app: &Entity<NyaTermApp>,
    predicate: impl Fn(&NyaTermApp) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        draw(cx);
        if app.read_with(cx, |app, _| predicate(app)) {
            break;
        }
        assert!(Instant::now() < deadline, "asset operation did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn connection_rename_from_asset_menu_edits_the_name_in_place() {
    for mode in [AssetViewMode::List, AssetViewMode::Cards] {
        let root = TestTempDir::new("nyaterm-assets-rename");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx, &root, mode);
        let cx = &mut host(&mut cx, &app);
        // GPUI only emits input focus transitions in an active window.
        cx.update(|window, _| window.activate_window());
        draw(cx);
        let position = item_position(cx, mode, "first");
        click(cx, position, MouseButton::Right, 1);
        cx.simulate_keystrokes("down down down enter");
        draw(cx);
        draw(cx);
        cx.update(|window, cx| {
            let state = &app.read(cx).connection_state;
            let field = &state.asset_rename("first").unwrap().field;
            assert!(field.read(cx).component_focus_handle(cx).is_focused(window));
            assert!(state.sidebar_rename().is_none());
        });
        cx.simulate_input("新名称");
        draw(cx);
        cx.update(|window, cx| {
            let state = &app.read(cx).connection_state;
            let field = &state.asset_rename("first").unwrap().field;
            assert_eq!(field.read(cx).value(cx), "新名称", "input in {mode:?}");
            window.blur(cx);
        });
        wait_for(cx, &app, |app| {
            app.connection_state.connection_by_id("first").unwrap().name == "新名称"
        });
        app.read_with(cx, |app, _| {
            assert!(app.connection_state.asset_rename("first").is_none());
            assert_eq!(
                app.connection_state
                    .connection_by_id("second")
                    .unwrap()
                    .name,
                "second"
            );
        });
    }
}

#[test]
fn asset_selection_changes_only_when_clicking_the_checkbox() {
    for (mode, selector) in [
        (AssetViewMode::List, "asset-select-row-first"),
        (AssetViewMode::Cards, "asset-select-card-first"),
    ] {
        let root = TestTempDir::new("nyaterm-assets-checkbox");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx, &root, mode);
        let cx = &mut host(&mut cx, &app);
        for checked in [true, false] {
            let checkbox = cx.debug_bounds(selector).unwrap();
            click(cx, checkbox.center(), MouseButton::Left, 1);
            for id in ["first", "second"] {
                let position = item_position(cx, mode, id);
                click(cx, position, MouseButton::Left, 1);
                app.read_with(cx, |app, _| {
                    assert_eq!(app.start_workspace.is_asset_selected("first"), checked);
                    assert!(!app.start_workspace.is_asset_selected("second"));
                });
            }
        }
    }
}

#[test]
fn assets_connect_only_on_left_double_click_and_keep_editor_buttons_separate() {
    for mode in [AssetViewMode::List, AssetViewMode::Cards] {
        let root = TestTempDir::new("nyaterm-assets-double-click");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx, &root, mode);
        let cx = &mut host(&mut cx, &app);
        for count in [1, 2, 3] {
            app.update(cx, |app, _| app.shell.set_status("untouched"));
            let position = item_position(cx, mode, "first");
            click(cx, position, MouseButton::Left, count);
            app.read_with(cx, |app, _| {
                if count == 2 {
                    assert_eq!(
                        app.shell.status(),
                        nyaterm_i18n::t!("dialog.shellArgsUnclosedQuote")
                    );
                } else {
                    assert_eq!(app.shell.status(), "untouched");
                }
            });
        }
        let position = item_position(cx, mode, "first");
        click(cx, position, MouseButton::Right, 1);
        cx.simulate_keystrokes("down enter");
        draw(cx);
        cx.update(|window, cx| {
            assert!(app.read(cx).terminal.input_focus().is_focused(window));
        });
        app.update(cx, |app, _| app.shell.set_status("untouched"));
        let edit = cx.debug_bounds("asset-edit-first").unwrap();
        if mode == AssetViewMode::Cards {
            let card = cx.debug_bounds("asset-card-first").unwrap();
            let footer = cx.debug_bounds("asset-card-footer-first").unwrap();
            let actions = cx.debug_bounds("asset-card-actions-first").unwrap();
            assert!(
                edit.left() >= card.left() && edit.right() <= card.right(),
                "card={card:?}, footer={footer:?}, actions={actions:?}, edit={edit:?}"
            );
        }
        click(cx, edit.center(), MouseButton::Left, 2);
        app.read_with(cx, |app, _| {
            assert_ne!(
                app.shell.status(),
                nyaterm_i18n::t!("dialog.shellArgsUnclosedQuote")
            );
            assert_eq!(
                app.connection_state
                    .active_editor_draft()
                    .unwrap()
                    .id
                    .as_deref(),
                Some("first")
            );
            assert_eq!(app.session.session_order_len(), 0);
        });
    }
}

#[test]
fn asset_context_targets_follow_rows_fixed_actions_sort_and_search_and_reset_on_blank() {
    for mode in [AssetViewMode::List, AssetViewMode::Cards] {
        let root = TestTempDir::new("nyaterm-assets-context-target");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx, &root, mode);
        let cx = &mut host(&mut cx, &app);
        for id in ["first", "second", "third"] {
            let position = item_position(cx, mode, id);
            click(cx, position, MouseButton::Right, 1);
            app.read_with(cx, |app, _| {
                assert_eq!(app.start_workspace.context_connection_id(), Some(id));
                assert_eq!(app.connection_state.selected_connections().len(), 2);
            });
            cx.simulate_keystrokes("escape");
            draw(cx);
        }
        if mode == AssetViewMode::List {
            let actions = cx.debug_bounds("asset-actions-second").unwrap();
            click(cx, actions.center(), MouseButton::Right, 1);
            app.read_with(cx, |app, _| {
                assert_eq!(app.start_workspace.context_connection_id(), Some("second"))
            });
            cx.simulate_keystrokes("escape");
        } else {
            cx.simulate_resize(gpui::size(px(640.), px(768.)));
            draw(cx);
            app.read_with(cx, |app, _| {
                assert_eq!(app.start_workspace.card_columns(), 2)
            });
        }
        app.update(cx, |app, cx| {
            app.start_workspace.cycle_sort(AssetSortKey::Name);
            app.start_workspace.cycle_sort(AssetSortKey::Name);
            app.start_workspace.search_field().update(cx, |_, cx| {
                cx.emit(NyaInputEvent::Changed("second".into()));
            });
            cx.notify();
        });
        draw(cx);
        let position = item_position(cx, mode, "second");
        click(cx, position, MouseButton::Right, 1);
        cx.simulate_keystrokes("down down enter");
        draw(cx);
        app.read_with(cx, |app, _| {
            assert_eq!(
                app.connection_state
                    .active_editor_draft()
                    .unwrap()
                    .id
                    .as_deref(),
                Some("second")
            );
        });
        app.update(cx, |app, cx| app.close_connection_editor(cx));
        draw(cx);
        let selector = if mode == AssetViewMode::List {
            "asset-table"
        } else {
            "asset-cards"
        };
        let bounds = cx.debug_bounds(selector).unwrap();
        click(
            cx,
            point(bounds.left() + px(20.), bounds.bottom() - px(25.)),
            MouseButton::Right,
            1,
        );
        app.read_with(cx, |app, _| {
            assert_eq!(app.start_workspace.context_connection_id(), None)
        });
        cx.simulate_keystrokes("down enter");
        draw(cx);
        app.read_with(cx, |app, _| {
            assert!(!app.connection_state.editor_has_draft())
        });
    }
}

#[test]
fn asset_menu_on_an_unselected_asset_connects_copies_moves_and_deletes_only_that_asset() {
    for mode in [AssetViewMode::List, AssetViewMode::Cards] {
        let root = TestTempDir::new("nyaterm-assets-single-target");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx, &root, mode);
        let cx = &mut host(&mut cx, &app);
        app.update(cx, |app, cx| {
            app.toggle_asset_selection("first", cx);
            app.toggle_asset_selection("second", cx);
        });
        draw(cx);
        let position = item_position(cx, mode, "third");
        click(cx, position, MouseButton::Right, 1);
        cx.simulate_keystrokes("down enter");
        draw(cx);
        app.read_with(cx, |app, _| {
            assert_eq!(
                app.shell.status(),
                nyaterm_i18n::t!("dialog.shellArgsUnclosedQuote")
            );
            assert_eq!(app.session.session_order_len(), 0);
        });
        let position = item_position(cx, mode, "third");
        click(cx, position, MouseButton::Right, 1);
        cx.simulate_keystrokes("down down down down enter");
        wait_for(cx, &app, |app| {
            app.connection_state.connections().len() == 4
        });
        app.read_with(cx, |app, _| {
            assert_eq!(app.connection_state.selected_connections().len(), 2);
            assert_eq!(
                app.start_workspace.selected_asset_ids(),
                ["first", "second"]
            );
            let copied = app
                .connection_state
                .connections()
                .iter()
                .find(|item| !["first", "second", "third"].contains(&item.id.as_str()))
                .unwrap();
            assert!(copied.name.starts_with("third"));
        });
        let position = item_position(cx, mode, "third");
        click(cx, position, MouseButton::Right, 1);
        cx.simulate_keystrokes("down down down down down right down enter");
        wait_for(cx, &app, |app| {
            app.connection_state
                .connection_by_id("third")
                .unwrap()
                .group_id
                .as_deref()
                == Some("destination")
        });
        app.read_with(cx, |app, _| {
            assert!(
                app.connection_state
                    .connection_by_id("first")
                    .unwrap()
                    .group_id
                    .is_none()
            );
            assert!(
                app.connection_state
                    .connection_by_id("second")
                    .unwrap()
                    .group_id
                    .is_none()
            );
        });
        let position = item_position(cx, mode, "third");
        click(cx, position, MouseButton::Right, 1);
        cx.simulate_keystrokes(DELETE_ASSET_KEYS);
        draw(cx);
        cx.update(|window, cx| assert!(window.has_active_nya_dialog(cx)));
        cx.simulate_keystrokes("escape");
        draw(cx);
        cx.update(|window, cx| assert!(!window.has_active_nya_dialog(cx)));
        let position = item_position(cx, mode, "third");
        click(cx, position, MouseButton::Right, 1);
        cx.simulate_keystrokes(DELETE_ASSET_KEYS);
        draw(cx);
        // Mount the dialog, then paint its final layout before reading bounds.
        draw(cx);
        let confirm = cx.debug_bounds("nya-dialog-action-button").unwrap();
        cx.simulate_click(confirm.center(), Modifiers::default());
        draw(cx);
        cx.update(|window, cx| assert!(!window.has_active_nya_dialog(cx)));
        wait_for(cx, &app, |app| {
            app.connection_state.connection_by_id("third").is_none()
        });
        app.read_with(cx, |app, _| {
            assert!(app.connection_state.connection_by_id("first").is_some());
            assert!(app.connection_state.connection_by_id("second").is_some());
        });
    }
}

#[test]
fn asset_menu_connect_copy_and_move_use_the_whole_asset_selection() {
    for mode in [AssetViewMode::List, AssetViewMode::Cards] {
        let root = TestTempDir::new("nyaterm-assets-batch-menu");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx, &root, mode);
        let cx = &mut host(&mut cx, &app);
        app.update(cx, |app, cx| {
            app.toggle_asset_selection("first", cx);
            app.toggle_asset_selection("second", cx);
            // The sidebar has a different selection; only the asset selection
            // may determine this menu's batch targets.
            app.connection_state.select_list_connection(
                "third".into(),
                &["first".into(), "second".into(), "third".into()],
                false,
                false,
            );
        });
        draw(cx);
        let position = item_position(cx, mode, "second");
        click(cx, position, MouseButton::Right, 1);
        app.update(cx, |app, cx| {
            let ids = app.start_workspace.asset_menu_target_ids("second");
            let targets = app.resolve_saved_connection_targets(&ids, cx).unwrap();
            assert_eq!(
                targets
                    .iter()
                    .map(|item| item.id.as_str())
                    .collect::<Vec<_>>(),
                ["first", "second"]
            );
        });
        cx.simulate_keystrokes("down enter");
        draw(cx);
        app.read_with(cx, |app, _| {
            assert_eq!(app.shell.status(), "starting 2 connection(s)");
            assert_eq!(app.session.session_order_len(), 0);
        });

        let position = item_position(cx, mode, "second");
        click(cx, position, MouseButton::Right, 1);
        cx.simulate_keystrokes("down down down down enter");
        wait_for(cx, &app, |app| {
            app.connection_state.connections().len() == 5
        });
        app.read_with(cx, |app, _| {
            let copies = app
                .connection_state
                .connections()
                .iter()
                .filter(|item| !["first", "second", "third"].contains(&item.id.as_str()))
                .collect::<Vec<_>>();
            assert_eq!(copies.len(), 2);
            assert_eq!(
                copies
                    .iter()
                    .filter(|item| item.name.starts_with("first"))
                    .count(),
                1
            );
            assert_eq!(
                copies
                    .iter()
                    .filter(|item| item.name.starts_with("second"))
                    .count(),
                1
            );
            assert_eq!(
                app.start_workspace.selected_asset_ids(),
                ["first", "second"]
            );
            assert_eq!(app.connection_state.selected_connections()[0].id, "third");
        });

        let position = item_position(cx, mode, "second");
        click(cx, position, MouseButton::Right, 1);
        cx.simulate_keystrokes("down down down down down right down enter");
        wait_for(cx, &app, |app| {
            ["first", "second"].iter().all(|id| {
                app.connection_state
                    .connection_by_id(id)
                    .unwrap()
                    .group_id
                    .as_deref()
                    == Some("destination")
            })
        });
        app.read_with(cx, |app, _| {
            assert!(
                app.connection_state
                    .connections()
                    .iter()
                    .filter(|item| !["first", "second"].contains(&item.id.as_str()))
                    .all(|item| item.group_id.is_none())
            );
        });
    }
}

#[test]
fn large_asset_connect_selection_requires_confirmation_and_rechecks_targets() {
    for mode in [AssetViewMode::List, AssetViewMode::Cards] {
        let root = TestTempDir::new("nyaterm-assets-connect-confirm");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx, &root, mode);
        let connections = (0..21)
            .map(|i| connection(&format!("host-{i:02}")))
            .collect::<Vec<_>>();
        app.update(&mut cx, |app, cx| {
            app.connection_state
                .replace_loaded(connections.clone(), Vec::new());
            app.shell.set_status("untouched");
            cx.notify();
        });
        let cx = &mut host(&mut cx, &app);
        app.update(cx, |app, cx| app.toggle_asset_select_all(cx));
        draw(cx);
        app.read_with(cx, |app, _| {
            assert_eq!(app.start_workspace.selected_asset_count(), 21)
        });
        let open_connect_menu = |cx: &mut VisualTestContext| {
            let position = item_position(cx, mode, "host-00");
            click(cx, position, MouseButton::Right, 1);
            cx.simulate_keystrokes("down enter");
            draw(cx);
        };
        open_connect_menu(cx);
        cx.update(|window, cx| assert!(window.has_active_nya_dialog(cx)));
        app.read_with(cx, |app, _| {
            assert_eq!(app.shell.status(), "untouched");
            assert_eq!(app.session.session_order_len(), 0);
        });
        cx.simulate_keystrokes("escape");
        draw(cx);
        app.read_with(cx, |app, _| {
            assert_eq!(app.start_workspace.selected_asset_count(), 21)
        });

        open_connect_menu(cx);
        app.update(cx, |app, _| {
            app.connection_state
                .replace_loaded(connections[..20].to_vec(), Vec::new());
        });
        draw(cx);
        let confirm = cx.debug_bounds("nya-dialog-action-button").unwrap();
        cx.simulate_click(confirm.center(), Modifiers::default());
        draw(cx);
        app.read_with(cx, |app, _| {
            assert_eq!(app.shell.status(), "connection is no longer available");
            assert_eq!(app.session.session_order_len(), 0);
        });

        app.update(cx, |app, cx| {
            app.connection_state
                .replace_loaded(connections.clone(), Vec::new());
            app.start_workspace.clear_asset_selection();
            cx.notify();
        });
        draw(cx);
        app.update(cx, |app, cx| app.toggle_asset_select_all(cx));
        draw(cx);
        open_connect_menu(cx);
        draw(cx);
        let confirm = cx.debug_bounds("nya-dialog-action-button").unwrap();
        cx.simulate_click(confirm.center(), Modifiers::default());
        draw(cx);
        app.read_with(cx, |app, _| {
            assert_eq!(app.shell.status(), "starting 21 connection(s)");
            assert_eq!(app.session.session_order_len(), 0);
        });
        app.update(cx, |app, cx| app.toggle_asset_selection("host-20", cx));
        draw(cx);
        open_connect_menu(cx);
        cx.update(|window, cx| assert!(!window.has_active_nya_dialog(cx)));
        app.read_with(cx, |app, _| {
            assert_eq!(app.shell.status(), "starting 20 connection(s)")
        });
    }
}

#[test]
fn asset_menu_delete_includes_selection_hidden_by_search_and_cancel_preserves_it() {
    for mode in [AssetViewMode::List, AssetViewMode::Cards] {
        let root = TestTempDir::new("nyaterm-assets-delete-hidden");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx, &root, mode);
        let cx = &mut host(&mut cx, &app);
        app.update(cx, |app, cx| {
            app.toggle_asset_selection("first", cx);
            app.toggle_asset_selection("second", cx);
            app.start_workspace.search_field().update(cx, |_, cx| {
                cx.emit(NyaInputEvent::Changed("second".into()));
            });
            cx.notify();
        });
        draw(cx);
        app.read_with(cx, |app, _| {
            let records = app.start_workspace.visible_records();
            assert_eq!(app.start_workspace.visible_selected_count(records), 1);
            assert_eq!(app.start_workspace.hidden_selected_count(records), 1);
            assert_eq!(
                app.start_workspace.asset_menu_target_ids("second"),
                ["first", "second"]
            );
        });
        let position = item_position(cx, mode, "second");
        click(cx, position, MouseButton::Right, 1);
        cx.simulate_keystrokes(DELETE_ASSET_KEYS);
        draw(cx);
        cx.update(|window, cx| assert!(window.has_active_nya_dialog(cx)));
        cx.simulate_keystrokes("escape");
        draw(cx);
        app.read_with(cx, |app, _| {
            assert_eq!(app.connection_state.connections().len(), 3);
            assert_eq!(
                app.start_workspace.selected_asset_ids(),
                ["first", "second"]
            );
        });
        delete_from_asset_menu(cx, mode, "second");
        wait_for(cx, &app, |app| {
            app.connection_state.connections().len() == 1
        });
        app.read_with(cx, |app, _| {
            assert!(app.connection_state.connection_by_id("third").is_some());
            assert_eq!(app.start_workspace.selected_asset_count(), 0);
        });
    }
}

// The local connection menu places Excel export immediately before Delete.
const DELETE_ASSET_KEYS: &str = "down down down down down down down enter";

/// Open the context menu of ID and confirm its Delete entry.
fn delete_from_asset_menu(cx: &mut VisualTestContext, mode: AssetViewMode, id: &str) {
    let position = item_position(cx, mode, id);
    click(cx, position, MouseButton::Right, 1);
    cx.simulate_keystrokes(DELETE_ASSET_KEYS);
    draw(cx);
    // Mount the dialog, then paint its final layout before reading bounds.
    draw(cx);
    let confirm = cx.debug_bounds("nya-dialog-action-button").unwrap();
    cx.simulate_click(confirm.center(), Modifiers::default());
    draw(cx);
}

#[test]
fn asset_menu_on_a_selected_asset_deletes_the_whole_asset_selection() {
    for mode in [AssetViewMode::List, AssetViewMode::Cards] {
        let root = TestTempDir::new("nyaterm-assets-delete-selection");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx, &root, mode);
        let cx = &mut host(&mut cx, &app);
        app.update(cx, |app, cx| app.toggle_asset_select_all(cx));
        draw(cx);
        app.read_with(cx, |app, _| {
            assert_eq!(app.start_workspace.selected_asset_count(), 3)
        });

        delete_from_asset_menu(cx, mode, "third");

        wait_for(cx, &app, |app| {
            app.connection_state.connections().is_empty()
        });
    }
}

#[test]
fn asset_menu_on_an_unselected_asset_deletes_only_that_asset() {
    for mode in [AssetViewMode::List, AssetViewMode::Cards] {
        let root = TestTempDir::new("nyaterm-assets-delete-unselected");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx, &root, mode);
        let cx = &mut host(&mut cx, &app);
        app.update(cx, |app, cx| {
            app.toggle_asset_selection("first", cx);
            app.toggle_asset_selection("second", cx);
        });
        draw(cx);

        delete_from_asset_menu(cx, mode, "third");

        wait_for(cx, &app, |app| {
            app.connection_state.connection_by_id("third").is_none()
        });
        app.read_with(cx, |app, _| {
            assert!(app.connection_state.connection_by_id("first").is_some());
            assert!(app.connection_state.connection_by_id("second").is_some());
        });
    }
}

#[test]
fn asset_virtual_list_context_uses_the_current_scrolled_connection() {
    for mode in [AssetViewMode::List, AssetViewMode::Cards] {
        let root = TestTempDir::new("nyaterm-assets-scroll-target");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx, &root, mode);
        app.update(&mut cx, |app, _| {
            let connections = (0..100)
                .map(|i| connection(&format!("host-{i:03}")))
                .collect();
            app.connection_state.replace_loaded(connections, Vec::new());
        });
        let cx = &mut host(&mut cx, &app);
        app.update(cx, |app, cx| {
            let scroll = if mode == AssetViewMode::List {
                app.start_workspace.list_scroll()
            } else {
                app.start_workspace.card_scroll()
            };
            scroll.scroll_to_item(20, ScrollStrategy::Top);
            cx.notify();
        });
        draw(cx);
        let index = app.read_with(cx, |app, _| {
            if mode == AssetViewMode::List {
                20
            } else {
                20 * app.start_workspace.card_columns()
            }
        });
        let id = format!("host-{index:03}");
        let position = item_position(cx, mode, &id);
        click(cx, position, MouseButton::Right, 1);
        app.read_with(cx, |app, _| {
            assert_eq!(
                app.start_workspace.context_connection_id(),
                Some(id.as_str())
            )
        });
    }
}

#[test]
fn asset_menu_rechecks_a_connection_removed_after_opening() {
    for mode in [AssetViewMode::List, AssetViewMode::Cards] {
        let root = TestTempDir::new("nyaterm-assets-stale-menu");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx, &root, mode);
        let cx = &mut host(&mut cx, &app);
        let position = item_position(cx, mode, "first");
        click(cx, position, MouseButton::Right, 1);
        app.update(cx, |app, _| {
            app.connection_state
                .replace_loaded(vec![connection("second")], Vec::new());
        });
        cx.simulate_keystrokes("down enter");
        draw(cx);
        app.read_with(cx, |app, _| {
            assert_eq!(app.shell.status(), "connection is no longer available");
            assert_eq!(app.session.session_order_len(), 0);
        });
    }
}

#[test]
fn asset_card_columns_follow_available_viewport_width() {
    assert_eq!(responsive_asset_card_columns(f32::NAN), 1);
    assert_eq!(responsive_asset_card_columns(631.), 1);
    assert_eq!(responsive_asset_card_columns(632.), 2);
    assert_eq!(responsive_asset_card_columns(939.), 2);
    assert_eq!(responsive_asset_card_columns(940.), 3);
    assert_eq!(responsive_asset_card_columns(1248.), 4);
    assert_eq!(responsive_asset_card_columns(1556.), 5);
    assert_eq!(responsive_asset_card_columns(1920.), 5);
}

#[test]
fn asset_actions_stay_fixed_at_the_viewport_right_edge() {
    let viewport_width = px(960.);

    for horizontal_scroll in [px(0.), px(-120.), px(-480.)] {
        let decoration_left = asset_action_left_in_decoration(viewport_width, horizontal_scroll);
        assert_eq!(
            horizontal_scroll + decoration_left,
            px(856.),
            "the 104px action column must stay pinned to the 960px viewport"
        );
    }
}

/// Every built-in dark theme must show a measurable zebra step above its base
/// row, and a hover fill one step above that stripe.
#[test]
fn asset_row_stripes_are_visible_on_every_dark_theme() {
    let mut failures = Vec::new();
    for id in nyaterm_ui::APPEARANCE_THEME_IDS {
        let palette = nyaterm_ui::theme_palette(id);
        if !palette.is_dark() {
            continue;
        }
        let fills = asset_row_fills(palette);
        let base = relative_luminance(palette.bg);
        let stripe = relative_luminance(fills.stripe);
        let hover = relative_luminance(fills.hover);
        if base >= stripe || stripe >= hover {
            failures.push(format!("{id}: luminance order base < stripe < hover"));
        }
        if contrast_ratio(palette.bg, fills.stripe) < 1.10 {
            failures.push(format!("{id}: base->stripe contrast below 1.10"));
        }
        if contrast_ratio(fills.stripe, fills.hover) < 1.10 {
            failures.push(format!("{id}: stripe->hover contrast below 1.10"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Light themes keep the established subtle tint, but it still has to read as
/// a stripe instead of collapsing into the white base.
#[test]
fn asset_row_stripes_stay_subtle_but_visible_on_every_light_theme() {
    let mut failures = Vec::new();
    for id in nyaterm_ui::APPEARANCE_THEME_IDS {
        let palette = nyaterm_ui::theme_palette(id);
        if palette.is_dark() {
            continue;
        }
        let fills = asset_row_fills(palette);
        if fills.stripe != palette.surface {
            failures.push(format!("{id}: light stripe must stay on the surface token"));
        }
        // Some light palettes raise `surface` above `bg` (windterm-light), so the
        // stripe may be lighter or darker; it only has to be a distinct step.
        if (relative_luminance(fills.stripe) - relative_luminance(palette.bg)).abs() <= f32::EPSILON
        {
            failures.push(format!("{id}: light stripe must differ from the base"));
        }
        if contrast_ratio(palette.bg, fills.stripe) < 1.05 {
            failures.push(format!("{id}: light stripe is indistinguishable"));
        }
        if contrast_ratio(fills.stripe, fills.hover) < 1.05 {
            failures.push(format!(
                "{id}: light hover is indistinguishable from the stripe"
            ));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

fn ssh_connection(id: &str) -> SavedConnection {
    serde_json::from_value(serde_json::json!({
        "id": id, "name": id, "type": "ssh", "host": "example.com", "username": "root",
    }))
    .unwrap()
}

fn rdp_connection(id: &str) -> SavedConnection {
    serde_json::from_value(serde_json::json!({
        "id": id, "name": id, "type": "rdp", "host": "example.invalid",
    }))
    .unwrap()
}

/// Three SSH connections, one local terminal, and two RDP connections, all
/// selected, so every protocol in the selection has a distinct count.
fn mixed_protocol_app(cx: &mut TestAppContext, root: &TestTempDir) -> Entity<NyaTermApp> {
    let app = app(cx, root, AssetViewMode::List);
    app.update(cx, |app, _| {
        let connections = vec![
            ssh_connection("ssh-1"),
            ssh_connection("ssh-2"),
            ssh_connection("ssh-3"),
            connection("local-1"),
            rdp_connection("rdp-1"),
            rdp_connection("rdp-2"),
        ];
        let ids: Vec<String> = connections.iter().map(|record| record.id.clone()).collect();
        app.connection_state.replace_loaded(connections, Vec::new());
        app.start_workspace.clear_asset_selection();
        for id in &ids {
            app.start_workspace.toggle_asset_selection(id);
        }
    });
    app
}

#[test]
fn asset_batch_edit_opens_mixed_selection_on_first_protocol_without_confirmation() {
    let root = TestTempDir::new("nyaterm-assets-batch-mixed-protocols");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = mixed_protocol_app(&mut cx, &root);
    let cx = &mut host(&mut cx, &app);
    let selected = app.read_with(cx, |app, _| app.start_workspace.selected_asset_ids());
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_asset_batch_edit(window, cx)));
    draw(cx);
    cx.update(|window, cx| assert!(!window.has_active_nya_dialog(cx)));
    app.read_with(cx, |app, cx| {
        assert!(app.start_workspace.batch_panel().is_some());
        assert_eq!(
            app.start_workspace
                .batch_panel()
                .unwrap()
                .read(cx)
                .draft
                .display_kind(),
            Some(nyaterm_core::ConnectionBatchKind::Ssh)
        );
        assert_eq!(app.start_workspace.selected_asset_ids(), selected);
    });
}

#[test]
fn asset_batch_edit_opens_directly_when_the_selection_has_one_protocol() {
    let root = TestTempDir::new("nyaterm-assets-batch-single-protocol");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, &root, AssetViewMode::List);
    let cx = &mut host(&mut cx, &app);
    app.update(cx, |app, _| {
        app.start_workspace.clear_asset_selection();
        app.start_workspace.toggle_asset_selection("first");
        app.start_workspace.toggle_asset_selection("second");
    });
    cx.update(|window, cx| {
        app.update(cx, |app, cx| app.open_asset_batch_edit(window, cx));
    });
    draw(cx);
    cx.update(|window, cx| assert!(!window.has_active_nya_dialog(cx)));
    app.read_with(cx, |app, _| {
        assert!(app.start_workspace.batch_panel().is_some())
    });
}

#[test]
fn select_assets_only_replaces_the_whole_selection_from_another_flow() {
    let root = TestTempDir::new("nyaterm-select-only-many");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = mixed_protocol_app(&mut cx, &root);
    let cx = &mut host(&mut cx, &app);
    draw(cx);
    app.update(cx, |app, _cx| {
        let records = app.start_workspace.visible_records().to_vec();
        let ids: Vec<String> = records
            .iter()
            .map(|record| record.connection.id.clone())
            .collect();
        app.start_workspace.select_asset_only(&ids[0]);
        app.start_workspace.toggle_asset_selection(&ids[1]);
        let replacement = vec![ids[2].clone(), ids[3].clone()];
        app.start_workspace.select_assets_only(&replacement);
        assert!(!app.start_workspace.is_asset_selected(&ids[0]));
        assert!(!app.start_workspace.is_asset_selected(&ids[1]));
        assert!(app.start_workspace.is_asset_selected(&ids[2]));
        assert!(app.start_workspace.is_asset_selected(&ids[3]));
        assert_eq!(app.start_workspace.selected_asset_count(), 2);
    });
}

#[test]
fn revealed_assets_clear_hidden_filters_and_scroll_to_the_selection_in_each_layout() {
    for mode in [AssetViewMode::List, AssetViewMode::Cards] {
        let root = TestTempDir::new("nyaterm-assets-reveal");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx, &root, mode);
        app.update(&mut cx, |app, _| {
            app.connection_state.replace_loaded(
                (0..100)
                    .map(|i| connection(&format!("host-{i:03}")))
                    .collect(),
                Vec::new(),
            );
        });
        let cx = &mut host(&mut cx, &app);
        draw(cx);
        let search = app.read_with(cx, |app, _| app.start_workspace.search_field());
        search.update(cx, |search, cx| search.set_content("unrelated", cx));
        app.update(cx, |app, cx| {
            app.start_workspace
                .toggle_filter(nyaterm_core::AssetFilterKey::Tag("other".into()));
            cx.notify();
        });
        draw(cx);
        app.read_with(cx, |app, _| {
            assert!(app.start_workspace.visible_records().is_empty())
        });
        app.update(cx, |app, cx| {
            app.start_workspace.reveal_assets(&["host-080".into()], cx);
            cx.notify();
        });
        draw(cx);
        draw(cx);
        let position = item_position(cx, mode, "host-080");
        assert!(position.y > px(0.) && position.y < px(700.));
        app.read_with(cx, |app, _| {
            assert!(app.start_workspace.is_asset_selected("host-080"));
            assert!(!app.start_workspace.asset_reveal_pending());
        });
    }
}

#[test]
fn visible_selection_keeps_shift_anchor_and_preserves_hidden_items() {
    let root = TestTempDir::new("nyaterm-visible-selection");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = mixed_protocol_app(&mut cx, &root);
    let cx = &mut host(&mut cx, &app);
    draw(cx);
    app.update(cx, |app, cx| {
        let records = app.start_workspace.visible_records().to_vec();
        let ids = records
            .iter()
            .map(|record| record.connection.id.clone())
            .collect::<Vec<_>>();
        app.start_workspace.select_asset_only(&ids[1]);
        app.start_workspace
            .select_asset_range(&records, &ids[4], false);
        assert_eq!(app.start_workspace.selected_asset_count(), 4);
        app.start_workspace
            .select_asset_range(&records, &ids[2], false);
        assert_eq!(app.start_workspace.selected_asset_count(), 2);
        assert!(app.start_workspace.is_asset_selected(&ids[1]));
        app.start_workspace
            .select_asset_range(&records, &ids[5], true);
        assert_eq!(app.start_workspace.selected_asset_count(), 5);
        let filtered = &records[3..];
        app.start_workspace.deselect_visible_assets(filtered);
        assert_eq!(app.start_workspace.selected_asset_count(), 2);
        assert_eq!(app.start_workspace.hidden_selected_count(filtered), 2);
        app.start_workspace
            .select_asset_range(filtered, &ids[4], false);
        assert_eq!(
            app.start_workspace.selected_asset_ids(),
            vec![ids[4].clone()]
        );
        app.start_workspace
            .select_asset_range(filtered, &ids[5], false);
        assert_eq!(app.start_workspace.selected_asset_count(), 2);
        app.start_workspace.clear_asset_selection();
        assert_eq!(app.start_workspace.hidden_selected_count(filtered), 0);
        app.start_workspace.select_asset_only(&ids[0]);
        app.start_workspace.toggle_asset_selection(&ids[1]);
        let connections = app
            .connection_state
            .connections()
            .iter()
            .filter(|connection| connection.id != ids[1])
            .cloned()
            .collect();
        app.connection_state.replace_loaded(connections, Vec::new());
        _ = app.asset_workspace_state(cx);
        assert_eq!(
            app.start_workspace.selected_asset_ids(),
            vec![ids[0].clone()]
        );
    });
}

#[test]
fn batch_text_events_update_apply_state_and_undo_removes_patch() {
    use crate::features::assets::BatchFieldKey;
    let root = TestTempDir::new("nyaterm-batch-live-input");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = mixed_protocol_app(&mut cx, &root);
    let cx = &mut host(&mut cx, &app);
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_asset_batch_edit(window, cx)));
    let panel = app.read_with(cx, |app, _| {
        app.start_workspace.batch_panel().unwrap().clone()
    });
    let _observation =
        cx.update(|_, cx| cx.observe(&app, |_, _| panic!("batch input notified the workspace")));
    panel.update(cx, |panel, cx| {
        assert!(!panel.draft.has_edits());
        let input = panel
            .controls
            .field(&crate::features::assets::batch_field_text_input_id(
                BatchFieldKey::Description,
            ))
            .unwrap();
        input.update(cx, |_, cx| {
            cx.emit(NyaInputEvent::Changed("description".into()))
        });
    });
    cx.run_until_parked();
    panel.read_with(cx, |panel, _| {
        assert!(panel.draft.has_edits());
        assert!(panel.draft.build_edits().is_ok())
    });
    panel.update(cx, |panel, cx| {
        panel.undo_asset_batch_field(BatchFieldKey::Description, cx);
        assert!(!panel.draft.has_edits());
        assert!(panel.draft.build_edits().is_err());
    });
    let password = panel.update(cx, |panel, cx| {
        panel.set_asset_batch_scope(Some(nyaterm_core::ConnectionBatchKind::Ssh), cx);
        let input = panel
            .controls
            .field(&crate::features::assets::batch_field_text_input_id(
                BatchFieldKey::Password,
            ))
            .unwrap();
        input.update(cx, |state, cx| {
            // This offscreen field has not mounted its component yet. Queue its
            // content and send the user-edit event explicitly, as for description.
            state.set_content("  replacement  ", cx);
            cx.emit(NyaInputEvent::Changed("  replacement  ".into()));
        });
        input
    });
    cx.run_until_parked();
    panel.read_with(cx, |panel, _| {
        assert_eq!(panel.draft.replacement_password(), "  replacement  ")
    });
    panel.update(cx, |panel, cx| {
        panel.undo_asset_batch_field(BatchFieldKey::Password, cx)
    });
    password.read_with(cx, |input, cx| assert_eq!(input.value(cx), ""));
    panel.read_with(cx, |panel, _| {
        assert_eq!(panel.draft.replacement_password(), "")
    });
}

#[test]
fn stale_batch_completion_preserves_a_new_editor_and_refresh_failure_reports_saved() {
    let root = TestTempDir::new("nyaterm-batch-completion");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, &root, AssetViewMode::List);
    let cx = &mut host(&mut cx, &app);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.start_workspace.select_asset_only("first");
            app.open_asset_batch_edit(window, cx);
            let old = app.start_workspace.batch_panel().unwrap().entity_id();
            app.close_asset_batch_edit(cx);
            app.open_asset_batch_edit(window, cx);
            let new = app.start_workspace.batch_panel().unwrap().entity_id();
            app.start_workspace
                .batch_panel()
                .unwrap()
                .clone()
                .update(cx, |panel, _| panel.draft.set_saving(true));
            app.finish_asset_batch_save(
                old,
                Err(nyaterm_store::StorageError::InvalidData("old request".into()).into()),
                cx,
            );
            assert!(app.start_workspace.batch_panel().unwrap().entity_id() == new);
            assert!(
                app.start_workspace
                    .batch_panel()
                    .unwrap()
                    .read(cx)
                    .draft
                    .saving()
            );
            assert!(
                app.start_workspace
                    .batch_panel()
                    .unwrap()
                    .read(cx)
                    .draft
                    .error()
                    .is_none()
            );
            app.finish_asset_batch_save(
                old,
                Ok(AssetBatchSaveSummary {
                    updated_connections: 1,
                    ..Default::default()
                }),
                cx,
            );
            assert!(app.start_workspace.batch_panel().unwrap().entity_id() == new);
            assert!(
                app.start_workspace
                    .batch_panel()
                    .unwrap()
                    .read(cx)
                    .draft
                    .saving()
            );
        })
    });
    draw(cx);
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.finish_asset_batch_refresh(
                AssetBatchSaveSummary {
                    updated_connections: 1,
                    ..Default::default()
                },
                Err(nyaterm_store::StorageError::InvalidData("refresh fixture".into()).into()),
                cx,
            );
            assert!(
                app.shell
                    .status()
                    .contains(nyaterm_i18n::t!("assets.batch.refreshFailed").as_ref())
            );
            assert!(
                app.shell.status().contains(
                    nyaterm_i18n::t!(
                        "assets.batch.saved",
                        updated = 1,
                        unchanged = 0,
                        skippedFields = 0
                    )
                    .as_ref()
                )
            );
            assert!(app.start_workspace.batch_panel().is_some());
            assert!(
                app.start_workspace
                    .batch_panel()
                    .unwrap()
                    .read(cx)
                    .draft
                    .saving()
            );
            assert!(
                app.start_workspace
                    .batch_panel()
                    .unwrap()
                    .read(cx)
                    .draft
                    .error()
                    .is_none()
            );
        })
    });
}

#[test]
fn narrow_batch_form_retains_zero_applicability_rows_and_enables_them_after_backend_change() {
    use crate::features::assets::{BatchEditMode, BatchFieldKey};
    use nyaterm_core::models::connection_batch::ConnectionBatchKind;
    let root = TestTempDir::new("nyaterm-batch-rdp-controls");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, &root, AssetViewMode::List);
    {
        let visual = &mut host(&mut cx, &app);
        visual.update(|window, cx| {
            app.update(cx, |app, cx| {
                let connection: SavedConnection = serde_json::from_value(serde_json::json!({
                    "id": "rdp", "name": "RDP", "type": "rdp", "host": "example.test",
                    "backend": "mstsc", "display": { "mode": "native" }
                }))
                .unwrap();
                app.connection_state
                    .replace_loaded(vec![connection], Vec::new());
                app.start_workspace.select_asset_only("rdp");
                app.open_asset_batch_edit(window, cx);
                app.start_workspace
                    .batch_panel()
                    .unwrap()
                    .clone()
                    .update(cx, |panel, cx| {
                        assert_eq!(panel.draft.display_kind(), Some(ConnectionBatchKind::Rdp));
                        panel.select_asset_batch_section(
                            crate::models::ConnectionEditorSection::Security,
                            cx,
                        );
                    });
            });
        });
    }
    let form_app = app.clone();
    let (_, ref mut visual) = cx.add_window_view(move |window, cx| {
        let panel = form_app
            .read(cx)
            .start_workspace
            .batch_panel()
            .unwrap()
            .clone();
        cx.observe(&panel, |_, _, cx| cx.notify()).detach();
        let fixture = cx.new(|_| AssetBatchFormFixture { app: form_app });
        nya_root(fixture, window, cx)
    });
    draw(visual);
    assert!(visual.debug_bounds("asset-batch-scope-select").is_some());
    assert!(
        visual
            .debug_bounds("asset-batch-field-rdp-use-nla")
            .is_some()
    );
    app.read_with(visual, |app, cx| {
        let draft = &app.start_workspace.batch_panel().unwrap().read(cx).draft;
        assert_eq!(draft.mode(BatchFieldKey::RdpUseNla), BatchEditMode::Keep);
        let state = draft.rdp_applicability(BatchFieldKey::RdpUseNla).unwrap();
        assert_eq!((state.applicable, state.total), (0, 1));
    });
    app.update(visual, |app, cx| {
        let field = app
            .start_workspace
            .batch_panel()
            .unwrap()
            .read(cx)
            .controls
            .selects
            .field(&crate::features::assets::batch_field_select_id(
                BatchFieldKey::RdpBackend,
            ))
            .unwrap();
        field.update(cx, |_, cx| {
            cx.emit(nyaterm_ui::NyaSelectEvent::Changed(Some("builtin".into())))
        });
    });
    draw(visual);
    app.read_with(visual, |app, cx| {
        let draft = &app.start_workspace.batch_panel().unwrap().read(cx).draft;
        assert_eq!(draft.mode(BatchFieldKey::RdpBackend), BatchEditMode::Set);
        assert_eq!(draft.mode(BatchFieldKey::RdpUseNla), BatchEditMode::Keep);
        assert_eq!(
            draft
                .rdp_applicability(BatchFieldKey::RdpUseNla)
                .unwrap()
                .applicable,
            1
        );
        assert!(draft.field_available(BatchFieldKey::RdpWidth));
    });
}

#[test]
fn asset_port_column_sits_between_address_and_connection_time_and_supports_sort_search_and_resize()
{
    use crate::features::assets::AssetColumn;
    use nyaterm_core::AssetSortDirection;

    let root = TestTempDir::new("nyaterm-assets-port-column");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, &root, AssetViewMode::List);
    app.update(&mut cx, |app, _| {
        let mut ssh_high = ssh_connection("ssh-2222");
        if let nyaterm_core::ConnectionType::Ssh { port, .. } = &mut ssh_high.config {
            *port = 2222;
        }
        let connections = vec![
            connection("local-1"),
            rdp_connection("rdp-3389"),
            ssh_connection("ssh-22"),
            ssh_high,
        ];
        app.connection_state.replace_loaded(connections, Vec::new());
    });

    let cx = &mut host(&mut cx, &app);
    let address_header = cx.debug_bounds("asset-sort-address").unwrap();
    let port_header = cx.debug_bounds("asset-sort-port").unwrap();
    let time_header = cx.debug_bounds("asset-sort-connectionTime").unwrap();
    assert_eq!(address_header.right(), port_header.left());
    assert_eq!(port_header.right(), time_header.left());

    click(cx, port_header.center(), MouseButton::Left, 1);
    app.read_with(cx, |app, _| {
        let sort = app.start_workspace.sort().unwrap();
        assert_eq!(sort.key, AssetSortKey::Port);
        assert_eq!(sort.direction, AssetSortDirection::Asc);
        assert_eq!(
            app.start_workspace
                .visible_records()
                .iter()
                .map(|record| record.connection.id.as_str())
                .collect::<Vec<_>>(),
            ["ssh-22", "ssh-2222", "rdp-3389", "local-1"]
        );
    });

    click(cx, port_header.center(), MouseButton::Left, 1);
    app.read_with(cx, |app, _| {
        let sort = app.start_workspace.sort().unwrap();
        assert_eq!(sort.key, AssetSortKey::Port);
        assert_eq!(sort.direction, AssetSortDirection::Desc);
        assert_eq!(
            app.start_workspace
                .visible_records()
                .iter()
                .map(|record| record.connection.id.as_str())
                .collect::<Vec<_>>(),
            ["rdp-3389", "ssh-2222", "ssh-22", "local-1"]
        );
    });

    app.update(cx, |app, cx| {
        let initial = app.start_workspace.column_width(AssetColumn::Port);
        app.start_workspace
            .begin_column_resize(AssetColumn::Port, 200.);
        assert!(app.start_workspace.update_column_resize(100.));
        assert_eq!(app.start_workspace.column_width(AssetColumn::Port), 68.);
        assert!(app.start_workspace.update_column_resize(230.));
        assert_eq!(
            app.start_workspace.column_width(AssetColumn::Port),
            initial + 30.
        );
        assert!(app.start_workspace.finish_column_resize());

        app.start_workspace.search_field().update(cx, |_, cx| {
            cx.emit(NyaInputEvent::Changed("2222".into()));
        });
        cx.notify();
    });
    draw(cx);
    app.read_with(cx, |app, _| {
        assert_eq!(
            app.start_workspace
                .visible_records()
                .iter()
                .map(|record| record.connection.id.as_str())
                .collect::<Vec<_>>(),
            ["ssh-2222"]
        );
    });
}

#[test]
fn asset_sort_uses_natural_first_direction_and_three_state_cycle() {
    use nyaterm_core::AssetSortDirection;

    let root = TestTempDir::new("nyaterm-assets-sort-cycle");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, &root, AssetViewMode::List);

    app.update(&mut cx, |app, _| {
        // Lexical/network keys start ascending, then descending, then clear to default.
        app.start_workspace.cycle_sort(AssetSortKey::Name);
        assert_eq!(
            app.start_workspace.sort().map(|s| (s.key, s.direction)),
            Some((AssetSortKey::Name, AssetSortDirection::Asc))
        );
        app.start_workspace.cycle_sort(AssetSortKey::Name);
        assert_eq!(
            app.start_workspace.sort().map(|s| (s.key, s.direction)),
            Some((AssetSortKey::Name, AssetSortDirection::Desc))
        );
        app.start_workspace.cycle_sort(AssetSortKey::Name);
        assert_eq!(app.start_workspace.sort(), None);

        // Recency & hardware capacity keys start descending, then ascending, then clear.
        app.start_workspace.cycle_sort(AssetSortKey::ConnectionTime);
        assert_eq!(
            app.start_workspace.sort().map(|s| (s.key, s.direction)),
            Some((AssetSortKey::ConnectionTime, AssetSortDirection::Desc))
        );
        assert!(app.start_workspace.toggle_sort_direction());
        assert_eq!(
            app.start_workspace.sort().map(|s| (s.key, s.direction)),
            Some((AssetSortKey::ConnectionTime, AssetSortDirection::Asc))
        );
        app.start_workspace.cycle_sort(AssetSortKey::ConnectionTime);
        assert_eq!(app.start_workspace.sort(), None);
    });
}

#[test]
fn asset_table_expands_flexible_columns_on_wide_viewports() {
    use crate::features::assets::AssetColumn;

    let root = TestTempDir::new("nyaterm-assets-elastic-widths");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, &root, AssetViewMode::List);

    app.update(&mut cx, |app, _| {
        let base_total = app.start_workspace.table_width();
        let base_name = app.start_workspace.column_width(AssetColumn::Name);
        let base_accel = app.start_workspace.column_width(AssetColumn::Accelerators);

        // Narrow viewport preserves configured widths verbatim.
        app.start_workspace.set_table_viewport_width(900.);
        assert_eq!(
            app.start_workspace
                .effective_column_width(AssetColumn::Name),
            base_name
        );
        assert_eq!(
            app.start_workspace
                .effective_column_width(AssetColumn::Accelerators),
            base_accel
        );

        // Wide viewport distributes extra width to Name and Accelerators so no
        // dead empty gap appears before the pinned actions column.
        let wide = base_total + 400.;
        assert!(app.start_workspace.set_table_viewport_width(wide));
        assert_eq!(app.start_workspace.effective_table_width(), wide);
        assert!(
            app.start_workspace
                .effective_column_width(AssetColumn::Name)
                > base_name
        );
        assert!(
            app.start_workspace
                .effective_column_width(AssetColumn::Accelerators)
                > base_accel
        );
    });
}

#[test]
fn asset_view_mode_persists_in_workspace_ui_state_and_detail_drawer_toggles() {
    use nyaterm_core::models::workspace_layout::AssetWorkspaceViewMode;

    let root = TestTempDir::new("nyaterm-assets-view-and-drawer");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, &root, AssetViewMode::List);
    let cx = &mut host(&mut cx, &app);

    let cards_btn = cx.debug_bounds("asset-view-cards").unwrap();
    click(cx, cards_btn.center(), MouseButton::Left, 1);
    app.read_with(cx, |app, _| {
        assert_eq!(app.start_workspace.view_mode(), AssetViewMode::Cards);
        assert_eq!(
            app.capture_workspace_ui_state().asset_view_mode,
            AssetWorkspaceViewMode::Cards
        );
    });

    // Open quick detail drawer via inspect button and switch by clicking another card.
    let inspect_btn = cx.debug_bounds("asset-inspect-first").unwrap();
    click(cx, inspect_btn.center(), MouseButton::Left, 1);
    // Let responsive card_columns settle after the 320px drawer narrows the grid.
    draw(cx);
    assert!(cx.debug_bounds("asset-detail-drawer").is_some());
    app.read_with(cx, |app, _| {
        assert_eq!(app.start_workspace.inspected_asset_id(), Some("first"));
        assert_eq!(app.start_workspace.card_columns(), 2);
    });

    let second_pos = item_position(cx, AssetViewMode::Cards, "second");
    click(cx, second_pos, MouseButton::Left, 1);
    app.read_with(cx, |app, _| {
        assert_eq!(app.start_workspace.inspected_asset_id(), Some("second"));
        assert!(!app.start_workspace.is_asset_selected("second"));
    });

    // Clicking inspect button again closes the drawer.
    let inspect_second = cx.debug_bounds("asset-inspect-second").unwrap();
    click(cx, inspect_second.center(), MouseButton::Left, 1);
    assert!(cx.debug_bounds("asset-detail-drawer").is_none());
}

#[test]
fn asset_keyboard_navigation_and_filter_reset_work() {
    let root = TestTempDir::new("nyaterm-assets-keyboard-nav");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, &root, AssetViewMode::List);
    let cx = &mut host(&mut cx, &app);

    app.update(cx, |app, cx| {
        assert_eq!(
            app.start_workspace.move_focused_asset(1).as_deref(),
            Some("first")
        );
        assert_eq!(
            app.start_workspace.move_focused_asset(1).as_deref(),
            Some("second")
        );
        assert_eq!(
            app.start_workspace.move_focused_asset(-1).as_deref(),
            Some("first")
        );

        app.start_workspace
            .toggle_filter(nyaterm_core::AssetFilterKey::Gpu);
        assert!(app.start_workspace.has_active_filters());
        app.start_workspace.clear_search_and_filters(cx);
        assert!(!app.start_workspace.has_active_filters());
    });
}
