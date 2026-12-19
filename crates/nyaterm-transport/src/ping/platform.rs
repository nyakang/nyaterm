//! 平台特定的原生 ICMP 实现。
//!
//! Windows 走 iphlpapi.dll::IcmpSendEcho（普通用户权限），Unix 走
//! libc::socket(AF_INET, SOCK_DGRAM, IPPROTO_ICMP) 的 ping socket
//! （同样普通用户权限，仅极少数老 Unix 需要 root + SOCK_RAW）。
//!
//! 设计目标：单函数、单线程、零外部进程、零额外 crate 依赖。

use std::io;
use std::net::Ipv4Addr;

// ============================================================================
// 统一公开入口
// ============================================================================

/// 对单个目标执行一次原生 ICMP Echo。
///
/// 返回 `Ok(Some(rtt_ms))` 表示成功并给出 RTT，`Ok(None)` 表示超时或
/// 不可达，`Err(io::Error)` 表示函数级失败（通常可重试或回退）。
pub fn ping_one(target: &str, timeout_ms: u64, data_size: u32) -> Result<Option<u64>, String> {
    #[cfg(target_os = "windows")]
    {
        let ip = icmp_ffi::resolve_v4(target)?;
        icmp_ffi::icmp_ping_v4(ip, timeout_ms, data_size).map_err(|e| e.to_string())
    }

    #[cfg(unix)]
    {
        unix_icmp::ping_one_native(target, timeout_ms, data_size)
    }
}

// ============================================================================
// Windows FFI：iphlpapi.dll IcmpSendEcho
// ============================================================================

#[cfg(target_os = "windows")]
#[allow(non_snake_case, dead_code)]
mod icmp_ffi {
    use super::{Ipv4Addr, io};
    use std::net::ToSocketAddrs;
    use std::ptr;

    #[repr(C)]
    pub union IPAddr {
        pub s_addr: u32,
        pub b: [u8; 4],
    }

    #[repr(C)]
    pub struct IP_OPTION_INFORMATION {
        pub Ttl: u8,
        pub Tos: u8,
        pub Flags: u8,
        pub OptionsSize: u8,
        pub OptionsData: *mut u8,
    }

    #[repr(C)]
    pub struct ICMP_ECHO_REPLY {
        pub Address: IPAddr,
        pub Status: u32,
        pub RoundTripTime: u32,
        pub DataSize: u16,
        pub Reserved: u16,
        pub Data: *mut u8,
        pub Options: IP_OPTION_INFORMATION,
    }

    unsafe extern "system" {
        fn IcmpCreateFile() -> *mut std::ffi::c_void;
        fn IcmpCloseHandle(handle: *mut std::ffi::c_void) -> i32;
        fn IcmpSendEcho(
            icmp_handle: *mut std::ffi::c_void,
            destination_address: IPAddr,
            request_data: *const u8,
            request_size: u16,
            request_options: *const IP_OPTION_INFORMATION,
            reply_buffer: *mut ICMP_ECHO_REPLY,
            reply_size: u32,
            timeout: u32,
        ) -> u32;
    }

    const IP_SUCCESS: u32 = 0;

    pub fn resolve_v4(target: &str) -> Result<Ipv4Addr, String> {
        let with_port = format!("{}:0", target);
        match with_port.to_socket_addrs() {
            Ok(iter) => {
                for addr in iter {
                    if let std::net::SocketAddr::V4(v4) = addr {
                        return Ok(*v4.ip());
                    }
                }
                Err("no IPv4 address found".to_string())
            }
            Err(e) => Err(format!("DNS resolve failed: {e}")),
        }
    }

