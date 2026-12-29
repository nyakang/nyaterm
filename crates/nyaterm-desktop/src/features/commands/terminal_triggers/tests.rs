use std::io::Read;
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{AppContext, Entity, TestAppContext};
use nyaterm_core::terminal_macro::trigger::{
    TriggerAction, TriggerDocument, TriggerKey, TriggerScope,
};
use nyaterm_core::terminal_macro::{MacroCatalog, TerminalMacro};
use nyaterm_transport::{SessionManager, TelnetSessionConfig};

use crate::features::NyaTermApp;
use crate::features::commands::terminal_triggers::{
    TRIGGER_LOOP_MAX_FIRES, TriggerActivityOutcome,
};
use crate::features::test_support::app_with_visible_local_session;
use crate::models::SessionLaunchConfig;
use crate::test_support::{TestAppCleanup, TestConfigDir};

struct TriggerFixture {
    cx: TestAppContext,
    app: Entity<NyaTermApp>,
    session_id: String,
    peer: TcpStream,
    _manager: Arc<SessionManager>,
    _cleanup: TestAppCleanup,
    _root: TestConfigDir,
}

impl TriggerFixture {
    fn new(connection_id: Option<&str>) -> Self {
        let root = TestConfigDir::new("nyaterm-terminal-triggers");
        let mut cx = TestAppContext::single();
        let cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "fixture");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (manager, session_id) = cx.update_entity(&app, |app, _| {
            let manager = app.session.manager_handle();
            let template = app.session.metadata("fixture").unwrap().clone();
            let config = TelnetSessionConfig {
                host: "127.0.0.1".into(),
                port,
                raw_tcp: true,
                send_naws: false,
                send_sga: false,
                enter_mode: nyaterm_transport::TelnetEnterMode::Cr,
                ..Default::default()
            };
            let info = manager.create_telnet_session(config.clone()).unwrap();
            let mut metadata = template;
            metadata.launch_config = SessionLaunchConfig::Telnet(config);
            metadata.source_connection_id = connection_id.map(ToOwned::to_owned);
            app.register_session_for_start(&info.id, metadata, None, None);
            (manager, info.id)
        });
        let (peer, _) = listener.accept().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        Self {
            cx,
            app,
            session_id,
            peer,
            _manager: manager,
            _cleanup: cleanup,
            _root: root,
        }
    }

    fn read_exact(&mut self, len: usize) -> Vec<u8> {
        let mut buf = vec![0u8; len];
        self.peer.read_exact(&mut buf).unwrap();
        buf
    }

    fn current_generation(&mut self) -> u64 {
        let sid = self.session_id.clone();
        self.cx.read_entity(&self.app, |app, _| {
            app.commands
                .triggers
                .sessions
                .get(&sid)
                .map(|state| state.generation)
                .unwrap_or(0)
        })
    }
}

#[test]
fn trigger_scope_filters_global_vs_connection_and_sends_key_or_escaped_text() {
    let mut fixture = TriggerFixture::new(Some("conn-router"));
    let mut pager = TriggerDocument::new(
        "--More--".into(),
        TriggerAction::SendKey {
            key: TriggerKey::Space,
        },
    );
    pager.cooldown_ms = 0;

    let mut confirm = TriggerDocument::new(
        "Continue?".into(),
        TriggerAction::SendText {
            text: r"yes\t1".into(),
            append_enter: true,
            interpret_escapes: true,
        },
    );
    confirm.scope = TriggerScope::Connections {
        connection_ids: vec!["conn-router".into()],
    };
    confirm.cooldown_ms = 0;

    let mut other_conn = TriggerDocument::new(
        "Other".into(),
        TriggerAction::SendText {
            text: "nope".into(),
            append_enter: false,
            interpret_escapes: false,
        },
    );
    other_conn.scope = TriggerScope::Connections {
        connection_ids: vec!["conn-other".into()],
    };

    let catalog = MacroCatalog {
        macros: vec![
            TerminalMacro::new_trigger("pager".into(), "Pager".into(), pager),
            TerminalMacro::new_trigger("confirm".into(), "Confirm".into(), confirm),
            TerminalMacro::new_trigger("other".into(), "Other".into(), other_conn),
        ],
        ..Default::default()
    };

    let sid = fixture.session_id.clone();
    fixture.cx.update_entity(&fixture.app, |app, _| {
        app.replace_terminal_macro_catalog(catalog);
        let summary = app.session_triggers_summary(&sid);
        assert_eq!(summary.active_rules, 2);
        assert!(!summary.muted);
        assert!(!summary.tripped);
    });

    let generation = fixture.current_generation();
    let now = Instant::now();
    fixture.cx.update_entity(&fixture.app, |app, cx| {
        app.handle_trigger_matched_at(sid.clone(), generation, "pager".into(), now, cx);
        app.handle_trigger_matched_at(sid.clone(), generation, "confirm".into(), now, cx);
        app.handle_trigger_matched_at(sid.clone(), generation, "other".into(), now, cx);
    });
    assert_eq!(fixture.read_exact(7), b" yes\t1\r");
}

