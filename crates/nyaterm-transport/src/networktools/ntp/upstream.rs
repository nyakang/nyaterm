//! Upstream sampling and reply validation for the NTP service.
//!
//! Sampling runs on its own thread so an unreachable upstream never delays a
//! client answer. Every reply is validated before it can influence what the
//! listener serves; a rejected sample leaves the previous one in place and the
//! serving path decides when that sample has gone stale.
//!
//! Validation is protocol-level only. There is no NTS, no shared secret and no
//! certificate: the guarantees are that a reply answers this exact query
//! (origin stamp match), arrives from the address we sent to (a connected UDP
//! socket), and agrees with the other upstreams.

use std::collections::{HashMap, HashSet};
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use nyaterm_core::diagnostics::log_host_port_id;
use nyaterm_core::models::networktools::{NtpSettings, NtpUpstream};

use super::packet::{self, Reply};

/// Cancellation latency of the sampler, matching the listener's poll.
const POLL_SLICE: Duration = Duration::from_millis(200);
const REPLY_BUFFER: usize = 1024;
/// Tolerated clock skew while ordering the four timestamps of one exchange.
const ORDER_SLACK_NANOS: i128 = 1_000_000_000;
const NANOS_PER_MILLI: i128 = 1_000_000;

/// One validated measurement, published to the listener.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct SyncSample {
    /// Server time minus local time.
    pub offset_nanos: i128,
    /// Round-trip delay to the reference upstream.
    pub delay_nanos: i128,
    pub stratum: u8,
    pub reference_id: [u8; 4],
    /// The reference timestamp the upstream reported, in local NTP nanoseconds.
    pub reference_nanos: i128,
    pub root_delay_ms: f64,
    pub root_dispersion_ms: f64,
    /// Local instant of the measurement, used to age the sample.
    pub taken_at: Instant,
}

/// State shared by the listener and the sampler.
pub(super) struct Shared {
    pub settings: NtpSettings,
    pub sample: Mutex<Option<SyncSample>>,
}

impl Shared {
    pub(super) fn new(settings: NtpSettings) -> Self {
        Self {
            settings,
            sample: Mutex::new(None),
        }
    }

    pub(super) fn current_sample(&self) -> Option<SyncSample> {
        self.sample
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

/// Why a reply cannot be used. Every variant is a distinct test case.
#[derive(Debug)]
pub(super) enum Rejection {
    Io(io::Error),
    /// A structural or sanity check failed; the message names the check.
    Malformed(&'static str),
    /// Kiss-o'-death `RATE`: slow down but keep the server.
    KissRapid,
    /// Kiss-o'-death `DENY`/`RSTR`: stop using this server for this run.
    KissDenied,
    /// Any other stratum-zero kiss code.
    KissOther([u8; 4]),
}

impl std::fmt::Display for Rejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::Malformed(reason) => f.write_str(reason),
            Self::KissRapid => f.write_str("kiss-o'-death RATE"),
            Self::KissDenied => f.write_str("kiss-o'-death DENY"),
            Self::KissOther(code) => write!(f, "kiss-o'-death {:?}", String::from_utf8_lossy(code)),
        }
    }
}

/// The policy the validator applies, derived from the settings once per run.
#[derive(Debug, Clone, Copy)]
pub(super) struct Limits {
    pub timeout_nanos: i128,
    pub max_root_distance_ms: f64,
    pub max_offset_nanos: i128,
    /// The listener's own address; a reply from it means a loop.
    pub own_address: SocketAddr,
}

impl Limits {
    pub(super) fn from_settings(settings: &NtpSettings, own_address: SocketAddr) -> Self {
        Self {
            timeout_nanos: i128::from(settings.upstream_timeout_ms) * NANOS_PER_MILLI,
            max_root_distance_ms: f64::from(settings.max_root_distance_ms),
            max_offset_nanos: i128::from(settings.max_offset_ms) * NANOS_PER_MILLI,
            own_address,
        }
    }
}

