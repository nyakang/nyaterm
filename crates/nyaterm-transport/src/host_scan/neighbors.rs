//! Layer-2 neighbour discovery for the scan table's MAC column.
//!
//! The value comes from the operating system's ARP/neighbour table, so it is the
//! MAC of the **next hop**, not necessarily of the scanned host: on the same
//! subnet that is the host itself, but across a router, VPN or another subnet it
//! is the gateway's address. The UI states this next to the column.
//!
//! Every source is readable without elevation and, on Windows, without a child
//! process: the scan re-reads the table every couple of seconds, and a console
//! helper would flash its window over the application on each refresh. The
//! platform sources are `GetIpNetTable` on Windows, `/proc/net/arp` on Linux and
//! `arp -an` on macOS. Nothing here runs on a render path.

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

/// Neighbour entries keyed by IPv4 address. Empty when the platform table could
/// not be read; the column then shows "unknown" instead of a wrong address.
pub fn neighbor_table() -> HashMap<Ipv4Addr, String> {
    #[cfg(target_os = "windows")]
    {
        windows_table::read()
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        if let Ok(text) = std::fs::read_to_string("/proc/net/arp") {
            let table = parse_arp_output(&text);
            if !table.is_empty() {
                return table;
            }
        }
        run_arp(&["-an"])
            .map(|text| parse_arp_output(&text))
            .unwrap_or_default()
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        HashMap::new()
    }
}

/// Run `arp` once and collect its stdout. The argument list is fixed and there
/// is no shell, so no scanned address can reach a command line.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn run_arp(args: &[&str]) -> Option<String> {
    let output = std::process::Command::new("arp").args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Parse any supported neighbour listing: `/proc/net/arp` and BSD/macOS
/// `arp -an` rows both appear in the wild behind the same column, so one
/// line-oriented parser accepts both. Windows has no text source any more; its
/// table is read natively in [`windows_table`].
#[cfg(any(target_os = "linux", target_os = "macos", test))]
pub fn parse_arp_output(text: &str) -> HashMap<Ipv4Addr, String> {
    let mut table = HashMap::new();
    for line in text.lines() {
        let Some((ip, mac)) = parse_arp_line(line) else {
            continue;
        };
        if usable_neighbor_address(ip) {
            table.insert(ip, mac);
        }
    }
    table
}

#[cfg(any(target_os = "linux", target_os = "macos", test))]
fn parse_arp_line(line: &str) -> Option<(Ipv4Addr, String)> {
    parse_bsd_arp_line(line).or_else(|| parse_proc_net_arp_line(line))
}

/// `? (10.0.0.1) at aa:bb:cc:dd:ee:ff on en0 ifscope [ethernet]`
#[cfg(any(target_os = "linux", target_os = "macos", test))]
fn parse_bsd_arp_line(line: &str) -> Option<(Ipv4Addr, String)> {
    let open = line.find('(')?;
    let close = line[open..].find(')')? + open;
    let ip: Ipv4Addr = line[open + 1..close].trim().parse().ok()?;
    let rest = &line[close + 1..];
    let mac_start = rest.find(" at ")? + " at ".len();
    let mac = rest[mac_start..].split_whitespace().next()?;
    Some((ip, parse_mac(mac)?))
}

/// `10.0.0.1  0x1  0x2  aa:bb:cc:dd:ee:ff  *  eth0` — only complete entries
/// (`0x2`) carry a usable address; incomplete ones hold zeros or no MAC at all.
#[cfg(any(target_os = "linux", target_os = "macos", test))]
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
#[cfg(any(target_os = "linux", target_os = "macos", test))]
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
    fn bsd_rows_are_read_from_the_parenthesised_address() {
        let text = "? (10.1.0.7) at 3c:22:fb:11:22:33 on en0 ifscope [ethernet]\n\
                    ? (10.1.0.8) at (incomplete) on en0 ifscope [ethernet]\n";
        let table = parse_arp_output(text);
        assert_eq!(table.len(), 1);
        assert_eq!(
            table.get(&Ipv4Addr::new(10, 1, 0, 7)).unwrap(),
            "3C:22:FB:11:22:33"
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
