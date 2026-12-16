//! Host scan port catalogue.
//!
//! The host scan (the panel's "network scan" tool) probes one TCP port per
//! connection type, so its table columns stay backed by the same defaults the
//! connection editor uses instead of a second copy of the numbers.
//!
//! The names here are deliberately scoped to *host* scanning: a standalone port
//! scan of a single host is a different tool and owns its own catalogue, so the
//! two never have to be told apart by convention.
//!
//! Only types that own a network port are listed. Mosh and ET bootstrap over SSH
//! port 22 and a TCP probe cannot tell them apart from SSH, so they share the
//! SSH column rather than adding ambiguous ones. Local, Serial and ADB have no
//! TCP port at all.

use std::sync::LazyLock;

use super::connection_batch::ConnectionBatchKind;

/// One probed port and the connection type it stands for.
pub type HostScanPort = (u16, ConnectionBatchKind);

/// Ports the host scan probes, in table-column order.
///
/// `Browser` appears twice: a plain-HTTP endpoint and a TLS endpoint are
/// different columns even though they are the same connection type.
static HOST_SCAN_PORTS: LazyLock<Vec<HostScanPort>> = LazyLock::new(|| {
    vec![
        (
            ConnectionBatchKind::Ssh.default_port(),
            ConnectionBatchKind::Ssh,
        ),
        (
            ConnectionBatchKind::Telnet.default_port(),
            ConnectionBatchKind::Telnet,
        ),
        (
            ConnectionBatchKind::Rdp.default_port(),
            ConnectionBatchKind::Rdp,
        ),
        (
            ConnectionBatchKind::Vnc.default_port(),
            ConnectionBatchKind::Vnc,
        ),
        (
            ConnectionBatchKind::Spice.default_port(),
            ConnectionBatchKind::Spice,
        ),
        (
            ConnectionBatchKind::Ftp.default_port(),
            ConnectionBatchKind::Ftp,
        ),
        (80, ConnectionBatchKind::Browser),
        (443, ConnectionBatchKind::Browser),
    ]
});

/// Probed ports in table-column order.
pub fn host_scan_ports() -> &'static [HostScanPort] {
    HOST_SCAN_PORTS.as_slice()
}

/// The connection type a probed port maps back to, for "create connection"
/// actions on an open cell.
pub fn connection_kind_for_host_scan_port(port: u16) -> Option<ConnectionBatchKind> {
    host_scan_ports()
        .iter()
        .find(|(probed, _)| *probed == port)
        .map(|(_, kind)| *kind)
}

/// Whether a port is one of the columns rather than an "other port".
pub fn is_host_scan_port(port: u16) -> bool {
    connection_kind_for_host_scan_port(port).is_some()
}

#[cfg(test)]
mod tests {
    use super::super::connection_batch::ConnectionBatchKind;
    use super::{connection_kind_for_host_scan_port, host_scan_ports, is_host_scan_port};

    #[test]
    fn every_probed_port_is_unique_and_non_zero() {
        let mut ports: Vec<u16> = host_scan_ports().iter().map(|(port, _)| *port).collect();
        let count = ports.len();
        ports.sort_unstable();
        ports.dedup();
        assert_eq!(ports.len(), count, "scan columns must not repeat a port");
        assert!(ports.iter().all(|port| *port != 0));
    }

    #[test]
    fn probed_ports_follow_the_connection_defaults() {
        assert_eq!(
            host_scan_ports(),
            [
                (22, ConnectionBatchKind::Ssh),
                (23, ConnectionBatchKind::Telnet),
                (3389, ConnectionBatchKind::Rdp),
                (5900, ConnectionBatchKind::Vnc),
                (5901, ConnectionBatchKind::Spice),
                (21, ConnectionBatchKind::Ftp),
                (80, ConnectionBatchKind::Browser),
                (443, ConnectionBatchKind::Browser),
            ]
        );
        for (port, kind) in host_scan_ports() {
            if *port != 80 {
                assert_eq!(*port, kind.default_port());
            }
        }
    }

    #[test]
    fn ssh_backed_and_local_types_do_not_add_columns() {
        for kind in [
            ConnectionBatchKind::Mosh,
            ConnectionBatchKind::Et,
            ConnectionBatchKind::LocalTerminal,
            ConnectionBatchKind::Serial,
            ConnectionBatchKind::Adb,
        ] {
            assert!(
                !host_scan_ports().iter().any(|(_, probed)| *probed == kind),
                "{kind:?} must not own a scan column"
            );
        }
    }

    #[test]
    fn port_lookup_round_trips_and_rejects_unprobed_ports() {
        for (port, kind) in host_scan_ports() {
            assert_eq!(connection_kind_for_host_scan_port(*port), Some(*kind));
            assert!(is_host_scan_port(*port));
        }
        assert_eq!(connection_kind_for_host_scan_port(65535), None);
        assert_eq!(connection_kind_for_host_scan_port(0), None);
        assert!(!is_host_scan_port(8080));
    }
}
