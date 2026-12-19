//! TCP port probing shared by the network tools.
//!
//! A full `connect` is used on purpose: it needs no elevated privileges and the
//! three outcomes are enough for every current caller. A refused connection is a
//! real answer from the host's TCP stack, which is what lets a host that filters
//! ICMP still be classified as alive.

use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use socket2::{Domain, Protocol, Socket, Type};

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
    match connect(ip, port, timeout) {
        // The handshake is the measurement; nothing is written to the peer.
        Ok(()) => PortState::Open,
        Err(error) => state_from_connect_error(&error),
    }
}

fn connect(ip: Ipv4Addr, port: u16, timeout: Duration) -> io::Result<()> {
    let socket = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP))?;
    #[cfg(windows)]
    disable_syn_retransmission(&socket);
    socket.connect_timeout(&SocketAddr::from((ip, port)).into(), timeout)
}

/// Windows answers an RST by retransmitting the SYN, and only reports the
/// refusal after the last retry, about two seconds later. A probe with a
/// shorter timeout would then see a closed port as filtered. Without retries
/// the first RST ends the connect at once.
///
/// Best effort: if the option is rejected the probe keeps the default
/// behaviour, so a failure is deliberately ignored.
#[cfg(windows)]
fn disable_syn_retransmission(socket: &Socket) {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{
        SIO_TCP_INITIAL_RTO, SOCKET, TCP_INITIAL_RTO_PARAMETERS, WSAIoctl,
    };

    // `mstcpip.h` defines these as `(USHORT)-1` and `(UCHAR)-2`. windows-sys
    // omits the first and types the second as `u16`, which does not fit the
    // field, so both are spelled out here.
    const UNSPECIFIED_RTT: u16 = u16::MAX;
    const NO_SYN_RETRANSMISSIONS: u8 = u8::MAX - 1;

    let parameters = TCP_INITIAL_RTO_PARAMETERS {
        Rtt: UNSPECIFIED_RTT,
        MaxSynRetransmissions: NO_SYN_RETRANSMISSIONS,
    };
    let mut returned = 0u32;
    // SAFETY: the socket handle is valid for the duration of the call, the
    // input buffer is a live `TCP_INITIAL_RTO_PARAMETERS` of the stated size,
    // and no output buffer or overlapped operation is requested.
    unsafe {
        WSAIoctl(
            socket.as_raw_socket() as SOCKET,
            SIO_TCP_INITIAL_RTO,
            (&raw const parameters).cast(),
            size_of::<TCP_INITIAL_RTO_PARAMETERS>() as u32,
            std::ptr::null_mut(),
            0,
            &raw mut returned,
            std::ptr::null_mut(),
            None,
        );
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

    /// The refusal has to arrive inside the default probe timeout, or every
    /// closed port would be reported as filtered.
    #[cfg(windows)]
    #[test]
    fn a_refused_loopback_port_is_closed_within_the_timeout() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("loopback listener");
        let port = listener.local_addr().expect("bound address").port();
        drop(listener);
        let started = std::time::Instant::now();
        let state = probe_port(Ipv4Addr::LOCALHOST, port, Duration::from_millis(500));
        assert_eq!(state, PortState::Closed);
        assert!(started.elapsed() < Duration::from_millis(500));
    }
}