    pub fn icmp_ping_v4(
        target: Ipv4Addr,
        timeout_ms: u64,
        data_size: u32,
    ) -> Result<Option<u64>, io::Error> {
        let handle = unsafe { IcmpCreateFile() };
        if handle.is_null() || handle == std::ptr::without_provenance_mut(usize::MAX) {
            return Err(io::Error::last_os_error());
        }

        let result = (|| -> Result<Option<u64>, io::Error> {
            let timeout = timeout_ms.min(u32::MAX as u64) as u32;

            let ip_bytes = target.octets();
            let dest = IPAddr {
                b: [ip_bytes[0], ip_bytes[1], ip_bytes[2], ip_bytes[3]],
            };

            let req_size = data_size.min(u16::MAX as u32) as u16;
            let req_data = vec![0u8; req_size as usize];

            let reply_body_size = (req_size as usize).saturating_add(8);
            let reply_bytes_size = std::mem::size_of::<ICMP_ECHO_REPLY>() + reply_body_size;
            let mut reply_buf = vec![0u8; reply_bytes_size];

            let ret = unsafe {
                IcmpSendEcho(
                    handle,
                    dest,
                    req_data.as_ptr(),
                    req_size,
                    ptr::null(),
                    reply_buf.as_mut_ptr() as *mut ICMP_ECHO_REPLY,
                    reply_bytes_size as u32,
                    timeout,
                )
            };

            if ret > 0 {
                let reply_ptr = reply_buf.as_ptr() as *const ICMP_ECHO_REPLY;
                // The byte buffer does not promise the alignment of ICMP_ECHO_REPLY.
                let reply = unsafe { reply_ptr.read_unaligned() };
                let status = reply.Status;
                if status == IP_SUCCESS {
                    let rtt = reply.RoundTripTime;
                    return Ok(Some(rtt as u64));
                }
                return Ok(None);
            }
            Ok(None)
        })();

        unsafe {
            IcmpCloseHandle(handle);
        }

        result
    }
}

// ============================================================================
// Unix 原生 ICMP（SOCK_DGRAM + IPPROTO_ICMP，无需 root）
// ============================================================================

#[cfg(unix)]
mod unix_icmp {
    use super::{Ipv4Addr, io};
    use std::net::ToSocketAddrs;
    use std::time::Instant;

    use socket2::{Domain, Protocol, Socket, Type};
    use std::io::Read;
    use std::net::SocketAddrV4;
    use std::time::Duration;

    fn icmp_checksum(data: &[u8]) -> u16 {
        let mut sum: u32 = 0;
        let mut i = 0;
        while i + 1 < data.len() {
            sum += u16::from_be_bytes([data[i], data[i + 1]]) as u32;
            i += 2;
        }
        if data.len() % 2 == 1 {
            sum += (data.last().copied().unwrap_or(0) as u32) << 8;
        }
        while (sum >> 16) != 0 {
            sum = (sum & 0xffff) + (sum >> 16);
        }
        !(sum as u16)
    }

    fn resolve_v4(target: &str) -> Result<Ipv4Addr, String> {
        let with_port = format!("{}:0", target);
        match with_port.to_socket_addrs() {
            Ok(iter) => {
                for addr in iter {
                    if let std::net::SocketAddr::V4(v4) = addr {
                        return Ok(*v4.ip());
                    }
                }
                Err("no IPv4 address found".to_string())
            }
            Err(e) => Err(format!("DNS resolve failed: {e}")),
        }
    }

    fn build_echo_request(identifier: u16, sequence: u16, payload_size: usize) -> Vec<u8> {
        let mut buf = Vec::with_capacity(8 + payload_size);
        buf.push(8); // Type: Echo Request
        buf.push(0); // Code
        buf.extend_from_slice(&0u16.to_be_bytes()); // Checksum placeholder
        buf.extend_from_slice(&identifier.to_be_bytes());
        buf.extend_from_slice(&sequence.to_be_bytes());
        buf.resize(8 + payload_size, 0);
        let cksum = icmp_checksum(&buf);
        buf[2..4].copy_from_slice(&cksum.to_be_bytes());
        buf
    }

    fn matches_echo_reply(frame: &[u8], identifier: u16, sequence: u16) -> bool {
        // Linux ping sockets return bare ICMP. Darwin and raw sockets can
        // include an IPv4 header with options.
        let icmp = if frame.first().is_some_and(|byte| byte >> 4 == 4) {
            let header_len = usize::from(frame[0] & 0x0f) * 4;
            if header_len < 20 || frame.len() < header_len || frame[9] != 1 {
                return false;
            }
            &frame[header_len..]
        } else {
            frame
        };
        icmp.len() >= 8
            && icmp[..2] == [0, 0]
            && icmp[4..6] == identifier.to_be_bytes()
            && icmp[6..8] == sequence.to_be_bytes()
    }

