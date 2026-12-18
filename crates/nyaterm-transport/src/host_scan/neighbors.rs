//! Layer-2 neighbour discovery for the scan table's MAC column.
//!
//! The value comes from the operating system's ARP/neighbour table, so it is the
//! MAC of the **next hop**, not necessarily of the scanned host: on the same
//! subnet that is the host itself, but across a router, VPN or another subnet it
//! is the gateway's address. The UI states this next to the column.
//!
//! Every source is readable without elevation and without a child process: the
//! scan re-reads the table every couple of seconds, so a spawned helper would be
//! paid on every refresh. The platform sources are `GetIpNetTable` on Windows, a
//! `sysctl` route dump on macOS and a `NETLINK_ROUTE` neighbour dump on Linux,
//! with `/proc/net/arp` as the Linux fallback when that socket cannot be used.
//! Nothing here runs on a render path.

use std::collections::HashMap;
use std::net::Ipv4Addr;

/// Whether [`probe_mac`] can ask for an address that is not already cached.
///
/// Windows has `SendARP`, which resolves one address on demand and is the only
/// way to recover a MAC the system already dropped from its table. The other
/// platforms only expose the table, so the scan falls back to refreshing it.
pub const ACTIVE_PROBE: bool = cfg!(target_os = "windows");

/// Resolve one address' MAC by asking the stack to perform the ARP exchange now.
///
/// Returns `None` when the address is off-link, does not answer, or the platform
/// has no active probe. The caller treats a value as fresh proof the host exists.
pub fn probe_mac(ip: Ipv4Addr) -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        windows_arp::send_arp(ip)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = ip;
        None
    }
}

#[cfg(target_os = "windows")]
mod windows_arp {
    use super::format_mac;
    use std::net::Ipv4Addr;

    #[repr(C)]
    struct IpAddr {
        address: u32,
    }

    // iphlpapi is already linked for the ICMP bindings in `ping::platform`, so
    // this adds no new dependency. `SendARP` blocks until the ARP exchange
    // finishes, which the stack bounds on its own.
    unsafe extern "system" {
        fn SendARP(destination: IpAddr, source: IpAddr, mac: *mut u8, mac_len: *mut u32) -> u32;
    }

    const NO_ERROR: u32 = 0;

    pub fn send_arp(ip: Ipv4Addr) -> Option<String> {
        let mut mac = [0u8; 8];
        let mut mac_len = mac.len() as u32;
        let destination = IpAddr {
            address: u32::from_ne_bytes(ip.octets()),
        };
        let source = IpAddr { address: 0 };
        let result = unsafe { SendARP(destination, source, mac.as_mut_ptr(), &mut mac_len) };
        if result != NO_ERROR || mac_len < 6 {
            return None;
        }
        format_mac(mac.get(..6)?)
    }
}

/// The neighbour table `arp -a` prints, read through `GetIpNetTable` instead.
///
/// No child process is started, so a scan refreshing the table every couple of
/// seconds cannot flash a console window over the application.
#[cfg(target_os = "windows")]
mod windows_table {
    use super::{format_mac, usable_neighbor_address};
    use std::collections::HashMap;
    use std::net::Ipv4Addr;
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetIpNetTable, MIB_IPNET_TYPE_DYNAMIC, MIB_IPNET_TYPE_STATIC, MIB_IPNETROW_LH,
        MIB_IPNETTABLE,
    };

    const NO_ERROR: u32 = 0;
    /// The sizing call succeeded but the table grew before the real read.
    const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
    /// How often the sizing call may be repeated. The table only changes when
    /// the stack resolves a next hop, so a concurrent entry is the only reason
    /// the buffer can come back too small.
    const ATTEMPTS: u32 = 3;

    pub(super) fn read() -> HashMap<Ipv4Addr, String> {
        let mut size = 0u32;
        let mut status = unsafe { GetIpNetTable(std::ptr::null_mut(), &mut size, 0) };
        for _ in 0..ATTEMPTS {
            if status != ERROR_INSUFFICIENT_BUFFER {
                // Anything else — including `ERROR_NO_DATA` for a table without a
                // single entry — means "unknown", which an empty map states.
                return HashMap::new();
            }
            // At least one whole header-and-row must be allocated, or `parse`
            // could not even read the entry count.
            let capacity = (size as usize).max(std::mem::size_of::<MIB_IPNETTABLE>());
            // `Vec<u32>` keeps the four-byte alignment the API's rows require.
            let mut buffer = vec![0u32; capacity.div_ceil(std::mem::size_of::<u32>())];
            let bytes = buffer.len() * std::mem::size_of::<u32>();
            let mut available = bytes as u32;
            status = unsafe {
                GetIpNetTable(
                    buffer.as_mut_ptr().cast::<MIB_IPNETTABLE>(),
                    &mut available,
                    0,
                )
            };
            if status != NO_ERROR {
                // Retry with the size the API just reported.
                size = available;
                continue;
            }
            return parse(&buffer, bytes);
        }
        HashMap::new()
    }

    /// Read every row of a table the API filled into `buffer`.
    pub(super) fn parse(buffer: &[u32], bytes: usize) -> HashMap<Ipv4Addr, String> {
        // SAFETY: `read` allocates at least `size_of::<MIB_IPNETTABLE>()` bytes,
        // and the API only reports `NO_ERROR` once it filled them.
        let table = unsafe { &*buffer.as_ptr().cast::<MIB_IPNETTABLE>() };
        let count = table.dwNumEntries as usize;
        // A count that cannot fit the buffer would mean this layout assumption is
        // wrong: report "unknown" rather than read past the allocation.
        let required = std::mem::offset_of!(MIB_IPNETTABLE, table)
            + count * std::mem::size_of::<MIB_IPNETROW_LH>();
        if required > bytes {
            return HashMap::new();
        }
        // SAFETY: the rows are contiguous behind the count field and the bound
        // above keeps the slice inside the buffer.
        let rows = unsafe { std::slice::from_raw_parts(table.table.as_ptr(), count) };
        rows.iter().filter_map(entry).collect()
    }

    /// One row, or `None` when it carries no usable address.
    pub(super) fn entry(row: &MIB_IPNETROW_LH) -> Option<(Ipv4Addr, String)> {
        // The API fills the union as the DWORD `arp -a` prints as the entry type.
        let entry_type = unsafe { row.Anonymous.dwType };
        if entry_type != MIB_IPNET_TYPE_DYNAMIC as u32 && entry_type != MIB_IPNET_TYPE_STATIC as u32
        {
            return None;
        }
        // `dwAddr` holds the address in network byte order — its octets in memory
        // order — which is the convention `SendARP` above also uses.
        let ip = Ipv4Addr::from(row.dwAddr.to_ne_bytes());
        if !usable_neighbor_address(ip) {
            return None;
        }
        let length = (row.dwPhysAddrLen as usize).min(row.bPhysAddr.len());
        let mac = format_mac(row.bPhysAddr.get(..length)?)?;
        Some((ip, mac))
    }
}

