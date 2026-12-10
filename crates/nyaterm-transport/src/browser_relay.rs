//! A loopback HTTP proxy that lets an embedded webview use any shared proxy
//! profile — including authenticated, command-based and SSH-jump routes.
//!
//! Webview engines accept exactly one proxy endpoint and cannot carry
//! credentials, run a ProxyCommand or open an SSH channel. Embedding a small
//! relay solves all three at once: the engine only ever sees
//! `http://127.0.0.1:<ephemeral port>`, while each CONNECT target is dialed
//! through the same [`crate::network_route::NetworkRouteConfig`] chain a
//! terminal session uses. Credentials therefore stay in this process's memory
//! (never in a URL or a child process command line), and a domain target is
//! handed to the upstream proxy as a domain, so DNS is resolved on the far side
//! of the tunnel.
//!
//! The listener is bound to IPv4 loopback only and every peer is checked again,
//! so a remote machine can never use it. It is not token-authenticated: the
//! engine has no way to present a token, so exposure is limited to other local
//! processes for as long as the tab that owns the relay is open.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};

use crate::connection_attempt::ConnectionAttempt;
use crate::network_route::{NetworkRouteConfig, open_stream};
use crate::{SshProxyConfig, SshSessionConfig};

/// How many destinations may be dialed at the same time through one relay.
const MAX_PENDING: usize = 32;
/// A proxy request head is small; a larger one is either hostile or broken.
const MAX_REQUEST_HEAD: usize = 16 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const DIAL_TIMEOUT: Duration = Duration::from_secs(30);

const BAD_REQUEST: &[u8] =
    b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
const BAD_GATEWAY: &[u8] =
    b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
const TUNNEL_ESTABLISHED: &[u8] = b"HTTP/1.1 200 Connection established\r\n\r\n";

/// The upstream chain shared by every destination this relay dials.
#[derive(Clone)]
pub struct BrowserRelayConfig {
    pub proxy: Option<SshProxyConfig>,
    pub jump: Option<SshSessionConfig>,
}

impl BrowserRelayConfig {
    /// A relay without an upstream route would bypass the whole point of it:
    /// the page would dial the destination directly from this machine.
    pub fn is_routable(&self) -> bool {
        self.proxy.is_some() || self.jump.is_some()
    }
}

