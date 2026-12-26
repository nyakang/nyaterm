use nyaterm_core::action_links::find_action_links;
use std::{collections::VecDeque, io::Read, net::TcpListener, time::Duration};

use gpui::{
    AppContext as _, Bounds, ClickEvent, ClipboardItem, Context, Entity, InteractiveElement as _,
    IntoElement, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, MouseButton, MouseClickEvent,
    MouseDownEvent, MouseUpEvent, ParentElement as _, Point, Render, Styled as _, TestAppContext,
    VisualTestContext, Window, div, point, px, size,
};
use nyaterm_core::{ActionLinksMatcherSettings, mac_address::MacAddressCase};
use nyaterm_transport::TelnetSessionConfig;
use nyaterm_ui::nya_root;

use crate::action_links::{ActionLinkPlatform, ActionLinkTarget, actions_for_match_on};
use crate::features::NyaTermApp;
use crate::features::test_support::{app_with_visible_local_session, session_focus_test_window};
use crate::models::{
    ActionLinkMenuAction, ActionLinkMenuState, SessionLaunchConfig, TerminalFrameEvent,
};
use crate::test_support::{TestAppCleanup, TestConfigDir};

fn menu(session_id: &str, generation: u64) -> ActionLinkMenuState {
    let item = find_action_links(
        "905d.7c16.b6d9",
        &ActionLinksMatcherSettings::default(),
        true,
    )
    .remove(0);
    ActionLinkMenuState {
        generation,
        session_id: session_id.into(),
        x: px(900.),
        y: px(700.),
        kind_label: "MAC".into(),
        value: item.value.clone(),
        actions: actions_for_match_on(&item, ActionLinkPlatform::default())
            .into_iter()
            .map(|action| ActionLinkMenuAction {
                id: action.id,
                label: action.label,
                target: action.target,
                mac_format: action.mac_format,
                mac_case: action.mac_case,
                is_default: action.is_default,
            })
            .collect(),
    }
}

#[gpui::test]
fn ctrl_click_mac_copies_the_matched_source_text(cx: &mut TestAppContext) {
    let root = TestConfigDir::new("nyaterm-mac-ctrl-click");
    let _cleanup = TestAppCleanup::new(cx);
    let app = app_with_visible_local_session(cx, root.path(), "s1");
    app.update(cx, |app, _| {
        app.terminal.layout.surface_bounds =
            Some(Bounds::new(point(px(0.), px(0.)), size(px(800.), px(600.))));
        let text = "0060.e07d.56bf";
        app.terminal
            .seed_session_view("s1".into(), text.into(), "UTF-8");
        let pipeline = &app.terminal.view.frame_pipeline;
        pipeline.seed_session("s1", text, "UTF-8", 1000);
        pipeline.request_snapshot("s1", 0, false, Default::default());
        pipeline.flush_for_test();
        let mut events = VecDeque::new();
        pipeline.drain_events_into(&mut events, usize::MAX);
        let snapshot = events
            .into_iter()
            .find_map(|event| match event {
                TerminalFrameEvent::Snapshot(frame) => Some(frame.snapshot),
                _ => None,
            })
            .expect("terminal snapshot");
        let view = app.terminal.view.views.get_mut("s1").unwrap();
        view.frame_snapshot = Some(snapshot);
        view.render_degraded = false;
        view.output_burst_bytes = 0;
        let mut settings = app.settings.summary().clone();
        settings.terminal_action_links_enabled = true;
        app.settings.replace_summary(settings);
    });
    let vcx = &mut session_focus_test_window(cx, &app);
    let position = vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            let geometry = app
                .terminal_hit_test_geometry_for_session(Some("s1"), cx)
                .unwrap();
            Point {
                x: geometry.bounds.origin.x
                    + px(geometry.padding_left + geometry.gutter + 2.5 * geometry.cell_w),
                y: geometry.bounds.origin.y
                    + px(geometry.padding_top + geometry.visual_y_offset + 0.5 * geometry.cell_h),
            }
        })
    });
    let modifiers = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    let event = ClickEvent::Mouse(MouseClickEvent {
        down: MouseDownEvent {
            position,
            button: MouseButton::Left,
            modifiers,
            ..MouseDownEvent::default()
        },
        up: MouseUpEvent {
            position,
            button: MouseButton::Left,
            modifiers,
            ..MouseUpEvent::default()
        },
    });
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            assert!(app.try_activate_action_link_at_click(&event, window, cx));
            assert_eq!(
                cx.read_clipboard(gpui::ClipboardKind::Standard)
                    .and_then(|item| item.text())
                    .as_deref(),
                Some("0060.e07d.56bf"),
                "Ctrl+click must copy the raw matched text, not a formatted row"
            );
        });
    });
}

