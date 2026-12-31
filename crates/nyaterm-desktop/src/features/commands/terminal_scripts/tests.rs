use std::{
    collections::VecDeque,
    io::Read,
    net::{TcpListener, TcpStream},
    sync::Arc,
    time::{Duration, Instant},
};

use futures::channel::oneshot;
use gpui::{AppContext, Entity, TestAppContext};
use nyaterm_automation_runtime::{
    host::{HostRequest, HostResponse, SendInput},
    runtime::RunControl,
};
use nyaterm_core::automation::{SessionHandle, stream::StreamId};
use nyaterm_transport::{SessionManager, TelnetSessionConfig};

use super::{ActiveRun, ScriptBindings, ScriptLease, ScriptRunView};
use crate::features::{
    NyaTermApp, terminal::terminal_runtime::StagedCommandInput,
    test_support::app_with_visible_local_session,
};
use crate::models::SessionLaunchConfig;
use crate::test_support::{TestAppCleanup, TestConfigDir};

struct Fixture {
    cx: TestAppContext,
    app: Entity<NyaTermApp>,
    ids: Vec<String>,
    peers: Vec<TcpStream>,
    manager: Arc<SessionManager>,
    _cleanup: TestAppCleanup,
    _root: TestConfigDir,
}

impl Fixture {
    fn new(count: usize) -> Self {
        let root = TestConfigDir::new("nyaterm-script-ownership");
        let mut cx = TestAppContext::single();
        let cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "fixture");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (manager, ids) = cx.update_entity(&app, |app, _| {
            let manager = app.session.manager_handle();
            let template = app.session.metadata("fixture").unwrap().clone();
            let mut ids = Vec::new();
            for _ in 0..count {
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
                let mut metadata = template.clone();
                metadata.launch_config = SessionLaunchConfig::Telnet(config);
                app.session.register_session_metadata(&info.id, metadata);
                app.terminal
                    .seed_session_view(info.id.clone(), String::new(), "UTF-8");
                ids.push(info.id);
            }
            app.session.select_active_session(&ids[0]);
            (manager, ids)
        });
        let peers = (0..count)
            .map(|_| {
                let (peer, _) = listener.accept().unwrap();
                peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                peer
            })
            .collect();
        Self {
            cx,
            app,
            ids,
            peers,
            manager,
            _cleanup: cleanup,
            _root: root,
        }
    }

    fn wire(&mut self, index: usize, expected: &[u8]) {
        self.cx.update_entity(&self.app, |app, _| {
            app.write_session_protocol_response(&self.ids[index], b"END")
                .unwrap();
        });
        let mut actual = vec![0; expected.len() + 3];
        self.peers[index].read_exact(&mut actual).unwrap();
        assert_eq!(actual, [expected, b"END"].concat());
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        for id in &self.ids {
            let _ = self.manager.close_detached(id);
        }
    }
}

fn install(app: &mut NyaTermApp, run: u64, ids: &[String]) -> (RunControl, Vec<SessionHandle>) {
    let control = RunControl::default();
    app.commands.scripts.active.insert(
        run,
        ActiveRun {
            bindings: ScriptBindings::default(),
            connections: Default::default(),
            control: control.clone(),
            access_stamp: app.credential_access_stamp(),
            worker: None,
            logs: std::sync::Arc::new(std::sync::Mutex::new(super::ScriptLogBuffer::new(
                std::time::Instant::now(),
            ))),
            deferred: VecDeque::new(),
            operations: Default::default(),
            deliveries: Default::default(),
        },
    );
    let mut view = ScriptRunView::new(
        run,
        "Fixture".into(),
        "fixture".into(),
        Arc::from(""),
        Instant::now(),
    );
    view.status = "running".into();
    app.commands.scripts.runs.push(view);
    let handles = ids
        .iter()
        .map(|id| {
            let handle = SessionHandle {
                id: id.clone(),
                instance: app.session.input_instance(id).unwrap(),
            };
            app.commands.scripts.owners.insert(
                id.clone(),
                ScriptLease {
                    run,
                    handle: handle.clone(),
                    stream: StreamId(run),
                    created: false,
                    delivery: None,
                },
            );
            handle
        })
        .collect();
    (control, handles)
}

