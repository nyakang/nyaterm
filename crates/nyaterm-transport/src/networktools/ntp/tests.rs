//! End-to-end tests for the NTP listener and the upstream sampler.

use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use nyaterm_core::models::networktools::{NtpSettings, NtpSyncMode, NtpUnsynchronized};

use super::NtpServer;
use super::packet::{self, Reply, Response, Timestamp};
use crate::networktools::event::NetworkToolEvent;
use crate::networktools::registry::NetworkToolError;

const WAIT: Duration = Duration::from_secs(5);

fn start(mut settings: NtpSettings) -> (NtpServer, SocketAddr, Receiver<NetworkToolEvent>) {
    settings.bind_address = "127.0.0.1".into();
    settings.port = 0;
    let (sender, receiver) = std::sync::mpsc::sync_channel(32);
    let server = NtpServer::start(settings, sender, 1).expect("listener starts");
    let address = server.local_addr();
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        match receiver.recv_timeout(Duration::from_millis(200)) {
            Ok(NetworkToolEvent::Started { kind, .. }) => {
                assert_eq!(kind, crate::networktools::registry::NetworkToolKind::Ntp);
                return (server, address, receiver);
            }
            Ok(_) => continue,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(error) => panic!("listener never reported Started: {error}"),
        }
    }
    panic!("listener never reported Started");
}

fn client() -> UdpSocket {
    let socket = UdpSocket::bind("127.0.0.1:0").expect("client socket");
    socket
        .set_read_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    socket
}

fn query(socket: &UdpSocket, server: SocketAddr) -> Option<Reply> {
    let sent = packet::timestamp(packet::now_nanos(SystemTime::now()));
    socket
        .send_to(&packet::build_request(sent), server)
        .expect("send query");
    let mut buffer = [0u8; 1024];
    let (size, _) = socket.recv_from(&mut buffer).ok()?;
    packet::parse_reply(&buffer[..size])
}

fn local_nanos() -> i128 {
    packet::now_nanos(SystemTime::now())
}

#[test]
fn the_listener_answers_a_query_from_the_local_clock() {
    let (server, address, _events) = start(NtpSettings::default());
    let socket = client();
    let reply = query(&socket, address).expect("answer");
    assert_eq!(reply.mode, packet::MODE_SERVER);
    assert_eq!(reply.leap, 0);
    assert_eq!(reply.stratum, 2);
    assert_eq!(reply.reference_id, *b"LOCL");
    assert_ne!(reply.transmit, Timestamp::default());
    let served = packet::resolve(reply.transmit, local_nanos());
    assert!((served - local_nanos()).abs() < 2_000_000_000);
    drop(server);
}

#[test]
fn a_busy_port_is_reported_as_a_bind_error() {
    let occupied = UdpSocket::bind("127.0.0.1:0").expect("occupy a port");
    let port = occupied.local_addr().unwrap().port();
    let settings = NtpSettings {
        bind_address: "127.0.0.1".into(),
        port,
        ..NtpSettings::default()
    };
    let (sender, _receiver) = std::sync::mpsc::sync_channel(8);
    let result = NtpServer::start(settings, sender, 1).map(|_| ());
    assert!(matches!(result, Err(NetworkToolError::Bind(_))));
}

#[test]
fn an_unsynchronized_upstream_listener_says_so() {
    let settings = NtpSettings {
        sync_mode: NtpSyncMode::Upstream,
        upstreams: vec!["192.0.2.9".into()],
        unsynchronized: NtpUnsynchronized::Answer,
        ..NtpSettings::default()
    };
    let (server, address, _events) = start(settings);
    let socket = client();
    let reply = query(&socket, address).expect("answer");
    assert_eq!(reply.leap, packet::LEAP_UNSYNCHRONIZED);
    assert_eq!(reply.stratum, 16);
    assert_eq!(reply.reference_id, *b"INIT");
    drop(server);
}

#[test]
fn an_unsynchronized_listener_can_stay_silent() {
    let settings = NtpSettings {
        sync_mode: NtpSyncMode::Upstream,
        upstreams: vec!["192.0.2.9".into()],
        unsynchronized: NtpUnsynchronized::Drop,
        ..NtpSettings::default()
    };
    let (server, address, _events) = start(settings);
    let socket = client();
    assert!(query(&socket, address).is_none(), "drop means no answer");
    drop(server);
}

