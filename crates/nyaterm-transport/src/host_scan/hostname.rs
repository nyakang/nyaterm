//! Reverse name resolution for the scan table.
//!
//! The system resolver has no timeout parameter, so every lookup runs on its own
//! thread and the caller only waits for its deadline. A lookup that overruns is
//! abandoned instead of blocking the scan or the window close path.
//!
//! The system resolver, multicast DNS and NetBIOS node status are asked at the
//! same time, because each covers devices the others do not: PTR records exist
//! only where the network publishes them, `.local` names live in mDNS, and
//! Windows workstations answer NBSTAT when the DNS server knows nothing about
//! them. Their answers are merged rather than raced: the first one starts a
//! short settle window, then the most informative name wins. Asking at the same
//! time also means the name arrives after ~400ms instead of after the resolver's
//! own multi-second timeout.
//!
//! A target that is one of this machine's own addresses skips the network
//! entirely and reports the local computer name.

use std::net::Ipv4Addr;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// mDNS and NetBIOS node status are both a single small UDP exchange; neither
/// needs the full DNS deadline.
const LOCAL_PROBE_TIMEOUT: Duration = Duration::from_millis(400);
/// After the first answer, how long the other paths may still add theirs before
/// the candidates are ranked. Long enough for a local protocol to land, short
/// enough that a PTR answer is not delayed by the resolver's deadline.
const NAME_SETTLE: Duration = Duration::from_millis(150);
/// mDNS recommends repeating a query that went unanswered; 200ms keeps two
/// attempts inside the local probe budget without flooding the group.
const MDNS_RETRY: Duration = Duration::from_millis(200);

const MDNS_GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const MDNS_PORT: u16 = 5353;
const NETBIOS_PORT: u16 = 137;
const DNS_TYPE_PTR: u16 = 0x000C;

/// Where a name came from. A canonical DNS answer outranks a local one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Dns,
    Local,
}

/// Resolve `ip` to a host name within `timeout`.
///
/// `None` means the address has no name or every lookup exceeded its budget;
/// the table shows "unknown" rather than an empty cell.
///
/// `late` receives the system resolver's answer if it only arrives after the
/// deadline. `getnameinfo` cannot be cancelled: on a host whose name is
/// published only over mDNS, Windows first times out its PTR query and then
/// falls back to mDNS, probing every adapter; that takes seconds on a machine
/// with several virtual adapters. Returning `None` at the deadline would throw
/// away a name that is merely slow, so the caller can publish it as a late row
/// update instead.
pub fn reverse_lookup(
    ip: Ipv4Addr,
    timeout: Duration,
    late: Option<Box<dyn FnOnce(String) + Send>>,
) -> Option<String> {
    // A scan can include this machine; its own name needs no network at all.
    if is_local_address(ip)
        && let Some(name) = local_host_name()
    {
        return Some(name);
    }

    let (sender, receiver) = mpsc::channel::<(Source, String)>();
    let deadline = Instant::now() + timeout;

    std::thread::spawn({
        let sender = sender.clone();
        move || {
            let Some(name) = system_reverse_lookup(ip) else {
                return;
            };
            // When the deadline already passed the receiver is gone; the answer
            // is still correct and the caller asked to hear about it.
            if sender.send((Source::Dns, name.clone())).is_err()
                && let Some(late) = late
            {
                late(name);
            }
        }
    });
    for lookup in [lookup_mdns, lookup_netbios] {
        let sender = sender.clone();
        let budget = timeout.min(LOCAL_PROBE_TIMEOUT);
        std::thread::spawn(move || {
            if let Some(name) = lookup(ip, budget) {
                let _ = sender.send((Source::Local, name));
            }
        });
    }
    drop(sender);

    let mut candidates: Vec<(Source, String)> = Vec::new();
    let mut settle: Option<Instant> = None;
    loop {
        let wait_until = settle.map_or(deadline, |settle| settle.min(deadline));
        let Some(remaining) = wait_until.checked_duration_since(Instant::now()) else {
            return choose_name(&candidates);
        };
        match receiver.recv_timeout(remaining) {
            Ok(candidate) => {
                candidates.push(candidate);
                // Every path has its own budget; the settle window lets them
                // merge instead of returning whichever answered first.
                settle.get_or_insert_with(|| Instant::now() + NAME_SETTLE);
            }
            // Either the deadline passed or every lookup finished without a
            // name; both mean "whatever the paths produced".
            Err(_) => return choose_name(&candidates),
        }
    }
}

