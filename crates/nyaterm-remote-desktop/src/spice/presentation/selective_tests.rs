use std::sync::{Arc, mpsc};
use std::time::Duration;

use crate::spice::display::{SpiceDisplayId, SpiceMonitor};
use crate::spice::presentation::{PresentationClient, PresentationWorker};
use crate::spice::protocol::{
    SpiceCapabilities, SpiceControl, SpicePresentationTarget, SpiceSessionState,
};
use crate::{PixelFormat, RemoteFrameEvent};

fn monitor(index: u32, x: u32) -> SpiceMonitor {
    SpiceMonitor {
        id: SpiceDisplayId {
            channel: 0,
            monitor: index,
        },
        surface: 0,
        x,
        y: 0,
        width: 64,
        height: 2,
    }
}

fn request(client: &PresentationClient) -> u64 {
    let mut sent = None;
    client
        .request_target(|command| {
            sent = Some(command);
            Ok(())
        })
        .unwrap();
    let Some(SpiceControl::SetPresentationTarget { generation, .. }) = sent else {
        panic!("expected a fresh target request")
    };
    generation
}

fn frame(client: &PresentationClient, x: u32, width: u32, value: u8) {
    client
        .frame(
            0,
            RemoteFrameEvent::Bitmap {
                epoch: 1,
                full: false,
                x,
                y: 0,
                width,
                height: 2,
                stride: width * 4,
                format: PixelFormat::Bgra8,
                pixels: vec![value; width as usize * 8].into(),
            },
        )
        .unwrap();
}

fn ready(client: &PresentationClient, generation: u64, target: SpiceMonitor) {
    client
        .control(&SpiceControl::PresentationTargetReady {
            generation,
            target: Some(SpicePresentationTarget {
                monitor: target,
                epoch: 1,
            }),
        })
        .unwrap();
}

fn fixture() -> (PresentationWorker, mpsc::Receiver<()>) {
    let (sender, receiver) = mpsc::channel();
    let worker = PresentationWorker::spawn(
        Arc::default(),
        Some(Arc::new(move || {
            let _ = sender.send(());
        })),
        |error| panic!("{error:?}"),
    )
    .unwrap();
    worker
        .client
        .control(&SpiceControl::Capabilities {
            capabilities: SpiceCapabilities {
                selective_presentation: true,
                ..Default::default()
            },
        })
        .unwrap();
    worker
        .client
        .control(&SpiceControl::SurfaceReset {
            channel: 0,
            epoch: 1,
            width: 128,
            height: 2,
        })
        .unwrap();
    worker
        .client
        .control(&SpiceControl::Monitors {
            monitors: vec![monitor(0, 0), monitor(1, 64)],
        })
        .unwrap();
    worker
        .client
        .configure(true, Some(monitor(0, 0).id), Duration::from_millis(8));
    (worker, receiver)
}

#[test]
fn partial_snapshots_stay_private_and_input_waits_for_actual_upload() {
    let (worker, wake) = fixture();
    let generation = request(&worker.client);
    frame(&worker.client, 0, 32, 11);
    assert!(!worker.client.input_ready());
    assert!(wake.recv_timeout(Duration::from_millis(30)).is_err());
    assert!(worker.client.take().is_none());
    frame(&worker.client, 32, 32, 22);
    ready(&worker.client, generation, monitor(0, 0));
    wake.recv_timeout(Duration::from_secs(2)).unwrap();
    let output = worker.client.take().unwrap();
    assert_eq!(&output.frame.regions[0].pixels[..4], &[11; 4]);
    assert_eq!(&output.frame.regions[0].pixels[32 * 4..33 * 4], &[22; 4]);
    assert!(!worker.client.input_ready());
    worker.client.acknowledge(output.id());
    assert!(worker.client.input_ready());
    assert!(worker.client.current(output.id(), &output.display));

    // Same ID and surface epoch, different crop: an old queued callback or ACK
    // cannot reenable input. Reader fences it before compositor processing.
    worker
        .client
        .control(&SpiceControl::Monitors {
            monitors: vec![monitor(0, 64)],
        })
        .unwrap();
    assert!(!worker.client.current(output.id(), &output.display));
    worker.client.acknowledge(output.id());
    assert!(!worker.client.input_ready());
    let moved = request(&worker.client);
    ready(&worker.client, generation, monitor(0, 0));
    frame(&worker.client, 64, 64, 33);
    ready(&worker.client, moved, monitor(0, 64));
    wake.recv_timeout(Duration::from_secs(2)).unwrap();
    let output = worker.client.take().unwrap();
    assert_eq!(output.display.x, 64);
    assert!(output.frame.regions[0].pixels.iter().all(|v| *v == 33));
}