/// Validate one reply and turn it into a sample.
///
/// `sent` is the local instant the query was transmitted and `received` the
/// local instant the answer arrived, both as NTP nanoseconds.
pub(super) fn validate(
    reply: &Reply,
    sent: i128,
    received: i128,
    source: SocketAddr,
    limits: &Limits,
) -> Result<SyncSample, Rejection> {
    if reply.mode != packet::MODE_SERVER {
        return Err(Rejection::Malformed("not a server reply"));
    }
    if !(3..=4).contains(&reply.version) {
        return Err(Rejection::Malformed("unsupported version"));
    }
    if reply.leap == packet::LEAP_UNSYNCHRONIZED {
        return Err(Rejection::Malformed("upstream is unsynchronized"));
    }
    if reply.stratum == 0 {
        return Err(match &reply.reference_id {
            b"RATE" => Rejection::KissRapid,
            b"DENY" | b"RSTR" => Rejection::KissDenied,
            other => Rejection::KissOther(*other),
        });
    }
    if reply.stratum > 15 {
        return Err(Rejection::Malformed("stratum out of range"));
    }
    if source == limits.own_address {
        return Err(Rejection::Malformed("upstream is this listener"));
    }
    // Anti-spoofing: the origin field must echo the transmit stamp of this
    // exact query. Together with the connected socket this rejects blind
    // off-path injection and replayed packets.
    if reply.origin != packet::timestamp(sent) {
        return Err(Rejection::Malformed("origin stamp does not match"));
    }
    if reply.transmit.is_zero() {
        return Err(Rejection::Malformed("zero transmit stamp"));
    }

    let t2 = packet::resolve(reply.receive, received);
    let t3 = packet::resolve(reply.transmit, received);
    if t2 < sent - ORDER_SLACK_NANOS
        || t3 + ORDER_SLACK_NANOS < t2
        || received + ORDER_SLACK_NANOS < t3
    {
        return Err(Rejection::Malformed("timestamps out of order"));
    }

    let delay = (received - sent) - (t3 - t2);
    if delay < 0 || delay > limits.timeout_nanos {
        return Err(Rejection::Malformed("implausible round-trip delay"));
    }
    let root_delay = packet::fixed_to_millis(reply.root_delay);
    let root_dispersion = packet::fixed_to_millis(reply.root_dispersion);
    let distance_ms = delay as f64 / 2.0 / 1e6 + root_delay / 2.0 + root_dispersion;
    if distance_ms > limits.max_root_distance_ms {
        return Err(Rejection::Malformed("root distance too large"));
    }
    let offset = ((t2 - sent) + (t3 - received)) / 2;
    if offset.abs() > limits.max_offset_nanos {
        return Err(Rejection::Malformed(
            "offset exceeds the configured maximum",
        ));
    }

    Ok(SyncSample {
        offset_nanos: offset,
        delay_nanos: delay,
        stratum: reply.stratum,
        reference_id: reply.reference_id,
        reference_nanos: packet::resolve(reply.reference, received) + offset,
        root_delay_ms: root_delay,
        root_dispersion_ms: root_dispersion,
        taken_at: Instant::now(),
    })
}

fn sample_distance_ms(sample: &SyncSample) -> f64 {
    sample.delay_nanos as f64 / 2.0 / 1e6 + sample.root_delay_ms / 2.0 + sample.root_dispersion_ms
}