/// Rank the names the paths returned.
///
/// A DNS answer outranks a local-protocol answer, and a qualified name outranks
/// a bare label, so `nas.lan` and `nas.local` beat a NetBIOS `NAS` for the same
/// host. Duplicate spellings are folded case-insensitively.
fn choose_name(candidates: &[(Source, String)]) -> Option<String> {
    let mut best: Option<((u8, bool, String), &str)> = None;
    for (source, name) in candidates {
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        let rank = match source {
            Source::Dns => 0,
            Source::Local => 1,
        };
        let key = (rank, !name.contains('.'), name.to_lowercase());
        if best.as_ref().is_none_or(|(current, _)| key < *current) {
            best = Some((key, name));
        }
    }
    best.map(|(_, name)| name.to_string())
}

/// Whether `ip` is assigned to this machine.
///
/// Binding a UDP socket to an address only succeeds when the stack owns it, so
/// this needs no interface enumeration. Loopback always belongs to this host.
fn is_local_address(ip: Ipv4Addr) -> bool {
    ip.is_loopback() || ip.is_unspecified() || std::net::UdpSocket::bind((ip, 0)).is_ok()
}

#[cfg(target_os = "windows")]
fn local_host_name() -> Option<String> {
    std::env::var("COMPUTERNAME")
        .ok()
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
}

#[cfg(unix)]
fn local_host_name() -> Option<String> {
    let mut buffer = [libc::c_char::default(); 256];
    if unsafe { libc::gethostname(buffer.as_mut_ptr(), buffer.len()) } != 0 {
        return None;
    }
    let bytes: Vec<u8> = buffer
        .iter()
        .map(|value| *value as u8)
        .take_while(|byte| *byte != 0)
        .collect();
    let name = String::from_utf8_lossy(&bytes).trim().to_string();
    (!name.is_empty()).then_some(name)
}

#[cfg(target_os = "windows")]
fn system_reverse_lookup(ip: Ipv4Addr) -> Option<String> {
    #[repr(C)]
    struct SockAddrIn {
        family: u16,
        port: u16,
        address: u32,
        zero: [u8; 8],
    }

    // Declared directly, like the ICMP bindings in `ping::platform`: the only
    // symbol needed is the ANSI reverse lookup from the socket library the
    // standard library already links.
    unsafe extern "system" {
        fn getnameinfo(
            address: *const SockAddrIn,
            address_len: i32,
            host: *mut u8,
            host_len: u32,
            service: *mut u8,
            service_len: u32,
            flags: i32,
        ) -> i32;
    }

    const AF_INET: u16 = 2;
    /// Fail instead of returning a numeric address as the "name".
    const NI_NAMEREQD: i32 = 0x4;

    let address = SockAddrIn {
        family: AF_INET,
        port: 0,
        address: u32::from_ne_bytes(ip.octets()),
        zero: [0; 8],
    };
    let mut buffer = [0u8; 256];
    let result = unsafe {
        getnameinfo(
            &address,
            std::mem::size_of::<SockAddrIn>() as i32,
            buffer.as_mut_ptr(),
            buffer.len() as u32,
            std::ptr::null_mut(),
            0,
            NI_NAMEREQD,
        )
    };
    if result != 0 {
        return None;
    }
    let end = buffer
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(buffer.len());
    let name = String::from_utf8_lossy(&buffer[..end]).trim().to_string();
    (!name.is_empty()).then_some(name)
}