/// The neighbour table `arp -an` prints, read out of one route dump instead.
///
/// `sysctl` with the routing MIB (`NET_RT_FLAGS`, `RTF_LLINFO`) hands back every
/// ARP entry in a single call, so a scan refresh costs no child process and no
/// wait on the coordinator thread.
#[cfg(target_os = "macos")]
mod macos_table {
    use super::{format_mac, usable_neighbor_address};
    use std::collections::HashMap;
    use std::net::Ipv4Addr;

    /// `{ CTL_NET, PF_ROUTE, 0, AF_INET, NET_RT_FLAGS, RTF_LLINFO }`.
    const MIB: [libc::c_int; 6] = [
        libc::CTL_NET,
        libc::PF_ROUTE,
        0,
        libc::AF_INET,
        libc::NET_RT_FLAGS,
        libc::RTF_LLINFO,
    ];
    const MIB_LEN: libc::c_uint = MIB.len() as libc::c_uint;
    /// How often a dump may be re-taken after the table grew underneath it.
    const MAX_ATTEMPTS: usize = 3;
    /// `sockaddr` puts its length and family in the first two bytes.
    const SOCKADDR_FAMILY: usize = 1;
    /// `sockaddr_dl` keeps its variable-length name and link address behind a
    /// fixed header; these are the kernel's field offsets.
    const SOCKADDR_DL_NLEN: usize = std::mem::offset_of!(libc::sockaddr_dl, sdl_nlen);
    const SOCKADDR_DL_ALEN: usize = std::mem::offset_of!(libc::sockaddr_dl, sdl_alen);
    const SOCKADDR_DL_DATA: usize = std::mem::offset_of!(libc::sockaddr_dl, sdl_data);

    pub(super) fn read() -> HashMap<Ipv4Addr, String> {
        let mut mib = MIB;
        let mut size = match requested_size(&mut mib) {
            Some(size) if size > 0 => size,
            _ => return HashMap::new(),
        };
        for _ in 0..MAX_ATTEMPTS {
            // `u64` keeps the alignment `rt_msghdr` and its sockaddrs expect.
            let mut buffer = vec![0u64; size.div_ceil(std::mem::size_of::<u64>())];
            let mut written = buffer.len() * std::mem::size_of::<u64>();
            let status = unsafe {
                libc::sysctl(
                    mib.as_mut_ptr(),
                    MIB_LEN,
                    buffer.as_mut_ptr().cast(),
                    &mut written,
                    std::ptr::null_mut(),
                    0,
                )
            };
            if status == 0 {
                return parse(&buffer, written);
            }
            // `ENOMEM` means an entry appeared between the sizing call and this
            // one; anything else means there is no table to report.
            if std::io::Error::last_os_error().raw_os_error() != Some(libc::ENOMEM) {
                return HashMap::new();
            }
            size = requested_size(&mut mib).unwrap_or(0);
            if size == 0 {
                return HashMap::new();
            }
        }
        HashMap::new()
    }

    /// Ask the kernel how many bytes the dump needs.
    fn requested_size(mib: &mut [libc::c_int; 6]) -> Option<usize> {
        let mut size = 0usize;
        let status = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                MIB_LEN,
                std::ptr::null_mut(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        (status == 0).then_some(size)
    }

    /// Walk every `rt_msghdr` of a dump and keep the entries that carry both an
    /// address and a link-layer address.
    pub(super) fn parse(buffer: &[u64], bytes: usize) -> HashMap<Ipv4Addr, String> {
        let header = std::mem::size_of::<libc::rt_msghdr>();
        // SAFETY: `read` allocates at least `bytes` and the kernel fills exactly
        // the number it reports as written.
        let data = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), bytes) };
        let mut table = HashMap::new();
        let mut offset = 0;
        while offset + header <= data.len() {
            // Messages are only four-byte aligned, so the header is read unaligned.
            let message = unsafe {
                std::ptr::read_unaligned(data.as_ptr().add(offset).cast::<libc::rt_msghdr>())
            };
            let length = message.rtm_msglen as usize;
            // A zero length would stall the walk; a length that leaves the dump
            // means the buffer is malformed.
            if length < header || offset + length > data.len() {
                break;
            }
            if message.rtm_version as libc::c_int == libc::RTM_VERSION
                && let Some((ip, mac)) =
                    entry(&data[offset..offset + length], header, message.rtm_addrs)
            {
                table.insert(ip, mac);
            }
            offset += length;
        }
        table
    }

    /// One message's destination address and gateway MAC.
    fn entry(message: &[u8], header: usize, addrs: libc::c_int) -> Option<(Ipv4Addr, String)> {
        let mut destination: Option<Ipv4Addr> = None;
        let mut mac: Option<String> = None;
        let mut offset = header;
        // The bitmask names which sockaddrs follow, and they appear in bit order.
        for bit in 0..libc::RTAX_MAX {
            if addrs & (1 << bit) == 0 {
                continue;
            }
            // Each sockaddr carries its own length, padded to four bytes so the
            // next one starts aligned.
            let length = *message.get(offset)? as usize;
            // A zero length cannot advance the walk, so keep what this row has
            // already reported and stop reading its sockaddrs.
            if length == 0 {
                break;
            }
            let sockaddr = message.get(offset..offset + length)?;
            match bit {
                libc::RTAX_DST => destination = ipv4(sockaddr),
                libc::RTAX_GATEWAY => mac = link_mac(sockaddr),
                _ => {}
            }
            offset += length.next_multiple_of(4);
        }
        let ip = destination?;
        if !usable_neighbor_address(ip) {
            return None;
        }
        Some((ip, mac?))
    }

    /// The IPv4 address of an `AF_INET` sockaddr.
    fn ipv4(sockaddr: &[u8]) -> Option<Ipv4Addr> {
        if sockaddr.len() < std::mem::size_of::<libc::sockaddr_in>()
            || *sockaddr.get(SOCKADDR_FAMILY)? as libc::c_int != libc::AF_INET
        {
            return None;
        }
        // SAFETY: the length was checked against the struct, and the read is
        // unaligned because messages only guarantee four-byte alignment.
        let address =
            unsafe { std::ptr::read_unaligned(sockaddr.as_ptr().cast::<libc::sockaddr_in>()) };
        // `sin_addr` is in network byte order, so its octets are in memory order.
        Some(Ipv4Addr::from(address.sin_addr.s_addr.to_ne_bytes()))
    }

    /// The six-octet hardware address of an `AF_LINK` sockaddr.
    fn link_mac(sockaddr: &[u8]) -> Option<String> {
        if *sockaddr.get(SOCKADDR_FAMILY)? as libc::c_int != libc::AF_LINK {
            return None;
        }
        let name_length = *sockaddr.get(SOCKADDR_DL_NLEN)? as usize;
        let address_length = *sockaddr.get(SOCKADDR_DL_ALEN)? as usize;
        if address_length != 6 {
            return None;
        }
        let start = SOCKADDR_DL_DATA.checked_add(name_length)?;
        format_mac(sockaddr.get(start..start + address_length)?)
    }
}

