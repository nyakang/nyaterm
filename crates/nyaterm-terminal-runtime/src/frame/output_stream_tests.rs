use futures::{FutureExt, StreamExt};
use nyaterm_core::automation::stream::{OutputStreamEvent, StreamEndReason, StreamId};

use super::output_stream::OUTPUT_STREAM_CHUNK_BYTES;
use super::{OutputCondition, OutputObservation, OutputStreamReceiver, TerminalFramePipeline};

fn next_event(output: &mut OutputStreamReceiver) -> OutputStreamEvent {
    output
        .next()
        .now_or_never()
        .expect("frame fence already completed")
        .expect("stream remains open")
}

fn attach(pipeline: &TerminalFramePipeline, id: StreamId) -> OutputStreamReceiver {
    pipeline.ensure_session("script", "UTF-8", 100);
    let mut subscription = pipeline.attach_output_stream("script".into(), id);
    pipeline.finish_pending_output().unwrap();
    assert_eq!(subscription.ready.try_recv().unwrap(), Some(Ok(0)));
    assert_eq!(
        next_event(&mut subscription.output),
        OutputStreamEvent::Ready {
            stream_id: id,
            cursor: 0,
        }
    );
    subscription.output
}

#[test]
fn continuous_stream_keeps_same_chunk_tail_and_unicode_across_control_sequences() {
    let pipeline = TerminalFramePipeline::default();
    // Keep the ANSI parser's state when attachment falls inside a split OSC.
    pipeline.submit_output("script", b"old prompt\x1b]0;".to_vec(), "UTF-8", 100);
    let mut output = attach(&pipeline, StreamId(1));
    pipeline.set_snapshot_priority(Vec::new());
    pipeline.submit_output("script", b"hidden prompt\x07\x1b[3".to_vec(), "UTF-8", 100);
    let bytes = "1m中文\x1b[0mUsername:Password:".as_bytes();
    // Split inside the first UTF-8 character, not just between characters.
    pipeline.submit_output("script", bytes[..3].to_vec(), "UTF-8", 100);
    pipeline.finish_pending_output().unwrap();
    pipeline.submit_output("script", bytes[3..].to_vec(), "UTF-8", 100);
    pipeline.finish_pending_output().unwrap();
    assert_eq!(
        next_event(&mut output),
        OutputStreamEvent::Data {
            stream_id: StreamId(1),
            start: 0,
            text: "中文Username:Password:".into(),
        }
    );
    assert!(output.next().now_or_never().is_none());
}

#[test]
fn continuous_stream_observes_full_text_before_visible_tail_and_chunks_at_utf8_boundaries() {
    let pipeline = TerminalFramePipeline::default();
    let mut output = attach(&pipeline, StreamId(2));
    let text = format!("prompt:{}tail", "中".repeat(9_000));
    pipeline.submit_output("script", text.as_bytes().to_vec(), "UTF-8", 100);
    pipeline.finish_pending_output().unwrap();
    let mut received = String::new();
    while let Some(Some(event)) = output.next().now_or_never() {
        let OutputStreamEvent::Data { start, text, .. } = event else {
            panic!("continuous data expected");
        };
        assert_eq!(start, received.len() as u64);
        assert!(text.len() <= OUTPUT_STREAM_CHUNK_BYTES);
        received.push_str(&text);
    }
    assert_eq!(received, text);
}

#[test]
fn continuous_stream_tees_the_same_normalized_text_without_changing_macro_waits() {
    let pipeline = TerminalFramePipeline::default();
    let mut output = attach(&pipeline, StreamId(3));
    let mut wait = pipeline.observe_output("script".into(), OutputCondition::Text("ready".into()));
    pipeline.submit_output("script", b"\x1b[32mready\x1b[0mtail".to_vec(), "UTF-8", 100);
    pipeline.finish_pending_output().unwrap();
    assert_eq!(wait.ready.try_recv().unwrap(), Some(true));
    assert_eq!(
        wait.result.try_recv().unwrap(),
        Some(OutputObservation::Matched)
    );
    assert_eq!(
        next_event(&mut output),
        OutputStreamEvent::Data {
            stream_id: StreamId(3),
            start: 0,
            text: "readytail".into(),
        }
    );
    pipeline.submit_output("script", b"after".to_vec(), "UTF-8", 100);
    pipeline.finish_pending_output().unwrap();
    assert_eq!(
        next_event(&mut output),
        OutputStreamEvent::Data {
            stream_id: StreamId(3),
            start: 9,
            text: "after".into(),
        }
    );
}