#[cfg(unix)]
fn system_reverse_lookup(ip: Ipv4Addr) -> Option<String> {
    let mut address: libc::sockaddr_in = unsafe { std::mem::zeroed() };
    address.sin_family = libc::AF_INET as libc::sa_family_t;
    address.sin_port = 0;
    // `s_addr` is stored in network byte order, so the octets must be copied in
    // memory order rather than converted through a big-endian integer.
    address.sin_addr.s_addr = u32::from_ne_bytes(ip.octets());
    let mut host = [libc::c_char::default(); 256];
    let result = unsafe {
        libc::getnameinfo(
            &address as *const libc::sockaddr_in as *const libc::sockaddr,
            std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t,
            host.as_mut_ptr(),
            host.len() as libc::socklen_t,
            std::ptr::null_mut(),
            0,
            libc::NI_NAMEREQD,
        )
    };
    if result != 0 {
        return None;
    }
    let bytes: Vec<u8> = host
        .iter()
        .map(|value| *value as u8)
        .take_while(|byte| *byte != 0)
        .collect();
    let name = String::from_utf8_lossy(&bytes).trim().to_string();
    (!name.is_empty()).then_some(name)
}

/// Ask the address for its NetBIOS node status (UDP 137) and return the
/// workstation name. Used when the DNS lookup produced nothing.
fn lookup_netbios(ip: Ipv4Addr, timeout: Duration) -> Option<String> {
    use std::net::UdpSocket;

    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.set_write_timeout(Some(timeout)).ok()?;
    socket.connect((ip, NETBIOS_PORT)).ok()?;
    let query = build_node_status_query(0x4e59);
    let attempts = 2;
    for _ in 0..attempts {
        socket.set_read_timeout(Some(timeout / attempts)).ok()?;
        // NetBIOS name service is a single datagram; Windows drops the odd one
        // under load, so one unanswered query is not evidence of no name.
        let _ = socket.send(&query);
        let mut buffer = [0u8; 1024];
        if let Ok(read) = socket.recv(&mut buffer)
            && let Some(name) = parse_node_status_response(&buffer[..read])
        {
            return Some(name);
        }
    }
    None
}

/// Ask the mDNS group for the address's PTR record.
///
/// A query sent from an ephemeral port gets a unicast answer (the QU bit asks for
/// one explicitly), so no multicast socket or membership is needed.
fn lookup_mdns(ip: Ipv4Addr, timeout: Duration) -> Option<String> {
    use std::net::UdpSocket;

    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.set_write_timeout(Some(timeout)).ok()?;
    let query = build_ptr_query(0x6d64, &ptr_name(ip), true);

    let deadline = Instant::now() + timeout;
    let mut next_send = Instant::now();
    let mut buffer = [0u8; 1024];
    while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
        if Instant::now() >= next_send {
            // mDNS is a single datagram over multicast, which a busy or lossy
            // segment drops; mDNS's own remedy is to ask again.
            let _ = socket.send_to(&query, (MDNS_GROUP, MDNS_PORT));
            next_send = Instant::now() + MDNS_RETRY;
        }
        socket
            .set_read_timeout(Some(remaining.min(MDNS_RETRY)))
            .ok()?;
        match socket.recv_from(&mut buffer) {
            Ok((read, _)) => {
                if let Some(name) = parse_ptr_response(&buffer[..read]) {
                    return Some(name);
                }
            }
            Err(_) => continue,
        }
    }
    None
}

/// `10.1.2.3` becomes `3.2.1.10.in-addr.arpa`.
fn ptr_name(ip: Ipv4Addr) -> String {
    let [a, b, c, d] = ip.octets();
    format!("{d}.{c}.{b}.{a}.in-addr.arpa")
}

