use super::{NoteTerminalTarget, compact_target_name, distinguish_target_labels};
use crate::features::NyaTermApp;
use crate::features::test_support::app_with_visible_local_session;
use crate::models::{
    SessionLaunchConfig, WorkspacePaneNode, WorkspaceSplitDirection, WorkspaceTabId,
};
use crate::test_support::{TestAppCleanup, TestConfigDir};
use gpui::{Entity, TestAppContext};
use nyaterm_core::terminal::editing::EditPhase;
use nyaterm_transport::{SessionManager, TelnetSessionConfig};
use std::io::Read;
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

#[test]
fn note_target_labels_stay_compact_and_distinct_without_exposing_session_ids() {
    let name = "生产服务器".repeat(10);
    let mut targets = vec![
        NoteTerminalTarget {
            session_id: "first-full-session-id".into(),
            instance: 7,
            label: compact_target_name(&name),
            details: name.clone(),
        },
        NoteTerminalTarget {
            session_id: "second-full-session-id".into(),
            instance: 8,
            label: compact_target_name(&name),
            details: name,
        },
        NoteTerminalTarget {
            session_id: "third-full-session-id".into(),
            instance: 9,
            label: compact_target_name("172.16.0.100"),
            details: "root@172.16.0.100:22".into(),
        },
    ];
    distinguish_target_labels(&mut targets);
    assert_ne!(targets[0].label, targets[1].label);
    assert!(targets[0].label.ends_with(" · #7"));
    assert!(targets[1].label.ends_with(" · #8"));
    assert_eq!(targets[2].label, "172.16.0.100");
    for target in targets {
        assert!(!target.label.contains(&target.session_id));
        assert!(target.label.chars().count() <= 30);
    }
}

struct Fixture {
    cx: TestAppContext,
    app: Entity<NyaTermApp>,
    manager: Arc<SessionManager>,
    target: NoteTerminalTarget,
    peer: TcpStream,
    _cleanup: TestAppCleanup,
    _dir: TestConfigDir,
}
impl Fixture {
    fn new() -> Self {
        let dir = TestConfigDir::new("nyaterm-note-run-input");
        let mut cx = TestAppContext::single();
        let cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "fixture");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let (manager, target) = app.update(&mut cx, |app, _| {
            let config = TelnetSessionConfig {
                host: "127.0.0.1".into(),
                port: listener.local_addr().unwrap().port(),
                raw_tcp: true,
                ..Default::default()
            };
            let manager = app.session.manager_handle();
            let info = manager.create_telnet_session(config.clone()).unwrap();
            let mut metadata = app.session.metadata("fixture").unwrap().clone();
            // Use a raw wire peer to inspect bytes, with an ordinary Telnet
            // shell projection so it remains eligible in the target selector.
            metadata.launch_config = SessionLaunchConfig::Telnet(TelnetSessionConfig {
                raw_tcp: false,
                ..config
            });
            app.session.register_session_metadata(&info.id, metadata);
            app.terminal
                .seed_session_view(info.id.clone(), String::new(), "UTF-8");
            let target = NoteTerminalTarget {
                instance: app.session.input_instance(&info.id).unwrap(),
                session_id: info.id,
                label: "test".into(),
                details: "test connection".into(),
            };
            (manager, target)
        });
        let (peer, _) = listener.accept().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        Self {
            cx,
            app,
            manager,
            target,
            peer,
            _cleanup: cleanup,
            _dir: dir,
        }
    }
    fn send(&mut self, text: &str, execute: bool) -> Result<(), String> {
        self.app.update(&mut self.cx, |app, cx| {
            app.send_note_terminal_input(&self.target, text, execute, cx)
        })
    }
    fn quiet(&mut self) {
        self.peer
            .set_read_timeout(Some(Duration::from_millis(30)))
            .unwrap();
        let mut byte = [0];
        assert!(self.peer.read(&mut byte).is_err());
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.manager.close(&self.target.session_id);
    }
}

#[test]
fn note_target_list_includes_secondary_pane_and_sends_to_that_exact_session() {
    let mut f = Fixture::new();
    f.app.update(&mut f.cx, |app, _| {
        app.shell.insert_workspace_pane_root(
            "fixture".into(),
            WorkspacePaneNode::Split {
                id: "note-test-split".into(),
                direction: WorkspaceSplitDirection::Horizontal,
                ratio_percent: 50,
                first: Box::new(WorkspacePaneNode::leaf("fixture")),
                second: Box::new(WorkspacePaneNode::leaf(&f.target.session_id)),
            },
        );
        assert!(app.is_secondary_pane_session(&f.target.session_id));
        let targets = app.note_terminal_targets();
        let target = targets
            .iter()
            .find(|target| target.session_id == f.target.session_id)
            .expect("secondary terminal pane must be selectable");
        assert_eq!(target.instance, f.target.instance);
        assert!(app.note_target_live(target));
    });
    f.send("echo pane", true).unwrap();
    let mut bytes = [0; 10];
    f.peer.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"echo pane\r");
    f.app.update(&mut f.cx, |app, _| {
        app.shell.hide_workspace_session(&f.target.session_id);
        assert!(
            app.note_terminal_targets()
                .iter()
                .all(|target| target.session_id != f.target.session_id)
        );
        assert!(!app.note_target_live(&f.target));
    });
}

