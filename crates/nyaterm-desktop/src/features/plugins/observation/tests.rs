use crate::features::test_support::app_with_visible_local_session;
use crate::models::SessionLaunchConfig;
use crate::test_support::{TestAppCleanup, TestConfigDir};
use gpui::{AppContext, TestAppContext};
use nyaterm_core::plugins::extension::{
    Authorization, Capability, Grant, HostRequest, Scope, SessionHandle, TaskEvent, TerminalCursor,
    TerminalPattern, TerminalReadResult, TerminalReadStatus,
};
use nyaterm_plugin_host::{authority::Authority, desktop_bridge::DesktopBridge, tasks::TaskBroker};
use nyaterm_transport::{TelnetEnterMode, TelnetSessionConfig};
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::Arc,
    time::{Duration, Instant},
};

#[test]
fn telnet_observation_captures_immediate_reply_and_releases_on_manual_input() {
    let root = TestConfigDir::new("nyaterm-plugin-observation");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "fixture");
    let manager = cx.update_entity(&app, |app, _| app.session.manager_handle());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let config = TelnetSessionConfig {
        host: "127.0.0.1".into(),
        port: listener.local_addr().unwrap().port(),
        send_naws: false,
        send_sga: false,
        enter_mode: TelnetEnterMode::Cr,
        ..Default::default()
    };
    let info = manager.create_telnet_session(config.clone()).unwrap();
    let (mut peer, _) = listener.accept().unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let id = info.id;
    cx.update_entity(&app, |app, _| {
        let mut metadata = app.session.metadata("fixture").unwrap().clone();
        metadata.source_connection_id = Some("saved".into());
        metadata.launch_config = SessionLaunchConfig::Telnet(config);
        app.register_session_for_start(&id, metadata, None, None);
        app.terminal.ensure_script_output(&id, "UTF-8", 1000);
    });
    let bridge = Arc::new(DesktopBridge::default());
    let mut requests = bridge.register();
    let capabilities = vec![Capability::TerminalRead, Capability::TerminalWrite];
    let grants = capabilities
        .iter()
        .map(|capability| Grant {
            capability: *capability,
            scope: Scope::Connection { id: "saved".into() },
        })
        .collect();
    let auth = Authority::new(
        capabilities,
        Authorization {
            plugin_id: "test".into(),
            source: "fixture".into(),
            grants,
        },
    );
    let mut broker = TaskBroker::new(auth, bridge);
    let session = SessionHandle {
        id: id.clone(),
        connection_id: Some("saved".into()),
        generation: 0,
    };
    let mut pump = |task: u64, broker: &mut TaskBroker, takeover: bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            cx.run_until_parked();
            cx.update_entity(&app, |app, cx| {
                while let Ok(request) = requests.try_recv() {
                    app.dispatch_extension_host(request, cx);
                }
                app.drain_session_events(cx);
                app.drain_terminal_frame_events(cx);
                if takeover
                    && app
                        .plugins
                        .observers
                        .get(&id)
                        .is_some_and(|o| o.pending.is_some())
                {
                    app.write_session_input_recorded(&id, b"x").unwrap();
                    assert!(!app.plugin_observes_terminal(&id));
                }
            });
            let event = broker.poll(task).unwrap();
            if !matches!(event, TaskEvent::Pending) {
                return event;
            }
            assert!(
                Instant::now() < deadline,
                "Timed out waiting for task {task}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let observe = || HostRequest::TerminalObserve {
        session: session.clone(),
    };
    let task = broker.submit(observe()).unwrap();
    let TaskEvent::Completed { bytes, .. } = pump(task, &mut broker, false) else {
        panic!("attach failed")
    };
    let cursor: TerminalCursor = serde_json::from_slice(&bytes).unwrap();
    let task = broker.submit(observe()).unwrap();
    assert!(matches!(pump(task,&mut broker,false),TaskEvent::Failed{code} if code=="SessionBusy"));
    let task = broker
        .submit(HostRequest::TerminalWrite {
            session: session.clone(),
            bytes: b"show\r".to_vec(),
        })
        .unwrap();
    assert!(matches!(
        pump(task, &mut broker, false),
        TaskEvent::Completed { .. }
    ));
    let mut command = [0; 5];
    peer.read_exact(&mut command).unwrap();
    assert_eq!(&command, b"show\r");
    peer.write_all(b"reply\r\nswitch#").unwrap();
    let wait = |cursor| HostRequest::TerminalWait {
        session: session.clone(),
        cursor,
        pattern: TerminalPattern::Text("switch#".into()),
        timeout_ms: 10000,
        max_bytes: 4096,
    };
    let task = broker.submit(wait(cursor.clone())).unwrap();
    let TaskEvent::Completed { bytes, .. } = pump(task, &mut broker, false) else {
        panic!("wait failed")
    };
    let result: TerminalReadResult = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(result.status, TerminalReadStatus::Matched);
    assert!(result.text.contains("reply"));
    let read = broker
        .submit(HostRequest::TerminalReadSince {
            session: session.clone(),
            cursor,
            max_bytes: 4096,
        })
        .unwrap();
    let TaskEvent::Completed { bytes, .. } = pump(read, &mut broker, false) else {
        panic!("read failed")
    };
    let replay: TerminalReadResult = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(replay.text, result.text);
    assert_eq!(replay.status, TerminalReadStatus::Read);
    let task = broker.submit(wait(result.cursor)).unwrap();
    assert!(
        matches!(pump(task,&mut broker,true),TaskEvent::Failed{code} if code=="ManualTakeover")
    );
    let _ = manager.close_detached(&id);
}