/// A PTR query for one name. `unicast_response` sets the mDNS QU bit, which asks
/// the responder to answer to the query's own port instead of the group.
fn build_ptr_query(transaction_id: u16, name: &str, unicast_response: bool) -> Vec<u8> {
    let mut packet = Vec::with_capacity(64);
    packet.extend_from_slice(&transaction_id.to_be_bytes());
    packet.extend_from_slice(&0x0000u16.to_be_bytes()); // flags: standard query
    packet.extend_from_slice(&1u16.to_be_bytes()); // questions
    packet.extend_from_slice(&0u16.to_be_bytes()); // answers
    packet.extend_from_slice(&0u16.to_be_bytes()); // authority
    packet.extend_from_slice(&0u16.to_be_bytes()); // additional
    for label in name.split('.') {
        if label.is_empty() || label.len() > 63 {
            continue;
        }
        packet.push(label.len() as u8);
        packet.extend_from_slice(label.as_bytes());
    }
    packet.push(0);
    packet.extend_from_slice(&DNS_TYPE_PTR.to_be_bytes());
    let question_class: u16 = if unicast_response { 0x8001 } else { 0x0001 };
    packet.extend_from_slice(&question_class.to_be_bytes());
    packet
}

/// Read the first PTR answer of a DNS response.
fn parse_ptr_response(packet: &[u8]) -> Option<String> {
    if packet.len() < 12 {
        return None;
    }
    let questions = u16::from_be_bytes([packet[4], packet[5]]) as usize;
    let answers = u16::from_be_bytes([packet[6], packet[7]]) as usize;
    let mut offset = 12;
    for _ in 0..questions {
        offset = skip_name(packet, offset)?;
        offset = offset.checked_add(4)?; // type + class
    }
    for _ in 0..answers {
        offset = skip_name(packet, offset)?;
        if offset + 10 > packet.len() {
            return None;
        }
        let record_type = u16::from_be_bytes([packet[offset], packet[offset + 1]]);
        let data_len = u16::from_be_bytes([packet[offset + 8], packet[offset + 9]]) as usize;
        offset += 10;
        if offset + data_len > packet.len() {
            return None;
        }
        if record_type == DNS_TYPE_PTR
            && let Some(name) = read_name(packet, offset)
        {
            let name = name.trim_end_matches('.').to_string();
            if !name.is_empty() {
                return Some(name);
            }
        }
        offset += data_len;
    }
    None
}

/// Read a possibly compressed DNS name and join its labels.
fn read_name(packet: &[u8], start: usize) -> Option<String> {
    let mut labels = Vec::new();
    let mut cursor = start;
    // A compression pointer may chain, but a malformed packet could loop.
    for _ in 0..8 {
        let length = *packet.get(cursor)?;
        match length {
            0 => return (!labels.is_empty()).then(|| labels.join(".")),
            0xC0..=0xFF => {
                let low = *packet.get(cursor + 1)? as usize;
                cursor = ((length as usize & 0x3F) << 8) | low;
            }
            _ => {
                let label_start = cursor + 1;
                let label_end = label_start.checked_add(length as usize)?;
                let label = packet.get(label_start..label_end)?;
                labels.push(String::from_utf8_lossy(label).into_owned());
                cursor = label_end;
            }
        }
    }
    None
}

/// NBSTAT wildcard query for the `*` name: `CK` encodes the `0x2A` name byte and
/// the remaining fifteen bytes are the zero padding, all shifted by `'A'`.
fn build_node_status_query(transaction_id: u16) -> Vec<u8> {
    let mut packet = Vec::with_capacity(50);
    packet.extend_from_slice(&transaction_id.to_be_bytes());
    packet.extend_from_slice(&0x0000u16.to_be_bytes()); // flags: query
    packet.extend_from_slice(&1u16.to_be_bytes()); // questions
    packet.extend_from_slice(&0u16.to_be_bytes()); // answers
    packet.extend_from_slice(&0u16.to_be_bytes()); // authority
    packet.extend_from_slice(&0u16.to_be_bytes()); // additional
    packet.push(0x20); // length of the encoded name
    packet.extend_from_slice(b"CK");
    for _ in 0..15 {
        packet.extend_from_slice(b"AA");
    }
    packet.push(0);
    packet.extend_from_slice(&0x0021u16.to_be_bytes()); // NBSTAT
    packet.extend_from_slice(&0x0001u16.to_be_bytes()); // IN
    packet
}