#[test]
fn manual_input_cancels_every_session_in_its_root_before_writing_and_keeps_other_roots() {
    let mut fixture = Fixture::new(3);
    fixture.cx.update_entity(&fixture.app, |app, _| {
        let (first, _) = install(app, 1, &fixture.ids[..2]);
        let (second, _) = install(app, 2, &fixture.ids[2..]);
        app.write_session_input_recorded(&fixture.ids[0], b"manual\r")
            .unwrap();
        assert!(first.is_cancelled());
        assert!(!second.is_cancelled());
        assert!(!app.script_owns_terminal(&fixture.ids[0]));
        assert!(!app.script_owns_terminal(&fixture.ids[1]));
        assert!(app.script_owns_terminal(&fixture.ids[2]));
    });
    fixture.wire(0, b"manual\r");
    fixture.wire(1, b"");
    fixture.wire(2, b"");
}

#[test]
fn competing_automatic_writers_are_rejected_but_protocol_replies_keep_the_lease() {
    let mut fixture = Fixture::new(1);
    fixture.cx.update_entity(&fixture.app, |app, _| {
        let (control, _) = install(app, 1, &fixture.ids);
        let id = &fixture.ids[0];
        assert!(
            app.write_automated_terminal_input(id, b"mcp", None)
                .is_err()
        );
        let staged = app.commands.staged.begin(&fixture.ids);
        assert!(
            app.try_write_staged_quick_command_input(
                id,
                b"quick",
                staged,
                StagedCommandInput::Text
            )
            .is_err()
        );
        assert!(
            app.write_macro_sensitive_input(id, b"macro-secret-fixture", staged)
                .is_err()
        );
        app.write_session_protocol_response(id, b"\x1b[0n").unwrap();
        assert!(app.script_owns_terminal(id));
        assert!(!control.is_cancelled());
    });
    fixture.wire(0, b"\x1b[0n");
}

#[test]
fn pause_defers_a_queued_host_write_until_resume_and_rejects_replayed_operations() {
    let mut fixture = Fixture::new(1);
    let mut receiver = fixture.cx.update_entity(&fixture.app, |app, cx| {
        let (control, handles) = install(app, 1, &fixture.ids);
        control.pause();
        let (reply, receiver) = oneshot::channel();
        app.admit_script_request(
            1,
            0,
            1,
            HostRequest::Send {
                session: handles[0].clone(),
                input: SendInput::Text("only-once".into()),
                enter: true,
            },
            reply,
            cx,
        );
        receiver
    });
    assert!(receiver.try_recv().unwrap().is_none());
    fixture.wire(0, b"");
    fixture.cx.update_entity(&fixture.app, |app, cx| {
        app.commands.scripts.active[&1].control.resume();
        app.drain_script_deliveries(1, cx);
        let handle = app.commands.scripts.owners[&fixture.ids[0]].handle.clone();
        let (reply, mut replay) = oneshot::channel();
        app.admit_script_request(
            1,
            0,
            1,
            HostRequest::Send {
                session: handle,
                input: SendInput::Text("replay".into()),
                enter: false,
            },
            reply,
            cx,
        );
        assert!(replay.try_recv().unwrap().unwrap().is_err());
    });
    assert!(matches!(
        receiver.try_recv().unwrap(),
        Some(Ok(HostResponse::Unit))
    ));
    fixture.wire(0, b"only-once\r");
}