/// Combine the samples of one round.
///
/// This is a deliberately small intersection: the largest group of samples that
/// agree within `max_dispersion` is selected (ties go to the group containing
/// the sample with the smallest root distance), and the published offset is the
/// median of that group. It is not RFC 5905 clock select, but it lets the
/// agreeing majority outvote a single falseticker instead of anchoring on it.
pub(super) fn combine(samples: &[SyncSample], max_dispersion_nanos: i128) -> Option<SyncSample> {
    let mut ordered: Vec<&SyncSample> = samples.iter().collect();
    ordered.sort_by(|left, right| {
        sample_distance_ms(left)
            .partial_cmp(&sample_distance_ms(right))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    // `ordered` is distance-ascending, so a strict `>` keeps the closest group
    // when two groups agree on size.
    let mut accepted: Vec<&SyncSample> = Vec::new();
    for candidate in &ordered {
        let mut group: Vec<&SyncSample> = ordered
            .iter()
            .copied()
            .filter(|sample| {
                (sample.offset_nanos - candidate.offset_nanos).abs() <= max_dispersion_nanos
            })
            .collect();
        if group.len() > accepted.len() {
            group.sort_by_key(|sample| sample.offset_nanos);
            accepted = group;
        }
    }
    let reference = accepted
        .iter()
        .copied()
        .min_by(|left, right| {
            sample_distance_ms(left)
                .partial_cmp(&sample_distance_ms(right))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .or_else(|| ordered.first().copied())?;
    let offset = if accepted.len() % 2 == 1 {
        accepted[accepted.len() / 2].offset_nanos
    } else {
        let middle = accepted.len() / 2;
        (accepted[middle - 1].offset_nanos + accepted[middle].offset_nanos) / 2
    };
    let mut combined = reference.clone();
    combined.offset_nanos = offset;
    combined.delay_nanos = accepted
        .iter()
        .map(|sample| sample.delay_nanos)
        .min()
        .unwrap_or(reference.delay_nanos);
    combined.stratum = accepted
        .iter()
        .map(|sample| sample.stratum)
        .min()
        .unwrap_or(reference.stratum);
    Some(combined)
}

pub(super) fn spawn(
    shared: Arc<Shared>,
    stop: Arc<AtomicBool>,
    own_address: SocketAddr,
) -> io::Result<JoinHandle<()>> {
    thread::Builder::new()
        .name("nyaterm-networktools-ntp-upstream".to_string())
        .spawn(move || run(shared, stop, own_address))
}

fn run(shared: Arc<Shared>, stop: Arc<AtomicBool>, own_address: SocketAddr) {
    let settings = &shared.settings;
    let entries = match settings.upstream_entries() {
        Ok(entries) if !entries.is_empty() => entries,
        Ok(_) => return,
        Err(error) => {
            tracing::warn!(target: "nyaterm::networktools::ntp", %error, "upstream list rejected");
            return;
        }
    };
    let limits = Limits::from_settings(settings, own_address);
    let timeout = Duration::from_millis(u64::from(settings.upstream_timeout_ms));
    let max_dispersion_nanos = i128::from(settings.max_dispersion_ms) * NANOS_PER_MILLI;
    let min_poll = settings.upstream_min_poll_secs;
    let max_poll = settings.upstream_max_poll_secs;
    let mut poll = min_poll;
    let mut resolved: HashMap<String, SocketAddr> = HashMap::new();
    let mut denied: HashSet<usize> = HashSet::new();

    while !stop.load(Ordering::Relaxed) {
        let mut samples = Vec::new();
        let mut rapid = false;
        for (index, upstream) in entries.iter().enumerate() {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            if denied.contains(&index) {
                continue;
            }
            let upstream_id = log_host_port_id(&upstream.host, upstream.port);
            let address = match resolve(upstream, &mut resolved) {
                Ok(address) => address,
                Err(error) => {
                    tracing::debug!(
                        target: "nyaterm::networktools::ntp",
                        upstream_id = %upstream_id,
                        %error,
                        "upstream could not be resolved"
                    );
                    continue;
                }
            };
            if is_self(address, own_address) {
                tracing::warn!(
                    target: "nyaterm::networktools::ntp",
                    upstream_id = %upstream_id,
                    "upstream resolves to this listener; ignoring it"
                );
                denied.insert(index);
                continue;
            }
            match query(address, timeout, &limits, &stop) {
                Ok(sample) => samples.push(sample),
                Err(Rejection::KissDenied) => {
                    tracing::warn!(
                        target: "nyaterm::networktools::ntp",
                        upstream_id = %upstream_id,
                        "upstream asked us to stop; disabling it for this run"
                    );
                    denied.insert(index);
                }
                Err(Rejection::KissRapid) => {
                    rapid = true;
                }
                Err(error) => {
                    tracing::debug!(
                        target: "nyaterm::networktools::ntp",
                        upstream_id = %upstream_id,
                        %error,
                        "upstream reply rejected"
                    );
                }
            }
        }

        if let Some(sample) = combine(&samples, max_dispersion_nanos) {
            *shared
                .sample
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(sample);
            poll = (poll / 2).max(min_poll);
        } else if !samples.is_empty() {
            // Samples existed but none survived the agreement check.
            poll = (poll.saturating_mul(2)).min(max_poll);
        } else {
            poll = (poll.saturating_mul(2)).min(max_poll);
        }
        if rapid {
            poll = (poll.saturating_mul(2)).min(max_poll);
        }
        sleep_until_next_poll(poll, &stop);
    }
}

fn resolve(
    upstream: &NtpUpstream,
    cache: &mut HashMap<String, SocketAddr>,
) -> io::Result<SocketAddr> {
    let key = format!("{}:{}", upstream.host, upstream.port);
    if let Some(address) = cache.get(&key) {
        return Ok(*address);
    }
    let mut addresses = (upstream.host.as_str(), upstream.port).to_socket_addrs()?;
    let address = addresses
        .next()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "upstream name has no address"))?;
    cache.insert(key, address);
    Ok(address)
}

fn is_self(upstream: SocketAddr, own: SocketAddr) -> bool {
    if upstream.port() != own.port() {
        return false;
    }
    if !own.ip().is_unspecified() {
        return upstream.ip() == own.ip();
    }
    // A wildcard listener is reachable through every local address, including
    // loopback, so a loopback upstream on the same port is a loop as well.
    upstream.ip().is_loopback()
}

fn query(
    address: SocketAddr,
    timeout: Duration,
    limits: &Limits,
    stop: &AtomicBool,
) -> Result<SyncSample, Rejection> {
    let bind: SocketAddr = if address.is_ipv4() {
        (Ipv4Addr::UNSPECIFIED, 0).into()
    } else {
        (Ipv6Addr::UNSPECIFIED, 0).into()
    };
    let socket = UdpSocket::bind(bind).map_err(Rejection::Io)?;
    // A connected socket makes the kernel drop datagrams from any other
    // source, which is half of the anti-spoofing story.
    socket.connect(address).map_err(Rejection::Io)?;
    socket
        .set_read_timeout(Some(timeout.min(POLL_SLICE)))
        .map_err(Rejection::Io)?;

    let sent = packet::now_nanos(SystemTime::now());
    socket
        .send(&packet::build_request(packet::timestamp(sent)))
        .map_err(Rejection::Io)?;

    let deadline = Instant::now() + timeout;
    let mut buffer = [0u8; REPLY_BUFFER];
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(Rejection::Io(io::ErrorKind::Interrupted.into()));
        }
        match socket.recv(&mut buffer) {
            Ok(size) => {
                let received = packet::now_nanos(SystemTime::now());
                let reply = packet::parse_reply(&buffer[..size])
                    .ok_or(Rejection::Malformed("truncated reply"))?;
                return validate(&reply, sent, received, address, limits);
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                if Instant::now() >= deadline {
                    return Err(Rejection::Io(io::ErrorKind::TimedOut.into()));
                }
            }
            // Windows surfaces an ICMP port-unreachable on a connected UDP
            // socket as a connection reset. The socket is unusable after it, so
            // report the failure and let the next round build a fresh one.
            Err(error) => return Err(Rejection::Io(error)),
        }
    }
}