#[test]
fn discard_reports_ordered_cursor_without_discarding_later_output() {
    let pipeline = TerminalFramePipeline::default();
    let mut output = attach(&pipeline, StreamId(4));
    pipeline.submit_output("script", "旧".as_bytes().to_vec(), "UTF-8", 100);
    let mut cursor = pipeline.discard_output_stream("script".into(), StreamId(4));
    pipeline.submit_output("script", b"new".to_vec(), "UTF-8", 100);
    pipeline.finish_pending_output().unwrap();
    assert_eq!(cursor.try_recv().unwrap(), Some(Ok(3)));
    assert!(matches!(
        next_event(&mut output),
        OutputStreamEvent::Data { start: 0, .. }
    ));
    assert_eq!(
        next_event(&mut output),
        OutputStreamEvent::Data {
            stream_id: StreamId(4),
            start: 3,
            text: "new".into(),
        }
    );
}

#[test]
fn duplicate_attach_and_stale_discard_or_detach_do_not_steal_the_current_stream() {
    let pipeline = TerminalFramePipeline::default();
    let mut output = attach(&pipeline, StreamId(5));
    let mut duplicate = pipeline.attach_output_stream("script".into(), StreamId(6));
    let mut stale = pipeline.discard_output_stream("script".into(), StreamId(6));
    pipeline.detach_output_stream("script".into(), StreamId(6), StreamEndReason::Detached);
    pipeline.submit_output("script", b"kept".to_vec(), "UTF-8", 100);
    pipeline.finish_pending_output().unwrap();
    assert_eq!(
        duplicate.ready.try_recv().unwrap(),
        Some(Err(StreamEndReason::Unavailable))
    );
    assert_eq!(
        stale.try_recv().unwrap(),
        Some(Err(StreamEndReason::Unavailable))
    );
    assert!(matches!(
        next_event(&mut output),
        OutputStreamEvent::Data {
            stream_id: StreamId(5),
            ..
        }
    ));
    drop(output);
    let _replacement = attach(&pipeline, StreamId(7));
}

#[test]
fn full_stream_queue_ends_with_overflow_and_never_blocks_the_frame_worker() {
    let pipeline = TerminalFramePipeline::default();
    let mut output = attach(&pipeline, StreamId(8));
    for _ in 0..150 {
        pipeline.submit_output("script", b"x".to_vec(), "UTF-8", 100);
        // Prevent coalescing from turning the queue-pressure fixture into one event.
        drop(pipeline.discard_output_stream("script".into(), StreamId(8)));
    }
    pipeline.finish_pending_output().unwrap();
    assert_eq!(
        next_event(&mut output),
        OutputStreamEvent::End {
            stream_id: StreamId(8),
            reason: StreamEndReason::Overflow,
        }
    );
    assert_eq!(output.next().now_or_never(), Some(None));
    // Failed observation does not stop terminal output or a later subscription.
    let _replacement = attach(&pipeline, StreamId(9));
}

#[test]
fn normal_removal_delivers_preceding_output_then_closes() {
    let pipeline = TerminalFramePipeline::default();
    let mut output = attach(&pipeline, StreamId(10));
    pipeline.submit_output("script", b"last".to_vec(), "UTF-8", 100);
    pipeline.remove_session("script");
    pipeline.finish_pending_output().unwrap();
    assert!(matches!(
        next_event(&mut output),
        OutputStreamEvent::Data { .. }
    ));
    assert_eq!(
        next_event(&mut output),
        OutputStreamEvent::End {
            stream_id: StreamId(10),
            reason: StreamEndReason::Closed,
        }
    );
    assert_eq!(output.next().now_or_never(), Some(None));
}

#[test]
fn reconnect_and_transfer_invalidate_the_old_stream() {
    let pipeline = TerminalFramePipeline::default();
    let mut output = attach(&pipeline, StreamId(11));
    pipeline.rekey_session("script", "new-id", "UTF-8", 100);
    pipeline.finish_pending_output().unwrap();
    assert_eq!(
        next_event(&mut output),
        OutputStreamEvent::End {
            stream_id: StreamId(11),
            reason: StreamEndReason::Reconnected,
        }
    );
    let mut output = attach(&pipeline, StreamId(12));
    let transferred = pipeline.take_session_for_transfer("script").unwrap();
    assert!(transferred.is_some());
    assert_eq!(
        next_event(&mut output),
        OutputStreamEvent::End {
            stream_id: StreamId(12),
            reason: StreamEndReason::Transferred,
        }
    );
}