#[test]
fn the_rate_limiter_drops_excess_queries() {
    let settings = NtpSettings {
        max_requests_per_second: 1,
        burst: 1,
        ..NtpSettings::default()
    };
    let (server, address, _events) = start(settings);
    let socket = client();
    // Fire the whole burst at once: waiting for each answer would let the
    // token bucket refill and make the count depend on timing.
    let request = packet::build_request(packet::timestamp(local_nanos()));
    for _ in 0..4 {
        socket.send_to(&request, address).expect("send burst query");
    }
    let mut buffer = [0u8; 1024];
    let mut answered = 0;
    while let Ok((size, _)) = socket.recv_from(&mut buffer) {
        if packet::parse_reply(&buffer[..size]).is_some() {
            answered += 1;
        }
    }
    assert_eq!(answered, 1, "only the burst may pass within one second");
    drop(server);
}

/// A fake upstream that answers every query with its clock shifted by `offset`.
fn fake_upstream(
    offset_nanos: i128,
    corrupt_origin: bool,
) -> (SocketAddr, Arc<AtomicBool>, JoinHandle<()>) {
    let socket = UdpSocket::bind("127.0.0.1:0").expect("fake upstream");
    socket
        .set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    let address = socket.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    let handle = thread::Builder::new()
        .name("ntp-fake-upstream".to_string())
        .spawn(move || {
            let mut buffer = [0u8; 1024];
            while !thread_stop.load(Ordering::Relaxed) {
                let Ok((size, peer)) = socket.recv_from(&mut buffer) else {
                    continue;
                };
                let Some(request) = packet::parse_request(&buffer[..size]) else {
                    continue;
                };
                let server_time = packet::now_nanos(SystemTime::now()) + offset_nanos;
                let response = Response {
                    leap: 0,
                    version: 4,
                    stratum: 1,
                    poll: 6,
                    precision: -20,
                    root_delay: packet::millis_to_fixed(0.2),
                    root_dispersion: packet::millis_to_fixed(0.1),
                    reference_id: *b"FAKE",
                    reference: packet::timestamp(server_time - 1_000_000_000),
                    origin: if corrupt_origin {
                        Timestamp {
                            seconds: 1,
                            fraction: 1,
                        }
                    } else {
                        request.transmit
                    },
                    receive: packet::timestamp(server_time),
                    transmit: packet::timestamp(server_time),
                };
                let _ = socket.send_to(&packet::build_response(&response), peer);
            }
        })
        .expect("fake upstream thread");
    (address, stop, handle)
}

#[test]
fn a_validated_upstream_shifts_the_served_time() {
    let (upstream, stop, handle) = fake_upstream(500_000_000, false);
    let settings = NtpSettings {
        sync_mode: NtpSyncMode::Upstream,
        upstreams: vec![upstream.to_string()],
        upstream_min_poll_secs: 16,
        upstream_max_poll_secs: 64,
        ..NtpSettings::default()
    };
    let (server, address, _events) = start(settings);
    let socket = client();

    let deadline = Instant::now() + WAIT;
    let mut synchronized = None;
    while Instant::now() < deadline {
        if let Some(reply) = query(&socket, address) {
            if reply.leap == 0 {
                synchronized = Some(reply);
                break;
            }
        }
    }
    let reply = synchronized.expect("the sampler synchronizes within the wait");
    assert_eq!(reply.stratum, 2, "upstream stratum plus one");
    assert_eq!(reply.reference_id, *b"FAKE");
    let offset = packet::resolve(reply.transmit, local_nanos()) - local_nanos();
    assert!(
        (400_000_000..600_000_000).contains(&offset),
        "served time should be shifted by about half a second, got {offset} ns"
    );

    drop(server);
    stop.store(true, Ordering::Relaxed);
    let _ = handle.join();
}

#[test]
fn a_spoofed_upstream_never_synchronizes() {
    let (upstream, stop, handle) = fake_upstream(0, true);
    let settings = NtpSettings {
        sync_mode: NtpSyncMode::Upstream,
        upstreams: vec![upstream.to_string()],
        upstream_min_poll_secs: 16,
        upstream_max_poll_secs: 64,
        ..NtpSettings::default()
    };
    let (server, address, _events) = start(settings);
    let socket = client();
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if let Some(reply) = query(&socket, address) {
            assert_eq!(reply.leap, packet::LEAP_UNSYNCHRONIZED);
            assert_eq!(reply.stratum, 16);
        }
    }
    drop(server);
    stop.store(true, Ordering::Relaxed);
    let _ = handle.join();
}

#[test]
fn stopping_the_listener_reports_stopped_once() {
    let (mut server, _address, events) = start(NtpSettings::default());
    server.stop();
    assert!(!server.is_running());
    let mut stopped = 0;
    while let Ok(event) = events.recv_timeout(Duration::from_millis(100)) {
        if matches!(event, NetworkToolEvent::Stopped { .. }) {
            stopped += 1;
        }
    }
    assert_eq!(stopped, 1);
}