#[test]
fn trigger_enforces_cooldown_one_shot_mute_and_loop_circuit_breaker() {
    let mut fixture = TriggerFixture::new(None);
    let mut one_shot = TriggerDocument::new(
        "Proceed?".into(),
        TriggerAction::SendText {
            text: "y".into(),
            append_enter: true,
            interpret_escapes: false,
        },
    );
    one_shot.one_shot = true;
    one_shot.cooldown_ms = 0;

    let mut fast = TriggerDocument::new(
        "tick".into(),
        TriggerAction::SendText {
            text: ".".into(),
            append_enter: false,
            interpret_escapes: false,
        },
    );
    fast.cooldown_ms = 500;

    let mut flood = TriggerDocument::new(
        "flood".into(),
        TriggerAction::SendText {
            text: "x".into(),
            append_enter: false,
            interpret_escapes: false,
        },
    );
    flood.cooldown_ms = 0;

    let catalog = MacroCatalog {
        macros: vec![
            TerminalMacro::new_trigger("once".into(), "Once".into(), one_shot),
            TerminalMacro::new_trigger("cool".into(), "Cool".into(), fast),
            TerminalMacro::new_trigger("flood".into(), "Flood".into(), flood),
        ],
        ..Default::default()
    };

    let sid = fixture.session_id.clone();
    fixture.cx.update_entity(&fixture.app, |app, _| {
        app.replace_terminal_macro_catalog(catalog);
    });

    // One-shot fires once and bumps generation so stale events are ignored.
    let generation = fixture.current_generation();
    let t0 = Instant::now();
    fixture.cx.update_entity(&fixture.app, |app, cx| {
        app.handle_trigger_matched_at(sid.clone(), generation, "once".into(), t0, cx);
    });
    assert_eq!(fixture.read_exact(2), b"y\r");
    let gen_after_once = fixture.current_generation();
    assert_ne!(generation, gen_after_once);
    fixture.cx.update_entity(&fixture.app, |app, cx| {
        app.handle_trigger_matched_at(sid.clone(), gen_after_once, "once".into(), t0, cx);
    });

    // Cooldown suppresses a second match within 500ms and allows after 600ms.
    fixture.cx.update_entity(&fixture.app, |app, cx| {
        app.handle_trigger_matched_at(sid.clone(), gen_after_once, "cool".into(), t0, cx);
        app.handle_trigger_matched_at(
            sid.clone(),
            gen_after_once,
            "cool".into(),
            t0 + Duration::from_millis(100),
            cx,
        );
        app.handle_trigger_matched_at(
            sid.clone(),
            gen_after_once,
            "cool".into(),
            t0 + Duration::from_millis(600),
            cx,
        );
    });
    assert_eq!(fixture.read_exact(2), b"..");

    // Muting blocks all deliveries until unmuted.
    fixture.cx.update_entity(&fixture.app, |app, cx| {
        app.toggle_session_triggers_muted(&sid, cx);
        assert!(app.session_triggers_summary(&sid).muted);
    });
    let gen_muted = fixture.current_generation();
    fixture.cx.update_entity(&fixture.app, |app, cx| {
        app.handle_trigger_matched_at(
            sid.clone(),
            gen_muted,
            "flood".into(),
            t0 + Duration::from_secs(10),
            cx,
        );
        app.toggle_session_triggers_muted(&sid, cx);
        assert!(!app.session_triggers_summary(&sid).muted);
    });

    // Firing TRIGGER_LOOP_MAX_FIRES + 1 times inside the 5s window trips circuit breaker.
    let gen_live = fixture.current_generation();
    let t_flood = t0 + Duration::from_secs(20);
    fixture.cx.update_entity(&fixture.app, |app, cx| {
        for i in 0..=TRIGGER_LOOP_MAX_FIRES {
            app.handle_trigger_matched_at(
                sid.clone(),
                gen_live,
                "flood".into(),
                t_flood + Duration::from_millis(i as u64),
                cx,
            );
        }
        assert!(app.session_triggers_summary(&sid).tripped);
        assert!(
            app.commands
                .triggers
                .events
                .back()
                .is_some_and(|entry| entry.outcome == TriggerActivityOutcome::Tripped)
        );
        app.reset_session_triggers_trip(&sid, cx);
        assert!(!app.session_triggers_summary(&sid).tripped);
    });
    assert_eq!(
        fixture.read_exact(TRIGGER_LOOP_MAX_FIRES),
        vec![b'x'; TRIGGER_LOOP_MAX_FIRES]
    );
}
