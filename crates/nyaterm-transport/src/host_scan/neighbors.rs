//! Layer-2 neighbour discovery for the scan table's MAC column.
//!
//! The value comes from the operating system's ARP/neighbour table, so it is the
//! MAC of the **next hop**, not necessarily of the scanned host: on the same
//! subnet that is the host itself, but across a router, VPN or another subnet it
//! is the gateway's address. The UI states this next to the column.
//!
//! Every source is readable without elevation: `/proc/net/arp` on Linux and the
//! `arp` command elsewhere. Nothing here runs on a render path.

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

/// Neighbour entries keyed by IPv4 address. Empty when the platform table could
/// not be read; the column then shows "unknown" instead of a wrong address.
pub fn neighbor_table() -> HashMap<Ipv4Addr, String> {
    #[cfg(target_os = "windows")]
    let output = run_arp(&["-a"]);
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    let output = {
        if let Ok(text) = std::fs::read_to_string("/proc/net/arp") {
            let table = parse_arp_output(&text);
            if !table.is_empty() {
                return table;
            }
        }
        run_arp(&["-an"])
    };
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    let output: Option<String> = None;

    output
        .map(|text| parse_arp_output(&text))
        .unwrap_or_default()
}

/// Run `arp` once and collect its stdout. The argument list is fixed and there
/// is no shell, so no scanned address can reach a command line.
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
fn run_arp(args: &[&str]) -> Option<String> {
    let output = std::process::Command::new("arp").args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Parse any supported neighbour listing: `/proc/net/arp`, BSD/macOS `arp -an`
/// and Windows `arp -a` rows all appear in the wild behind the same column, so
/// one line-oriented parser accepts all three formats.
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

fn parse_arp_line(line: &str) -> Option<(Ipv4Addr, String)> {
    parse_bsd_arp_line(line)
        .or_else(|| parse_proc_net_arp_line(line))
        .or_else(|| parse_windows_arp_line(line))
}

/// `? (10.0.0.1) at aa:bb:cc:dd:ee:ff on en0 ifscope [ethernet]`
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

/// `192.168.1.1  aa-bb-cc-dd-ee-ff  dynamic`
fn parse_windows_arp_line(line: &str) -> Option<(Ipv4Addr, String)> {
    let mut fields = line.split_whitespace();
    let ip: Ipv4Addr = fields.next()?.parse().ok()?;
    let mac = fields.next()?;
    let entry_type = fields.next()?;
    if !entry_type.eq_ignore_ascii_case("dynamic") && !entry_type.eq_ignore_ascii_case("static") {
        return None;
    }
    Some((ip, parse_mac(mac)?))
}

/// Normalize a MAC to uppercase colon-separated octets, rejecting the all-zero
/// placeholder an incomplete entry carries.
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
    use super::{parse_arp_output, parse_mac};
    use std::net::Ipv4Addr;

    #[test]
    fn windows_rows_keep_dynamic_and_static_entries() {
        let text = "\r\nInterface: 192.168.1.10 --- 0x5\r\n  \
                    Internet Address      Physical Address      Type\r\n  \
                    192.168.1.1           aa-bb-cc-dd-ee-ff     dynamic\r\n  \
                    192.168.1.2           00-11-22-33-44-55     static\r\n  \
                    192.168.1.3           00-00-00-00-00-00     invalid\r\n";
        let table = parse_arp_output(text);
        assert_eq!(
            table.get(&Ipv4Addr::new(192, 168, 1, 1)).unwrap(),
            "AA:BB:CC:DD:EE:FF"
        );
        assert_eq!(
            table.get(&Ipv4Addr::new(192, 168, 1, 2)).unwrap(),
            "00:11:22:33:44:55"
        );
        assert!(!table.contains_key(&Ipv4Addr::new(192, 168, 1, 3)));
        // The interface header is not an entry.
        assert_eq!(table.len(), 2);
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
        let text = "  0.0.0.0             aa-bb-cc-dd-ee-ff     dynamic\n  \
                    255.255.255.255     aa-bb-cc-dd-ee-ff     static\n  \
                    224.0.0.1           aa-bb-cc-dd-ee-ff     static\n";
        assert!(parse_arp_output(text).is_empty());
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