/// Read the first unique workstation (`0x00`) name out of a node status answer.
fn parse_node_status_response(packet: &[u8]) -> Option<String> {
    // Header: id, flags, question, answer, authority and additional counts.
    if packet.len() < 12 {
        return None;
    }
    let questions = u16::from_be_bytes([packet[4], packet[5]]) as usize;
    let answers = u16::from_be_bytes([packet[6], packet[7]]) as usize;
    let mut offset = 12;
    for _ in 0..questions {
        offset = skip_name(packet, offset)?;
        offset = offset.checked_add(4)?; // type + class
    }
    for _ in 0..answers {
        offset = skip_name(packet, offset)?;
        if offset + 10 > packet.len() {
            return None;
        }
        let record_type = u16::from_be_bytes([packet[offset], packet[offset + 1]]);
        let data_len = u16::from_be_bytes([packet[offset + 8], packet[offset + 9]]) as usize;
        offset += 10;
        if offset + data_len > packet.len() {
            return None;
        }
        if record_type == 0x21
            && let Some(name) = parse_node_status_entries(&packet[offset..offset + data_len])
        {
            return Some(name);
        }
        offset += data_len;
    }
    None
}

/// Entry layout: 15 name bytes, the suffix byte, then a two-byte flag word.
/// Group flags (`0x8000`) mark workgroup names, which are never the host.
fn parse_node_status_entries(data: &[u8]) -> Option<String> {
    let count = *data.first()? as usize;
    for index in 0..count {
        let start = 1 + index * 18;
        let entry = data.get(start..start + 18)?;
        let suffix = entry[15];
        let flags = u16::from_be_bytes([entry[16], entry[17]]);
        if flags & 0x8000 != 0 || (suffix != 0x00 && suffix != 0x20) {
            continue;
        }
        let raw = &entry[..15];
        let end = raw.iter().position(|byte| *byte == 0).unwrap_or(raw.len());
        let name = String::from_utf8_lossy(&raw[..end]).trim().to_string();
        if !name.is_empty() {
            return Some(name);
        }
    }
    None
}