#[test]
fn a_secret_resolved_before_pause_is_not_sent_after_credentials_change() {
    let mut fixture = Fixture::new(1);
    let mut receiver = fixture.cx.update_entity(&fixture.app, |app, _| {
        app.security.complete_unlock();
        let (control, handles) = install(app, 1, &fixture.ids);
        control.pause();
        let (reply, receiver) = oneshot::channel();
        app.deliver_script_payload(
            1,
            handles[0].clone(),
            b"secret-fixture".to_vec().into(),
            true,
            reply,
            Instant::now(),
        );
        receiver
    });
    assert!(receiver.try_recv().unwrap().is_none());
    fixture.wire(0, b"");
    fixture.cx.update_entity(&fixture.app, |app, cx| {
        let active = app.commands.scripts.active.get_mut(&1).unwrap();
        active.access_stamp.0 = active.access_stamp.0.wrapping_add(1);
        active.control.resume();
        app.drain_script_deliveries(1, cx);
    });
    assert!(receiver.try_recv().unwrap().unwrap().is_err());
    fixture.wire(0, b"");
}

#[test]
fn stale_instance_rejects_host_input_without_cancelling_a_new_instance() {
    let mut fixture = Fixture::new(1);
    fixture.cx.update_entity(&fixture.app, |app, cx| {
        let (control, mut handles) = install(app, 1, &fixture.ids);
        handles[0].instance += 1;
        let (reply, mut receiver) = oneshot::channel();
        app.dispatch_script_request(
            1,
            HostRequest::Send {
                session: handles.remove(0),
                input: SendInput::Text("stale".into()),
                enter: false,
            },
            reply,
            cx,
        );
        assert!(receiver.try_recv().unwrap().unwrap().is_err());
        assert!(!control.is_cancelled());
    });
    fixture.wire(0, b"");
}

#[test]
fn cancelled_child_requests_and_resolved_payloads_do_not_write_or_cancel_the_root() {
    let mut fixture = Fixture::new(1);
    fixture.cx.update_entity(&fixture.app, |app, cx| {
        let (control, handles) = install(app, 1, &fixture.ids);
        control.pause();
        let (reply, receiver) = oneshot::channel();
        app.admit_script_request(
            1,
            8,
            1,
            HostRequest::Send {
                session: handles[0].clone(),
                input: SendInput::Text("cancelled-request".into()),
                enter: true,
            },
            reply,
            cx,
        );
        drop(receiver);
        let (reply, receiver) = oneshot::channel();
        app.deliver_script_payload(
            1,
            handles[0].clone(),
            b"cancelled-payload".to_vec().into(),
            false,
            reply,
            Instant::now(),
        );
        drop(receiver);
        control.resume();
        app.drain_script_deliveries(1, cx);
        assert!(!control.is_cancelled());
        assert!(app.script_owns_terminal(&fixture.ids[0]));
        assert!(app.commands.scripts.active[&1].deferred.is_empty());
    });
    fixture.wire(0, b"");
}

#[test]
fn completed_task_history_is_bounded_and_evicted_tasks_do_not_reappear() {
    let mut fixture = Fixture::new(1);
    fixture.cx.update_entity(&fixture.app, |app, _| {
        install(app, 1, &fixture.ids);
        let view = &mut app.commands.scripts.runs[0];
        view.task_projection(0).unwrap().status = "running".into();
        view.task_projection(1).unwrap().status = "waiting".into();
        for id in 2..1024 {
            view.task_projection(id).unwrap().status = "succeeded".into();
            view.trim_completed_tasks();
        }
        assert_eq!(view.tasks.len(), 258);
        assert_eq!(view.tasks[&1].status, "waiting");
        assert!(view.task_projection(2).is_none());
        assert!(view.task_projection(0).is_some());
        for id in 1024..2048 {
            view.task_projection(id);
        }
        assert!(view.tasks.len() <= 289);
        assert!(view.tasks.contains_key(&0));
    });
}

