use std::io::Read;
use std::net::TcpListener;
use std::time::Duration;

use gpui::{
    AppContext as _, Bounds, ClipboardItem, Entity, InteractiveElement as _, IntoElement as _,
    Modifiers, MouseButton, ParentElement as _, Point, Render, Size, Styled as _, TestAppContext,
    Window, px,
};
use nyaterm_core::TerminalRightClickAction;
use nyaterm_transport::TelnetSessionConfig;

use crate::features::NyaTermApp;
use crate::features::test_support::app_with_visible_local_session;
use crate::test_support::{TestAppCleanup, TestConfigDir};

const SGR_MOUSE: &str = "\x1b[?1000;1006h";
const PASTE: TerminalRightClickAction = TerminalRightClickAction::Paste;

#[test]
fn right_click_paste_yields_to_alt_with_either_mouse_reporting_setting() {
    for require_alt in [false, true] {
        assert_eq!(
            right_click(
                PASTE,
                require_alt,
                Modifiers::default(),
                SGR_MOUSE,
                "payload"
            ),
            b"payload"
        );
        // Alt is released before mouse-up. The captured button still needs a release.
        assert_eq!(
            right_click(PASTE, require_alt, Modifiers::alt(), SGR_MOUSE, "payload"),
            b"\x1b[<10;3;1M\x1b[<2;3;1m"
        );
        assert_eq!(
            right_click(PASTE, require_alt, Modifiers::alt(), "", "payload"),
            b"payload"
        );
    }
}

#[test]
fn other_right_click_actions_still_report_both_press_and_release() {
    for action in [
        TerminalRightClickAction::Menu,
        TerminalRightClickAction::None,
    ] {
        assert_eq!(
            right_click(action, false, Modifiers::default(), SGR_MOUSE, "payload"),
            b"\x1b[<2;3;1M\x1b[<2;3;1m"
        );
    }
}

#[test]
fn right_click_respects_bracketed_paste_empty_clipboard_and_multiline_review() {
    let plain = Modifiers::default();
    assert_eq!(
        right_click(PASTE, false, plain, "\x1b[?1002;1006;2004h", "payload"),
        b"\x1b[200~payload\x1b[201~"
    );
    assert_eq!(
        right_click(PASTE, false, plain, "\x1b[?1000h", "payload"),
        b"payload"
    );
    assert!(right_click(PASTE, false, plain, SGR_MOUSE, "").is_empty());
    assert!(right_click(PASTE, false, plain, SGR_MOUSE, "one\ntwo").is_empty());
}

struct RightClickHost {
    app: Entity<NyaTermApp>,
    session_id: String,
}

impl Render for RightClickHost {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        let session_id = self.session_id.clone();
        let canvas = self.app.update(cx, |app, cx| {
            app.terminal_canvas_for(session_id, cx).into_any_element()
        });
        // The workspace normally owns the release listener outside the canvas.
        let app = self.app.clone();
        gpui::div().size_full().flex().child(canvas).on_mouse_up(
            MouseButton::Right,
            move |event, _, cx| {
                app.update(cx, |app, cx| app.finish_terminal_mouse_report(event, cx));
            },
        )
    }
}

fn right_click(
    action: TerminalRightClickAction,
    require_alt: bool,
    modifiers: Modifiers,
    protocol: &str,
    clipboard: &str,
) -> Vec<u8> {
    let dir = TestConfigDir::new("nyaterm-terminal-right-click-paste");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    cx.update(nyaterm_ui::init_components);
    let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
    let manager = cx.update_entity(&app, |app, _| app.session.manager_handle());
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let info = manager
        .create_telnet_session(TelnetSessionConfig {
            host: "127.0.0.1".into(),
            port: listener.local_addr().unwrap().port(),
            raw_tcp: true,
            ..TelnetSessionConfig::default()
        })
        .unwrap();
    let (mut peer, _) = listener.accept().unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    cx.update_entity(&app, |app, _| {
        let metadata = app.session.metadata("s1").unwrap().clone();
        app.session.register_session_metadata(&info.id, metadata);
        app.session.select_active_session(&info.id);
        app.terminal.layout.surface_bounds = Some(Bounds {
            origin: Point::default(),
            size: Size {
                width: px(800.0),
                height: px(600.0),
            },
        });
        app.terminal
            .seed_session_view(info.id.clone(), format!("{protocol}prompt"), "UTF-8");
        assert_eq!(
            app.terminal_protocol_state_for_session(&info.id)
                .mouse_reporting,
            !protocol.is_empty()
        );
        let mut settings = app.settings.summary().clone();
        settings.interaction_terminal_right_click_action = action;
        settings.interaction_mouse_events_require_alt = require_alt;
        settings.terminal_show_multi_line_paste_dialog = true;
        app.settings.replace_summary(settings);
    });
    let (_, ref mut vcx) = cx.add_window_view({
        let app = app.clone();
        let session_id = info.id.clone();
        move |window, cx| {
            let host = cx.new(|_| RightClickHost { app, session_id });
            nyaterm_ui::nya_root(host, window, cx)
        }
    });
    let position = vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
        cx.write_clipboard(
            gpui::ClipboardKind::Standard,
            ClipboardItem::new_string(clipboard.into()),
        );
        let geometry = app
            .read(cx)
            .terminal_hit_test_geometry_for_session(Some(&info.id), cx)
            .unwrap();
        Point {
            x: geometry.bounds.origin.x
                + px(geometry.padding_left + geometry.gutter + 2.5 * geometry.cell_w),
            y: geometry.bounds.origin.y
                + px(geometry.padding_top + geometry.visual_y_offset + 0.5 * geometry.cell_h),
        }
    });
    vcx.simulate_mouse_down(position, MouseButton::Right, modifiers);
    // Release Alt before the mouse-up to cover the captured-release path.
    vcx.simulate_mouse_up(position, MouseButton::Right, gpui::Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(
        vcx.update(|_, cx| app.read(cx).terminal.selection.mouse_report_button),
        None
    );
    vcx.update(|_, cx| {
        app.update(cx, |app, _| {
            assert_eq!(
                app.terminal.paste.editor.is_some(),
                clipboard.contains('\n')
            );
            app.write_session_protocol_response(&info.id, b"CLICK")
                .unwrap();
        });
    });
    let mut received = Vec::new();
    let mut byte = [0u8; 1];
    while !received.ends_with(b"CLICK") {
        peer.read_exact(&mut byte)
            .unwrap_or_else(|error| panic!("session received no sentinel bytes: {error}"));
        received.push(byte[0]);
    }
    manager.close(&info.id).unwrap();
    received.truncate(received.len() - b"CLICK".len());
    received
}
