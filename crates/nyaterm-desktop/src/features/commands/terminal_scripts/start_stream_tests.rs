use std::{
    collections::VecDeque,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::Arc,
    time::{Duration, Instant},
};

use futures::{FutureExt, StreamExt, channel::oneshot};
use gpui::{AppContext, Entity, TestAppContext};
use nyaterm_automation_runtime::{
    host::{AutomationError, HostRequest, HostResponse, SendInput, SessionConnection},
    runtime::RunControl,
};
use nyaterm_core::{
    SavedConnection,
    automation::{
        SessionHandle,
        stream::{OutputStreamEvent, StreamId},
    },
};
use nyaterm_transport::{SessionEvent, SessionManager, TelnetSessionConfig};

use super::{ActiveRun, PendingKind, PendingSession, ScriptBindings, ScriptLease, ScriptTarget};
use crate::features::{
    NyaTermApp,
    test_support::{app_with_visible_local_session, session_focus_test_window},
};
use crate::models::SessionLaunchConfig;
use crate::test_support::{TestAppCleanup, TestConfigDir};

type Reply = oneshot::Receiver<Result<HostResponse, AutomationError>>;

struct Fixture {
    cx: TestAppContext,
    app: Entity<NyaTermApp>,
    manager: Arc<SessionManager>,
    _cleanup: TestAppCleanup,
    _root: TestConfigDir,
}

