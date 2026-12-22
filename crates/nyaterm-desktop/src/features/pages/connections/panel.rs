pub(in crate::features) use nyaterm_connections_gpui::panel::{
    ConnectionChrome, ConnectionListKey, ConnectionListSnapshot, ConnectionPanel,
};

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::Path;
    use std::sync::Arc;

    use gpui::{
        AppContext as _, Entity, IntoElement, Modifiers, ParentElement as _, Render, ScrollDelta,
        ScrollEvent, Styled as _, TestAppContext, VisualTestContext, div, point, px,
    };
    use nyaterm_core::{AppRuntime, Group, RuntimeMode, SavedConnection};
    use nyaterm_ui::NyaInputEvent;

    use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
    use crate::features::NyaTermApp;
    use crate::features::connections::{
        ConnectionDragKind, ConnectionDropPosition, ConnectionDropTarget,
    };
    use crate::models::NavItem;
    use crate::test_support::TestConfigDir;

    fn app(cx: &mut TestAppContext, root: &Path) -> Entity<NyaTermApp> {
        // A uuid rather than a clock reading: these tests run in parallel and
        // Windows' ~15ms clock granularity lets a nanosecond timestamp repeat,
        // which would share one config dir and so one settings database.
        let runtime = AppRuntime::from_parts_for_test(
            RuntimeMode::Portable,
            root.to_path_buf(),
            root.join("config"),
            root.join("logs"),
            root.join("cache"),
            None,
        );
        let stores = UiStoreHandles {
            startup_restore: cx.new(|_| StartupRestoreStore::default()),
            overlays: cx.new(|_| OverlayStore::default()),
        };
        cx.new(|cx| NyaTermApp::new(runtime, stores, cx))
    }

    struct AppHost {
        app: Entity<NyaTermApp>,
        width: f32,
        cached: bool,
    }

    /// Mirrors what `single_side_panel` gives the real panel: a constrained,
    /// definitely-sized body, and the same cached style. Measuring `.cached()`
    /// against anything looser would not measure the shipped layout.
    impl Render for AppHost {
        fn render(
            &mut self,
            _window: &mut gpui::Window,
            cx: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            let panel = self.app.read(cx).connection_panel.clone();
            let panel = if self.cached {
                panel
                    .cached(crate::features::layout::cached_panel_style())
                    .into_any_element()
            } else {
                panel.into_any_element()
            };
            div()
                .w(px(self.width))
                .h(px(600.))
                .flex()
                .flex_col()
                .child(div().flex_1().min_h_0().overflow_hidden().child(panel))
                .into_any_element()
        }
    }

    fn connection(id: &str, name: &str, group_id: Option<&str>) -> SavedConnection {
        SavedConnection {
            extensions: Default::default(),
            tags: Vec::new(),
            id: id.to_string(),
            name: name.to_string(),
            config: nyaterm_core::ConnectionType::LocalTerminal {
                shell_path: String::new(),
                shell_args: String::new(),
                working_dir: None,
                ai_execution_profile: nyaterm_core::AiExecutionProfile::Auto,
                encoding: String::new(),
                dynamic_tab_title: false,
            },
            group_id: group_id.map(ToOwned::to_owned),
            description: None,
            tree_order: None,
            sort_order: 0,
            icon: None,
            icon_auto_detect: None,
            auth: None,
            recording: None,
            ssh_algorithms: None,
            allow_short_rsa_host_keys: false,
            ssh_compatibility_mode: false,
            ssh_profile: Default::default(),
            terminal_type: None,
            sftp: Default::default(),
            network: None,
            post_login: None,
            asset: None,
            created_at_ms: None,
            updated_at_ms: None,
            last_used_at_ms: None,
        }
    }

    fn group(id: &str, name: &str) -> Group {
        Group {
            id: id.to_string(),
            name: name.to_string(),
            parent_id: None,
            tree_order: None,
            sort_order: 0,
            created_at_ms: None,
            updated_at_ms: None,
        }
    }

    type Mutation = Box<dyn Fn(&mut NyaTermApp)>;

    fn select_only(app: &mut NyaTermApp, id: &str) {
        let visible = vec![id.to_string()];
        app.connection_state
            .select_list_connection(id.to_string(), &visible, false, false);
    }

    fn hosted<'a>(
        cx: &'a mut TestAppContext,
        root: &Path,
        connections: Vec<SavedConnection>,
        groups: Vec<Group>,
    ) -> (Entity<NyaTermApp>, &'a mut VisualTestContext) {
        hosted_with_layout(cx, root, connections, groups, 280., true)
    }

    fn hosted_at_width<'a>(
        cx: &'a mut TestAppContext,
        root: &Path,
        connections: Vec<SavedConnection>,
        groups: Vec<Group>,
        width: f32,
    ) -> (Entity<NyaTermApp>, &'a mut VisualTestContext) {
        hosted_with_layout(cx, root, connections, groups, width, false)
    }

    fn hosted_with_layout<'a>(
        cx: &'a mut TestAppContext,
        root: &Path,
        connections: Vec<SavedConnection>,
        groups: Vec<Group>,
        width: f32,
        cached: bool,
    ) -> (Entity<NyaTermApp>, &'a mut VisualTestContext) {
        let app = app(cx, root);
        cx.update_entity(&app, |app, cx| {
            app.sync_component_theme(cx);
            app.open_or_toggle_panel(NavItem::Connections, cx);
            app.connection_state.replace_loaded(connections, groups);
            app.flush_connection_panel_snapshot(cx);
        });
        let host_app = app.clone();
        let (_, vcx) = cx.add_window_view(move |_, _| AppHost {
            app: host_app,
            width,
            cached,
        });
        let vcx: &mut VisualTestContext = vcx;
        vcx.run_until_parked();
        for _ in 0..3 {
            vcx.update(|window, cx| {
                app.update(cx, |_, cx| cx.notify());
                _ = window.draw(cx);
            });
            vcx.run_until_parked();
        }
        (app, vcx)
    }

    fn paints(app: &Entity<NyaTermApp>, cx: &mut gpui::App) -> usize {
        app.read(cx).connection_panel.read(cx).paint_count()
    }

    #[test]
    fn connection_rename_is_scoped_to_its_source_and_submits_once() {
        use nyaterm_connections_gpui::panel::menus::ConnectionMenuSource;
        use std::time::{Duration, Instant};
        let root = TestConfigDir::new("nyaterm-connection-rename");
        let store = nyaterm_store::ConnectionStore::open(root.path().join("config")).unwrap();
        store
            .save_connection(&connection("a", "Alpha", None))
            .unwrap();
        let saved = store.load_sessions().unwrap();
        drop(store);
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let (app, cx) = hosted(&mut cx, root.path(), saved.connections, saved.groups);
        let open = |source, cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.begin_connection_rename("a".into(), source, window, cx)
                })
            });
            draw(&app, cx);
            cx.update(|window, cx| {
                let app = app.read(cx);
                let snapshot = app.connection_panel.read(cx).snapshot().unwrap();
                let asset = app.connection_state.asset_rename("a");
                assert_eq!(asset.is_some(), source == ConnectionMenuSource::Assets);
                assert_eq!(
                    snapshot.rename.is_some(),
                    source == ConnectionMenuSource::Sidebar
                );
                let input = asset.or(snapshot.rename.as_ref()).unwrap().field.clone();
                assert_eq!(input.read(cx).value(cx), "Alpha");
                assert!(input.read(cx).component_focus_handle(cx).is_focused(window));
                input
            })
        };
        let first = open(ConnectionMenuSource::Sidebar, cx);
        first.update(cx, |_, cx| cx.emit(NyaInputEvent::Submitted("  ".into())));
        draw(&app, cx);
        cx.read(|cx| {
            assert!(
                app.read(cx)
                    .connection_state
                    .sidebar_rename()
                    .unwrap()
                    .invalid
            )
        });
        cx.simulate_keystrokes("escape");
        draw(&app, cx);
        cx.read(|cx| assert!(app.read(cx).connection_state.sidebar_rename().is_none()));
        let second = open(ConnectionMenuSource::Assets, cx);
        first.update(cx, |_, cx| cx.emit(NyaInputEvent::Blurred("stale".into())));
        second.update(cx, |_, cx| {
            cx.emit(NyaInputEvent::Submitted(" Beta ".into()));
            cx.emit(NyaInputEvent::Blurred("duplicate".into()));
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            if cx.read(|cx| {
                app.read(cx)
                    .connection_state
                    .connection_by_id("a")
                    .unwrap()
                    .name
                    == "Beta"
            }) {
                break;
            }
            assert!(Instant::now() < deadline, "rename timed out");
            std::thread::sleep(Duration::from_millis(10));
        }
        cx.read(|cx| assert!(app.read(cx).connection_state.asset_rename("a").is_none()));
    }

    #[test]
    fn tree_drag_preview_and_persisted_mixed_order_agree() {
        tree_drag_pending_preview(true);
    }

    #[test]
    fn tree_drag_failed_save_restores_original_order() {
        tree_drag_pending_preview(false);
    }

    fn tree_drag_pending_preview(success: bool) {
        use gpui::MouseButton;
        use std::time::{Duration, Instant};
        let directory = TestConfigDir::new("nyaterm-tree-drag");
        let store = nyaterm_store::ConnectionStore::open(directory.path().join("config")).unwrap();
        store.save_group(&group("g", "Group")).unwrap();
        store.save_connection(&connection("a", "A", None)).unwrap();
        store.save_connection(&connection("b", "B", None)).unwrap();
        let saved = store.load_sessions().unwrap();
        if !success {
            // Make the store differ from the drag's expected catalog.
            store
                .save_connection(&connection("extra", "Extra", None))
                .unwrap();
        }
        drop(store);
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let (app, cx) = hosted(&mut cx, directory.path(), saved.connections, saved.groups);
        let source = cx.debug_bounds("connection-row-b").unwrap().center();
        cx.simulate_mouse_down(source, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(
            source + point(px(8.), px(0.)),
            MouseButton::Left,
            Modifiers::none(),
        );
        draw(&app, cx);
        let bounds = cx.debug_bounds("connections-list-scroll").unwrap();
        let target = point(source.x, bounds.top() + px(6.));
        cx.simulate_mouse_move(target, MouseButton::Left, Modifiers::none());
        draw(&app, cx);
        cx.read(|cx| {
            assert!(cx.has_active_drag());
            let panel = app.read(cx).connection_panel.read(cx);
            let p = panel.tree_projection().expect("one viewport-owned target");
            assert_eq!(p.destination.parent, None);
            assert_eq!(p.destination.before.as_ref().unwrap().id, "g");
        });
        let panel = cx.read(|cx| app.read(cx).connection_panel.clone());
        panel.update(cx, |panel, cx| {
            panel.test_release_tree_drag(target, cx);
            assert!(panel.test_drag_busy());
            assert!(!panel.test_drag_active());
            assert!(panel.test_drag_has_preview());
            // The persisted snapshot is still old while the displayed rows have
            // already moved. Ending the GPUI drag must not cancel this preview.
            assert_eq!(
                panel.snapshot().unwrap().rows[0].tree_key().unwrap().id,
                "g"
            );
            panel.test_cancel_tree_drag(cx);
            assert_eq!(panel.test_drag_row_key(0).unwrap().id, "b");
        });
        cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::none());
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            if cx.read(|cx| !app.read(cx).connection_panel.read(cx).test_drag_busy()) {
                break;
            }
            assert!(Instant::now() < deadline, "tree move timed out");
            std::thread::sleep(Duration::from_millis(10));
        }
        cx.read(|cx| {
            let app = app.read(cx);
            assert!(!app.connection_panel.read(cx).test_drag_has_preview());
            if !success {
                let rows = &app.connection_panel.read(cx).snapshot().unwrap().rows;
                assert_eq!(rows[0].tree_key().unwrap().id, "g");
                assert!(
                    app.connection_state
                        .connections()
                        .iter()
                        .all(|c| c.tree_order.is_none())
                );
                return;
            }
            assert_eq!(
                app.connection_state
                    .connections()
                    .iter()
                    .find(|c| c.id == "b")
                    .unwrap()
                    .tree_order,
                Some(0)
            );
            let rows = &app.connection_panel.read(cx).snapshot().unwrap().rows;
            assert_eq!(rows[0].tree_key().unwrap().id, "b");
            assert_eq!(rows[1].tree_key().unwrap().id, "g");
        });
    }

    #[test]
    fn tree_drag_leaving_viewport_clears_projection_without_moving() {
        use gpui::MouseButton;
        let directory = TestConfigDir::new("nyaterm-tree-drag-leave");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let (app, cx) = hosted(
            &mut cx,
            directory.path(),
            vec![connection("a", "A", None), connection("b", "B", None)],
            Vec::new(),
        );
        let source = cx.debug_bounds("connection-row-a").unwrap().center();
        cx.simulate_mouse_down(source, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(
            source + point(px(8.), px(0.)),
            MouseButton::Left,
            Modifiers::none(),
        );
        draw(&app, cx);
        let outside = point(px(500.), source.y);
        cx.simulate_mouse_move(outside, MouseButton::Left, Modifiers::none());
        cx.read(|cx| {
            assert!(
                app.read(cx)
                    .connection_panel
                    .read(cx)
                    .tree_projection()
                    .is_none()
            )
        });
        cx.simulate_mouse_up(outside, MouseButton::Left, Modifiers::none());
        cx.read(|cx| {
            assert!(
                app.read(cx)
                    .connection_state
                    .connections()
                    .iter()
                    .all(|c| c.tree_order.is_none())
            )
        });
    }

    #[test]
    fn tree_drag_name_sort_and_search_only_accept_group_membership() {
        use gpui::MouseButton;
        for filtering in [false, true] {
            let directory = TestConfigDir::new("nyaterm-tree-drag-filter");
            let mut cx = TestAppContext::single();
            let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
            let (app, cx) = hosted(
                &mut cx,
                directory.path(),
                vec![
                    connection("a", "Match A", None),
                    connection("b", "Match B", None),
                ],
                vec![group("g", "Match Group")],
            );
            app.update(cx, |app, cx| {
                if filtering {
                    app.connection_state.set_list_search_text("Match".into());
                } else {
                    app.connection_state.cycle_list_sort_mode();
                }
                app.flush_connection_panel_snapshot(cx);
            });
            draw(&app, cx);
            let source = cx.debug_bounds("connection-row-b").unwrap().center();
            cx.simulate_mouse_down(source, MouseButton::Left, Modifiers::none());
            cx.simulate_mouse_move(
                source + point(px(8.), px(0.)),
                MouseButton::Left,
                Modifiers::none(),
            );
            draw(&app, cx);
            let target = cx.debug_bounds("connection-row-a").unwrap().center();
            cx.simulate_mouse_move(target, MouseButton::Left, Modifiers::none());
            cx.read(|cx| {
                let panel = app.read(cx).connection_panel.read(cx);
                assert!(panel.tree_projection().is_none(), "filtering={filtering}, target={target:?}, projection={:?}, sort={:?}, search_empty={}", panel.tree_projection(), panel.snapshot().unwrap().sort_mode, panel.snapshot().unwrap().search_is_empty);
            });
            let bounds = cx.debug_bounds("connections-list-scroll").unwrap();
            let target = point(source.x, bounds.top() + px(20.));
            cx.simulate_mouse_move(target, MouseButton::Left, Modifiers::none());
            cx.read(|cx| {
                let panel = app.read(cx).connection_panel.read(cx);
                let projection = panel.tree_projection().unwrap();
                assert!(projection.inside);
                assert_eq!(projection.destination.parent.as_deref(), Some("g"));
            });
            cx.simulate_mouse_up(
                point(px(500.), source.y),
                MouseButton::Left,
                Modifiers::none(),
            );
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(20));
            cx.run_until_parked();
        }
    }

    #[test]
    fn tree_drag_dwell_expands_and_cancellation_restores_fold_state() {
        use gpui::MouseButton;
        use std::time::Duration;
        let directory = TestConfigDir::new("nyaterm-tree-drag-dwell");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let (app, cx) = hosted(
            &mut cx,
            directory.path(),
            vec![
                connection("a", "A", None),
                connection("child", "Child", Some("g")),
            ],
            vec![group("g", "Group")],
        );
        app.update(cx, |app, cx| {
            app.connection_state.set_all_catalog_groups_expanded(false);
            app.flush_connection_panel_snapshot(cx);
        });
        draw(&app, cx);
        let source = cx.debug_bounds("connection-row-a").unwrap().center();
        cx.simulate_mouse_down(source, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(
            source + point(px(8.), px(0.)),
            MouseButton::Left,
            Modifiers::none(),
        );
        draw(&app, cx);
        let bounds = cx.debug_bounds("connections-list-scroll").unwrap();
        let target = point(source.x, bounds.top() + px(20.));
        cx.simulate_mouse_move(target, MouseButton::Left, Modifiers::none());
        cx.read(|cx| {
            assert!(
                !app.read(cx)
                    .connection_state
                    .list_expanded_group_ids()
                    .contains("g")
            )
        });
        std::thread::sleep(Duration::from_millis(460));
        cx.executor().advance_clock(Duration::from_millis(20));
        cx.run_until_parked();
        cx.read(|cx| {
            assert!(
                app.read(cx)
                    .connection_state
                    .list_expanded_group_ids()
                    .contains("g")
            )
        });
        let outside = point(px(500.), source.y);
        cx.simulate_mouse_move(outside, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(outside, MouseButton::Left, Modifiers::none());
        cx.executor().advance_clock(Duration::from_millis(20));
        cx.run_until_parked();
        cx.read(|cx| {
            assert!(
                !app.read(cx)
                    .connection_state
                    .list_expanded_group_ids()
                    .contains("g")
            )
        });
    }

    #[test]
    fn tree_drag_keeps_expanded_group_target_stable_and_root_accessible() {
        use gpui::MouseButton;
        let directory = TestConfigDir::new("nyaterm-tree-drag-root");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let mut nested = group("nested", "Nested");
        nested.parent_id = Some("a".into());
        let connections: Vec<_> = (0..100)
            .map(|i| connection(&format!("c{i}"), &format!("C{i}"), Some("b")))
            .collect();
        let store = nyaterm_store::ConnectionStore::open(directory.path().join("config")).unwrap();
        for folder in [group("a", "A"), nested, group("b", "B")] {
            store.save_group(&folder).unwrap();
        }
        store.save_connections_atomic(&connections).unwrap();
        let saved = store.load_sessions().unwrap();
        drop(store);
        let (app, cx) = hosted(&mut cx, directory.path(), saved.connections, saved.groups);
        app.update(cx, |app, cx| {
            app.connection_state.set_all_catalog_groups_expanded(true);
            app.flush_connection_panel_snapshot(cx);
        });
        draw(&app, cx);
        let source = cx.debug_bounds("connection-group-nested").unwrap().center();
        let target = cx.debug_bounds("connection-group-b").unwrap().center();
        cx.simulate_mouse_down(source, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(
            source + point(px(8.), px(0.)),
            MouseButton::Left,
            Modifiers::none(),
        );
        draw(&app, cx);
        let root = cx.debug_bounds("connections-drop-root").unwrap().center();
        for _ in 0..3 {
            cx.simulate_mouse_move(target, MouseButton::Left, Modifiers::none());
            draw(&app, cx);
            assert_eq!(
                cx.debug_bounds("connection-group-b").unwrap().center(),
                target
            );
            cx.read(|cx| {
                let panel = app.read(cx).connection_panel.read(cx);
                assert_eq!(
                    panel
                        .tree_projection()
                        .unwrap()
                        .destination
                        .parent
                        .as_deref(),
                    Some("b")
                );
            });
        }
        cx.simulate_mouse_move(root, MouseButton::Left, Modifiers::none());
        draw(&app, cx);
        cx.read(|cx| {
            let panel = app.read(cx).connection_panel.read(cx);
            let p = panel.tree_projection().unwrap();
            assert!(p.inside && p.destination.parent.is_none() && p.destination.before.is_none());
            assert_eq!(panel.tree_scroll_offset().unwrap().y, px(0.));
        });
        cx.simulate_mouse_up(root, MouseButton::Left, Modifiers::none());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            if cx.read(|cx| {
                app.read(cx)
                    .connection_state
                    .groups()
                    .iter()
                    .any(|g| g.id == "nested" && g.parent_id.is_none())
            }) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "root drop did not persist"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn tree_drag_scrolls_at_viewport_edge_with_reduced_motion() {
        use gpui::MouseButton;
        use std::time::Duration;
        let directory = TestConfigDir::new("nyaterm-tree-drag-scroll");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let connections = (0..100)
            .map(|i| connection(&format!("c-{i:03}"), &format!("Connection {i:03}"), None))
            .collect();
        let (app, cx) = hosted(&mut cx, directory.path(), connections, Vec::new());
        cx.update(|_, cx| cx.set_reduce_motion(true));
        let source = cx.debug_bounds("connection-row-c-000").unwrap().center();
        cx.simulate_mouse_down(source, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(
            source + point(px(8.), px(0.)),
            MouseButton::Left,
            Modifiers::none(),
        );
        draw(&app, cx);
        let bounds = cx.debug_bounds("connections-list-scroll").unwrap();
        let target = point(source.x, bounds.bottom() - px(8.));
        cx.simulate_mouse_move(target, MouseButton::Left, Modifiers::none());
        for _ in 0..4 {
            cx.executor().advance_clock(Duration::from_millis(20));
            cx.run_until_parked();
            draw(&app, cx);
        }
        cx.read(|cx| {
            let panel = app.read(cx).connection_panel.read(cx);
            assert!(panel.tree_scroll_offset().unwrap().y < px(0.));
            assert!(panel.tree_projection().is_some());
        });
        let center = bounds.center();
        cx.simulate_mouse_move(center, MouseButton::Left, Modifiers::none());
        let before = cx.read(|cx| {
            let panel = app.read(cx).connection_panel.read(cx);
            panel.tree_projection().unwrap().index
        });
        cx.simulate_event(ScrollEvent {
            position: center,
            delta: ScrollDelta::Pixels(point(px(0.), px(-180.))),
            ..Default::default()
        });
        draw(&app, cx);
        cx.executor().advance_clock(Duration::from_millis(20));
        cx.run_until_parked();
        cx.read(|cx| {
            let panel = app.read(cx).connection_panel.read(cx);
            assert!(panel.tree_projection().unwrap().index > before);
        });
        let outside = point(px(500.), source.y);
        cx.simulate_mouse_move(outside, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(outside, MouseButton::Left, Modifiers::none());
        cx.executor().advance_clock(Duration::from_millis(20));
        cx.run_until_parked();
    }

    fn rows_built(app: &Entity<NyaTermApp>, cx: &mut gpui::App) -> usize {
        app.read(cx).connection_panel.read(cx).rows_built()
    }

    fn draw(app: &Entity<NyaTermApp>, vcx: &mut VisualTestContext) {
        vcx.update(|window, cx| {
            app.update(cx, |_, cx| cx.notify());
            _ = window.draw(cx);
        });
        vcx.run_until_parked();
    }

    /// The point of the whole batch: the panel no longer rides the app's redraws.
    #[test]
    fn an_unrelated_app_notify_does_not_repaint_the_panel() {
        let test_dir = TestConfigDir::new("nyaterm-connection-panel");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let (app, vcx) = hosted(
            &mut cx,
            test_dir.path(),
            vec![connection("a", "Alpha", None)],
            Vec::new(),
        );

        let before = vcx.update(|_, cx| paints(&app, cx));
        assert!(
            before > 0,
            "the panel must have painted at least once, or this proves nothing"
        );
        for _ in 0..5 {
            draw(&app, vcx);
        }
        assert_eq!(
            vcx.update(|_, cx| paints(&app, cx)),
            before,
            "five unrelated app notifies must not repaint the connections panel"
        );
    }

    /// A store reply has to reach the panel inside its own transaction, not on
    /// whatever paint happens to come next.
    #[test]
    fn a_catalog_replacement_reaches_the_snapshot_before_any_paint() {
        let test_dir = TestConfigDir::new("nyaterm-connection-panel");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let (app, vcx) = hosted(
            &mut cx,
            test_dir.path(),
            vec![connection("a", "Alpha", None)],
            Vec::new(),
        );

        vcx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.connection_state.replace_loaded(
                    vec![
                        connection("a", "Alpha", None),
                        connection("b", "Beta", None),
                    ],
                    Vec::new(),
                );
                app.flush_connection_panel_snapshot(cx);

                let panel = app.connection_panel.read(cx);
                let snapshot = panel.snapshot().expect("flushed");
                assert!(
                    snapshot.connection("b").is_some(),
                    "the new connection must be in the snapshot before anything paints"
                );
            });
        });
    }

    #[test]
    fn all_folder_actions_persist_expansion_and_publish_the_cached_panel() {
        let test_dir = TestConfigDir::new("nyaterm-connection-panel");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let mut child = group("child", "Child");
        child.parent_id = Some("parent".to_string());
        let (app, vcx) = hosted(
            &mut cx,
            test_dir.path(),
            vec![connection("a", "Alpha", Some("child"))],
            vec![group("parent", "Parent"), child],
        );

        for expanded in [true, false] {
            vcx.update(|_, cx| {
                app.update(cx, |app, cx| {
                    app.set_all_connection_groups_expanded(expanded, cx);
                    let persisted: HashSet<_> = app
                        .settings
                        .summary()
                        .ui_saved_connections_expanded_group_ids
                        .iter()
                        .cloned()
                        .collect();
                    let expected = if expanded {
                        HashSet::from(["parent".to_string(), "child".to_string()])
                    } else {
                        HashSet::new()
                    };
                    assert_eq!(persisted, expected);
                });
            });
            vcx.run_until_parked();

            vcx.update(|_, cx| {
                let panel = app.read(cx).connection_panel.read(cx);
                let snapshot = panel.snapshot().expect("flushed");
                assert_eq!(snapshot.group_is_expanded(Some("parent")), expanded);
                assert_eq!(snapshot.group_is_expanded(Some("child")), expanded);
                assert_eq!(
                    snapshot.rows.iter().any(|row| {
                        matches!(row, nyaterm_core::connection_list::ConnectionListRow::Connection { connection_id, .. } if connection_id == "a")
                    }),
                    expanded
                );
            });
        }
    }

    /// The bug the expansion guard used to have, driven through the real panel.
    #[test]
    fn a_catalog_move_under_an_unchanged_query_still_expands_the_new_match() {
        let test_dir = TestConfigDir::new("nyaterm-connection-panel");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let (app, vcx) = hosted(
            &mut cx,
            test_dir.path(),
            vec![connection("a", "prod-one", Some("g1"))],
            vec![group("g1", "One"), group("g2", "Two")],
        );

        vcx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.connection_state
                    .set_list_search_text("prod".to_string());
                app.flush_connection_panel_snapshot(cx);
                assert!(
                    app.connection_state
                        .list_expanded_groups_arc()
                        .contains("g1"),
                    "the folder holding the match must auto-expand"
                );

                // Same query, moved catalog: a second match arrives in a folder that
                // did not match before.
                app.connection_state.replace_loaded(
                    vec![
                        connection("a", "prod-one", Some("g1")),
                        connection("b", "prod-two", Some("g2")),
                    ],
                    vec![group("g1", "One"), group("g2", "Two")],
                );
                app.flush_connection_panel_snapshot(cx);
                assert!(
                    app.connection_state
                        .list_expanded_groups_arc()
                        .contains("g2"),
                    "a folder that started matching under the same query must expand"
                );
            });
        });
    }

    /// Selection, keyboard focus, hover and drop are not covered by the row-model
    /// key, so each has to move the panel key on its own.
    #[test]
    fn interaction_state_changes_reach_the_panel() {
        let test_dir = TestConfigDir::new("nyaterm-connection-panel");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let (app, vcx) = hosted(
            &mut cx,
            test_dir.path(),
            vec![connection("a", "Alpha", None)],
            Vec::new(),
        );

        for (label, mutate) in [
            (
                "selection",
                Box::new(|app: &mut NyaTermApp| select_only(app, "a")) as Mutation,
            ),
            (
                "keyboard active",
                Box::new(|app: &mut NyaTermApp| {
                    app.connection_state
                        .set_list_keyboard_active_connection_id(Some("a".to_string()));
                }),
            ),
            (
                "hover",
                Box::new(|app: &mut NyaTermApp| {
                    app.connection_state
                        .set_list_group_hover("g1".to_string(), true);
                }),
            ),
            (
                "drop target",
                Box::new(|app: &mut NyaTermApp| {
                    app.connection_state
                        .set_list_drop_target_if_changed(ConnectionDropTarget {
                            id: Some("a".to_string()),
                            kind: ConnectionDragKind::Connection,
                            position: ConnectionDropPosition::Before,
                        });
                }),
            ),
            (
                "search overlay",
                Box::new(|app: &mut NyaTermApp| {
                    app.connection_state.expand_list_search();
                }),
            ),
        ] {
            vcx.update(|_, cx| {
                app.update(cx, |app, cx| {
                    let before = app.connection_panel.read(cx).snapshot_key().cloned();
                    mutate(app);
                    app.flush_connection_panel_snapshot(cx);
                    let after = app.connection_panel.read(cx).snapshot_key().cloned();
                    assert!(before != after, "a {label} change must move the panel key");
                });
            });
        }
    }

    /// A listener updates the panel entity while the panel is still leased.
    /// The interaction flush must wait until that lease is returned, otherwise GPUI's
    /// re-entrant entity assertion is triggered.
    #[test]
    fn panel_interaction_flushes_after_its_lease_is_released() {
        let test_dir = TestConfigDir::new("nyaterm-connection-panel");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let (app, vcx) = hosted(
            &mut cx,
            test_dir.path(),
            vec![connection("a", "Alpha", None)],
            Vec::new(),
        );
        let panel = vcx.update(|_, cx| app.read(cx).connection_panel.clone());

        vcx.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.dispatch(
                    nyaterm_connections_gpui::panel::actions::ConnectionPanelAction::CycleSort,
                    None,
                    cx,
                );
                assert_eq!(
                    panel
                        .snapshot()
                        .expect("the hosted panel should have a snapshot")
                        .sort_mode,
                    nyaterm_core::connection_list::ConnectionSortMode::Default,
                    "the snapshot must remain unchanged until the panel lease is released"
                );
            });
        });
        vcx.run_until_parked();

        vcx.update(|_, cx| {
            let panel = app.read(cx).connection_panel.read(cx);
            assert_eq!(
                panel
                    .snapshot()
                    .expect("the hosted panel should have a snapshot")
                    .sort_mode,
                nyaterm_core::connection_list::ConnectionSortMode::NameAsc,
                "the deferred interaction flush must publish the changed sort mode"
            );
        });
    }

    #[test]
    fn closing_search_from_a_panel_listener_does_not_reenter_the_panel() {
        let test_dir = TestConfigDir::new("nyaterm-connection-panel");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let (app, vcx) = hosted(
            &mut cx,
            test_dir.path(),
            vec![connection("a", "Alpha", None)],
            Vec::new(),
        );
        let panel = vcx.update(|_, cx| app.read(cx).connection_panel.clone());

        vcx.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                let restore_focus = panel.focus_handle().clone();
                panel.dispatch(
                    nyaterm_connections_gpui::panel::actions::ConnectionPanelAction::FocusSearch,
                    Some(window),
                    cx,
                );
                panel.dispatch(
                    nyaterm_connections_gpui::panel::actions::ConnectionPanelAction::ClearSearch(
                        restore_focus,
                    ),
                    Some(window),
                    cx,
                );
            });
        });
        vcx.run_until_parked();

        vcx.update(|_, cx| {
            assert!(!app.read(cx).connection_state.list_search_is_expanded());
        });
    }

    /// A search subscription must publish the cached panel after the input event updates
    /// the authoritative connection state.
    #[test]
    fn search_input_changes_reach_the_snapshot_after_the_subscription_runs() {
        let test_dir = TestConfigDir::new("nyaterm-connection-panel");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let (app, vcx) = hosted(
            &mut cx,
            test_dir.path(),
            vec![connection("a", "Alpha", None)],
            Vec::new(),
        );
        let search_field = vcx.update(|_, cx| app.read(cx).connection_state.list_search_field());

        vcx.update(|_, cx| {
            search_field.update(cx, |_, cx| {
                cx.emit(NyaInputEvent::Changed("Alpha".to_string()));
            });
            assert!(
                app.read(cx)
                    .connection_panel
                    .read(cx)
                    .snapshot()
                    .expect("the hosted panel should have a snapshot")
                    .search_is_empty,
                "the snapshot must remain unchanged until the deferred flush runs"
            );
        });
        vcx.run_until_parked();

        vcx.update(|_, cx| {
            assert!(
                !app.read(cx)
                    .connection_panel
                    .read(cx)
                    .snapshot()
                    .expect("the hosted panel should have a snapshot")
                    .search_is_empty,
                "the search subscription must publish the changed search state"
            );
        });
    }

    /// The snapshot holds data, not rows. A big catalog must still only build the
    /// handful of rows the viewport can show.
    #[test]
    fn only_the_visible_range_is_materialised() {
        let test_dir = TestConfigDir::new("nyaterm-connection-panel");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let connections = (0..500)
            .map(|index| connection(&format!("c{index}"), &format!("Host {index}"), None))
            .collect();
        let (app, vcx) = hosted(&mut cx, test_dir.path(), connections, Vec::new());

        let built = vcx.update(|_, cx| rows_built(&app, cx));
        assert!(
            built > 0,
            "the list must have built some rows, or this proves nothing"
        );
        assert!(
            built < 500,
            "a 500-row catalog must not materialise every row; built {built}"
        );
    }

    /// The change signal is the pointer, so this pins the representation that
    /// makes that sound: while a snapshot holds the old `Arc`, every selection
    /// mutation must allocate a new one.
    #[test]
    fn every_selection_mutation_moves_the_arc_while_a_snapshot_holds_it() {
        let test_dir = TestConfigDir::new("nyaterm-connection-panel");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let (app, vcx) = hosted(
            &mut cx,
            test_dir.path(),
            vec![
                connection("a", "Alpha", None),
                connection("b", "Beta", None),
            ],
            Vec::new(),
        );

        let mutations: Vec<(&str, Mutation)> = vec![
            (
                "select_list_connection",
                Box::new(|app: &mut NyaTermApp| select_only(app, "a")),
            ),
            (
                "additive select",
                Box::new(|app: &mut NyaTermApp| {
                    let visible = vec!["a".to_string(), "b".to_string()];
                    app.connection_state.select_list_connection(
                        "b".to_string(),
                        &visible,
                        true,
                        false,
                    );
                }),
            ),
            (
                "clear_list_selection",
                Box::new(|app: &mut NyaTermApp| {
                    app.connection_state.clear_list_selection();
                }),
            ),
            (
                "remove_list_connection_references",
                Box::new(|app: &mut NyaTermApp| {
                    app.connection_state.remove_list_connection_references("a");
                }),
            ),
            (
                "clear_list_runtime_state",
                Box::new(|app: &mut NyaTermApp| {
                    app.connection_state.clear_list_runtime_state();
                }),
            ),
        ];

        for (label, mutate) in mutations {
            vcx.update(|_, cx| {
                app.update(cx, |app, cx| {
                    // The snapshot holds a clone, which is what forces `make_mut`
                    // to allocate rather than mutate in place.
                    let held = app.connection_state.list_selection();
                    mutate(app);
                    assert!(
                        !Arc::ptr_eq(&held, &app.connection_state.list_selection()),
                        "{label} must produce a new Arc while a snapshot holds the old one"
                    );
                    app.flush_connection_panel_snapshot(cx);
                });
            });
        }
    }

    /// A guard on the fixture itself: without a held clone the invariant above
    /// would be vacuous, because `make_mut` on a unique `Arc` mutates in place.
    #[test]
    fn the_selection_arc_signal_depends_on_the_snapshot_holding_a_clone() {
        let mut selection = Arc::new(HashSet::new());
        let held = selection.clone();
        Arc::make_mut(&mut selection).insert("a".to_string());
        assert!(!Arc::ptr_eq(&held, &selection));

        let mut unique = Arc::new(HashSet::new());
        let before = unique.clone();
        drop(before);
        let address = Arc::as_ptr(&unique);
        Arc::make_mut(&mut unique).insert("a".to_string());
        assert_eq!(
            address,
            Arc::as_ptr(&unique),
            "a unique Arc mutates in place, which is exactly why the snapshot must hold one"
        );
    }

    #[test]
    fn long_connection_actions_stay_at_minimum_panel_viewport_right_edge() {
        let test_dir = TestConfigDir::new("nyaterm-connection-panel");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let long_name = "生产环境-一段非常长且必须完整显示的-connection-name-0123456789";
        let (app, vcx) = hosted_at_width(
            &mut cx,
            test_dir.path(),
            vec![connection("long", long_name, None)],
            Vec::new(),
            160.,
        );
        vcx.update(|_, cx| {
            app.update(cx, |app, cx| {
                select_only(app, "long");
                app.flush_connection_panel_snapshot(cx);
            });
        });
        draw(&app, vcx);

        assert!(
            vcx.update(|_, cx| rows_built(&app, cx)) > 0,
            "the narrow viewport must still materialise its visible connection row"
        );
        let list = vcx
            .debug_bounds("connections-list-rows")
            .expect("the uniform-list viewport should be visible");
        let row = vcx
            .debug_bounds("connection-row-long")
            .expect("the long connection row should be visible");
        vcx.simulate_mouse_move(
            point(list.left() + px(12.), row.center().y),
            None,
            Modifiers::default(),
        );
        draw(&app, vcx);

        let actions_before = vcx
            .debug_bounds("connection-actions-long")
            .expect("hovering a connection should paint its actions");
        let name_before = vcx
            .debug_bounds("connection-row-name-long")
            .expect("the complete connection name should be laid out");
        assert_eq!(actions_before.right(), list.right() - px(8.));
        assert!(
            name_before.right() > list.right(),
            "the long name must overflow horizontally instead of being ellipsized"
        );

        vcx.simulate_event(ScrollEvent {
            position: point(list.left() + px(12.), row.center().y),
            delta: ScrollDelta::Pixels(point(px(-180.), px(0.))),
            ..Default::default()
        });
        draw(&app, vcx);
        vcx.simulate_mouse_move(
            point(list.left() + px(12.), row.center().y),
            None,
            Modifiers::default(),
        );
        draw(&app, vcx);

        let actions_after = vcx
            .debug_bounds("connection-actions-long")
            .expect("actions should remain visible after horizontal scrolling");
        let name_after = vcx
            .debug_bounds("connection-row-name-long")
            .expect("the name should remain laid out after scrolling");
        assert_eq!(actions_after.right(), actions_before.right());
        assert!(
            name_after.left() < name_before.left(),
            "horizontal wheel input must move the long name"
        );

        // The second 24px button starts after the strip's 4px left padding and
        // the first button. Its mouse-down must not bubble to the list and clear
        // selection before its click opens the editor.
        vcx.simulate_click(
            point(actions_after.left() + px(40.), actions_after.center().y),
            Modifiers::default(),
        );
        vcx.run_until_parked();
        vcx.update(|_, cx| {
            let app = app.read(cx);
            assert!(app.connection_state.list_contains_selected_id("long"));
            assert_eq!(
                app.connection_state
                    .active_editor_draft()
                    .and_then(|draft| draft.id),
                Some("long".to_string())
            );
        });
    }
}