#[test]
fn a_b_a_and_hidden_restore_require_the_latest_request_even_at_the_same_epoch() {
    let (worker, wake) = fixture();
    let first = request(&worker.client);
    worker
        .client
        .configure(true, Some(monitor(1, 64).id), Duration::from_millis(8));
    let second = request(&worker.client);
    worker
        .client
        .configure(false, Some(monitor(0, 0).id), Duration::from_millis(8));
    let hidden = request(&worker.client);
    worker
        .client
        .configure(true, Some(monitor(0, 0).id), Duration::from_millis(8));
    let restored = request(&worker.client);
    assert!(first < second && second < hidden && hidden < restored);
    frame(&worker.client, 0, 128, 44);
    ready(&worker.client, first, monitor(0, 0));
    ready(&worker.client, second, monitor(1, 64));
    worker
        .client
        .control(&SpiceControl::PresentationTargetReady {
            generation: hidden,
            target: None,
        })
        .unwrap();
    assert!(wake.recv_timeout(Duration::from_millis(30)).is_err());
    ready(&worker.client, restored, monitor(0, 0));
    wake.recv_timeout(Duration::from_secs(2)).unwrap();
    let output = worker.client.take().unwrap();
    assert_eq!(output.display.id, monitor(0, 0).id);
    assert!(output.frame.full);
}

#[test]
fn legacy_helpers_never_receive_new_commands_and_failed_enqueue_remains_retryable() {
    let worker = PresentationWorker::spawn(Arc::default(), None, |_| {}).unwrap();
    worker
        .client
        .configure(true, Some(monitor(0, 0).id), Duration::from_millis(16));
    worker
        .client
        .request_target(|_| panic!("legacy helper received new control"))
        .unwrap();
    assert!(worker.client.input_ready());
    worker
        .client
        .control(&SpiceControl::Capabilities {
            capabilities: SpiceCapabilities {
                selective_presentation: true,
                ..Default::default()
            },
        })
        .unwrap();
    assert!(
        worker
            .client
            .request_target(|_| Err(crate::spice::protocol::SpiceErrorKind::Connection))
            .is_err()
    );
    assert_eq!(request(&worker.client), 1);
    // Dynamic guest-agent updates must not switch a negotiated helper to legacy.
    worker
        .client
        .control(&SpiceControl::Capabilities {
            capabilities: Default::default(),
        })
        .unwrap();
    assert!(!worker.client.input_ready());
}

#[test]
fn migration_fences_uploaded_pixels_and_old_ready_until_a_fresh_connected_snapshot() {
    let (worker, wake) = fixture();
    let first = request(&worker.client);
    frame(&worker.client, 0, 64, 11);
    ready(&worker.client, first, monitor(0, 0));
    wake.recv_timeout(Duration::from_secs(2)).unwrap();
    let old = worker.client.take().unwrap();
    worker.client.acknowledge(old.id());
    assert!(worker.client.input_ready());
    worker
        .client
        .control(&SpiceControl::State {
            state: SpiceSessionState::Migrating,
        })
        .unwrap();
    assert!(!worker.client.input_ready());
    assert!(!worker.client.current(old.id(), &old.display));
    worker
        .client
        .request_target(|_| panic!("must not select old migration surfaces"))
        .unwrap();
    ready(&worker.client, first, monitor(0, 0));
    worker
        .client
        .control(&SpiceControl::State {
            state: SpiceSessionState::Connected,
        })
        .unwrap();
    ready(&worker.client, first, monitor(0, 0));
    assert!(!worker.client.input_ready());
    worker.client.acknowledge(old.id());
    assert!(wake.recv_timeout(Duration::from_millis(30)).is_err());
    assert!(worker.client.take().is_none());
    let current = request(&worker.client);
    assert!(current > first);
    frame(&worker.client, 0, 64, 22);
    ready(&worker.client, current, monitor(0, 0));
    wake.recv_timeout(Duration::from_secs(2)).unwrap();
    let new = worker.client.take().unwrap();
    assert!(new.frame.regions[0].pixels.iter().all(|v| *v == 22));
    assert!(!worker.client.input_ready());
    worker.client.acknowledge(new.id());
    assert!(worker.client.input_ready());
}
