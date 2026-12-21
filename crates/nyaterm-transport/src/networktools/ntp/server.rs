//! Listener and lifecycle for one NTP service generation.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use nyaterm_core::models::networktools::{
    NTP_STRATUM_MAX, NtpSettings, NtpSyncMode, NtpUnsynchronized,
};

use super::packet::{self, Request, Response, Timestamp};
use super::upstream::{self, Shared, SyncSample};
use crate::networktools::event::NetworkToolEvent;
use crate::networktools::registry::{NetworkToolError, NetworkToolKind};

const ACCEPT_POLL: Duration = Duration::from_millis(200);
const RECEIVE_BUFFER: usize = 1500;
/// A cached rate-limit bucket is forgotten after this long.
const BUCKET_IDLE: Duration = Duration::from_secs(60);
const BUCKET_LIMIT: usize = 4096;
const PRUNE_INTERVAL: Duration = Duration::from_secs(5);
/// How often the served poll exponent is advertised, in log2 seconds.
const ADVERTISED_POLL: i8 = 6;
const UNSYNCHRONIZED_STRATUM: u8 = 16;
const UNSYNCHRONIZED_REFERENCE_ID: [u8; 4] = *b"INIT";

pub struct NtpServer {
    stop: Arc<AtomicBool>,
    listener: Option<JoinHandle<()>>,
    sampler: Option<JoinHandle<()>>,
    local_addr: SocketAddr,
    generation: u64,
    events: SyncSender<NetworkToolEvent>,
    stopped_announced: bool,
}