fn sleep_until_next_poll(poll_secs: u16, stop: &AtomicBool) {
    // A little jitter keeps a fleet of clients from polling in lockstep.
    let jitter = (SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.subsec_nanos())
        .unwrap_or(0)
        % 200) as u64;
    let total = Duration::from_millis(u64::from(poll_secs) * 1000 + jitter * 10);
    let deadline = Instant::now() + total;
    while Instant::now() < deadline {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        thread::sleep(POLL_SLICE.min(deadline.saturating_duration_since(Instant::now())));
    }
}

/// A reply builder shared by the sampler tests and the end-to-end fixtures.
#[cfg(test)]
pub(super) fn test_reply(
    transmit: packet::Timestamp,
    reference: packet::Timestamp,
    sent: packet::Timestamp,
) -> Reply {
    Reply {
        leap: 0,
        version: 4,
        mode: packet::MODE_SERVER,
        stratum: 2,
        poll: 6,
        precision: -20,
        root_delay: packet::millis_to_fixed(1.0),
        root_dispersion: packet::millis_to_fixed(1.0),
        reference_id: *b"TEST",
        reference,
        origin: sent,
        receive: transmit,
        transmit,
    }
}

#[cfg(test)]
mod tests {
    use super::{Limits, Rejection, SyncSample, combine, test_reply, validate};
    use crate::networktools::ntp::packet::{self, Reply, Timestamp};
    use std::net::SocketAddr;
    use std::time::{Duration, Instant};

