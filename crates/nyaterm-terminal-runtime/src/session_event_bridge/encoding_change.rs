use std::sync::atomic::Ordering;

use nyaterm_transport::terminal_encoding::TerminalEncodingChangeError;

use super::SessionEncodingChange;

impl SessionEncodingChange {
    pub fn run(self) -> Result<(), TerminalEncodingChangeError> {
        // Finish the bridge's current routing turn before changing policy.
        let gate = self
            .state
            .transfer_gate
            .lock()
            .map_err(|_| TerminalEncodingChangeError::Unavailable)?;
        let mut control = self
            .state
            .control
            .lock()
            .map_err(|_| TerminalEncodingChangeError::Unavailable)?;
        if self.cancelled.load(Ordering::Acquire)
            || !control.owned_sessions.contains(&self.session_id)
            || control.protocol_consumers.contains_key(&self.session_id)
        {
            return Err(TerminalEncodingChangeError::Unavailable);
        }
        // This uses try_lock: a writer may hold its transport lock while echo
        // waits for source drain, which needs the bridge locks held here.
        self.session_manager
            .set_terminal_encoding(&self.session_id, self.encoding)?;
        // Retain UI routing until the UI has consumed the fence and submitted
        // its whole drain. Subsequent bytes must not carry the old projection.
        control.ui_routed_sessions.insert(self.session_id.clone());
        drop(control);
        drop(gate);
        // Source FIFO ordering puts the fence after every batch the bridge has
        // already dequeued; routing flushes those direct batches before it.
        // Enqueue without bridge locks so a backpressured producer can drain.
        if self.session_manager.enqueue_output_boundary_cancellable(
            &self.session_id,
            &self.token,
            &self.cancelled,
        ) {
            Ok(())
        } else {
            Err(TerminalEncodingChangeError::Unavailable)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};
    use std::io::Write;
    use std::net::TcpListener;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    use std::time::{Duration, Instant};

    use nyaterm_core::character_encoding::CharacterEncoding;
    use nyaterm_transport::terminal_encoding::TerminalEncodingChangeError;
    use nyaterm_transport::{SessionEvent, SessionManager, TelnetSessionConfig};

    use crate::frame::TerminalFramePipeline;
    use crate::session_event_bridge::SessionEventBridge;

    #[test]
    fn encoding_change_fences_queued_output_and_updates_direct_routing_after_ui_drain() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let manager = Arc::new(SessionManager::new());
        let info = manager
            .create_telnet_session(TelnetSessionConfig {
                host: "127.0.0.1".into(),
                port: listener.local_addr().unwrap().port(),
                send_naws: false,
                send_sga: false,
                keep_alive_interval_secs: 0,
                ..Default::default()
            })
            .unwrap();
        let (mut peer, _) = listener.accept().unwrap();
        let pipeline = TerminalFramePipeline::default();
        let bridge = SessionEventBridge::spawn(
            manager.clone(),
            pipeline.clone(),
            None,
            "UTF-8".into(),
            1000,
        );
        let configuration =
            |encoding: &str| HashMap::from([(info.id.clone(), encoding.to_owned())]);
        bridge.configure("UTF-8".into(), 1000, configuration("UTF-8"));
        bridge.route_session_to_ui(&info.id);
        bridge.claim_session(&info.id);
        peer.write_all("旧内容\r\n".as_bytes()).unwrap();
        // Ensure old bytes reached the bridge before placing the source fence.
        let deadline = Instant::now() + Duration::from_secs(5);
        while bridge.queued_output_bytes() == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(bridge.queued_output_bytes() > 0);
        bridge
            .prepare_encoding_change(
                info.id.clone(),
                "encoding:test".into(),
                CharacterEncoding::Gbk,
                Arc::new(AtomicBool::new(false)),
            )
            .run()
            .unwrap();
        peer.write_all(&[0xb2, 0xe2, 0xca, 0xd4]).unwrap();
        let mut encoding = "UTF-8";
        let mut boundary_seen = false;
        let mut text = String::new();
        while Instant::now() < deadline {
            // Budget one event per drain to exercise the handoff across turns.
            let drain = bridge.drain_events_with_output_budget(1, 4096);
            for event in drain.events {
                match event {
                    SessionEvent::Output { session_id, data } => {
                        pipeline.submit_output(session_id, data, encoding, 1000)
                    }
                    SessionEvent::OutputBoundary { token, .. } => {
                        assert_eq!(token, "encoding:test");
                        boundary_seen = true;
                        encoding = "GBK";
                        pipeline.ensure_session(&info.id, encoding, 1000);
                        bridge.configure("UTF-8".into(), 1000, configuration(encoding));
                        bridge.resume_session_direct_output(&info.id);
                    }
                    _ => {}
                }
            }
            bridge.complete_ui_drain(&HashSet::new());
            text = futures::executor::block_on(pipeline.request_all_text(info.id.clone()))
                .unwrap()
                .unwrap_or_default();
            if text.contains("测试") {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(boundary_seen);
        assert!(text.contains("旧内容"), "{text:?}");
        assert!(text.contains("测试"), "{text:?}");
        assert!(!text.contains('\u{fffd}'), "{text:?}");
        // A cancelled job must leave the installed charset and routing alone.
        let cancelled = Arc::new(AtomicBool::new(false));
        let request = bridge.prepare_encoding_change(
            info.id.clone(),
            "encoding:cancelled".into(),
            CharacterEncoding::Big5,
            cancelled.clone(),
        );
        cancelled.store(true, Ordering::Release);
        assert_eq!(request.run(), Err(TerminalEncodingChangeError::Unavailable));
        assert_eq!(
            bridge.state.control.lock().unwrap().session_encodings[&info.id],
            "GBK"
        );
        manager.close(&info.id).unwrap();
    }
}
