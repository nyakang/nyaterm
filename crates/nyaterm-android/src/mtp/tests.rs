use crate::mtp::{Client, Error, ObjectId, test_support::peer};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

fn object(name: &str) -> ObjectId {
    ObjectId {
        storage: "s".into(),
        object: name.into(),
    }
}

#[test]
fn concurrent_peers_keep_separate_sessions_and_process_markers() {
    let left = peer();
    let right = peer();
    let first = std::thread::spawn(move || {
        let client = Client::open(left.clone(), "fixture").unwrap();
        (
            client,
            std::fs::read_to_string(left.root.join("pid")).unwrap(),
        )
    });
    let second = Client::open(right.clone(), "fixture").unwrap();
    let (first, pid) = first.join().unwrap();
    assert!(!Arc::ptr_eq(&first, &second));
    assert_ne!(
        pid,
        std::fs::read_to_string(right.root.join("pid")).unwrap()
    );
}

#[test]
fn stream_round_trip_and_shared_device_session() {
    let component = peer();
    assert_eq!(Client::discover(component.clone()).unwrap().len(), 1);
    let client = Client::open(component.clone(), "fixture").unwrap();
    let shared = Client::open(component, "fixture").unwrap();
    assert!(Arc::ptr_eq(&client, &shared));
    let bytes = vec![45; 150_000];
    let entry = client
        .upload(
            &object("root"),
            "new",
            bytes.len() as u64,
            &mut bytes.as_slice(),
            Arc::new(|| false),
            |_| {},
        )
        .unwrap();
    let mut result = Vec::new();
    client
        .download(&entry.id, &mut result, Arc::new(|| false), |_| {})
        .unwrap();
    assert_eq!(bytes, result);
}
#[test]
fn malformed_frames_close_the_session() {
    for mode in ["oversized", "truncated"] {
        let client = Client::open(peer(), mode).unwrap();
        assert!(client.list(None).is_err());
        assert!(!client.is_valid());
    }
}
#[test]
fn cancellation_notifies_the_helper_and_aborts_the_stream() {
    let component = peer();
    let root = component.root.clone();
    let client = Client::open(component, "fixture").unwrap();
    let cancelled = Arc::new(AtomicBool::new(false));
    let flag = cancelled.clone();
    let mut bytes = Vec::new();
    let result = client.download(
        &object("large"),
        &mut bytes,
        Arc::new(move || flag.load(Ordering::Acquire)),
        |_| {
            cancelled.store(true, Ordering::Release);
        },
    );
    assert!(matches!(result, Err(Error::Cancelled)));
    assert!(root.join("cancelled").exists());
    assert!(bytes.len() < 3 * 65536);
}
#[test]
fn hung_transfer_is_reaped_after_cancellation_and_probe_does_not_wait() {
    let component = peer();
    let root = component.root.clone();
    let client = Client::open(component, "hang").unwrap();
    let flag = Arc::new(AtomicBool::new(false));
    let worker = client.clone();
    let cancel = flag.clone();
    let thread = std::thread::spawn(move || {
        worker.download(
            &object("file"),
            &mut Vec::new(),
            Arc::new(move || cancel.load(Ordering::Acquire)),
            |_| {},
        )
    });
    // Wait until the transfer owns the pipe rather than relying on scheduling.
    let started = Instant::now();
    while !root.join("downloading").exists() {
        assert!(started.elapsed() < Duration::from_secs(5));
        std::thread::yield_now();
    }
    let before = Instant::now();
    assert!(client.probe());
    assert!(before.elapsed() < Duration::from_millis(100));
    flag.store(true, Ordering::Release);
    assert!(thread.join().unwrap().is_err());
    assert!(before.elapsed() < Duration::from_secs(3));
    let pid: i32 = std::fs::read_to_string(root.join("pid"))
        .unwrap()
        .parse()
        .unwrap();
    let reaped = Instant::now();
    while unsafe { libc::kill(pid, 0) } == 0 {
        assert!(reaped.elapsed() < Duration::from_secs(2));
        std::thread::sleep(Duration::from_millis(10));
    }
}