/// The kernel's neighbour table, read through one `NETLINK_ROUTE` dump.
///
/// `RTM_GETNEIGH` with `NLM_F_DUMP` returns every entry the stack holds, which is
/// the same table `arp -an` prints but without a child process and without the
/// filesystem: it keeps working where `/proc` is masked and needs no net-tools.
#[cfg(target_os = "linux")]
mod linux_table {
    use super::{format_mac, usable_neighbor_address};
    use std::collections::HashMap;
    use std::net::Ipv4Addr;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    /// `linux/netlink.h` `struct nlmsghdr`; every field is native-endian.
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NlMsgHeader {
        len: u32,
        kind: u16,
        flags: u16,
        sequence: u32,
        port: u32,
    }

    /// `linux/neighbour.h` `struct ndmsg`.
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NdMsg {
        family: u8,
        pad1: u8,
        pad2: u16,
        index: i32,
        state: u16,
        flags: u8,
        kind: u8,
    }

    /// `linux/netlink.h` `struct sockaddr_nl`.
    #[repr(C)]
    struct SockaddrNl {
        family: libc::sa_family_t,
        pad: u16,
        port: u32,
        groups: u32,
    }

    /// `nlmsghdr` and every attribute are padded to four bytes.
    const ALIGN_TO: usize = 4;
    /// `linux/netlink.h` `NLA_F_NESTED | NLA_F_NET_BYTEORDER` occupy type bits.
    const NLA_TYPE_MASK: u16 = 0x3fff;
    /// `linux/neighbour.h` `NDA_DST` and `NDA_LLADDR`.
    const NDA_DST: u16 = 1;
    const NDA_LLADDR: u16 = 2;
    /// `linux/neighbour.h` `NUD_VALID`, `NUD_INCOMPLETE` and `NUD_FAILED`.
    const NUD_VALID: u16 = 0x9f;
    const NUD_INCOMPLETE: u16 = 0x01;
    const NUD_FAILED: u16 = 0x20;
    /// Large enough for a whole dump; a datagram that fills it was truncated.
    const RECEIVE_BYTES: usize = 64 * 1024;

    /// `None` when the dump could not be taken, so the caller can fall back to
    /// `/proc/net/arp`; an empty table means the stack really has no neighbours.
    pub(super) fn read() -> Option<HashMap<Ipv4Addr, String>> {
        // SAFETY: the descriptor is owned from here on and closed by `OwnedFd`.
        let descriptor = unsafe {
            libc::socket(
                libc::AF_NETLINK,
                libc::SOCK_RAW | libc::SOCK_CLOEXEC,
                libc::NETLINK_ROUTE,
            )
        };
        if descriptor < 0 {
            return None;
        }
        // SAFETY: `socket` returned a fresh descriptor that nothing else owns.
        let socket = unsafe { OwnedFd::from_raw_fd(descriptor) };
        if !bind_to_any_port(&socket) || !send_request(&socket) {
            return None;
        }
        receive(&socket)
    }

    /// Bind with port zero so the kernel assigns this socket its own port.
    fn bind_to_any_port(socket: &OwnedFd) -> bool {
        let address = SockaddrNl {
            family: libc::AF_NETLINK as libc::sa_family_t,
            pad: 0,
            port: 0,
            groups: 0,
        };
        let length = std::mem::size_of::<SockaddrNl>() as libc::socklen_t;
        // SAFETY: the address is a `sockaddr_nl` of the length passed with it.
        let status = unsafe { libc::bind(socket.as_raw_fd(), (&raw const address).cast(), length) };
        status == 0
    }

