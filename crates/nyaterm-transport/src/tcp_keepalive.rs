use std::io;
use std::time::Duration;

use socket2::{Socket, TcpKeepalive};

use crate::session_config::TelnetSessionConfig;

pub(crate) fn telnet_interval(config: &TelnetSessionConfig) -> Option<Duration> {
    if config.raw_tcp || config.keep_alive_interval_secs == 0 {
        return None;
    }
    // Existing documents accept every u32 value. Linux limits both TCP_KEEPIDLE
    // and TCP_KEEPINTVL to 32767 seconds; cap only the runtime socket settings so
    // those saved connections remain usable without rewriting their values.
    Some(Duration::from_secs(u64::from(
        config.keep_alive_interval_secs.min(32767),
    )))
}

pub(crate) fn configure(socket: &Socket, interval: Option<Duration>) -> io::Result<()> {
    match interval {
        Some(interval) => {
            // Telnet NOP may trigger peer parser bugs that consume the next
            // command's first byte (#1450). Kernel probes never
            // enter the application byte stream, even at a command's send deadline.
            socket.set_tcp_keepalive(
                &TcpKeepalive::new()
                    .with_time(interval)
                    .with_interval(interval),
            )
        }
        None => socket.set_keepalive(false),
    }
}