/// One running relay. Dropping it cancels the listener and every live tunnel.
pub struct BrowserRelay {
    address: SocketAddr,
    cancel: ConnectionAttempt,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl BrowserRelay {
    /// Binds an ephemeral loopback port and starts the accept loop on a worker
    /// thread with its own small Tokio runtime.
    pub fn start(config: BrowserRelayConfig) -> anyhow::Result<Arc<Self>> {
        anyhow::ensure!(
            config.is_routable(),
            "browser relay requires a proxy or a jump host"
        );
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let cancel = ConnectionAttempt::default();
        let stop = cancel.clone();
        let worker = std::thread::Builder::new()
            .name("nyaterm-browser-relay".into())
            .spawn(move || {
                let Ok(runtime) = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
                else {
                    return;
                };
                runtime.block_on(async move {
                    let Ok(listener) = TcpListener::from_std(listener) else {
                        return;
                    };
                    let mut tasks = tokio::task::JoinSet::new();
                    loop {
                        while tasks.try_join_next().is_some() {}
                        let Ok(Ok((local, peer))) = stop.until_cancelled(listener.accept()).await
                        else {
                            break;
                        };
                        // Defense in depth: the socket is loopback-bound, but a
                        // non-loopback peer must never be forwarded anyway.
                        if !peer.ip().is_loopback() || tasks.len() >= MAX_PENDING {
                            continue;
                        }
                        let config = config.clone();
                        let stop = stop.clone();
                        tasks.spawn(async move { serve(local, config, stop).await });
                    }
                    tasks.abort_all();
                    while tasks.join_next().await.is_some() {}
                });
            })?;
        Ok(Arc::new(Self {
            address,
            cancel,
            worker: Mutex::new(Some(worker)),
        }))
    }

    /// The endpoint the webview engine is told to use.
    pub fn proxy_uri(&self) -> String {
        format!("http://{}", self.address)
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Cancels and joins the worker. Used by tests and explicit teardown; the
    /// ordinary `Drop` only signals, so closing a tab never blocks the UI.
    pub fn close(&self) {
        self.cancel.cancel();
        let worker = self
            .worker
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(worker) = worker {
            let _ = worker.join();
        }
    }
}

impl Drop for BrowserRelay {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// One engine connection: parse the request, dial its target through the
/// chain, then pipe bytes in both directions until either side closes.
async fn serve(mut local: TcpStream, config: BrowserRelayConfig, stop: ConnectionAttempt) {
    let _ = local.set_nodelay(true);
    let Some((head, extra)) = read_request_head(&mut local, &stop).await else {
        return;
    };
    let request = match parse_request(&head) {
        Ok(request) => request,
        Err(()) => {
            let _ = local.write_all(BAD_REQUEST).await;
            return;
        }
    };
    let (host, port) = request.target();
    let opened = stop
        .until_cancelled(tokio::time::timeout(DIAL_TIMEOUT, async {
            open_stream(
                NetworkRouteConfig {
                    host: host.clone(),
                    port,
                    proxy: config.proxy.clone(),
                    jump: config.jump.clone(),
                },
                None,
            )
            .await
        }))
        .await;
    let (mut remote, owners) = match opened {
        Ok(Ok(Ok(stream))) => stream,
        _ => {
            let _ = local.write_all(BAD_GATEWAY).await;
            return;
        }
    };
    match &request {
        Request::Connect { .. } => {
            if local.write_all(TUNNEL_ESTABLISHED).await.is_err() {
                return;
            }
        }
        Request::Absolute { rewritten, .. } => {
            if remote.write_all(rewritten).await.is_err() {
                return;
            }
        }
    }
    // A CONNECT client may have pipelined its first TLS bytes; an absolute-form
    // request may have a body. Both belong to the upstream stream, not the reply.
    if !extra.is_empty() && remote.write_all(&extra).await.is_err() {
        return;
    }
    let _ = stop
        .until_cancelled(tokio::io::copy_bidirectional(&mut local, &mut remote))
        .await;
    drop(remote);
    // The SSH handle chain owns the jump channel; it must outlive the copy.
    drop(owners);
}

/// Reads through the first `\r\n\r\n`, returning the head and any bytes after
/// it. A hostile client cannot grow the buffer without bound.
async fn read_request_head(
    local: &mut TcpStream,
    stop: &ConnectionAttempt,
) -> Option<(Vec<u8>, Vec<u8>)> {
    let read = tokio::time::timeout(REQUEST_TIMEOUT, async {
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 1024];
        loop {
            let count = local.read(&mut chunk).await.ok()?;
            if count == 0 {
                return None;
            }
            buffer.extend_from_slice(&chunk[..count]);
            if let Some(index) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                let extra = buffer[index + 4..].to_vec();
                buffer.truncate(index + 4);
                return Some((buffer, extra));
            }
            if buffer.len() > MAX_REQUEST_HEAD {
                return None;
            }
        }
    });
    match stop.until_cancelled(read).await {
        Ok(Ok(result)) => result,
        _ => None,
    }
}

enum Request {
    Connect {
        host: String,
        port: u16,
    },
    Absolute {
        host: String,
        port: u16,
        /// The request rewritten into origin-form, with hop-by-hop proxy
        /// headers removed and `Connection: close` set (see below).
        rewritten: Vec<u8>,
    },
}

impl Request {
    fn target(&self) -> (String, u16) {
        match self {
            Self::Connect { host, port } | Self::Absolute { host, port, .. } => {
                (host.clone(), *port)
            }
        }
    }
}

fn parse_request(head: &[u8]) -> Result<Request, ()> {
    let text = std::str::from_utf8(head).map_err(|_| ())?;
    let mut lines = text.split("\r\n");
    let request_line = lines.next().ok_or(())?;
    let mut parts = request_line.split(' ');
    let method = parts.next().ok_or(())?;
    let target = parts.next().ok_or(())?;
    let version = parts.next().ok_or(())?;
    if parts.next().is_some() || !version.starts_with("HTTP/1.") {
        return Err(());
    }
    // A stray CR/LF inside a line is header injection into the origin server.
    // Horizontal tab is legal header whitespace and has to stay allowed.
    for line in lines.clone() {
        if line.contains(['\r', '\n']) || line.chars().any(|c| c.is_control() && c != '\t') {
            return Err(());
        }
    }
    if method == "CONNECT" {
        let (host, port) = parse_authority(target, None).ok_or(())?;
        return Ok(Request::Connect { host, port });
    }
    if !matches!(
        method,
        "GET" | "HEAD" | "POST" | "PUT" | "DELETE" | "PATCH" | "OPTIONS" | "TRACE"
    ) {
        return Err(());
    }
    let rest = target.strip_prefix("http://").ok_or(())?;
    let path_start = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..path_start];
    let path = &rest[path_start..];
    let path = if path.is_empty() { "/" } else { path };
    let (host, port) = parse_authority(authority, Some(80)).ok_or(())?;