    /// Ask for every neighbour of the IPv4 family.
    fn send_request(socket: &OwnedFd) -> bool {
        let header = NlMsgHeader {
            len: (std::mem::size_of::<NlMsgHeader>() + std::mem::size_of::<NdMsg>()) as u32,
            kind: libc::RTM_GETNEIGH,
            flags: (libc::NLM_F_REQUEST | libc::NLM_F_DUMP) as u16,
            sequence: 1,
            port: 0,
        };
        let neighbour = NdMsg {
            family: libc::AF_INET as u8,
            pad1: 0,
            pad2: 0,
            index: 0,
            state: 0,
            flags: 0,
            kind: 0,
        };
        let mut request = Vec::with_capacity(header.len as usize);
        // SAFETY: both structures are plain integers, so their bytes are a stable
        // and complete description of the message the kernel expects.
        unsafe {
            let bytes = std::slice::from_raw_parts(
                (&raw const header).cast::<u8>(),
                std::mem::size_of::<NlMsgHeader>(),
            );
            request.extend_from_slice(bytes);
            let bytes = std::slice::from_raw_parts(
                (&raw const neighbour).cast::<u8>(),
                std::mem::size_of::<NdMsg>(),
            );
            request.extend_from_slice(bytes);
        }
        // SAFETY: the buffer is the message written above, on a connected-free
        // netlink socket that takes whole messages.
        let sent = unsafe {
            libc::send(
                socket.as_raw_fd(),
                request.as_ptr().cast(),
                request.len(),
                0,
            )
        };
        sent == request.len() as isize
    }