#[test]
fn mac_menu_badges_match_the_case_each_button_writes() {
    let item = find_action_links(
        "905D.7C16.B6D9",
        &ActionLinksMatcherSettings::default(),
        true,
    )
    .remove(0);
    for action in actions_for_match_on(&item, ActionLinkPlatform::default()) {
        let text = action.target.text().to_owned();
        // The token is rendered beside the verb, never baked into it, so the
        // hover hint keeps its `verb + string` shape.
        assert!(
            !action.label.contains("AA") && !action.label.contains("aa"),
            "{} must stay a plain verb",
            action.label
        );
        match action.mac_case {
            Some(MacAddressCase::Upper) => assert_eq!(text, text.to_ascii_uppercase()),
            Some(MacAddressCase::Lower) => assert_eq!(text, text.to_ascii_lowercase()),
            None => {}
        }
    }
}

#[gpui::test]
fn mac_copy_never_touches_the_wire_and_the_default_keeps_the_source_spelling(
    cx: &mut TestAppContext,
) {
    let root = TestConfigDir::new("nyaterm-mac-actions-wire");
    let app = app_with_visible_local_session(cx, root.path(), "fixture");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let (manager, ids) = app.update(cx, |app, _| {
        let mut settings = app.settings.summary().clone();
        settings.terminal_action_links_insert_commands = true;
        app.settings.replace_summary(settings);
        let manager = app.session.manager_handle();
        let metadata = app.session.metadata("fixture").unwrap().clone();
        app.sync_input.create_group();
        let mut ids = Vec::new();
        for encoding in ["GBK", "UTF-8"] {
            let config = TelnetSessionConfig {
                host: "127.0.0.1".into(),
                port: listener.local_addr().unwrap().port(),
                raw_tcp: true,
                encoding: encoding.into(),
                ..Default::default()
            };
            let info = manager.create_telnet_session(config.clone()).unwrap();
            let mut metadata = metadata.clone();
            metadata.launch_config = SessionLaunchConfig::Telnet(config);
            app.session.register_session_metadata(&info.id, metadata);
            app.terminal
                .seed_session_view(info.id.clone(), String::new(), encoding);
            app.sync_input.toggle_selected_session(info.id.clone());
            ids.push(info.id);
        }
        app.session.select_active_session(&ids[0]);
        app.terminal
            .view
            .views
            .get_mut(&ids[1])
            .unwrap()
            .protocol_state
            .bracketed_paste = true;
        (manager, ids)
    });
    let mut streams = (0..2)
        .map(|_| {
            let stream = listener.accept().unwrap().0;
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            stream
        })
        .collect::<Vec<_>>();
    let cx = &mut session_focus_test_window(cx, &app);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            assert!(app.action_link_source_is_active(&ids[0]));
            let candidates = menu(&ids[0], 1);
            let copy = candidates
                .actions
                .iter()
                .find(|action| action.is_default)
                .unwrap()
                .target
                .clone();
            app.execute_action_link_target(copy, &ids[0], window, cx);
            // Ctrl+click hands over the matched text, separators and case included.
            assert_eq!(
                cx.read_clipboard(gpui::ClipboardKind::Standard)
                    .and_then(|item| item.text())
                    .as_deref(),
                Some("905d.7c16.b6d9")
            );
            let formatted = candidates
                .actions
                .iter()
                .find(|action| action.id == "mac-copy-low-1")
                .unwrap()
                .target
                .clone();
            app.execute_action_link_target(formatted, &ids[0], window, cx);
            assert_eq!(
                cx.read_clipboard(gpui::ClipboardKind::Standard)
                    .and_then(|item| item.text())
                    .as_deref(),
                Some("905d-7c16-b6d9")
            );
            // Neither copy wrote a byte; ordinary paste leaves the clipboard alone.
            app.paste_terminal_text("90:5d:7c:16:b6:d9".into(), window, cx);
            assert_eq!(
                cx.read_clipboard(gpui::ClipboardKind::Standard)
                    .and_then(|item| item.text())
                    .as_deref(),
                Some("905d-7c16-b6d9")
            );

            // Every rejected operation would appear before END if it wrote any bytes.
            let rejected = ActionLinkTarget::PasteText("REJECTED".into());
            app.execute_action_link_target(rejected.clone(), &ids[1], window, cx);
            app.terminal.menus.action_link_menu = Some(menu(&ids[0], 2));
            app.execute_action_link_menu_action(&candidates, rejected.clone(), window, cx);
            app.security.activate_screen_lock(String::new());
            app.execute_action_link_target(rejected.clone(), &ids[0], window, cx);
            app.security.deactivate_screen_lock();
            let mut metadata = app.session.metadata(&ids[0]).unwrap().clone();
            metadata.disconnected = true;
            app.session.register_session_metadata(&ids[0], metadata);
            app.execute_action_link_target(rejected, &ids[0], window, cx);
            for id in &ids {
                app.write_session_protocol_response(id, b"END").unwrap();
            }
            assert!(app.terminal.input.focus.is_focused(window));
        })
    });
    for (stream, expected) in streams.iter_mut().zip([
        b"90:5d:7c:16:b6:d9END".as_slice(),
        b"\x1b[200~90:5d:7c:16:b6:d9\x1b[201~END".as_slice(),
    ]) {
        let mut actual = vec![0; expected.len()];
        stream.read_exact(&mut actual).unwrap();
        assert_eq!(actual, expected);
    }
    for id in ids {
        manager.close(&id).unwrap();
    }
}