    fn icmp_ping_v4(
        target: Ipv4Addr,
        timeout_ms: u64,
        data_size: u32,
    ) -> Result<Option<u64>, io::Error> {
        // Let the OS encode sockaddr and timeval. In particular, storing a
        // big-endian integer in native memory reverses the destination on x86.
        let (mut socket, datagram) =
            match Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::ICMPV4)) {
                Ok(socket) => (socket, true),
                Err(_) => (
                    Socket::new(Domain::IPV4, Type::RAW, Some(Protocol::ICMPV4))?,
                    false,
                ),
            };
        let timeout = Duration::from_millis(timeout_ms.max(1));
        // A connected datagram socket only receives replies from this peer.
        socket.connect(&SocketAddrV4::new(target, 0).into())?;
        let seq = 1u16;
        // Linux assigns its own identifier to a ping socket. Keep validating
        // the identifier rather than accepting any packet with the same sequence.
        let ident = if cfg!(target_os = "linux") && datagram {
            socket
                .local_addr()?
                .as_socket_ipv4()
                .ok_or_else(|| io::Error::other("invalid local IPv4 address"))?
                .port()
        } else {
            std::process::id() as u16
        };
        let packet = build_echo_request(ident, seq, data_size.min(1472) as usize);
        let start = Instant::now();
        if socket.send(&packet)? != packet.len() {
            return Err(io::Error::other("truncated echo request"));
        }
        let mut reply = [0u8; 1500];
        // Raw loopback sockets can receive our own request before the reply.
        // Unrelated packets must never restart the timeout.
        loop {
            let remaining = timeout.saturating_sub(start.elapsed());
            if remaining.is_zero() {
                return Ok(None);
            }
            socket.set_read_timeout(Some(remaining))?;
            match socket.read(&mut reply) {
                Ok(n) if matches_echo_reply(&reply[..n], ident, seq) => {
                    return Ok(Some(start.elapsed().as_millis() as u64));
                }
                Ok(_) => continue,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err)
                    if matches!(
                        err.kind(),
                        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                    ) =>
                {
                    return Ok(None);
                }
                Err(err) => return Err(err),
            }
        }
    }

    pub fn ping_one_native(
        target: &str,
        timeout_ms: u64,
        data_size: u32,
    ) -> Result<Option<u64>, String> {
        let ip = resolve_v4(target)?;
        match icmp_ping_v4(ip, timeout_ms, data_size) {
            Ok(rtt_opt) => Ok(rtt_opt),
            Err(e) => Err(e.to_string()),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::matches_echo_reply;

        #[test]
        fn matches_bare_and_ipv4_wrapped_replies_with_options() {
            let reply = [0, 0, 0, 0, 0x12, 0x34, 0, 1];
            assert!(matches_echo_reply(&reply, 0x1234, 1));
            for words in [5, 6] {
                let mut frame = vec![0; usize::from(words) * 4];
                frame[0] = 0x40 | words;
                frame[9] = 1;
                frame.extend_from_slice(&reply);
                assert!(matches_echo_reply(&frame, 0x1234, 1));
                for len in 0..frame.len() {
                    assert!(!matches_echo_reply(&frame[..len], 0x1234, 1));
                }
                frame[9] = 17;
                assert!(!matches_echo_reply(&frame, 0x1234, 1));
            }
        }

        #[test]
        fn rejects_requests_and_unrelated_replies() {
            let mut packet = [8, 0, 0, 0, 0x12, 0x34, 0, 1];
            assert!(!matches_echo_reply(&packet, 0x1234, 1));
            packet[0] = 0;
            assert!(!matches_echo_reply(&packet, 0x1235, 1));
            assert!(!matches_echo_reply(&packet, 0x1234, 2));
        }
    }
}