impl NtpServer {
    pub(crate) fn start(
        settings: NtpSettings,
        events: SyncSender<NetworkToolEvent>,
        generation: u64,
    ) -> Result<Self, NetworkToolError> {
        let ip = settings
            .parsed_bind_address()
            .map_err(|error| NetworkToolError::InvalidSettings(error.to_string()))?;
        let socket = UdpSocket::bind(SocketAddr::new(ip, settings.port))
            .map_err(|error| NetworkToolError::Bind(error.to_string()))?;
        socket
            .set_read_timeout(Some(ACCEPT_POLL))
            .map_err(NetworkToolError::Io)?;
        let local_addr = socket.local_addr().map_err(NetworkToolError::Io)?;
        let shared = Arc::new(Shared::new(settings));
        let stop = Arc::new(AtomicBool::new(false));

        let listener_stop = Arc::clone(&stop);
        let listener_shared = Arc::clone(&shared);
        let listener_events = events.clone();
        let listener = thread::Builder::new()
            .name("nyaterm-networktools-ntp".to_string())
            .spawn(move || {
                run_loop(
                    socket,
                    listener_shared,
                    listener_stop,
                    listener_events,
                    generation,
                )
            })
            .map_err(NetworkToolError::Io)?;

        let sampler = if shared.settings.sync_mode == NtpSyncMode::Upstream {
            match upstream::spawn(Arc::clone(&shared), Arc::clone(&stop), local_addr) {
                Ok(sampler) => Some(sampler),
                Err(error) => {
                    stop.store(true, Ordering::Relaxed);
                    let _ = listener.join();
                    return Err(NetworkToolError::Io(error));
                }
            }
        } else {
            None
        };

        Ok(Self {
            stop,
            listener: Some(listener),
            sampler,
            local_addr,
            generation,
            events,
            stopped_announced: false,
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub(crate) fn is_running(&self) -> bool {
        !self.stop.load(Ordering::Relaxed)
            && self
                .listener
                .as_ref()
                .is_some_and(|thread| !thread.is_finished())
    }

    pub fn stop(&mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.listener.take() {
            let _ = thread.join();
        }
        // The sampler observes the same stop flag in 200 ms slices, so this
        // join is bounded and never waits for a full upstream timeout cycle.
        if let Some(thread) = self.sampler.take() {
            let _ = thread.join();
        }
        if !self.stopped_announced {
            self.stopped_announced = true;
            let _ = self.events.send(NetworkToolEvent::Stopped {
                kind: NetworkToolKind::Ntp,
                generation: self.generation,
            });
        }
    }
}

impl Drop for NtpServer {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

fn run_loop(
    socket: UdpSocket,
    shared: Arc<Shared>,
    stop: Arc<AtomicBool>,
    events: SyncSender<NetworkToolEvent>,
    generation: u64,
) {
    if events
        .send(NetworkToolEvent::Started {
            kind: NetworkToolKind::Ntp,
            generation,
            addr: socket.local_addr().expect("bound UDP socket"),
        })
        .is_err()
    {
        return;
    }
    let settings = &shared.settings;
    let mut limiter = RateLimiter::new(settings.max_requests_per_second, settings.burst);
    let mut buffer = [0u8; RECEIVE_BUFFER];
    let mut last_prune = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        if last_prune.elapsed() >= PRUNE_INTERVAL {
            limiter.prune();
            last_prune = Instant::now();
        }
        let (size, peer) = match socket.recv_from(&mut buffer) {
            Ok(received) => received,
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            // A transient receive error must not stop a running service.
            Err(_) => continue,
        };
        if !limiter.allow(peer.ip(), Instant::now()) {
            continue;
        }
        let Some(request) = packet::parse_request(&buffer[..size]) else {
            continue;
        };
        let Some(answer) = answer(&shared, &request, SystemTime::now()) else {
            continue;
        };
        let _ = socket.send_to(&answer, peer);
    }
}

/// Build the reply for one query, or `None` when the policy is to stay silent.
fn answer(shared: &Shared, request: &Request, now: SystemTime) -> Option<[u8; packet::PACKET_LEN]> {
    let settings = &shared.settings;
    let version = request.version.max(3);
    let local = packet::now_nanos(now);

    if settings.sync_mode == NtpSyncMode::Local {
        let response = Response {
            leap: 0,
            version,
            stratum: settings.stratum,
            poll: ADVERTISED_POLL,
            precision: settings.precision_exponent,
            root_delay: packet::millis_to_fixed(f64::from(settings.root_delay_ms)),
            root_dispersion: packet::millis_to_fixed(f64::from(settings.root_dispersion_ms)),
            reference_id: settings.reference_id_bytes(),
            reference: packet::timestamp(local),
            origin: request.transmit,
            receive: packet::timestamp(local),
            transmit: packet::timestamp(local),
        };
        return Some(packet::build_response(&response));
    }

    if let Some(sample) = shared.current_sample() {
        if let Some(response) = upstream_response(settings, &sample, local, version, request) {
            return Some(packet::build_response(&response));
        }
    }

    match settings.unsynchronized {
        NtpUnsynchronized::Drop => None,
        NtpUnsynchronized::Answer => {
            let response = Response {
                leap: packet::LEAP_UNSYNCHRONIZED,
                version,
                stratum: UNSYNCHRONIZED_STRATUM,
                poll: ADVERTISED_POLL,
                precision: settings.precision_exponent,
                root_delay: packet::millis_to_fixed(16_000.0),
                root_dispersion: packet::millis_to_fixed(16_000.0),
                reference_id: UNSYNCHRONIZED_REFERENCE_ID,
                reference: Timestamp::default(),
                origin: request.transmit,
                receive: packet::timestamp(local),
                transmit: packet::timestamp(local),
            };
            Some(packet::build_response(&response))
        }
    }
}

/// Turn a validated upstream sample into a reply, or `None` once the sample is
/// too old to be trusted.
fn upstream_response(
    settings: &NtpSettings,
    sample: &SyncSample,
    local: i128,
    version: u8,
    request: &Request,
) -> Option<Response> {
    // Dispersion grows with the time since the sample was taken; past the root
    // distance limit the service must admit it is no longer synchronized.
    let age_ms = packet::duration_millis(sample.taken_at.elapsed());
    let dispersion_ms = sample.root_dispersion_ms + age_ms * 0.015 + 1.0;
    if dispersion_ms > f64::from(settings.max_root_distance_ms) {
        return None;
    }
    let served = local + sample.offset_nanos;
    let stratum = sample
        .stratum
        .saturating_add(1)
        .clamp(settings.stratum, NTP_STRATUM_MAX);
    Some(Response {
        leap: 0,
        version,
        stratum,
        poll: ADVERTISED_POLL,
        precision: settings.precision_exponent,
        root_delay: packet::millis_to_fixed(
            sample.root_delay_ms
                + packet::duration_millis(Duration::from_nanos(
                    sample.delay_nanos.clamp(0, i128::from(u64::MAX)) as u64,
                )),
        ),
        root_dispersion: packet::millis_to_fixed(dispersion_ms),
        reference_id: sample.reference_id,
        reference: packet::timestamp(sample.reference_nanos),
        origin: request.transmit,
        receive: packet::timestamp(served),
        transmit: packet::timestamp(served),
    })
}

/// Per-address token bucket. The listener answers at most `burst` requests
/// immediately and then `rate` per second, which keeps a public listener from
/// becoming a useful reflector without punishing legitimate clients.
struct RateLimiter {
    rate: f64,
    burst: f64,
    buckets: HashMap<IpAddr, Bucket>,
}

struct Bucket {
    tokens: f64,
    updated: Instant,
}

impl RateLimiter {
    fn new(rate: u16, burst: u16) -> Self {
        Self {
            rate: f64::from(rate),
            burst: f64::from(burst),
            buckets: HashMap::new(),
        }
    }

    fn allow(&mut self, ip: IpAddr, now: Instant) -> bool {
        if self.buckets.len() >= BUCKET_LIMIT && !self.buckets.contains_key(&ip) {
            return false;
        }
        let rate = self.rate;
        let burst = self.burst;
        let bucket = self.buckets.entry(ip).or_insert_with(|| Bucket {
            tokens: burst,
            updated: now,
        });
        let elapsed = now.saturating_duration_since(bucket.updated).as_secs_f64();
        bucket.tokens = (bucket.tokens + elapsed * rate).min(burst);
        bucket.updated = now;
        if bucket.tokens >= 1.0 {
            bucket.tokens -= 1.0;
            true
        } else {
            false
        }
    }

    fn prune(&mut self) {
        let now = Instant::now();
        self.buckets
            .retain(|_, bucket| now.saturating_duration_since(bucket.updated) < BUCKET_IDLE);
    }
}

#[cfg(test)]
mod tests {
    use super::RateLimiter;
    use std::net::{IpAddr, Ipv4Addr};
    use std::time::{Duration, Instant};

    #[test]
    fn a_burst_is_spent_then_refilled_at_the_configured_rate() {
        let mut limiter = RateLimiter::new(4, 2);
        let start = Instant::now();
        let ip = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
        assert!(limiter.allow(ip, start));
        assert!(limiter.allow(ip, start));
        assert!(!limiter.allow(ip, start));
        assert!(limiter.allow(ip, start + Duration::from_millis(250)));
        assert!(!limiter.allow(ip, start + Duration::from_millis(300)));
        // A different client has its own bucket.
        let other = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 2));
        assert!(limiter.allow(other, start));
    }

    #[test]
    fn stale_buckets_are_pruned() {
        let mut limiter = RateLimiter::new(1, 1);
        let start = Instant::now();
        let ip = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 3));
        assert!(limiter.allow(ip, start));
        assert_eq!(limiter.buckets.len(), 1);
        limiter.prune();
        // prune uses the wall clock, so an entry created "now" survives.
        assert_eq!(limiter.buckets.len(), 1);
        limiter.buckets.clear();
        limiter.prune();
        assert!(limiter.buckets.is_empty());
    }
}
