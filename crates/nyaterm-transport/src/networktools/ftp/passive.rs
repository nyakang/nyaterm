//! Passive-mode port selection and reply formatting.
//!
//! `PASV` and `EPSV` both hand the client a port to connect back to; only the
//! reply syntax differs. Building the reply is pure so its comma/pipe escaping
//! is testable without a socket.

use std::net::Ipv4Addr;

/// Candidate ports for one passive listener, in the order they are tried.
///
/// An unset range yields a single request for an OS-assigned port. A configured
/// range is walked in order so a firewall rule can predict the server's ports.
pub(crate) fn port_candidates(min: u16, max: u16) -> Vec<u16> {
    if min == 0 {
        return vec![0];
    }
    (min..=max.max(min)).collect()
}

/// `227 Entering Passive Mode (h1,h2,h3,h4,p1,p2)`.
pub(crate) fn pasv_reply(address: Ipv4Addr, port: u16) -> String {
    let [a, b, c, d] = address.octets();
    let high = port >> 8;
    let low = port & 0xFF;
    format!("227 Entering Passive Mode ({a},{b},{c},{d},{high},{low})\r\n")
}

/// `229 Entering Extended Passive Mode (|||port|)`.
pub(crate) fn epsv_reply(port: u16) -> String {
    format!("229 Entering Extended Passive Mode (|||{port}|)\r\n")
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::{epsv_reply, pasv_reply, port_candidates};

    #[test]
    fn an_unset_range_asks_the_os_for_a_port() {
        assert_eq!(port_candidates(0, 0), vec![0]);
        assert_eq!(port_candidates(0, 50100), vec![0]);
    }

    #[test]
    fn a_configured_range_is_walked_in_order() {
        assert_eq!(
            port_candidates(50100, 50103),
            vec![50100, 50101, 50102, 50103]
        );
        assert_eq!(port_candidates(50100, 50100), vec![50100]);
    }

    #[test]
    fn pasv_reply_encodes_the_port_in_two_bytes() {
        assert_eq!(
            pasv_reply(Ipv4Addr::new(192, 168, 1, 10), 50000),
            "227 Entering Passive Mode (192,168,1,10,195,80)\r\n"
        );
        assert_eq!(
            pasv_reply(Ipv4Addr::LOCALHOST, 21),
            "227 Entering Passive Mode (127,0,0,1,0,21)\r\n"
        );
    }

    #[test]
    fn epsv_reply_carries_only_the_port() {
        assert_eq!(
            epsv_reply(6446),
            "229 Entering Extended Passive Mode (|||6446|)\r\n"
        );
    }
}