    // The relay dials exactly one destination per connection. Reusing a
    // keep-alive proxy connection for a second, different origin would send it
    // to the wrong upstream stream, so the forwarded request asks the origin to
    // close. CONNECT tunnels are unaffected: they are dedicated by definition.
    let mut rewritten = format!("{method} {path} {version}\r\n").into_bytes();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let name = line.split(':').next().unwrap_or("").trim();
        if name.eq_ignore_ascii_case("proxy-connection")
            || name.eq_ignore_ascii_case("proxy-authorization")
            || name.eq_ignore_ascii_case("proxy-authenticate")
            || name.eq_ignore_ascii_case("connection")
        {
            continue;
        }
        rewritten.extend_from_slice(line.as_bytes());
        rewritten.extend_from_slice(b"\r\n");
    }
    rewritten.extend_from_slice(b"Connection: close\r\n\r\n");
    Ok(Request::Absolute {
        host,
        port,
        rewritten,
    })
}

/// Parses `host:port`, `[ipv6]:port` or a bare `host` with a default port.
/// Returns the *unbracketed* host, which is what the upstream dialers want.
fn parse_authority(value: &str, default_port: Option<u16>) -> Option<(String, u16)> {
    if value.is_empty() || value.len() > 512 {
        return None;
    }
    let (host, port) = if let Some(rest) = value.strip_prefix('[') {
        let close = rest.find(']')?;
        let host = &rest[..close];
        let after = &rest[close + 1..];
        let port = if after.is_empty() {
            default_port?
        } else {
            after.strip_prefix(':')?.parse::<u16>().ok()?
        };
        (host, port)
    } else if let Some((host, port)) = value.rsplit_once(':') {
        (host, port.parse::<u16>().ok()?)
    } else {
        (value, default_port?)
    };
    if host.is_empty() || host.len() > 253 || port == 0 {
        return None;
    }
    if host.chars().any(|c| {
        c.is_whitespace()
            || c.is_control()
            || matches!(c, '@' | '/' | '\\' | '?' | '#' | '"' | '\'' | ';')
    }) {
        return None;
    }
    // A bare IPv6 literal would be ambiguous in both CONNECT lines and URLs.
    if !value.starts_with('[') && host.contains(':') {
        return None;
    }
    Some((host.to_string(), port))
}

#[cfg(test)]
mod tests {
    use super::{BAD_GATEWAY, BrowserRelay, BrowserRelayConfig, parse_authority, parse_request};
    use crate::SshProxyConfig;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::{TcpListener, TcpStream};

    fn relay_config(proxy: SshProxyConfig) -> BrowserRelayConfig {
        BrowserRelayConfig {
            proxy: Some(proxy),
            jump: None,
        }
    }