    /// Read datagrams until the dump reports it is done.
    fn receive(socket: &OwnedFd) -> Option<HashMap<Ipv4Addr, String>> {
        let mut table = HashMap::new();
        // `u64` keeps the eight-byte alignment the message structs expect.
        let mut buffer = vec![0u64; RECEIVE_BYTES.div_ceil(std::mem::size_of::<u64>())];
        let capacity = buffer.len() * std::mem::size_of::<u64>();
        loop {
            // SAFETY: the kernel writes at most `capacity` bytes into the buffer.
            let read =
                unsafe { libc::recv(socket.as_raw_fd(), buffer.as_mut_ptr().cast(), capacity, 0) };
            if read <= 0 {
                return None;
            }
            let read = read as usize;
            // A datagram that fills the buffer was truncated, so entries are
            // missing; let the caller fall back to a source that is complete.
            if read == capacity {
                return None;
            }
            // SAFETY: `read` bytes were just written by the kernel.
            let bytes = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), read) };
            if !messages(bytes, &mut table) {
                return Some(table);
            }
        }
    }

    /// Read every message of one datagram; false once the dump is complete or
    /// malformed.
    fn messages(bytes: &[u8], table: &mut HashMap<Ipv4Addr, String>) -> bool {
        let header_size = std::mem::size_of::<NlMsgHeader>();
        let mut offset = 0;
        while offset + header_size <= bytes.len() {
            // SAFETY: the length was checked, and messages are only four-byte
            // aligned, so the header is read unaligned.
            let header = unsafe {
                std::ptr::read_unaligned(bytes.as_ptr().add(offset).cast::<NlMsgHeader>())
            };
            let length = header.len as usize;
            // A zero length would stall the walk; a length that leaves the
            // datagram means the buffer is malformed.
            if length < header_size || offset + length > bytes.len() {
                return false;
            }
            if header.kind == libc::RTM_NEWNEIGH {
                if let Some((ip, mac)) = entry(&bytes[offset..offset + length]) {
                    table.insert(ip, mac);
                }
            } else if header.kind == libc::NLMSG_DONE as u16
                || header.kind == libc::NLMSG_ERROR as u16
            {
                return false;
            }
            offset += length.next_multiple_of(ALIGN_TO);
        }
        true
    }

    /// One `RTM_NEWNEIGH` message: the destination address and its link address.
    fn entry(message: &[u8]) -> Option<(Ipv4Addr, String)> {
        let header_size = std::mem::size_of::<NlMsgHeader>();
        let neighbour_size = std::mem::size_of::<NdMsg>();
        let attribute_size = std::mem::size_of::<libc::rtattr>();
        if message.len() < header_size + neighbour_size {
            return None;
        }
        // SAFETY: the length was checked, and messages are only four-byte aligned.
        let neighbour =
            unsafe { std::ptr::read_unaligned(message.as_ptr().add(header_size).cast::<NdMsg>()) };
        if neighbour.family as libc::c_int != libc::AF_INET {
            return None;
        }
        // A neighbour that never resolved has no hardware address to report.
        if neighbour.state & NUD_VALID == 0 || neighbour.state & (NUD_INCOMPLETE | NUD_FAILED) != 0
        {
            return None;
        }
        let mut destination: Option<Ipv4Addr> = None;
        let mut mac: Option<String> = None;
        let mut offset = header_size + neighbour_size;
        while offset + attribute_size <= message.len() {
            // SAFETY: the length was checked, and attributes follow the message
            // header, so they are only four-byte aligned at best.
            let attribute = unsafe {
                std::ptr::read_unaligned(message.as_ptr().add(offset).cast::<libc::rtattr>())
            };
            let length = attribute.rta_len as usize;
            if length < attribute_size || offset + length > message.len() {
                return None;
            }
            let value = &message[offset + attribute_size..offset + length];
            match attribute.rta_type & NLA_TYPE_MASK {
                NDA_DST => {
                    if let Some(octets) = value.first_chunk::<4>() {
                        destination = Some(Ipv4Addr::from(*octets));
                    }
                }
                NDA_LLADDR => mac = format_mac(value),
                _ => {}
            }
            offset += length.next_multiple_of(ALIGN_TO);
        }
        let ip = destination?;
        if !usable_neighbor_address(ip) {
            return None;
        }
        Some((ip, mac?))
    }

    #[cfg(test)]
    mod tests {
        use super::super::parse_arp_output;
        use super::{
            ALIGN_TO, NDA_DST, NDA_LLADDR, NUD_FAILED, NUD_INCOMPLETE, NdMsg, NlMsgHeader, entry,
            messages,
        };
        use std::collections::HashMap;
        use std::net::Ipv4Addr;

        /// The state a resolved neighbour carries: `NUD_VALID` is the union of
        /// the usable states, not a state an entry itself holds.
        const REACHABLE: u16 = 0x02;
        /// A static ARP entry's state.
        const PERMANENT: u16 = 0x80;

        /// One `RTM_NEWNEIGH` message: a header, an `ndmsg`, then the address and
        /// link attributes, each padded the way the kernel pads them.
        fn message(destination: [u8; 4], link: &[u8], state: u16) -> Vec<u8> {
            let header_size = std::mem::size_of::<NlMsgHeader>();
            let neighbour_size = std::mem::size_of::<NdMsg>();
            let attribute_size = std::mem::size_of::<libc::rtattr>();
            let mut body = Vec::new();
            for (kind, value) in [(NDA_DST, destination.to_vec()), (NDA_LLADDR, link.to_vec())] {
                let length = attribute_size + value.len();
                let start = body.len();
                body.resize(start + length, 0);
                // SAFETY: the buffer has room for the attribute and its value, and
                // attributes are only four-byte aligned at best.
                unsafe {
                    std::ptr::write_unaligned(
                        body.as_mut_ptr().add(start).cast::<libc::rtattr>(),
                        libc::rtattr {
                            rta_len: length as u16,
                            rta_type: kind,
                        },
                    );
                }
                body[start + attribute_size..start + length].copy_from_slice(&value);
                body.resize(start + length.next_multiple_of(ALIGN_TO), 0);
            }
            let mut bytes = vec![0u8; header_size + neighbour_size + body.len()];
            // SAFETY: the buffer is exactly one header, one `ndmsg` and `body`.
            unsafe {
                std::ptr::write_unaligned(
                    bytes.as_mut_ptr().cast::<NlMsgHeader>(),
                    NlMsgHeader {
                        len: bytes.len() as u32,
                        kind: libc::RTM_NEWNEIGH,
                        flags: 0,
                        sequence: 1,
                        port: 0,
                    },
                );
                std::ptr::write_unaligned(
                    bytes.as_mut_ptr().add(header_size).cast::<NdMsg>(),
                    NdMsg {
                        family: libc::AF_INET as u8,
                        pad1: 0,
                        pad2: 0,
                        index: 1,
                        state,
                        flags: 0,
                        kind: 0,
                    },
                );
            }
            bytes[header_size + neighbour_size..].copy_from_slice(&body);
            bytes
        }

        #[test]
        fn the_neighbour_message_layout_is_the_one_the_reader_assumes() {
            // `messages` and `entry` walk the datagram by these two sizes.
            assert_eq!(std::mem::size_of::<NlMsgHeader>(), 16);
            assert_eq!(std::mem::size_of::<NdMsg>(), 12);
            assert_eq!(std::mem::size_of::<libc::rtattr>(), 4);
        }

        #[test]
        fn a_neighbour_message_yields_its_address_and_mac() {
            let bytes = message(
                [192, 168, 1, 7],
                &[0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff],
                REACHABLE,
            );
            let mut table = HashMap::new();
            assert!(messages(&bytes, &mut table), "one message, then non-final");
            assert_eq!(table.len(), 1);
            assert_eq!(
                table
                    .get(&Ipv4Addr::new(192, 168, 1, 7))
                    .map(String::as_str),
                Some("AA:BB:CC:DD:EE:FF")
            );
        }

        #[test]
        fn a_permanent_neighbour_is_as_usable_as_a_reachable_one() {
            // `NUD_PERMANENT` is inside `NUD_VALID`, so a static ARP entry counts.
            let bytes = message(
                [192, 168, 1, 45],
                &[0x78, 0x7b, 0x8a, 0xb3, 0xd8, 0xb3],
                PERMANENT,
            );
            let mut table = HashMap::new();
            assert!(messages(&bytes, &mut table));
            assert_eq!(
                table
                    .get(&Ipv4Addr::new(192, 168, 1, 45))
                    .map(String::as_str),
                Some("78:7B:8A:B3:D8:B3")
            );
        }

        #[test]
        fn neighbours_that_never_resolved_are_skipped() {
            let link = [0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff];
            for state in [0, NUD_INCOMPLETE, NUD_FAILED] {
                let bytes = message([192, 168, 1, 8], &link, state);
                let mut table = HashMap::new();
                assert!(messages(&bytes, &mut table));
                assert!(table.is_empty(), "{state:#x} holds no hardware address");
            }
            let bytes = message([192, 168, 1, 9], &[0u8; 6], REACHABLE);
            let mut table = HashMap::new();
            assert!(messages(&bytes, &mut table));
            assert!(table.is_empty(), "the all-zero MAC is a placeholder");
        }

        #[test]
        fn unusable_destination_addresses_are_dropped() {
            for destination in [[0, 0, 0, 0], [255, 255, 255, 255], [224, 0, 0, 1]] {
                let bytes = message(
                    destination,
                    &[0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff],
                    REACHABLE,
                );
                let mut table = HashMap::new();
                assert!(messages(&bytes, &mut table));
                assert!(
                    table.is_empty(),
                    "{destination:?} is not a neighbour address"
                );
            }
        }

        #[test]
        fn a_stalled_or_overrunning_length_ends_the_walk() {
            let mut stalled = message(
                [192, 168, 1, 10],
                &[0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff],
                REACHABLE,
            );
            // A zero length would keep the walk on the same offset forever.
            stalled[..4].copy_from_slice(&0u32.to_ne_bytes());
            let mut table = HashMap::new();
            assert!(!messages(&stalled, &mut table));
            assert!(table.is_empty());

            let mut overrunning = message(
                [192, 168, 1, 11],
                &[0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff],
                REACHABLE,
            );
            let beyond = (overrunning.len() as u32) + 40;
            overrunning[..4].copy_from_slice(&beyond.to_ne_bytes());
            let mut table = HashMap::new();
            assert!(!messages(&overrunning, &mut table));
            assert!(table.is_empty());
        }

        #[test]
        fn the_live_dump_agrees_with_proc_when_both_report() {
            // Both read the same kernel table, so wherever `/proc` has an entry
            // for an address the dump reported, the MAC must match. Absence is
            // tolerated because entries can expire between the two reads.
            let Ok(text) = std::fs::read_to_string("/proc/net/arp") else {
                return;
            };
            let proc_table = parse_arp_output(&text);
            if proc_table.is_empty() {
                return;
            }
            let Some(table) = super::read() else {
                panic!("the neighbour dump must succeed when /proc reports {proc_table:?}");
            };
            assert!(
                !table.is_empty(),
                "/proc reported {proc_table:?} but the dump reported nothing"
            );
            for (ip, mac) in &table {
                if let Some(expected) = proc_table.get(ip) {
                    assert_eq!(mac, expected, "{ip} disagrees with /proc/net/arp");
                }
            }
        }

        #[test]
        fn the_live_dump_reports_only_well_formed_macs() {
            // The call itself is the property: it must never panic, and every
            // entry it reports must be six colon-separated octets.
            let Some(table) = super::read() else {
                return;
            };
            for (ip, mac) in table {
                assert_eq!(mac.len(), 17, "{ip} reported {mac}");
                assert!(
                    mac.split(':')
                        .all(|octet| octet.len() == 2
                            && octet.chars().all(|c| c.is_ascii_hexdigit())),
                    "{ip} reported {mac}"
                );
            }
        }

        #[test]
        fn entry_reads_a_whole_message() {
            let bytes = message(
                [10, 0, 0, 1],
                &[0x02, 0x00, 0x00, 0x00, 0x00, 0x01],
                REACHABLE,
            );
            assert_eq!(
                entry(&bytes),
                Some((Ipv4Addr::new(10, 0, 0, 1), "02:00:00:00:00:01".to_string()))
            );
        }
    }
}