#[test]
fn batch_keeps_the_connection_snapshot_when_a_queued_target_is_edited() {
    let mut fixture = Fixture::new(1);
    fixture.cx.update_entity(&fixture.app, |app, cx| {
        let mut connection: nyaterm_core::SavedConnection = serde_json::from_value(serde_json::json!({
            "id": "saved", "name": "Before", "type": "telnet", "host": "before.example", "port": 23
        })).unwrap();
        app.connection_state.replace_loaded(vec![connection.clone()], vec![]);
        let document = nyaterm_core::terminal_macro::TerminalMacro::new_script("batch".into(), "Batch".into(), "sleep(60000);".into());
        let target = super::ScriptTarget::Saved { connection_id: "saved".into() };
        app.queue_script_batch(
            document,
            ScriptBindings::default(),
            vec![target.clone(), target],
            "target".into(),
            1,
            cx,
        );
        connection.name = "After".into();
        if let nyaterm_core::ConnectionType::Telnet { host, .. } = &mut connection.config {
            *host = "after.example".into();
        }
        app.connection_state.update_connection(connection);
        let queued = app.commands.scripts.ui.batch.as_ref().unwrap();
        assert_eq!(queued.schedule.queued().len(), 1);
        let frozen = &queued.connections;
        assert!(std::sync::Arc::ptr_eq(frozen, &app.commands.scripts.active[&1].connections));
        assert_eq!(frozen["saved"].name, "Before");
        assert!(matches!(&frozen["saved"].config, nyaterm_core::ConnectionType::Telnet { host, .. } if host == "before.example"));
        assert!(app.commands.scripts.runs[0].target_label.contains("Before"));
        app.pause_terminal_script(1, true, cx);
        assert!(app.commands.scripts.runs[0].paused);
        assert!(app.commands.scripts.active[&1].control.is_paused());
        app.stop_terminal_script(1, cx);
        assert!(app.commands.scripts.runs[1].target_label.contains("Before"));
        assert_eq!(app.commands.scripts.active[&2].connections["saved"].name, "Before");
        app.stop_all_terminal_scripts(cx);
    });
}

#[test]
fn explicit_control_keys_use_terminal_encoding_and_keep_script_ownership() {
    let mut fixture = Fixture::new(1);
    fixture.cx.update_entity(&fixture.app, |app, cx| {
        let (control, handles) = install(app, 1, &fixture.ids);
        for key in ["ctrl+c", "ctrl+d"] {
            let (reply, mut receiver) = oneshot::channel();
            app.dispatch_script_request(
                1,
                HostRequest::SendKey {
                    session: handles[0].clone(),
                    key: key.into(),
                },
                reply,
                cx,
            );
            assert!(matches!(
                receiver.try_recv().unwrap(),
                Some(Ok(HostResponse::Unit))
            ));
        }
        assert!(!control.is_cancelled());
        assert!(app.script_owns_terminal(&fixture.ids[0]));
    });
    fixture.wire(0, b"\x03\x04");
}

