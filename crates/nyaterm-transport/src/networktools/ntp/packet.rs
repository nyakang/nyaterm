//! NTPv4/SNTP wire format, shared by the listener and the upstream sampler.
//!
//! Only the fixed 48-byte header is interpreted. Extension fields and message
//! authentication codes are ignored, because this service neither offers NTS
//! nor authenticates. Times are handled as `i128` nanoseconds counted from the
//! NTP epoch (1900-01-01), which keeps the offset arithmetic exact; the 32-bit
//! era wrap in the wire format is applied only at the edges by [`timestamp`]
//! and [`resolve`].

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Size of the fixed header every NTP packet starts with.
pub(super) const PACKET_LEN: usize = 48;

pub(super) const MODE_CLIENT: u8 = 3;
pub(super) const MODE_SERVER: u8 = 4;
/// Leap indicator: the sender is not synchronized.
pub(super) const LEAP_UNSYNCHRONIZED: u8 = 3;

const NANOS_PER_SECOND: i128 = 1_000_000_000;
/// Seconds from 1900-01-01 to 1970-01-01.
const UNIX_TO_NTP_SECONDS: i128 = 2_208_988_800;
/// One NTP era in nanoseconds (2^32 seconds).
const ERA_NANOS: i128 = (1_i128 << 32) * NANOS_PER_SECOND;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Timestamp {
    pub seconds: u32,
    pub fraction: u32,
}

impl Timestamp {
    pub(super) fn is_zero(self) -> bool {
        self.seconds == 0 && self.fraction == 0
    }
}

/// A parsed client request: only the mode and the transmit stamp matter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Request {
    pub version: u8,
    pub transmit: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Reply {
    pub leap: u8,
    pub version: u8,
    pub mode: u8,
    pub stratum: u8,
    pub poll: i8,
    pub precision: i8,
    /// Raw 16.16 fixed point seconds.
    pub root_delay: u32,
    /// Raw 16.16 fixed point seconds.
    pub root_dispersion: u32,
    pub reference_id: [u8; 4],
    pub reference: Timestamp,
    pub origin: Timestamp,
    pub receive: Timestamp,
    pub transmit: Timestamp,
}

/// The fields the listener writes into one answer.
pub(super) struct Response {
    pub leap: u8,
    pub version: u8,
    pub stratum: u8,
    pub poll: i8,
    pub precision: i8,
    pub root_delay: u32,
    pub root_dispersion: u32,
    pub reference_id: [u8; 4],
    pub reference: Timestamp,
    pub origin: Timestamp,
    pub receive: Timestamp,
    pub transmit: Timestamp,
}

/// Nanoseconds since the NTP epoch for an instant of the system clock.
pub(super) fn now_nanos(now: SystemTime) -> i128 {
    match now.duration_since(UNIX_EPOCH) {
        Ok(since) => UNIX_TO_NTP_SECONDS * NANOS_PER_SECOND + since.as_nanos() as i128,
        // A clock before 1970 is far outside anything this service should serve,
        // but subtracting keeps the arithmetic total instead of panicking.
        Err(error) => UNIX_TO_NTP_SECONDS * NANOS_PER_SECOND - error.duration().as_nanos() as i128,
    }
}

/// Split an absolute NTP time into the 32.32 wire representation. The era is
/// implicit: the seconds field wraps in 2036 exactly as RFC 5905 specifies.
pub(super) fn timestamp(nanos: i128) -> Timestamp {
    let seconds = nanos.div_euclid(NANOS_PER_SECOND);
    let remainder = nanos.rem_euclid(NANOS_PER_SECOND);
    Timestamp {
        seconds: (seconds.rem_euclid(1_i128 << 32)) as u32,
        fraction: ((remainder << 32) / NANOS_PER_SECOND) as u32,
    }
}

/// Expand a 32.32 wire time into the era closest to `near`.
pub(super) fn resolve(stamp: Timestamp, near: i128) -> i128 {
    let base = i128::from(stamp.seconds) * NANOS_PER_SECOND
        + (i128::from(stamp.fraction) * NANOS_PER_SECOND) / (1_i128 << 32);
    let offset = near - base;
    // Round to the nearest era so a value written just before the 2036 wrap
    // still lands in era 0 when the local clock says so.
    let eras = (offset + ERA_NANOS / 2).div_euclid(ERA_NANOS);
    base + eras * ERA_NANOS
}