    /// A minimal upstream: checks the request it is asked to make, connects to
    /// the echo target and copies bytes. `socks` selects a SOCKS5 conversation
    /// instead of an HTTP CONNECT conversation.
    async fn upstream(
        expect_domain: &str,
        expect_port: u16,
        expect_auth: bool,
        socks: bool,
    ) -> (SshProxyConfig, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let expect_domain = expect_domain.to_string();
        let task = tokio::spawn(async move {
            let (mut local, _) = listener.accept().await.unwrap();
            if socks {
                assert_eq!(local.read_u8().await.unwrap(), 5);
                let count = local.read_u8().await.unwrap();
                let mut methods = vec![0; count as usize];
                local.read_exact(&mut methods).await.unwrap();
                assert!(methods.contains(&if expect_auth { 2 } else { 0 }));
                local
                    .write_all(&[5, if expect_auth { 2 } else { 0 }])
                    .await
                    .unwrap();
                if expect_auth {
                    assert_eq!(local.read_u8().await.unwrap(), 1);
                    let len = local.read_u8().await.unwrap();
                    let mut user = vec![0; len as usize];
                    local.read_exact(&mut user).await.unwrap();
                    assert_eq!(user, b"proxy-user");
                    let len = local.read_u8().await.unwrap();
                    let mut pass = vec![0; len as usize];
                    local.read_exact(&mut pass).await.unwrap();
                    assert_eq!(pass, b"proxy-password");
                    local.write_all(&[1, 0]).await.unwrap();
                }
                let mut head = [0u8; 4];
                local.read_exact(&mut head).await.unwrap();
                assert_eq!(&head[..3], &[5, 1, 0]);
                // ATYP 3 = domain: the proxy, not this machine, resolves DNS.
                assert_eq!(head[3], 3);
                let len = local.read_u8().await.unwrap();
                let mut host = vec![0; len as usize];
                local.read_exact(&mut host).await.unwrap();
                assert_eq!(host, expect_domain.as_bytes());
                assert_eq!(local.read_u16().await.unwrap(), expect_port);
                local
                    .write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 0])
                    .await
                    .unwrap();
            } else {
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    request.push(local.read_u8().await.unwrap());
                }
                let request = String::from_utf8(request).unwrap();
                assert!(request.starts_with(&format!(
                    "CONNECT {expect_domain}:{expect_port} HTTP/1.1\r\n"
                )));
                if expect_auth {
                    use base64::Engine as _;
                    let expected = base64::engine::general_purpose::STANDARD
                        .encode("proxy-user:proxy-password");
                    assert!(request.contains(&format!("Proxy-Authorization: Basic {expected}")));
                }
                local
                    .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                    .await
                    .unwrap();
            }
            let mut remote = TcpStream::connect(("127.0.0.1", expect_port))
                .await
                .unwrap();
            let _ = tokio::io::copy_bidirectional(&mut local, &mut remote).await;
        });
        (
            SshProxyConfig {
                protocol: if socks { "socks5" } else { "http" }.into(),
                host: "127.0.0.1".into(),
                port,
                command: None,
                username: expect_auth.then(|| "proxy-user".into()),
                password: expect_auth.then(|| "proxy-password".into()),
            },
            task,
        )
    }

    async fn echo_target() -> (u16, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let task = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut bytes = [0u8; 4];
            stream.read_exact(&mut bytes).await.unwrap();
            assert_eq!(&bytes, b"ping");
            stream.write_all(b"pong").await.unwrap();
        });
        (port, task)
    }

    async fn connect_to(relay: &BrowserRelay, request: &[u8]) -> TcpStream {
        let mut stream = TcpStream::connect(relay.address()).await.unwrap();
        stream.write_all(request).await.unwrap();
        stream
    }

    #[tokio::test]
    async fn connect_tunnels_through_an_authenticated_http_proxy_without_local_dns() {
        let (target, echo) = echo_target().await;
        let (proxy, server) = upstream("device.internal", target, true, false).await;
        let relay = BrowserRelay::start(relay_config(proxy)).unwrap();
        assert!(relay.address().ip().is_loopback());
        assert!(relay.proxy_uri().starts_with("http://127.0.0.1:"));

        let mut stream = connect_to(
            &relay,
            format!("CONNECT device.internal:{target} HTTP/1.1\r\nHost: device.internal\r\n\r\n")
                .as_bytes(),
        )
        .await;
        let mut reply = [0u8; 39];
        stream.read_exact(&mut reply).await.unwrap();
        assert_eq!(&reply, b"HTTP/1.1 200 Connection established\r\n\r\n");
        stream.write_all(b"ping").await.unwrap();
        let mut answer = [0u8; 4];
        stream.read_exact(&mut answer).await.unwrap();
        assert_eq!(&answer, b"pong");

        relay.close();
        echo.await.unwrap();
        server.await.unwrap();
    }

    #[tokio::test]
    async fn socks5_upstream_receives_a_domain_and_credentials() {
        let (target, echo) = echo_target().await;
        let (proxy, server) = upstream("device.internal", target, true, true).await;
        let relay = BrowserRelay::start(relay_config(proxy)).unwrap();
        let mut stream = connect_to(
            &relay,
            format!("CONNECT device.internal:{target} HTTP/1.1\r\n\r\n").as_bytes(),
        )
        .await;
        let mut reply = [0u8; 39];
        stream.read_exact(&mut reply).await.unwrap();
        stream.write_all(b"ping").await.unwrap();
        let mut answer = [0u8; 4];
        stream.read_exact(&mut answer).await.unwrap();
        assert_eq!(&answer, b"pong");

        relay.close();
        echo.await.unwrap();
        server.await.unwrap();
    }

    #[test]
    fn absolute_form_requests_are_rewritten_and_proxy_headers_stripped() {
        let head = "GET http://device.internal:8080/index.html?x=1 HTTP/1.1\r\nHost: device.internal\r\nProxy-Connection: keep-alive\r\nProxy-Authorization: Basic secret\r\nConnection: keep-alive\r\n\r\n";
        let request = parse_request(head.as_bytes()).unwrap();
        let (host, port, rewritten) = match request {
            super::Request::Absolute {
                host,
                port,
                rewritten,
            } => (host, port, rewritten),
            _ => panic!("expected an absolute-form request"),
        };
        assert_eq!(host, "device.internal");
        assert_eq!(port, 8080);
        let text = String::from_utf8(rewritten).unwrap();
        assert!(text.starts_with("GET /index.html?x=1 HTTP/1.1\r\n"));
        assert!(text.contains("Host: device.internal\r\n"));
        assert!(!text.to_ascii_lowercase().contains("proxy-"));
        assert!(!text.to_ascii_lowercase().contains("connection: keep-alive"));
        assert!(text.ends_with("Connection: close\r\n\r\n"));
    }

    #[tokio::test]
    async fn an_unreachable_upstream_is_reported_as_a_bad_gateway() {
        let proxy = SshProxyConfig {
            protocol: "http".into(),
            host: "127.0.0.1".into(),
            // Port 0 is never a listening socket.
            port: 0,
            command: None,
            username: None,
            password: None,
        };
        let relay = BrowserRelay::start(relay_config(proxy)).unwrap();
        let mut stream = connect_to(&relay, b"CONNECT device.internal:443 HTTP/1.1\r\n\r\n").await;
        let mut reply = Vec::new();
        tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut reply))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(reply.as_slice(), BAD_GATEWAY);
        relay.close();
    }

    #[test]
    fn a_relay_without_an_upstream_route_is_refused() {
        let error = BrowserRelay::start(BrowserRelayConfig {
            proxy: None,
            jump: None,
        })
        .err()
        .expect("a relay without an upstream route must be refused");
        assert!(
            error
                .to_string()
                .contains("requires a proxy or a jump host")
        );
    }

    #[test]
    fn malformed_and_injected_targets_are_rejected() {
        for value in [
            "CONNECT  HTTP/1.1\r\n\r\n",
            "CONNECT device.internal:0 HTTP/1.1\r\n\r\n",
            "CONNECT device.internal:70000 HTTP/1.1\r\n\r\n",
            "CONNECT bad host:80 HTTP/1.1\r\n\r\n",
            "CONNECT device.internal:80 HTTP/1.1\r\nHost: a\nX-Injected: 1\r\n\r\n",
            "CONNECT user@device.internal:80 HTTP/1.1\r\n\r\n",
            "CONNECT 2001:db8::1:80 HTTP/1.1\r\n\r\n",
            "GET https://device.internal/ HTTP/1.1\r\n\r\n",
            "GET /index.html HTTP/1.1\r\n\r\n",
        ] {
            assert!(
                parse_request(value.as_bytes()).is_err(),
                "should be rejected: {value:?}"
            );
        }
        assert_eq!(
            parse_authority("device.internal:443", None),
            Some(("device.internal".into(), 443))
        );
        assert_eq!(
            parse_authority("[::1]:8443", None),
            Some(("::1".into(), 8443))
        );
        assert_eq!(
            parse_authority("device.internal", Some(80)),
            Some(("device.internal".into(), 80))
        );
    }

    #[test]
    fn dropping_the_relay_closes_its_listener() {
        let proxy = SshProxyConfig {
            protocol: "http".into(),
            host: "127.0.0.1".into(),
            port: 9,
            command: None,
            username: None,
            password: None,
        };
        let relay = BrowserRelay::start(relay_config(proxy)).unwrap();
        let address = relay.address();
        relay.close();
        assert!(std::net::TcpStream::connect(address).is_err());
    }
}