struct MenuHost {
    app: Entity<NyaTermApp>,
}

impl Render for MenuHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let overlay = self.app.update(cx, |app, cx| {
            app.shell
                .set_viewport_size_for_test((viewport.width.into(), viewport.height.into()));
            app.action_link_menu_overlay(cx).into_any_element()
        });
        let focus = self.app.read(cx).terminal.input_focus().clone();
        div()
            .size_full()
            .relative()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this
                    .app
                    .update(cx, |app, cx| app.handle_global_shortcut(event, window, cx))
                {
                    cx.stop_propagation();
                }
            }))
            .child(div().track_focus(&focus))
            .child(overlay)
    }
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    cx.run_until_parked();
}

fn press_key(cx: &mut VisualTestContext, key: &'static str) {
    let keystroke = Keystroke::parse(key).unwrap();
    // Native button activation completes on key-up, unlike menu key bindings.
    cx.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(KeyUpEvent { keystroke });
}

#[gpui::test]
fn mac_menu_rows_share_one_sample_width_plus_one_lowercase_chip(cx: &mut TestAppContext) {
    let root = TestConfigDir::new("nyaterm-mac-menu-keyboard");
    let app = app_with_visible_local_session(cx, root.path(), "source");
    app.update(cx, |app, cx| {
        app.sync_component_theme(cx);
        app.terminal.menus.action_link_menu = Some(menu("source", 1));
    });
    let host_app = app.clone();
    let (_, ref mut cx) = cx.add_window_view(move |window, cx| {
        cx.observe(&host_app, |_, _, cx| cx.notify()).detach();
        let host = cx.new(|_| MenuHost { app: host_app });
        nya_root(host, window, cx)
    });
    draw(cx);
    let bounds = cx.debug_bounds("action-link-menu").unwrap();
    let viewport = cx.update(|window, _| window.viewport_size());
    assert!(bounds.right() <= viewport.width - px(8.));
    assert!(bounds.bottom() <= viewport.height - px(8.));
    // One shared width for every action-link menu; MAC rows no longer widen it.
    assert_eq!(bounds.size.width, px(260.));
    for index in 0..5 {
        // `debug_bounds` wants a stable selector, so leak the per-row ids.
        let upper_id: &'static str =
            Box::leak(format!("action-link-menu-mac-copy-up-{index}").into_boxed_str());
        let lower_id: &'static str =
            Box::leak(format!("action-link-menu-mac-copy-low-{index}").into_boxed_str());
        let sample = cx.debug_bounds(upper_id).unwrap();
        let chip = cx.debug_bounds(lower_id).unwrap();
        assert_eq!(sample.origin.y, chip.origin.y);
        assert!(chip.origin.x >= sample.right());
        // Every format shares one hit target: without the pinned width the
        // natural widths were 135 / 113 / 113 / 135 / 99 px.
        assert_eq!(sample.size.width, px(144.), "row {index} width drifted");
        assert!(
            chip.right() <= bounds.right() - px(8.),
            "row {index} overflows the menu"
        );
        // The sample starts at the row padding and the chip ends at it, so the
        // row reads as `sample ........ aa` with nothing floating in the middle.
        // Sub-pixel layout rounding can shift either edge by up to 1px.
        assert!((sample.origin.x - (bounds.origin.x + px(12.))).abs() <= px(1.));
        assert!((sample.right() - (bounds.origin.x + px(156.))).abs() <= px(1.));
        assert!((chip.right() - (bounds.right() - px(12.))).abs() <= px(1.));
        // Highlighting the separators must not clip or push the sample out of
        // its pinned hit target.
        let runs_id: &'static str = Box::leak(format!("mac-sample-runs-{index}").into_boxed_str());
        let runs = cx.debug_bounds(runs_id).unwrap();
        assert!(
            runs.origin.x >= sample.origin.x,
            "row {index}: runs misaligned"
        );
        assert!(
            runs.right() <= sample.right(),
            "row {index}: sample clipped"
        );
    }
    press_key(cx, "enter");
    cx.update(|window, cx| {
        assert_eq!(
            cx.read_clipboard(gpui::ClipboardKind::Standard)
                .and_then(|item| item.text())
                .as_deref(),
            Some("90-5D-7C-16-B6-D9")
        );
        assert!(app.read(cx).terminal.input_focus().is_focused(window));
        assert!(app.read(cx).terminal.menus.action_link_menu.is_none());
    });
    draw(cx);
    app.update(cx, |app, cx| {
        app.terminal.menus.action_link_menu = Some(menu("source", 2));
        cx.write_clipboard(
            gpui::ClipboardKind::Standard,
            ClipboardItem::new_string("unchanged".into()),
        );
        cx.notify();
    });
    draw(cx);
    // Tab lands on the lowercase copy of the first format.
    press_key(cx, "tab");
    press_key(cx, "enter");
    cx.update(|window, cx| {
        assert!(app.read(cx).terminal.menus.action_link_menu.is_none());
        assert!(app.read(cx).terminal.input_focus().is_focused(window));
        assert_eq!(
            cx.read_clipboard(gpui::ClipboardKind::Standard)
                .and_then(|item| item.text())
                .as_deref(),
            Some("90-5d-7c-16-b6-d9")
        );
    });
    draw(cx);
    app.update(cx, |app, cx| {
        app.terminal.menus.action_link_menu = Some(menu("source", 3));
        cx.notify();
    });
    draw(cx);
    press_key(cx, "escape");
    cx.update(|window, cx| {
        assert!(app.read(cx).terminal.menus.action_link_menu.is_none());
        assert!(app.read(cx).terminal.input_focus().is_focused(window));
    });
    draw(cx);
    app.update(cx, |app, cx| {
        app.terminal.menus.action_link_menu = Some(menu("source", 4));
        cx.notify();
    });
    draw(cx);
    let copy = cx.debug_bounds("action-link-menu-mac-copy-up-4").unwrap();
    cx.simulate_click(copy.center(), gpui::Modifiers::default());
    cx.update(|window, cx| {
        assert_eq!(
            cx.read_clipboard(gpui::ClipboardKind::Standard)
                .and_then(|item| item.text())
                .as_deref(),
            Some("905D7C16B6D9")
        );
        assert!(app.read(cx).terminal.menus.action_link_menu.is_none());
        assert!(app.read(cx).terminal.input_focus().is_focused(window));
    });
}

