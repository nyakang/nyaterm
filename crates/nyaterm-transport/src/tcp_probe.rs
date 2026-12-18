//! TCP port probing shared by the network tools.
//!
//! A full `connect` is used on purpose: it needs no elevated privileges and the
//! three outcomes are enough for every current caller. A refused connection is a
//! real answer from the host's TCP stack, which is what lets a host that filters
//! ICMP still be classified as alive.

use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

/// What one TCP probe learned about a port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortState {
    /// The host completed the handshake.
    Open,
    /// The host answered with RST. It proves the host is up.
    Closed,
    /// No answer: dropped by a firewall, unreachable, or timed out.
    Filtered,
}

impl PortState {
    pub fn is_open(self) -> bool {
        matches!(self, Self::Open)
    }

    /// The host reacted with anything other than silence.
    pub fn proves_host_alive(self) -> bool {
        matches!(self, Self::Open | Self::Closed)
    }
}

/// Connect to `port` once and classify the outcome. Never panics: every socket
/// error is a state, because a failed probe is a result, not an error.
pub fn probe_port(ip: Ipv4Addr, port: u16, timeout: Duration) -> PortState {
    match TcpStream::connect_timeout(&SocketAddr::from((ip, port)), timeout) {
        Ok(stream) => {
            // The handshake is the measurement; nothing is written to the peer.
            drop(stream);
            PortState::Open
        }
        Err(error) => state_from_connect_error(&error),
    }
}

/// Map a connect error onto a scan state.
///
/// Only `ConnectionRefused` carries information beyond "no answer": the peer's
/// stack replied with RST. Everything else (timeout, host unreachable, no
/// route, local resource exhaustion) is treated as filtered so an inconclusive
/// probe is never reported as a closed port.
pub fn state_from_connect_error(error: &io::Error) -> PortState {
    match error.kind() {
        io::ErrorKind::ConnectionRefused => PortState::Closed,
        _ => PortState::Filtered,
    }
}

#[cfg(test)]
mod tests {
    use super::{PortState, probe_port, state_from_connect_error};
    use std::io;
    use std::net::{Ipv4Addr, TcpListener};
    use std::time::Duration;

    #[test]
    fn a_refused_connection_is_closed_and_silence_is_filtered() {
        assert_eq!(
            state_from_connect_error(&io::Error::from(io::ErrorKind::ConnectionRefused)),
            PortState::Closed
        );
        assert_eq!(
            state_from_connect_error(&io::Error::from(io::ErrorKind::TimedOut)),
            PortState::Filtered
        );
        assert_eq!(
            state_from_connect_error(&io::Error::from(io::ErrorKind::WouldBlock)),
            PortState::Filtered
        );
    }

    #[test]
    fn a_listening_loopback_port_is_open() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("loopback listener");
        let port = listener.local_addr().expect("bound address").port();
        assert_eq!(
            probe_port(Ipv4Addr::LOCALHOST, port, Duration::from_millis(500)),
            PortState::Open
        );
    }

    #[test]
    fn a_dropped_loopback_port_is_not_open() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("loopback listener");
        let port = listener.local_addr().expect("bound address").port();
        drop(listener);
        // The exact state depends on whether the platform still holds the port
        // in a lingering state, so only "not open" is asserted.
        assert_ne!(
            probe_port(Ipv4Addr::LOCALHOST, port, Duration::from_millis(500)),
            PortState::Open
        );
    }
}
