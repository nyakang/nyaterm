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
        if handle.is_null() {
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
                let status = unsafe { (*reply_ptr).Status };
                if status == IP_SUCCESS {
                    let rtt = unsafe { (*reply_ptr).RoundTripTime };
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

    #[repr(C)]
    pub struct sockaddr_in {
        pub sin_family: u16,
        pub sin_port: u16,
        pub sin_addr: u32,
        pub sin_zero: [u8; 8],
    }

    #[repr(C)]
    pub struct timeval {
        pub tv_sec: i64,
        pub tv_usec: i64,
    }

    unsafe extern "C" {
        fn socket(domain: i32, ty: i32, protocol: i32) -> i32;
        fn sendto(
            fd: i32,
            buf: *const std::ffi::c_void,
            len: usize,
            flags: i32,
            dest: *const sockaddr_in,
            addrlen: u32,
        ) -> isize;
        fn recvfrom(
            fd: i32,
            buf: *mut std::ffi::c_void,
            len: usize,
            flags: i32,
            src: *mut sockaddr_in,
            addrlen: *mut u32,
        ) -> isize;
        fn setsockopt(
            fd: i32,
            level: i32,
            optname: i32,
            optval: *const std::ffi::c_void,
            optlen: u32,
        ) -> i32;
        fn close(fd: i32) -> i32;
        fn getpid() -> i32;
    }

    const AF_INET: i32 = 2;
    const SOCK_DGRAM: i32 = 2;
    const SOCK_RAW: i32 = 3;
    const IPPROTO_ICMP: i32 = 1;
    const SOL_SOCKET: i32 = 1;
    const SO_RCVTIMEO: i32 = 20;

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

    fn icmp_ping_v4(
        target: Ipv4Addr,
        timeout_ms: u64,
        data_size: u32,
    ) -> Result<Option<u64>, io::Error> {
        let pid = unsafe { getpid() } as u16;
        let ident = pid;
        let seq = 1u16;
        let payload_size = data_size.min(1472) as usize;

        let fd = unsafe { socket(AF_INET, SOCK_DGRAM, IPPROTO_ICMP) };
        let fd = if fd < 0 {
            let raw_fd = unsafe { socket(AF_INET, SOCK_RAW, IPPROTO_ICMP) };
            if raw_fd < 0 {
                return Err(io::Error::last_os_error());
            }
            raw_fd
        } else {
            fd
        };

        let result = do_icmp_ping(fd, target, timeout_ms, ident, seq, payload_size);
        unsafe {
            close(fd);
        }
        result
    }

    fn do_icmp_ping(
        fd: i32,
        target: Ipv4Addr,
        timeout_ms: u64,
        ident: u16,
        seq: u16,
        payload_size: usize,
    ) -> Result<Option<u64>, io::Error> {
        let result = (|| -> Result<Option<u64>, io::Error> {
            let tv_sec = (timeout_ms / 1000) as i64;
            let tv_usec = ((timeout_ms % 1000) * 1000) as i64;
            let timeout = timeval {
                tv_sec,
                tv_usec: if tv_usec == 0 && timeout_ms > 0 {
                    1000
                } else {
                    tv_usec
                },
            };
            let ret = unsafe {
                setsockopt(
                    fd,
                    SOL_SOCKET,
                    SO_RCVTIMEO,
                    &timeout as *const timeval as *const std::ffi::c_void,
                    std::mem::size_of::<timeval>() as u32,
                )
            };
            if ret != 0 {
                return Err(io::Error::last_os_error());
            }

            let ip_bytes = target.octets();
            let dest = sockaddr_in {
                sin_family: AF_INET as u16,
                sin_port: 0,
                sin_addr: u32::from_be_bytes(ip_bytes),
                sin_zero: [0u8; 8],
            };

            let packet = build_echo_request(ident, seq, payload_size);

            let send_start = Instant::now();
            let sent = unsafe {
                sendto(
                    fd,
                    packet.as_ptr() as *const std::ffi::c_void,
                    packet.len(),
                    0,
                    &dest,
                    std::mem::size_of::<sockaddr_in>() as u32,
                )
            };
            if sent < 0 {
                return Err(io::Error::last_os_error());
            }
            if sent as usize != packet.len() {
                return Err(io::Error::new(io::ErrorKind::Other, "sendto truncated"));
            }

            let mut recv_buf = vec![0u8; 1500];
            let mut src_addr = sockaddr_in {
                sin_family: 0,
                sin_port: 0,
                sin_addr: 0,
                sin_zero: [0u8; 8],
            };
            let mut addrlen = std::mem::size_of::<sockaddr_in>() as u32;

            let recv_n = unsafe {
                recvfrom(
                    fd,
                    recv_buf.as_mut_ptr() as *mut std::ffi::c_void,
                    recv_buf.len(),
                    0,
                    &mut src_addr,
                    &mut addrlen,
                )
            };

            if recv_n < 0 {
                return Ok(None);
            }

            let elapsed = send_start.elapsed().as_millis() as u64;

            if recv_n < 8 {
                return Ok(None);
            }

            let icmp_type = recv_buf[0];
            let icmp_code = recv_buf[1];
            let reply_ident = u16::from_be_bytes([recv_buf[4], recv_buf[5]]);
            let reply_seq = u16::from_be_bytes([recv_buf[6], recv_buf[7]]);

            if icmp_type == 0 && icmp_code == 0 && reply_ident == ident && reply_seq == seq {
                return Ok(Some(elapsed));
            }

            Ok(None)
        })();

        result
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
}