#[gpui::test]
fn mac_menu_keeps_samples_and_copy_chips_visible_at_largest_ui_font_size(cx: &mut TestAppContext) {
    let root = TestConfigDir::new("nyaterm-mac-menu-large-font");
    let _cleanup = TestAppCleanup::new(cx);
    let app = app_with_visible_local_session(cx, root.path(), "source");
    app.update(cx, |app, cx| {
        let mut settings = app.settings.summary().clone();
        settings.ui_font_size = 24;
        app.settings.replace_summary(settings);
        app.sync_component_theme(cx);
        app.terminal.menus.action_link_menu = Some(menu("source", 1));
    });
    let (_, ref mut cx) = cx.add_window_view(move |window, cx| {
        cx.observe(&app, |_, _, cx| cx.notify()).detach();
        let host = cx.new(|_| MenuHost { app });
        nya_root(host, window, cx)
    });
    draw(cx);
    let bounds = cx.debug_bounds("action-link-menu").unwrap();
    let viewport = cx.update(|window, _| {
        assert_eq!(window.rem_size(), px(24.));
        window.viewport_size()
    });
    assert_eq!(bounds.size.width, px(260.));
    assert!(bounds.right() <= viewport.width - px(8.));
    assert!(bounds.bottom() <= viewport.height - px(8.));
    for index in 0..5 {
        let upper_id: &'static str =
            Box::leak(format!("action-link-menu-mac-copy-up-{index}").into_boxed_str());
        let lower_id: &'static str =
            Box::leak(format!("action-link-menu-mac-copy-low-{index}").into_boxed_str());
        let runs_id: &'static str = Box::leak(format!("mac-sample-runs-{index}").into_boxed_str());
        let sample = cx.debug_bounds(upper_id).unwrap();
        let chip = cx.debug_bounds(lower_id).unwrap();
        let runs = cx.debug_bounds(runs_id).unwrap();
        assert_eq!(sample.size.width, px(144.));
        assert!(chip.origin.x >= sample.right(), "row {index} overlaps");
        assert!(
            chip.right() <= bounds.right() - px(8.),
            "row {index} overflows"
        );
        assert!(
            runs.origin.x >= sample.origin.x,
            "row {index} is misaligned"
        );
        assert!(runs.right() <= sample.right(), "row {index} is clipped");
        assert!(sample.bottom() <= bounds.bottom(), "row {index} is hidden");
        assert!(chip.bottom() <= bounds.bottom(), "row {index} is hidden");
    }
}

#[gpui::test]
fn switching_session_closes_mac_menu_and_rejects_old_callbacks(cx: &mut TestAppContext) {
    let root = TestConfigDir::new("nyaterm-mac-menu-session-switch");
    let app = app_with_visible_local_session(cx, root.path(), "source");
    let cx = &mut session_focus_test_window(cx, &app);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let original = menu("source", 1);
            app.terminal.menus.action_link_menu = Some(original.clone());
            let metadata = app.session.metadata("source").unwrap().clone();
            app.session.register_session_metadata("other", metadata);
            app.terminal
                .seed_session_view("other".into(), String::new(), "UTF-8");
            app.activate_session_id("other", cx);
            assert!(app.terminal.menus.action_link_menu.is_none());
            cx.write_clipboard(
                gpui::ClipboardKind::Standard,
                ClipboardItem::new_string("unchanged".into()),
            );
            app.execute_action_link_menu_action(
                &original,
                ActionLinkTarget::CopyText("REJECTED".into()),
                window,
                cx,
            );
            assert_eq!(
                cx.read_clipboard(gpui::ClipboardKind::Standard)
                    .and_then(|item| item.text())
                    .as_deref(),
                Some("unchanged")
            );
        })
    });
}