impl Fixture {
    fn new() -> Self {
        let root = TestConfigDir::new("nyaterm-script-stream");
        let mut cx = TestAppContext::single();
        let cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "fixture");
        let manager = cx.update_entity(&app, |app, _| {
            app.terminal.ensure_script_output("fixture", "UTF-8", 1000);
            app.commands.scripts.active.insert(
                1,
                ActiveRun {
                    bindings: ScriptBindings::default(),
                    connections: Default::default(),
                    control: RunControl::default(),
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
            app.session.manager_handle()
        });
        Self {
            cx,
            app,
            manager,
            _cleanup: cleanup,
            _root: root,
        }
    }

    fn pump(&mut self) {
        self.cx.run_until_parked();
        self.cx.update_entity(&self.app, |app, cx| {
            app.drain_session_events(cx);
            app.drain_terminal_frame_events(cx);
        });
        self.cx.run_until_parked();
    }

    fn until(&mut self, mut ready: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.pump();
            if ready(self) {
                break;
            }
            assert!(Instant::now() < deadline, "script stream fixture timed out");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn response(&mut self, mut receiver: Reply) -> HostResponse {
        let mut response = None;
        self.until(|_| {
            response = receiver.try_recv().unwrap();
            response.is_some()
        });
        response.unwrap().unwrap()
    }

    fn text(&mut self, connection: &mut SessionConnection, expected: &str) -> String {
        let mut text = String::new();
        self.until(|_| {
            while let Some(Some(event)) = connection.output.next().now_or_never() {
                match event {
                    OutputStreamEvent::Ready { cursor, .. } => assert_eq!(cursor, 0),
                    OutputStreamEvent::Data {
                        start, text: chunk, ..
                    } => {
                        assert_eq!(start, text.len() as u64);
                        text.push_str(&chunk);
                    }
                    OutputStreamEvent::End { reason, .. } => panic!("stream ended: {reason:?}"),
                }
            }
            text.len() >= expected.len()
        });
        text
    }

    fn existing_telnet(&mut self) -> (String, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let config = TelnetSessionConfig {
            host: "127.0.0.1".into(),
            port: listener.local_addr().unwrap().port(),
            username: "saved-user".into(),
            send_naws: false,
            send_sga: false,
            enter_mode: nyaterm_transport::TelnetEnterMode::Cr,
            ..Default::default()
        };
        let info = self.manager.create_telnet_session(config.clone()).unwrap();
        let (peer, _) = listener.accept().unwrap();
        peer.set_read_timeout(Some(Duration::from_millis(150)))
            .unwrap();
        self.cx.update_entity(&self.app, |app, _| {
            let mut metadata = app.session.metadata("fixture").unwrap().clone();
            metadata.launch_config = SessionLaunchConfig::Telnet(config);
            app.register_session_for_start(&info.id, metadata, None, None);
            let instance = app.session.input_instance(&info.id).unwrap();
            app.commands
                .scripts
                .active
                .get_mut(&1)
                .unwrap()
                .bindings
                .targets
                .insert(
                    "target".into(),
                    ScriptTarget::Existing {
                        session_id: info.id.clone(),
                        instance,
                    },
                );
        });
        (info.id, peer)
    }

    fn request(&mut self, request: HostRequest) -> Reply {
        let (reply, receiver) = oneshot::channel();
        self.cx.update_entity(&self.app, |app, cx| {
            app.dispatch_script_request(1, request, reply, cx);
        });
        receiver
    }

    fn start(&mut self, port: u16) -> Reply {
        session_focus_test_window(&mut self.cx, &self.app);
        let saved: SavedConnection = serde_json::from_value(serde_json::json!({
            "id":"saved", "name":"Login fixture", "type":"telnet", "host":"127.0.0.1",
            "port":port, "username":"saved-user", "send_naws":false, "send_sga":false,
            "enter_mode":"cr", "auto_login":{"enabled":true, "send_wake_enter":true}
        }))
        .unwrap();
        let (reply, receiver) = oneshot::channel();
        self.cx.update_entity(&self.app, |app, cx| {
            app.start_session_start_event_drain(cx);
            app.commands.scripts.pending.insert(
                20,
                PendingSession {
                    run: 1,
                    reply,
                    handle: None,
                    kind: PendingKind::Attach,
                    created: true,
                    prepared: None,
                },
            );
            app.start_script_saved_connection(saved, 20, cx);
        });
        receiver
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        for info in self.manager.list_sessions().unwrap() {
            let _ = self.manager.close_detached(&info.id);
        }
    }
}

fn session(response: HostResponse) -> SessionConnection {
    match response {
        HostResponse::Session(connection) => connection,
        _ => panic!("expected session"),
    }
}

fn boundary(
    app: &mut NyaTermApp,
    kind: PendingKind,
    reply: oneshot::Sender<Result<HostResponse, AutomationError>>,
) {
    let handle = SessionHandle {
        id: "fixture".into(),
        instance: app.session.input_instance("fixture").unwrap(),
    };
    app.commands.scripts.owners.insert(
        "fixture".into(),
        ScriptLease {
            run: 1,
            handle: handle.clone(),
            stream: StreamId(10),
            created: false,
            delivery: None,
        },
    );
    app.commands.scripts.pending.insert(
        10,
        PendingSession {
            run: 1,
            reply,
            handle: Some(handle),
            kind,
            created: false,
            prepared: None,
        },
    );
    app.commands
        .scripts
        .boundaries
        .insert("nyascript-10".into(), 10);
    app.session.extend_pending_events([
        SessionEvent::Output {
            session_id: "fixture".into(),
            data: b"old:".to_vec(),
        },
        SessionEvent::OutputBoundary {
            session_id: "fixture".into(),
            token: "nyascript-10".into(),
        },
        SessionEvent::Output {
            session_id: "fixture".into(),
            data: b"new".to_vec(),
        },
    ]);
}

#[test]
fn attach_fence_excludes_a_protocol_prefix_held_before_the_boundary() {
    let mut fixture = Fixture::new();
    let (reply, mut receiver) = oneshot::channel();
    fixture.cx.update_entity(&fixture.app, |app, cx| {
        boundary(app, PendingKind::Attach, reply);
        app.drain_session_events(cx);
        assert!(app.is_script_output_boundary("nyascript-10"));
    });
    assert!(receiver.try_recv().unwrap().is_none());
    let mut connection = session(fixture.response(receiver));
    assert_eq!(fixture.text(&mut connection, "new"), "new");
}

#[test]
fn discard_fence_counts_a_protocol_prefix_held_before_the_boundary() {
    let mut fixture = Fixture::new();
    let subscription = fixture.cx.update_entity(&fixture.app, |app, _| {
        app.terminal
            .attach_script_output("fixture".into(), StreamId(10))
    });
    assert_eq!(
        futures::executor::block_on(subscription.ready)
            .unwrap()
            .unwrap(),
        0
    );
    let (reply, receiver) = oneshot::channel();
    fixture.cx.update_entity(&fixture.app, |app, _| {
        boundary(app, PendingKind::Discard, reply)
    });
    assert!(matches!(
        fixture.response(receiver),
        HostResponse::Cursor(4)
    ));
    let mut connection = SessionConnection {
        handle: SessionHandle {
            id: "fixture".into(),
            instance: 1,
        },
        output: Box::pin(subscription.output),
    };
    assert_eq!(fixture.text(&mut connection, "old:new"), "old:new");
}

#[test]
fn saved_telnet_connect_observes_the_first_prompt_without_sending_saved_login_input() {
    let mut fixture = Fixture::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let reply = fixture.start(port);
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    // Do not pump GPUI until the peer has sent its first prompt. The transport
    // can finish connecting while its UI registration remains queued.
    let mut peer = loop {
        match listener.accept() {
            Ok((peer, _)) => break peer,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(
                    Instant::now() < deadline,
                    "saved Telnet connection did not start"
                );
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(error) => panic!("Telnet fixture accept failed: {error}"),
        }
    };
    // Accepted sockets inherit O_NONBLOCK on macOS. The peer uses blocking
    // reads with timeouts below, independently of the listener's polling mode.
    peer.set_nonblocking(false).unwrap();
    peer.write_all(b"Press RETURN to get started\r\nUsername:")
        .unwrap();
    peer.set_read_timeout(Some(Duration::from_millis(150)))
        .unwrap();
    let mut connection = session(fixture.response(reply));
    assert_eq!(
        fixture.text(&mut connection, "Press RETURN to get started\r\nUsername:"),
        "Press RETURN to get started\r\nUsername:"
    );
    fixture.cx.update_entity(&fixture.app, |app, _| {
        let SessionLaunchConfig::Telnet(config) = &app
            .session
            .metadata(&connection.handle.id)
            .unwrap()
            .launch_config
        else {
            panic!("expected Telnet")
        };
        assert!(!config.auto_login.enabled);
        assert!(!config.auto_login.send_wake_enter);
    });
    let mut bytes = [0; 64];
    let error = peer.read(&mut bytes).unwrap_err();
    assert!(matches!(
        error.kind(),
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
    ));
    let reply = fixture.request(HostRequest::Send {
        session: connection.handle,
        input: SendInput::Text("script-user".into()),
        enter: true,
    });
    assert!(matches!(fixture.response(reply), HostResponse::Unit));
    peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let mut actual = [0; 12];
    peer.read_exact(&mut actual).unwrap();
    assert_eq!(&actual, b"script-user\r");
}

#[test]
fn attaching_telnet_disables_delayed_automatic_login_before_the_first_script_send() {
    let mut fixture = Fixture::new();
    let (_, mut peer) = fixture.existing_telnet();
    let reply = fixture.request(HostRequest::Attach {
        alias: "target".into(),
    });
    let mut connection = session(fixture.response(reply));
    peer.write_all(b"Username:").unwrap();
    assert_eq!(fixture.text(&mut connection, "Username:"), "Username:");
    let mut bytes = [0; 64];
    let error = peer.read(&mut bytes).unwrap_err();
    assert!(matches!(
        error.kind(),
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
    ));
}

#[test]
fn cancelled_attach_releases_its_lease_without_stopping_the_parent_or_existing_session() {
    for cancel_before_boundary in [true, false] {
        let mut fixture = Fixture::new();
        let (id, _peer) = fixture.existing_telnet();
        let reply = fixture.request(HostRequest::Attach {
            alias: "target".into(),
        });
        if !cancel_before_boundary {
            fixture.cx.update_entity(&fixture.app, |app, cx| {
                app.script_output_boundary(&id, "nyascript-1", cx);
            });
        }
        drop(reply);
        fixture.until(|fixture| {
            fixture.cx.update_entity(&fixture.app, |app, cx| {
                app.drain_script_deliveries(1, cx);
                !app.script_owns_terminal(&id)
            })
        });
        fixture.cx.update_entity(&fixture.app, |app, _| {
            assert!(!app.commands.scripts.active[&1].control.is_cancelled());
            assert!(app.commands.scripts.pending.is_empty());
        });
        assert!(
            fixture
                .manager
                .list_sessions()
                .unwrap()
                .iter()
                .any(|info| info.id == id)
        );
    }
}

#[test]
fn cancelled_first_session_delivery_closes_a_new_transport_before_it_is_adopted() {
    for cancel_before_ready in [true, false] {
        let mut fixture = Fixture::new();
        let (id, _peer) = fixture.existing_telnet();
        let (reply, receiver) = oneshot::channel();
        fixture.cx.update_entity(&fixture.app, |app, cx| {
            app.commands.scripts.pending.insert(
                20,
                PendingSession {
                    run: 1,
                    reply,
                    handle: None,
                    kind: PendingKind::Attach,
                    created: true,
                    prepared: None,
                },
            );
            app.bind_script_start(20, "created".into());
            app.prepare_script_start_stream("created", &id, "UTF-8");
            app.complete_script_start("created", Some(&id), cx);
        });
        if !cancel_before_ready {
            fixture.until(|fixture| {
                fixture.cx.update_entity(&fixture.app, |app, _| {
                    app.commands
                        .scripts
                        .owners
                        .get(&id)
                        .is_some_and(|lease| lease.delivery.is_some())
                })
            });
        }
        drop(receiver);
        fixture.until(|fixture| {
            fixture
                .cx
                .update_entity(&fixture.app, |app, cx| app.drain_script_deliveries(1, cx));
            fixture
                .manager
                .list_sessions()
                .unwrap()
                .iter()
                .all(|info| info.id != id)
        });
        fixture.cx.update_entity(&fixture.app, |app, _| {
            assert!(!app.commands.scripts.active[&1].control.is_cancelled());
            assert!(!app.script_owns_terminal(&id));
        });
    }
}

#[test]
fn cancelled_connect_closes_the_unclaimed_transport_and_keeps_the_parent_running() {
    let mut fixture = Fixture::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let reply = fixture.start(listener.local_addr().unwrap().port());
    drop(reply);
    fixture.until(|fixture| {
        fixture.cx.update_entity(&fixture.app, |app, cx| {
            app.drain_script_deliveries(1, cx);
            app.commands.scripts.pending.is_empty() && !app.session.start_has_pending()
        })
    });
    fixture.until(|fixture| fixture.manager.list_sessions().unwrap().is_empty());
    fixture.cx.update_entity(&fixture.app, |app, _| {
        assert!(!app.commands.scripts.active[&1].control.is_cancelled());
        assert!(app.commands.scripts.owners.is_empty());
    });
}