    fn limits() -> Limits {
        Limits {
            timeout_nanos: 1_000_000_000,
            max_root_distance_ms: 1500.0,
            max_offset_nanos: 5_000_000_000i128,
            own_address: "127.0.0.1:123".parse::<SocketAddr>().unwrap(),
        }
    }

    fn source() -> SocketAddr {
        "192.0.2.5:123".parse().unwrap()
    }

    fn exchange(offset_nanos: i128) -> (Timestamp, i128, i128, Reply) {
        let sent = 3_900_000_000_000_000_000i128;
        let received = sent + 20_000_000;
        let server_time = sent + offset_nanos;
        let reply = test_reply(
            packet::timestamp(server_time),
            packet::timestamp(server_time - 1_000_000_000),
            packet::timestamp(sent),
        );
        (packet::timestamp(sent), sent, received, reply)
    }

    #[test]
    fn a_consistent_reply_becomes_a_sample() {
        let (_, sent, received, reply) = exchange(500_000_000);
        let sample = validate(&reply, sent, received, source(), &limits()).unwrap();
        // The 20 ms of measured one-way delay is split across both legs, so the
        // estimate lands at 490 ms rather than the true 500 ms.
        assert!((sample.offset_nanos - 490_000_000).abs() < 1_000);
        assert_eq!(sample.delay_nanos, 20_000_000);
    }

    #[test]
    fn structural_failures_are_rejected() {
        let (_, sent, received, reply) = exchange(0);

        let mut wrong_mode = reply.clone();
        wrong_mode.mode = 3;
        assert!(matches!(
            validate(&wrong_mode, sent, received, source(), &limits()),
            Err(Rejection::Malformed("not a server reply"))
        ));

        let mut wrong_version = reply.clone();
        wrong_version.version = 2;
        assert!(matches!(
            validate(&wrong_version, sent, received, source(), &limits()),
            Err(Rejection::Malformed("unsupported version"))
        ));

        let mut unsynchronized = reply.clone();
        unsynchronized.leap = packet::LEAP_UNSYNCHRONIZED;
        assert!(matches!(
            validate(&unsynchronized, sent, received, source(), &limits()),
            Err(Rejection::Malformed(_))
        ));

        let mut high_stratum = reply.clone();
        high_stratum.stratum = 16;
        assert!(matches!(
            validate(&high_stratum, sent, received, source(), &limits()),
            Err(Rejection::Malformed("stratum out of range"))
        ));
    }

    #[test]
    fn kiss_codes_are_classified() {
        let (_, sent, received, reply) = exchange(0);
        for (code, rapid) in [(b"RATE", true), (b"DENY", false), (b"RSTR", false)] {
            let mut kiss = reply.clone();
            kiss.stratum = 0;
            kiss.reference_id = *code;
            match validate(&kiss, sent, received, source(), &limits()) {
                Err(Rejection::KissRapid) => assert!(rapid),
                Err(Rejection::KissDenied) => assert!(!rapid),
                other => panic!("unexpected outcome for {code:?}: {other:?}"),
            }
        }
        let mut other = reply.clone();
        other.stratum = 0;
        other.reference_id = *b"STEP";
        assert!(matches!(
            validate(&other, sent, received, source(), &limits()),
            Err(Rejection::KissOther(_))
        ));
    }

    #[test]
    fn a_spoofed_origin_stamp_is_rejected() {
        let (sent_stamp, sent, received, mut reply) = exchange(0);
        reply.origin = Timestamp {
            seconds: sent_stamp.seconds,
            fraction: sent_stamp.fraction.wrapping_add(1),
        };
        assert!(matches!(
            validate(&reply, sent, received, source(), &limits()),
            Err(Rejection::Malformed("origin stamp does not match"))
        ));
    }