/// Neighbour entries keyed by IPv4 address. Empty when the platform table could
/// not be read; the column then shows "unknown" instead of a wrong address.
pub fn neighbor_table() -> HashMap<Ipv4Addr, String> {
    #[cfg(target_os = "windows")]
    {
        windows_table::read()
    }
    #[cfg(target_os = "macos")]
    {
        macos_table::read()
    }
    #[cfg(target_os = "linux")]
    {
        // Both sources read the same kernel table, so a dump that reports no
        // neighbours at all is worth a second opinion before the column is left
        // empty for the whole scan.
        if let Some(table) = linux_table::read().filter(|table| !table.is_empty()) {
            return table;
        }
        std::fs::read_to_string("/proc/net/arp")
            .map(|text| parse_arp_output(&text))
            .unwrap_or_default()
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        HashMap::new()
    }
}

/// Parse a `/proc/net/arp` listing, the Linux fallback for a neighbour dump that
/// could not be taken. Windows, macOS and the Linux dump read their tables
/// natively in [`windows_table`], [`macos_table`] and [`linux_table`].
#[cfg(any(target_os = "linux", test))]
pub fn parse_arp_output(text: &str) -> HashMap<Ipv4Addr, String> {
    let mut table = HashMap::new();
    for line in text.lines() {
        let Some((ip, mac)) = parse_proc_net_arp_line(line) else {
            continue;
        };
        if usable_neighbor_address(ip) {
            table.insert(ip, mac);
        }
    }
    table
}

/// `10.0.0.1  0x1  0x2  aa:bb:cc:dd:ee:ff  *  eth0` — only complete entries
/// (`0x2`) carry a usable address; incomplete ones hold zeros or no MAC at all.
#[cfg(any(target_os = "linux", test))]
fn parse_proc_net_arp_line(line: &str) -> Option<(Ipv4Addr, String)> {
    let mut fields = line.split_whitespace();
    let ip: Ipv4Addr = fields.next()?.parse().ok()?;
    let _hardware_type = fields.next()?;
    let flags = u32::from_str_radix(fields.next()?.trim_start_matches("0x"), 16).ok()?;
    if flags & 0x2 == 0 {
        return None;
    }
    let mac = fields.next()?;
    Some((ip, parse_mac(mac)?))
}

/// Normalize a MAC to uppercase colon-separated octets, rejecting the all-zero
/// placeholder an incomplete entry carries.
#[cfg(any(target_os = "linux", test))]
fn parse_mac(text: &str) -> Option<String> {
    let bytes = text
        .split([':', '-'])
        .map(|part| u8::from_str_radix(part, 16))
        .collect::<Result<Vec<u8>, _>>()
        .ok()?;
    format_mac(&bytes)
}

/// Render six octets the way every caller displays them, rejecting the all-zero
/// placeholder an incomplete entry carries.
fn format_mac(bytes: &[u8]) -> Option<String> {
    if bytes.len() != 6 || bytes.iter().all(|byte| *byte == 0) {
        return None;
    }
    Some(
        bytes
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<Vec<_>>()
            .join(":"),
    )
}

