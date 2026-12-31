//! Exercises the packaged guest and real callback ABI without requiring a device.
use super::PluginManager;
use crate::{desktop_bridge::DesktopBridge, runtime::RuntimeLimits};
use futures::executor::block_on;
use nyaterm_core::{
    plugins::{
        extension::{
            HostRequest, PanelElement, TaskEvent, TerminalCursor, TerminalReadResult,
            TerminalReadStatus,
        },
        invocation::{ActionInput, ParameterValue},
    },
    test_support::TestTempDir,
};
use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

#[test]
#[ignore = "scripts/plugins/verify.py builds the network-inspector archive first"]
fn packaged_inspector_preflights_and_advances_only_after_matching() {
    let root = TestTempDir::new("nyaterm-inspector");
    let mut manager = PluginManager::open(
        root.join("host"),
        env!("CARGO_PKG_VERSION"),
        RuntimeLimits::default(),
    )
    .unwrap();
    let bridge = Arc::new(DesktopBridge::default());
    let mut messages = bridge.register();
    manager.set_host_adapter(bridge);
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/plugin-examples/network-inspector.zip");
    let id = manager.install(&path, false).unwrap();
    let snapshot = manager.snapshot();
    assert_eq!(
        snapshot
            .contributions
            .iter()
            .filter(|c| !c.action.hidden)
            .count(),
        1
    );
    let revision = snapshot.plugins[0].revision;
    let invoke = |name: &str, input| {
        let call = manager
            .invoke_checked(&format!("{id}:{name}"), Some(revision), input, Some(42))
            .unwrap();
        block_on(call.result()).unwrap();
    };
    let mut input = ActionInput {
        text: Some(r#"{"session":{"id":"device","generation":0}}"#.to_owned()),
        ..Default::default()
    };
    invoke("open", input.clone());
    input
        .parameters
        .insert("prompt".into(), ParameterValue::String("switch#".into()));
    invoke("run", input);
    let deadline = Instant::now() + Duration::from_secs(10);
    let requested = loop {
        let snapshot = manager.snapshot();
        if let Some(grants) = snapshot.permission_requests.get(&id) {
            assert_eq!(snapshot.approval_origins[&id].0, 42);
            assert_eq!(grants.len(), 2);
            break grants.clone();
        }
        assert!(Instant::now() < deadline, "permission request timed out");
        std::thread::sleep(Duration::from_millis(2));
    };
    manager
        .authorize_batch(&id, revision, requested.clone(), Some(requested))
        .unwrap();
    let mut writes = Vec::new();
    let mut offset = 0;
    let mut closed = false;
    let mut finished = false;
    while !closed || !finished {
        assert!(Instant::now() < deadline, "guest did not finish");
        let Ok(message) = messages.try_recv() else {
            std::thread::sleep(Duration::from_millis(2));
            continue;
        };
        assert_eq!(message.request.session().unwrap().id, "device");
        let bytes = match message.request {
            HostRequest::ShowPanel { elements, .. } => {
                finished |= elements
                    .iter()
                    .any(|e| matches!(e, PanelElement::Text { text } if text == "Finished"));
                vec![]
            }
            HostRequest::TerminalObserve { .. } => serde_json::to_vec(&TerminalCursor {
                observer_id: "observer".into(),
                offset,
            })
            .unwrap(),
            HostRequest::TerminalWrite { bytes, .. } => {
                writes.push(bytes);
                vec![]
            }
            HostRequest::TerminalWait { mut cursor, .. } => {
                assert_eq!(cursor.observer_id, "observer");
                assert_eq!(cursor.offset, offset);
                let prompt = if writes.len() == 1 {
                    "--More--"
                } else {
                    "switch#"
                };
                let text = format!("device output\n{prompt}");
                offset += text.len() as u64;
                cursor.offset = offset;
                serde_json::to_vec(&TerminalReadResult {
                    cursor,
                    text,
                    matched: Some(prompt.into()),
                    groups: vec![],
                    truncated: false,
                    status: TerminalReadStatus::Matched,
                })
                .unwrap()
            }
            HostRequest::TerminalCloseObserver { observer_id, .. } => {
                assert_eq!(observer_id, "observer");
                closed = true;
                vec![]
            }
            _ => panic!("unexpected operation"),
        };
        assert!(
            message
                .reply
                .send(Ok(TaskEvent::Completed {
                    bytes,
                    exit_code: None
                }))
                .is_ok()
        );
    }
    assert_eq!(
        writes,
        [
            b"show version\r".to_vec(),
            b" ".to_vec(),
            b"show interfaces\r".to_vec()
        ]
    );
}