#[test]
fn note_run_sends_to_explicit_inactive_terminal_while_note_tab_is_active() {
    let mut f = Fixture::new();
    f.app.update(&mut f.cx, |app, _| {
        app.ensure_terminal_windows_root();
        let key = WorkspaceTabId::Note("note".into()).layout_key();
        let mut tree = app.shell.terminal_window_tree().unwrap();
        let group = tree.first_leaf_id();
        tree.ensure_tab(&key, group.as_deref());
        app.shell.restore_terminal_window_tree(Some(tree));
        app.shell.workspace.focused_group = app.shell.sync_terminal_windows_active_tab(&key);
    });
    f.send("echo note", true).unwrap();
    let mut bytes = [0; 10];
    f.peer.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"echo note\r");
    f.app.read_with(&f.cx, |app, _| {
        assert_eq!(app.session.active_id(), Some("fixture"))
    });
}

#[test]
fn changed_output_allows_note_input_but_replaced_session_rejects_it() {
    let mut f = Fixture::new();
    f.app.update(&mut f.cx, |app, _| {
        app.terminal
            .view
            .views
            .get_mut(&f.target.session_id)
            .unwrap()
            .screen_revision += 1;
    });
    f.send("echo fresh", true).unwrap();
    let mut bytes = [0; 11];
    f.peer.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"echo fresh\r");
    f.app.update(&mut f.cx, |app, _| {
        let metadata = app.session.metadata(&f.target.session_id).unwrap().clone();
        app.session
            .register_session_metadata(&f.target.session_id, metadata);
    });
    assert!(f.send("echo stale", true).is_err());
    f.quiet();
}

#[test]
fn multiline_insertion_without_bracketed_paste_and_control_characters_are_rejected() {
    let mut f = Fixture::new();
    assert!(f.send("echo first\necho second", false).is_err());
    assert!(f.send("echo\x1b[201~", true).is_err());
    f.quiet();
}

#[test]
fn note_input_sends_despite_running_commands_pending_input_or_alternate_screen() {
    let mut f = Fixture::new();
    for (running, input, phase, alternate) in [
        (true, "", EditPhase::Uncertain, false),
        (false, "existing input", EditPhase::Uncertain, false),
        (false, "", EditPhase::Pending, false),
        (false, "", EditPhase::Uncertain, true),
    ] {
        f.app.update(&mut f.cx, |app, _| {
            let state = app
                .terminal
                .editing
                .sessions
                .entry(f.target.session_id.clone())
                .or_default();
            state.command_running = running;
            state.model.input.value = input.into();
            state.model.phase = phase;
            app.terminal
                .view
                .views
                .get_mut(&f.target.session_id)
                .unwrap()
                .protocol_state
                .alternate_screen = alternate;
            assert!(app.note_terminal_input(&f.target).is_ok());
        });
        f.send("echo note", true).unwrap();
        let mut bytes = [0; 10];
        f.peer.read_exact(&mut bytes).unwrap();
        assert_eq!(&bytes, b"echo note\r");
    }
}

#[test]
fn single_line_insertion_does_not_require_a_confirmed_empty_prompt() {
    let mut f = Fixture::new();
    f.send("echo note", false).unwrap();
    let mut bytes = [0; 9];
    f.peer.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"echo note");
    f.quiet();
}

#[test]
fn note_input_never_broadcasts_to_other_connected_sessions() {
    let mut f = Fixture::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let peer_id = f.app.update(&mut f.cx, |app, _| {
        let config = TelnetSessionConfig {
            host: "127.0.0.1".into(),
            port: listener.local_addr().unwrap().port(),
            raw_tcp: true,
            ..Default::default()
        };
        let info = app
            .session
            .manager_handle()
            .create_telnet_session(config.clone())
            .unwrap();
        let mut metadata = app.session.metadata("fixture").unwrap().clone();
        metadata.launch_config = SessionLaunchConfig::Telnet(config);
        app.session.register_session_metadata(&info.id, metadata);
        app.sync_input.toggle_broadcast_to_all();
        info.id
    });
    let (mut other, _) = listener.accept().unwrap();
    f.send("echo note", true).unwrap();
    let mut bytes = [0; 10];
    f.peer.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"echo note\r");
    other
        .set_read_timeout(Some(Duration::from_millis(30)))
        .unwrap();
    assert!(other.read(&mut bytes).is_err());
    let _ = f.manager.close(&peer_id);
}

#[test]
fn safe_multiline_note_insertion_uses_bracketed_paste_without_submitting() {
    let mut f = Fixture::new();
    let id = f.target.session_id.clone();
    f.target.instance = f.app.update(&mut f.cx, |app, cx| {
        let mut metadata = app.session.metadata(&id).unwrap().clone();
        metadata.launch_config = app
            .session
            .metadata("fixture")
            .unwrap()
            .launch_config
            .clone();
        app.session.register_session_metadata(&id, metadata);
        app.session.select_active_session(&id);
        app.terminal.activate_shell_editing_session(&id);
        app.terminal
            .seed_session_view(id.clone(), "$ \x1b]133;B\x07".into(), "UTF-8");
        let view = app.terminal.view.views.get_mut(&id).unwrap();
        view.protocol_state.bracketed_paste = true;
        view.frame_snapshot = Some(Arc::new(view.screen.viewport_snapshot(0)));
        app.reconcile_shell_editing(&id, cx);
        app.session.input_instance(&id).unwrap()
    });
    f.send("echo one\necho two\n", false).unwrap();
    // The existing paste pipeline normalizes line endings inside the bracket.
    let expected = b"\x1b[200~echo one\recho two\r\x1b[201~";
    let mut bytes = vec![0; expected.len()];
    f.peer.read_exact(&mut bytes).unwrap();
    assert_eq!(bytes, expected);
    f.app.read_with(&f.cx, |app, _| {
        assert_eq!(
            app.terminal
                .editing
                .sessions
                .get(&id)
                .unwrap()
                .model
                .input
                .value,
            "echo one\necho two\n"
        );
        assert!(app.note_terminal_input(&f.target).is_ok());
    });
    f.quiet();
}