#[test]
fn pause_during_compile_survives_worker_start_and_completion_releases_an_attached_session() {
    let mut fixture = Fixture::new(1);
    let run = fixture.cx.update_entity(&fixture.app, |app, cx| {
        let id = &fixture.ids[0];
        let metadata = app.session.metadata(id).unwrap().clone();
        app.register_session_for_start(id, metadata, None, None);
        let mut bindings = ScriptBindings::default();
        bindings.targets.insert(
            "target".into(),
            super::ScriptTarget::Existing {
                session_id: id.clone(),
                instance: app.session.input_instance(id).unwrap(),
            },
        );
        let source = r#"let s = attach("target"); sendln(s, "from-script");"#;
        let run = app
            .run_terminal_script(
                nyaterm_core::terminal_macro::TerminalMacro::new_script(
                    "script".into(),
                    "Pause fixture".into(),
                    source.into(),
                ),
                bindings,
                cx,
            )
            .unwrap();
        app.pause_terminal_script(run, true, cx);
        run
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        fixture.cx.run_until_parked();
        let started = fixture.cx.update_entity(&fixture.app, |app, _| {
            assert!(app.commands.scripts.runs[0].paused);
            app.commands.scripts.active[&run].worker.is_some()
        });
        if started {
            break;
        }
        assert!(Instant::now() < deadline, "worker did not start");
        std::thread::sleep(Duration::from_millis(2));
    }
    fixture.wire(0, b"");
    fixture.cx.update_entity(&fixture.app, |app, cx| {
        app.pause_terminal_script(run, false, cx)
    });
    loop {
        fixture.cx.advance_clock(Duration::from_millis(25));
        fixture.cx.run_until_parked();
        let finished = fixture.cx.update_entity(&fixture.app, |app, cx| {
            app.drain_session_events(cx);
            app.drain_terminal_frame_events(cx);
            app.commands.scripts.runs[0].finished
        });
        if finished {
            break;
        }
        assert!(Instant::now() < deadline, "script did not finish");
        std::thread::sleep(Duration::from_millis(2));
    }
    fixture.cx.update_entity(&fixture.app, |app, _| {
        assert_eq!(app.commands.scripts.runs[0].status, "succeeded");
        assert!(!app.script_owns_terminal(&fixture.ids[0]));
        assert!(app.session.input_instance(&fixture.ids[0]).is_some());
    });
    fixture.wire(0, b"from-script\r");
}

#[test]
fn manual_takeover_drains_logs_even_when_the_ui_wake_has_not_arrived() {
    let dir = TestConfigDir::new("nyaterm-script-log-cancel");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, dir.path(), "target");
    cx.update_entity(&app, |app, _| {
        install(app, 1, &["target".into()]);
        let buffer = app.commands.scripts.active[&1].logs.clone();
        buffer.lock().unwrap().push(
            7,
            nyaterm_automation_runtime::syntax::SourceLocation {
                line: 14,
                column: 3,
            },
            "accepted before stop".into(),
            false,
        );
        app.cancel_script_for_manual_input("target");
        buffer.lock().unwrap().push(
            7,
            nyaterm_automation_runtime::syntax::SourceLocation {
                line: 15,
                column: 1,
            },
            "after stop".into(),
            false,
        );
        let run = &app.commands.scripts.runs[0];
        assert_eq!(run.status, "cancelled");
        assert_eq!(run.plain_log(), "accepted before stop");
        assert_eq!(run.logs[0].task, Some(7));
        assert_eq!(run.logs[0].location.unwrap().line, 14);
        assert_eq!(buffer.lock().unwrap().drain().count(), 0);
    });
}

#[test]
fn late_cancellation_does_not_replace_a_finished_run_result() {
    let dir = TestConfigDir::new("nyaterm-script-log-final-status");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, dir.path(), "target");
    cx.update_entity(&app, |app, cx| {
        install(app, 1, &["target".into()]);
        app.end_script_run_inner(1, "cancelled");
        app.commands.scripts.runs[0].finish("failed");
        app.stop_terminal_script(1, cx);
        assert_eq!(app.commands.scripts.runs[0].status, "failed");
    });
}

#[test]
fn session_failure_preserves_its_kind_and_drains_logs_before_the_error() {
    let dir = TestConfigDir::new("nyaterm-script-log-session-error");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, dir.path(), "target");
    cx.update_entity(&app, |app, cx| {
        install(app, 1, &["target".into()]);
        app.commands.scripts.active[&1].logs.lock().unwrap().push(
            3,
            nyaterm_automation_runtime::syntax::SourceLocation { line: 7, column: 1 },
            "before disconnect".into(),
            false,
        );
        app.fail_scripts_for_session(
            "target",
            nyaterm_automation_runtime::host::ErrorKind::Disconnected,
            "Disconnected",
            cx,
        );
        let run = &app.commands.scripts.runs[0];
        assert_eq!(run.status, "failed");
        assert_eq!(
            run.error.as_ref().unwrap().kind,
            nyaterm_automation_runtime::host::ErrorKind::Disconnected
        );
        assert_eq!(run.logs[0].message.as_ref(), "before disconnect");
        assert_eq!(run.logs[0].sequence, 1);
        assert_eq!(run.logs[1].sequence, 2);
        assert!(run.logs[1].matches_task(Some(99)));
    });
}