/// Addresses that can never own a real neighbour entry.
fn usable_neighbor_address(ip: Ipv4Addr) -> bool {
    !(ip.is_unspecified() || ip.is_loopback() || ip.is_multicast() || ip == Ipv4Addr::BROADCAST)
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "windows")]
    use super::windows_table;
    use super::{parse_arp_output, parse_mac};
    use std::net::Ipv4Addr;
    #[cfg(target_os = "windows")]
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        MIB_IPNETROW_LH, MIB_IPNETROW_LH_0, MIB_IPNETTABLE,
    };

    /// One table row as the API fills it.
    #[cfg(target_os = "windows")]
    fn row(address: [u8; 4], mac: [u8; 6], entry_type: u32) -> MIB_IPNETROW_LH {
        let mut phys_addr = [0u8; 8];
        phys_addr[..mac.len()].copy_from_slice(&mac);
        MIB_IPNETROW_LH {
            dwIndex: 1,
            dwPhysAddrLen: mac.len() as u32,
            bPhysAddr: phys_addr,
            dwAddr: u32::from_ne_bytes(address),
            Anonymous: MIB_IPNETROW_LH_0 { dwType: entry_type },
        }
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn the_table_layout_is_the_one_the_reader_assumes() {
        // `parse` bounds-checks the reported count against these two numbers.
        assert_eq!(std::mem::size_of::<MIB_IPNETROW_LH>(), 24);
        assert_eq!(std::mem::offset_of!(MIB_IPNETTABLE, table), 4);
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn windows_rows_keep_dynamic_and_static_entries() {
        assert_eq!(
            windows_table::entry(&row(
                [192, 168, 1, 1],
                [0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff],
                3
            )),
            Some((
                Ipv4Addr::new(192, 168, 1, 1),
                "AA:BB:CC:DD:EE:FF".to_string()
            )),
            "a dynamic entry keeps its address and MAC"
        );
        assert_eq!(
            windows_table::entry(&row(
                [192, 168, 1, 2],
                [0x00, 0x11, 0x22, 0x33, 0x44, 0x55],
                4
            )),
            Some((
                Ipv4Addr::new(192, 168, 1, 2),
                "00:11:22:33:44:55".to_string()
            )),
            "a static entry is as usable as a dynamic one"
        );
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn windows_rows_reject_invalid_types_placeholders_and_special_addresses() {
        let mac = [0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff];
        assert_eq!(
            windows_table::entry(&row([192, 168, 1, 3], mac, 2)),
            None,
            "an invalid entry holds no address"
        );
        assert_eq!(
            windows_table::entry(&row([192, 168, 1, 4], [0u8; 6], 3)),
            None,
            "the all-zero MAC is an incomplete entry's placeholder"
        );
        assert_eq!(windows_table::entry(&row([0u8; 4], mac, 3)), None);
        assert_eq!(
            windows_table::entry(&row([255, 255, 255, 255], mac, 3)),
            None
        );
        assert_eq!(windows_table::entry(&row([224, 0, 0, 1], mac, 3)), None);
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn a_row_count_that_exceeds_the_buffer_yields_no_entries() {
        let mut buffer = vec![0u32; 8];
        // SAFETY: the buffer is at least one whole table header long.
        unsafe {
            buffer
                .as_mut_ptr()
                .cast::<MIB_IPNETTABLE>()
                .write(MIB_IPNETTABLE {
                    dwNumEntries: 500,
                    table: [MIB_IPNETROW_LH::default(); 1],
                });
        }
        let bytes = buffer.len() * std::mem::size_of::<u32>();
        assert!(windows_table::parse(&buffer, bytes).is_empty());
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn the_live_table_reports_only_well_formed_macs() {
        // The call itself is the property: it must never panic, and every entry
        // it reports must be six colon-separated octets.
        for (ip, mac) in super::neighbor_table() {
            assert_eq!(mac.len(), 17, "{ip} reported {mac}");
            assert!(
                mac.split(':')
                    .all(|octet| octet.len() == 2 && octet.chars().all(|c| c.is_ascii_hexdigit())),
                "{ip} reported {mac}"
            );
        }
    }

    /// One `sockaddr_in` as the kernel emits it.
    #[cfg(target_os = "macos")]
    fn ipv4_sockaddr(address: [u8; 4]) -> Vec<u8> {
        let length = std::mem::size_of::<libc::sockaddr_in>();
        let mut bytes = vec![0u8; length];
        bytes[std::mem::offset_of!(libc::sockaddr_in, sin_len)] = length as u8;
        bytes[std::mem::offset_of!(libc::sockaddr_in, sin_family)] = libc::AF_INET as u8;
        let address_start = std::mem::offset_of!(libc::sockaddr_in, sin_addr);
        bytes[address_start..address_start + address.len()].copy_from_slice(&address);
        bytes
    }

    /// One `sockaddr_dl` carrying a link address and no interface name.
    #[cfg(target_os = "macos")]
    fn link_sockaddr(mac: &[u8]) -> Vec<u8> {
        let data = std::mem::offset_of!(libc::sockaddr_dl, sdl_data);
        let mut bytes = vec![0u8; data + mac.len()];
        bytes[std::mem::offset_of!(libc::sockaddr_dl, sdl_len)] = bytes.len() as u8;
        bytes[std::mem::offset_of!(libc::sockaddr_dl, sdl_family)] = libc::AF_LINK as u8;
        bytes[std::mem::offset_of!(libc::sockaddr_dl, sdl_alen)] = mac.len() as u8;
        bytes[data..].copy_from_slice(mac);
        bytes
    }

    /// One `rt_msghdr` followed by the sockaddrs its bitmask names, each padded
    /// the way the kernel pads them.
    #[cfg(target_os = "macos")]
    fn route_message(destination: Option<&[u8]>, gateway: Option<&[u8]>) -> Vec<u8> {
        let header = std::mem::size_of::<libc::rt_msghdr>();
        let mut body = Vec::new();
        let mut addrs: libc::c_int = 0;
        for (bit, sockaddr) in [(libc::RTA_DST, destination), (libc::RTA_GATEWAY, gateway)] {
            let Some(sockaddr) = sockaddr else {
                continue;
            };
            addrs |= bit;
            body.extend_from_slice(sockaddr);
            body.resize(body.len().next_multiple_of(4), 0);
        }
        let mut bytes = vec![0u8; header];
        let length = (header + body.len()) as u16;
        bytes[std::mem::offset_of!(libc::rt_msghdr, rtm_msglen)..][..2]
            .copy_from_slice(&length.to_ne_bytes());
        bytes[std::mem::offset_of!(libc::rt_msghdr, rtm_version)] = libc::RTM_VERSION as u8;
        bytes[std::mem::offset_of!(libc::rt_msghdr, rtm_addrs)..][..4]
            .copy_from_slice(&addrs.to_ne_bytes());
        bytes.extend_from_slice(&body);
        bytes
    }

    /// Stack messages into the word-aligned buffer the reader hands to `parse`.
    #[cfg(target_os = "macos")]
    fn dump(messages: &[Vec<u8>]) -> (Vec<u64>, usize) {
        let bytes = messages.concat();
        let mut buffer = vec![0u64; bytes.len().div_ceil(std::mem::size_of::<u64>())];
        // SAFETY: the destination is at least `bytes.len()` long.
        unsafe {
            std::ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                buffer.as_mut_ptr().cast::<u8>(),
                bytes.len(),
            );
        }
        (buffer, bytes.len())
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn the_route_message_layout_is_the_one_the_reader_assumes() {
        // The walk starts after the header and reads these byte offsets instead
        // of the variable-length `sockaddr_dl` tail.
        assert_eq!(std::mem::offset_of!(libc::rt_msghdr, rtm_addrs), 12);
        assert_eq!(std::mem::offset_of!(libc::sockaddr_dl, sdl_nlen), 5);
        assert_eq!(std::mem::offset_of!(libc::sockaddr_dl, sdl_alen), 6);
        assert_eq!(std::mem::offset_of!(libc::sockaddr_dl, sdl_data), 8);
        // `ipv4` refuses anything shorter than the struct it reads.
        assert_eq!(std::mem::size_of::<libc::sockaddr_in>(), 16);
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn a_route_message_yields_its_address_and_mac() {
        let message = route_message(
            Some(&ipv4_sockaddr([192, 168, 1, 7])),
            Some(&link_sockaddr(&[0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff])),
        );
        let (buffer, bytes) = dump(&[message]);
        let table = super::macos_table::parse(&buffer, bytes);
        assert_eq!(table.len(), 1);
        assert_eq!(
            table
                .get(&Ipv4Addr::new(192, 168, 1, 7))
                .map(String::as_str),
            Some("AA:BB:CC:DD:EE:FF")
        );
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn consecutive_messages_are_walked_by_their_own_length() {
        let messages = [
            route_message(
                Some(&ipv4_sockaddr([10, 0, 0, 1])),
                Some(&link_sockaddr(&[0x02, 0, 0, 0, 0, 0x01])),
            ),
            route_message(
                Some(&ipv4_sockaddr([10, 0, 0, 2])),
                Some(&link_sockaddr(&[0x02, 0, 0, 0, 0, 0x02])),
            ),
        ];
        let (buffer, bytes) = dump(&messages);
        let table = super::macos_table::parse(&buffer, bytes);
        assert_eq!(table.len(), 2, "{table:?}");
        assert_eq!(
            table.get(&Ipv4Addr::new(10, 0, 0, 2)).map(String::as_str),
            Some("02:00:00:00:00:02")
        );
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn messages_without_a_usable_gateway_are_skipped() {
        let short_link = route_message(
            Some(&ipv4_sockaddr([192, 168, 1, 8])),
            Some(&link_sockaddr(&[0u8; 4])),
        );
        let (buffer, bytes) = dump(&[short_link]);
        assert!(
            super::macos_table::parse(&buffer, bytes).is_empty(),
            "only six-octet link addresses are MACs"
        );

        let no_gateway = route_message(Some(&ipv4_sockaddr([192, 168, 1, 9])), None);
        let (buffer, bytes) = dump(&[no_gateway]);
        assert!(
            super::macos_table::parse(&buffer, bytes).is_empty(),
            "an address with no gateway carries no MAC"
        );
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn unusable_destination_addresses_are_dropped() {
        for address in [[0, 0, 0, 0], [255, 255, 255, 255], [224, 0, 0, 1]] {
            let message = route_message(
                Some(&ipv4_sockaddr(address)),
                Some(&link_sockaddr(&[0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff])),
            );
            let (buffer, bytes) = dump(&[message]);
            assert!(
                super::macos_table::parse(&buffer, bytes).is_empty(),
                "{address:?} is not a neighbour address"
            );
        }
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn a_stalled_or_overrunning_length_ends_the_walk() {
        let mut stalled = route_message(
            Some(&ipv4_sockaddr([192, 168, 1, 10])),
            Some(&link_sockaddr(&[0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff])),
        );
        // A zero length would keep the walk on the same offset forever.
        stalled[..2].copy_from_slice(&0u16.to_ne_bytes());
        let (buffer, bytes) = dump(&[stalled]);
        assert!(super::macos_table::parse(&buffer, bytes).is_empty());

        let mut overrunning = route_message(
            Some(&ipv4_sockaddr([192, 168, 1, 11])),
            Some(&link_sockaddr(&[0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff])),
        );
        let beyond = (overrunning.len() as u16) + 40;
        overrunning[..2].copy_from_slice(&beyond.to_ne_bytes());
        let (buffer, bytes) = dump(&[overrunning]);
        assert!(super::macos_table::parse(&buffer, bytes).is_empty());
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn the_live_table_reports_only_well_formed_macs() {
        // The call itself is the property: it must never panic, and every entry
        // it reports must be six colon-separated octets.
        for (ip, mac) in super::neighbor_table() {
            assert_eq!(mac.len(), 17, "{ip} reported {mac}");
            assert!(
                mac.split(':')
                    .all(|octet| octet.len() == 2 && octet.chars().all(|c| c.is_ascii_hexdigit())),
                "{ip} reported {mac}"
            );
        }
    }

    #[test]
    fn proc_rows_require_the_complete_flag() {
        let text = "IP address       HW type     Flags       HW address            Mask     Device\n\
                    10.0.0.1         0x1         0x2         aa:bb:cc:dd:ee:ff     *        eth0\n\
                    10.0.0.2         0x1         0x0         00:00:00:00:00:00     *        eth0\n";
        let table = parse_arp_output(text);
        assert_eq!(table.len(), 1);
        assert_eq!(
            table.get(&Ipv4Addr::new(10, 0, 0, 1)).unwrap(),
            "AA:BB:CC:DD:EE:FF"
        );
    }

    #[test]
    fn unusable_neighbour_addresses_are_dropped() {
        let text = "0.0.0.0           0x1  0x2  aa:bb:cc:dd:ee:ff  *  eth0\n\
                    255.255.255.255   0x1  0x2  aa:bb:cc:dd:ee:ff  *  eth0\n\
                    224.0.0.1         0x1  0x2  aa:bb:cc:dd:ee:ff  *  eth0\n\
                    10.0.0.9          0x1  0x2  aa:bb:cc:dd:ee:ff  *  eth0\n";
        let table = parse_arp_output(text);
        assert_eq!(table.len(), 1, "only the ordinary host survives: {table:?}");
        assert!(table.contains_key(&Ipv4Addr::new(10, 0, 0, 9)));
    }

    #[test]
    fn macs_are_normalized_and_placeholders_are_rejected() {
        assert_eq!(
            parse_mac("aa:bb:cc:dd:ee:ff").as_deref(),
            Some("AA:BB:CC:DD:EE:FF")
        );
        assert_eq!(
            parse_mac("AA-BB-CC-DD-EE-FF").as_deref(),
            Some("AA:BB:CC:DD:EE:FF")
        );
        assert_eq!(parse_mac("00:00:00:00:00:00"), None);
        assert_eq!(parse_mac("zz:bb:cc:dd:ee:ff"), None);
        assert_eq!(parse_mac("aa:bb"), None);
    }
}