/// Advance past a (possibly compressed) DNS name and return the next offset.
fn skip_name(packet: &[u8], mut offset: usize) -> Option<usize> {
    loop {
        let length = *packet.get(offset)?;
        match length {
            0 => return Some(offset + 1),
            // Compression pointer: two bytes and the name ends here.
            0xC0..=0xFF => return offset.checked_add(2).filter(|next| *next <= packet.len()),
            _ => offset = offset.checked_add(1 + length as usize)?,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Source, build_node_status_query, build_ptr_query, choose_name, is_local_address,
        local_host_name, parse_node_status_response, parse_ptr_response, ptr_name, read_name,
        reverse_lookup, skip_name,
    };
    use std::net::Ipv4Addr;
    use std::time::{Duration, Instant};

    fn ptr_response(answer_name: &[u8], compressed: bool) -> Vec<u8> {
        let mut packet = Vec::new();
        packet.extend_from_slice(&0x6d64u16.to_be_bytes());
        packet.extend_from_slice(&0x8400u16.to_be_bytes()); // response
        packet.extend_from_slice(&1u16.to_be_bytes()); // one question
        packet.extend_from_slice(&1u16.to_be_bytes()); // one answer
        packet.extend_from_slice(&0u16.to_be_bytes());
        packet.extend_from_slice(&0u16.to_be_bytes());
        // Echoed question: 3.2.1.10.in-addr.arpa PTR IN
        for label in ["3", "2", "1", "10", "in-addr", "arpa"] {
            packet.push(label.len() as u8);
            packet.extend_from_slice(label.as_bytes());
        }
        packet.push(0);
        packet.extend_from_slice(&0x000Cu16.to_be_bytes());
        packet.extend_from_slice(&0x0001u16.to_be_bytes());
        if compressed {
            // The answer name points back at the question name.
            packet.extend_from_slice(&[0xC0, 0x0C]);
        } else {
            for label in ["3", "2", "1", "10", "in-addr", "arpa"] {
                packet.push(label.len() as u8);
                packet.extend_from_slice(label.as_bytes());
            }
            packet.push(0);
        }
        packet.extend_from_slice(&0x000Cu16.to_be_bytes()); // PTR
        packet.extend_from_slice(&0x0001u16.to_be_bytes()); // IN
        packet.extend_from_slice(&120u32.to_be_bytes()); // ttl
        packet.extend_from_slice(&(answer_name.len() as u16).to_be_bytes());
        packet.extend_from_slice(answer_name);
        packet
    }

    #[test]
    fn a_dns_name_outranks_both_local_protocols() {
        let candidates = [
            (Source::Local, "nas.local".to_string()),
            (Source::Local, "NAS".to_string()),
            (Source::Dns, "nas.lan".to_string()),
        ];
        assert_eq!(choose_name(&candidates).as_deref(), Some("nas.lan"));
    }

    #[test]
    fn a_qualified_local_name_outranks_a_bare_label_and_nothing_is_none() {
        let candidates = [
            (Source::Local, "NAS".to_string()),
            (Source::Local, "nas.local".to_string()),
        ];
        assert_eq!(choose_name(&candidates).as_deref(), Some("nas.local"));

        let empty: Vec<(Source, String)> = Vec::new();
        assert_eq!(choose_name(&empty), None);
    }

    #[test]
    fn the_loopback_address_is_this_machine_and_has_a_local_name() {
        assert!(is_local_address(Ipv4Addr::LOCALHOST));
        assert!(local_host_name().is_some_and(|name| !name.is_empty()));
    }

    #[test]
    fn a_ptr_query_encodes_the_reversed_address() {
        let query = build_ptr_query(0x6d64, &ptr_name(Ipv4Addr::new(10, 1, 2, 3)), true);
        assert_eq!(&query[..2], &[0x6d, 0x64]);
        assert_eq!(&query[4..6], &1u16.to_be_bytes());
        // The QU bit must be set so the answer is unicast.
        assert_eq!(&query[query.len() - 4..], &[0x00, 0x0C, 0x80, 0x01]);
        assert_eq!(
            ptr_name(Ipv4Addr::new(192, 168, 0, 5)),
            "5.0.168.192.in-addr.arpa"
        );
    }

    #[test]
    fn a_ptr_answer_yields_the_host_name() {
        let packet = ptr_response(b"\x03nas\x05local\x00", false);
        assert_eq!(parse_ptr_response(&packet).as_deref(), Some("nas.local"));
    }

    #[test]
    fn a_compressed_answer_name_is_skipped_before_reading_the_target() {
        let packet = ptr_response(b"\x03nas\x05local\x00", true);
        assert_eq!(parse_ptr_response(&packet).as_deref(), Some("nas.local"));
    }

    #[test]
    fn malformed_dns_packets_yield_no_name() {
        assert_eq!(parse_ptr_response(&[]), None);
        assert_eq!(parse_ptr_response(&[0u8; 12]), None);
        assert_eq!(read_name(&[0xC0], 0), None);
        assert_eq!(read_name(&[0xC0, 0x0C], 0), None, "out of bounds");
        assert_eq!(
            read_name(&[0xC0, 0x00], 0),
            None,
            "a self pointer must terminate"
        );
    }

    fn node_status_response(entries: &[(&[u8; 15], u8, u16)]) -> Vec<u8> {
        let mut packet = Vec::new();
        packet.extend_from_slice(&0x4e59u16.to_be_bytes());
        packet.extend_from_slice(&0x8400u16.to_be_bytes()); // response
        packet.extend_from_slice(&1u16.to_be_bytes()); // one question
        packet.extend_from_slice(&1u16.to_be_bytes()); // one answer
        packet.extend_from_slice(&0u16.to_be_bytes());
        packet.extend_from_slice(&0u16.to_be_bytes());
        // Echoed question: `*` name plus type and class.
        packet.push(0x20);
        packet.extend_from_slice(b"CK");
        for _ in 0..15 {
            packet.extend_from_slice(b"AA");
        }
        packet.push(0);
        packet.extend_from_slice(&0x0021u16.to_be_bytes());
        packet.extend_from_slice(&0x0001u16.to_be_bytes());
        // Answer with a compression pointer to the question name.
        packet.extend_from_slice(&[0xC0, 0x0C]);
        packet.extend_from_slice(&0x0021u16.to_be_bytes());
        packet.extend_from_slice(&0x0001u16.to_be_bytes());
        packet.extend_from_slice(&0u32.to_be_bytes()); // ttl
        let mut data = vec![entries.len() as u8];
        for (name, suffix, flags) in entries {
            data.extend_from_slice(*name);
            data.push(*suffix);
            data.extend_from_slice(&flags.to_be_bytes());
        }
        packet.extend_from_slice(&(data.len() as u16).to_be_bytes());
        packet.extend_from_slice(&data);
        packet
    }

    #[test]
    fn the_query_is_a_well_formed_wildcard_nbstat_request() {
        let query = build_node_status_query(0x4e59);
        assert_eq!(&query[..2], &[0x4e, 0x59]);
        assert_eq!(&query[4..6], &1u16.to_be_bytes());
        assert_eq!(query[12], 0x20);
        assert_eq!(query.len(), 50);
        assert_eq!(&query[query.len() - 4..], &[0x00, 0x21, 0x00, 0x01]);
    }

    #[test]
    fn a_node_status_answer_yields_the_workstation_name() {
        let packet = node_status_response(&[(b"DESKTOP-ABC123\0", 0x00, 0x0000)]);
        assert_eq!(
            parse_node_status_response(&packet).as_deref(),
            Some("DESKTOP-ABC123")
        );
    }

    #[test]
    fn workgroup_entries_are_skipped_in_favour_of_the_host_name() {
        let packet = node_status_response(&[
            (b"WORKGROUP\0\0\0\0\0\0", 0x00, 0x8000),
            (b"MYHOST\0\0\0\0\0\0\0\0\0", 0x00, 0x0000),
        ]);
        assert_eq!(
            parse_node_status_response(&packet).as_deref(),
            Some("MYHOST")
        );
    }

    #[test]
    fn truncated_or_empty_packets_are_ignored() {
        assert_eq!(parse_node_status_response(&[]), None);
        assert_eq!(parse_node_status_response(&[0u8; 11]), None);
        assert_eq!(parse_node_status_response(&[0u8; 24]), None);
    }

    #[test]
    fn compressed_names_end_at_the_pointer() {
        let packet = [0xC0u8, 0x0C];
        assert_eq!(skip_name(&packet, 0), Some(2));
        assert_eq!(skip_name(&[0u8], 0), Some(1));
        assert_eq!(skip_name(&[0xC0, 0x0C], 1), None);
    }

    #[test]
    fn a_lookup_without_an_answer_still_returns_within_its_timeout() {
        // TEST-NET-1 has no resolver entry and no NetBIOS service, so the
        // interesting property is that the call finishes instead of blocking.
        let started = Instant::now();
        let name = reverse_lookup(
            Ipv4Addr::new(192, 0, 2, 1),
            Duration::from_millis(300),
            None,
        );
        assert_eq!(name, None);
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "reverse lookup must honour its deadline"
        );
    }
}