    #[test]
    fn a_reply_from_our_own_listener_is_rejected() {
        let (_, sent, received, reply) = exchange(0);
        let own = limits().own_address;
        assert!(matches!(
            validate(&reply, sent, received, own, &limits()),
            Err(Rejection::Malformed("upstream is this listener"))
        ));
    }

    #[test]
    fn disordered_timestamps_are_rejected() {
        let (_, sent, received, mut reply) = exchange(0);
        reply.receive = packet::timestamp(sent - 5_000_000_000);
        assert!(matches!(
            validate(&reply, sent, received, source(), &limits()),
            Err(Rejection::Malformed(_))
        ));
    }

    #[test]
    fn a_negative_or_huge_delay_is_rejected() {
        let (_, sent, _, reply) = exchange(0);
        // The answer claims it arrived before we sent the query.
        let received = sent - 5_000_000;
        assert!(matches!(
            validate(&reply, sent, received, source(), &limits()),
            Err(Rejection::Malformed(_))
        ));
    }

    #[test]
    fn root_distance_and_offset_limits_are_enforced() {
        let (_, sent, received, reply) = exchange(0);
        let mut tight = limits();
        tight.max_root_distance_ms = 0.001;
        assert!(matches!(
            validate(&reply, sent, received, source(), &tight),
            Err(Rejection::Malformed("root distance too large"))
        ));

        // An 8.99 s offset would also look out of order, so stay inside the
        // ordering slack and tighten the offset ceiling instead.
        let (_, sent, received, reply) = exchange(900_000_000);
        let mut tight = limits();
        tight.max_offset_nanos = 500_000_000;
        assert!(matches!(
            validate(&reply, sent, received, source(), &tight),
            Err(Rejection::Malformed(
                "offset exceeds the configured maximum"
            ))
        ));
    }

    fn sample(offset: i128, delay: i128, dispersion: f64) -> SyncSample {
        SyncSample {
            offset_nanos: offset,
            delay_nanos: delay,
            stratum: 2,
            reference_id: *b"TEST",
            reference_nanos: 0,
            root_delay_ms: 1.0,
            root_dispersion_ms: dispersion,
            taken_at: Instant::now(),
        }
    }

    #[test]
    fn combine_takes_the_median_of_agreeing_samples() {
        let samples = [
            sample(100_000_000, 20_000_000, 1.0),
            sample(120_000_000, 10_000_000, 2.0),
            sample(140_000_000, 30_000_000, 3.0),
        ];
        let combined = combine(&samples, 200_000_000).unwrap();
        assert_eq!(combined.offset_nanos, 120_000_000);
        assert_eq!(combined.delay_nanos, 10_000_000);
    }

    #[test]
    fn a_falseticker_is_dropped_instead_of_averaged_in() {
        let samples = [
            sample(100_000_000, 20_000_000, 1.0),
            sample(105_000_000, 30_000_000, 1.0),
            // The closest server is also the wrong one; the agreeing pair wins.
            sample(900_000_000, 5_000_000, 1.0),
        ];
        let combined = combine(&samples, 50_000_000).unwrap();
        assert_eq!(combined.offset_nanos, 102_500_000);
        assert_eq!(combined.stratum, 2);
    }

    #[test]
    fn a_lone_falseticker_cannot_outvote_the_majority() {
        let samples = [
            sample(10_000_000, 5_000_000, 1.0),
            sample(12_000_000, 6_000_000, 1.0),
            sample(500_000_000, 1_000_000, 0.5),
        ];
        let combined = combine(&samples, 20_000_000).unwrap();
        assert_eq!(combined.offset_nanos, 11_000_000);
    }

    #[test]
    fn combine_needs_at_least_one_sample() {
        assert!(combine(&[], 200_000_000).is_none());
    }

    #[test]
    fn a_timed_out_query_reports_an_io_error() {
        // No upstream answers on this reserved port; the sampler must fail
        // within its own timeout rather than hang.
        let limits = limits();
        let stop = std::sync::atomic::AtomicBool::new(false);
        let result = super::query(
            "127.0.0.1:9".parse().unwrap(),
            Duration::from_millis(100),
            &limits,
            &stop,
        );
        assert!(matches!(result, Err(Rejection::Io(_))));
    }
}