#[test]
fn transient_alternate_screen_and_local_text_never_enter_the_stream() {
    let pipeline = TerminalFramePipeline::default();
    let mut output = attach(&pipeline, StreamId(13));
    pipeline.submit_output(
        "script",
        b"\x1b[?1049hpassword\x1b[?1049l".to_vec(),
        "UTF-8",
        100,
    );
    pipeline.finish_pending_output().unwrap();
    assert_eq!(
        next_event(&mut output),
        OutputStreamEvent::End {
            stream_id: StreamId(13),
            reason: StreamEndReason::AlternateScreen,
        }
    );
    let mut output = attach(&pipeline, StreamId(14));
    pipeline.submit_synthetic_output("script".into(), "ready".into());
    pipeline.finish_pending_output().unwrap();
    assert_eq!(
        next_event(&mut output),
        OutputStreamEvent::End {
            stream_id: StreamId(14),
            reason: StreamEndReason::OutputLost,
        }
    );
}

#[test]
fn encoding_change_ends_stream_and_worker_shutdown_never_leaves_a_wait_pending() {
    let mut pipeline = TerminalFramePipeline::default();
    let mut output = attach(&pipeline, StreamId(15));
    pipeline.ensure_session("script", "GBK", 100);
    pipeline.finish_pending_output().unwrap();
    assert_eq!(
        next_event(&mut output),
        OutputStreamEvent::End {
            stream_id: StreamId(15),
            reason: StreamEndReason::OutputLost,
        }
    );
    let mut output = attach(&pipeline, StreamId(16));
    pipeline.shutdown();
    assert_eq!(
        next_event(&mut output),
        OutputStreamEvent::End {
            stream_id: StreamId(16),
            reason: StreamEndReason::Unavailable,
        }
    );
}

#[test]
fn stream_installed_before_claim_receives_the_first_telnet_login_prompt() {
    use std::io::Write;
    use std::net::TcpListener;
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, Instant};

    use crate::session_event_bridge::SessionEventBridge;
    use nyaterm_transport::{
        SessionEvent, SessionManager, TelnetAutoLoginConfig, TelnetSessionConfig,
    };

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let (release, released) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.write_all(b"Username:").unwrap();
        let _ = released.recv_timeout(Duration::from_secs(10));
    });
    let manager = Arc::new(SessionManager::new());
    let pipeline = TerminalFramePipeline::default();
    let bridge =
        SessionEventBridge::spawn(manager.clone(), pipeline.clone(), None, "UTF-8".into(), 100);
    let info = manager
        .create_telnet_session(TelnetSessionConfig {
            host: address.ip().to_string(),
            port: address.port(),
            auto_login: TelnetAutoLoginConfig {
                enabled: false,
                ..Default::default()
            },
            ..Default::default()
        })
        .unwrap();
    // Prove output is queued before observer installation, without consuming it.
    let pending = manager.register_event_consumer();
    manager.assign_session_event_consumer(&info.id, pending);
    assert!(manager.wait_for_events_for_consumer(pending, Duration::from_secs(5)));
    manager.clear_session_event_consumer(&info.id, pending);
    pipeline.ensure_session(&info.id, "UTF-8", 100);
    let mut subscription = pipeline.attach_output_stream(info.id.clone(), StreamId(17));
    bridge.configure(
        "UTF-8".into(),
        100,
        [(info.id.clone(), "UTF-8".into())].into(),
    );
    // This is the desktop startup handoff: enqueue attach, then release source output.
    bridge.claim_session(&info.id);
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut received = String::new();
    while received.len() < "Username:".len() && Instant::now() < deadline {
        // A trailing colon is also a possible split transfer-protocol prefix.
        // Exercise the UI handoff as well as the bridge's direct output path.
        let drain = bridge.drain_events_with_output_budget(512, 128 * 1024);
        for event in drain.events {
            if let SessionEvent::Output { session_id, data } = event {
                pipeline.submit_output(session_id, data, "UTF-8", 100);
            }
        }
        bridge.complete_ui_drain(&Default::default());
        if let Some(Some(event)) = subscription.output.next().now_or_never() {
            match event {
                OutputStreamEvent::Ready { cursor, .. } => assert_eq!(cursor, 0),
                OutputStreamEvent::Data { start, text, .. } => {
                    assert_eq!(start, received.len() as u64);
                    received.push_str(&text);
                }
                OutputStreamEvent::End { reason, .. } => panic!("early stream end: {reason:?}"),
            }
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    let _ = release.send(());
    server.join().unwrap();
    manager.close(&info.id).unwrap();
    assert_eq!(received, "Username:");
    assert_eq!(subscription.ready.try_recv().unwrap(), Some(Ok(0)));
}