/// NaN-safe conversion of milliseconds into the 16.16 fixed point format.
///
/// The field saturates at its largest representable value instead of wrapping,
/// so an absurd configuration can never turn into a tiny root delay.
pub(super) fn millis_to_fixed(millis: f64) -> u32 {
    if millis.is_nan() || millis <= 0.0 {
        return 0;
    }
    let scaled = millis / 1000.0 * 65536.0;
    if scaled >= f64::from(u32::MAX) {
        u32::MAX
    } else {
        scaled.round() as u32
    }
}

pub(super) fn fixed_to_millis(value: u32) -> f64 {
    f64::from(value) * 1000.0 / 65536.0
}

/// Parse a client query. Anything that is not a well-formed client mode packet
/// is dropped silently: answering malformed input only creates a reflector.
pub(super) fn parse_request(bytes: &[u8]) -> Option<Request> {
    if bytes.len() < PACKET_LEN {
        return None;
    }
    let version = (bytes[0] >> 3) & 0x07;
    let mode = bytes[0] & 0x07;
    if mode != MODE_CLIENT || version == 0 || version > 4 {
        return None;
    }
    Some(Request {
        version,
        transmit: read_timestamp(bytes, 40),
    })
}

/// Parse an upstream answer. Field acceptance is decided by the sampler, so
/// this only rejects truncated packets.
pub(super) fn parse_reply(bytes: &[u8]) -> Option<Reply> {
    if bytes.len() < PACKET_LEN {
        return None;
    }
    let mut reference_id = [0u8; 4];
    reference_id.copy_from_slice(&bytes[12..16]);
    Some(Reply {
        leap: bytes[0] >> 6,
        version: (bytes[0] >> 3) & 0x07,
        mode: bytes[0] & 0x07,
        stratum: bytes[1],
        poll: bytes[2] as i8,
        precision: bytes[3] as i8,
        root_delay: read_u32(bytes, 4),
        root_dispersion: read_u32(bytes, 8),
        reference_id,
        reference: read_timestamp(bytes, 16),
        origin: read_timestamp(bytes, 24),
        receive: read_timestamp(bytes, 32),
        transmit: read_timestamp(bytes, 40),
    })
}

pub(super) fn build_request(transmit: Timestamp) -> [u8; PACKET_LEN] {
    let mut bytes = [0u8; PACKET_LEN];
    // No leap warning, version 4, client mode.
    bytes[0] = 4 << 3 | MODE_CLIENT;
    bytes[2] = 4; // poll hint, informational only
    write_timestamp(&mut bytes, 40, transmit);
    bytes
}

pub(super) fn build_response(response: &Response) -> [u8; PACKET_LEN] {
    let mut bytes = [0u8; PACKET_LEN];
    bytes[0] = (response.leap << 6) | ((response.version & 0x07) << 3) | MODE_SERVER;
    bytes[1] = response.stratum;
    bytes[2] = response.poll as u8;
    bytes[3] = response.precision as u8;
    bytes[4..8].copy_from_slice(&response.root_delay.to_be_bytes());
    bytes[8..12].copy_from_slice(&response.root_dispersion.to_be_bytes());
    bytes[12..16].copy_from_slice(&response.reference_id);
    write_timestamp(&mut bytes, 16, response.reference);
    write_timestamp(&mut bytes, 24, response.origin);
    write_timestamp(&mut bytes, 32, response.receive);
    write_timestamp(&mut bytes, 40, response.transmit);
    bytes
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn read_timestamp(bytes: &[u8], offset: usize) -> Timestamp {
    Timestamp {
        seconds: read_u32(bytes, offset),
        fraction: read_u32(bytes, offset + 4),
    }
}

fn write_timestamp(bytes: &mut [u8], offset: usize, stamp: Timestamp) {
    bytes[offset..offset + 4].copy_from_slice(&stamp.seconds.to_be_bytes());
    bytes[offset + 4..offset + 8].copy_from_slice(&stamp.fraction.to_be_bytes());
}

/// Round a duration to the nearest whole millisecond, for 16.16 fields.
pub(super) fn duration_millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

#[cfg(test)]
mod tests {
    use super::{
        ERA_NANOS, LEAP_UNSYNCHRONIZED, MODE_SERVER, NANOS_PER_SECOND, PACKET_LEN, Response,
        Timestamp, UNIX_TO_NTP_SECONDS, build_request, build_response, fixed_to_millis,
        millis_to_fixed, now_nanos, parse_reply, parse_request, resolve, timestamp,
    };
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn a_client_request_is_well_formed_and_round_trips_its_transmit_stamp() {
        let stamp = timestamp(now_nanos(UNIX_EPOCH + Duration::from_secs(1_700_000_000)));
        let bytes = build_request(stamp);
        assert_eq!(bytes.len(), PACKET_LEN);
        assert_eq!(bytes[0] & 0x07, 3);
        assert_eq!((bytes[0] >> 3) & 0x07, 4);
        let request = parse_request(&bytes).expect("client request");
        assert_eq!(request.version, 4);
        assert_eq!(request.transmit, stamp);
    }

    #[test]
    fn only_client_mode_packets_are_requests() {
        let mut bytes = build_request(Timestamp::default());
        bytes[0] = 4 << 3 | 4;
        assert!(parse_request(&bytes).is_none());
        bytes[0] = 4 << 3 | 3;
        assert!(parse_request(&bytes).is_some());
        assert!(parse_request(&bytes[..PACKET_LEN - 1]).is_none());
        bytes[0] = 5 << 3 | 3;
        assert!(parse_request(&bytes).is_none());
    }

    #[test]
    fn a_response_round_trips_every_field_that_matters() {
        let response = Response {
            leap: 0,
            version: 4,
            stratum: 3,
            poll: 6,
            precision: -20,
            root_delay: millis_to_fixed(12.5),
            root_dispersion: millis_to_fixed(3.25),
            reference_id: *b"GPS ",
            reference: Timestamp {
                seconds: 3_900_000_000,
                fraction: 1,
            },
            origin: Timestamp {
                seconds: 3_900_000_001,
                fraction: 2,
            },
            receive: Timestamp {
                seconds: 3_900_000_002,
                fraction: 3,
            },
            transmit: Timestamp {
                seconds: 3_900_000_003,
                fraction: 4,
            },
        };
        let bytes = build_response(&response);
        assert_eq!(bytes[0] & 0x07, MODE_SERVER);
        assert_eq!(bytes[1], 3);
        assert_eq!(bytes[2], 6);
        assert_eq!(bytes[3], (-20i8) as u8);
        let reply = parse_reply(&bytes).expect("reply");
        assert_eq!(reply.version, 4);
        assert_eq!(reply.stratum, 3);
        assert_eq!(reply.poll, 6);
        assert_eq!(reply.precision, -20);
        assert!((fixed_to_millis(reply.root_delay) - 12.5).abs() < 0.01);
        assert!((fixed_to_millis(reply.root_dispersion) - 3.25).abs() < 0.01);
        assert_eq!(reply.reference_id, *b"GPS ");
        assert_eq!(reply.origin, response.origin);
        assert_eq!(reply.transmit, response.transmit);
        assert!(parse_reply(&bytes[..PACKET_LEN - 1]).is_none());
    }

    #[test]
    fn timestamps_resolve_to_the_era_near_the_reference() {
        let now = UNIX_TO_NTP_SECONDS * NANOS_PER_SECOND + 1_700_000_000 * NANOS_PER_SECOND;
        let stamp = timestamp(now);
        assert!((resolve(stamp, now) - now).abs() < 1_000);

        // Past the 2036 wrap the seconds field restarts, and the reference is
        // what tells the decoder which era it is looking at.
        let after_wrap = ERA_NANOS + 1_000 * NANOS_PER_SECOND;
        let stamp = timestamp(after_wrap);
        assert_eq!(stamp.seconds, 1_000);
        assert!((resolve(stamp, after_wrap) - after_wrap).abs() < 1_000);
        assert_eq!(timestamp(after_wrap).seconds, stamp.seconds);
    }

    #[test]
    fn zero_and_unsynchronized_markers_are_visible() {
        assert!(Timestamp::default().is_zero());
        let response = Response {
            leap: LEAP_UNSYNCHRONIZED,
            version: 4,
            stratum: 16,
            poll: 0,
            precision: 0,
            root_delay: 0,
            root_dispersion: 0,
            reference_id: *b"INIT",
            reference: Timestamp::default(),
            origin: Timestamp::default(),
            receive: Timestamp::default(),
            transmit: Timestamp::default(),
        };
        let reply = parse_reply(&build_response(&response)).unwrap();
        assert_eq!(reply.leap, LEAP_UNSYNCHRONIZED);
        assert_eq!(reply.stratum, 16);
        assert!(reply.transmit.is_zero());
    }

    #[test]
    fn millisecond_conversion_saturates_instead_of_wrapping() {
        assert_eq!(millis_to_fixed(0.0), 0);
        assert_eq!(millis_to_fixed(f64::NAN), 0);
        assert_eq!(millis_to_fixed(1_000.0), 65_536);
        assert_eq!(millis_to_fixed(1e12), u32::MAX);
        assert!((fixed_to_millis(millis_to_fixed(250.0)) - 250.0).abs() < 0.01);
    }
}
