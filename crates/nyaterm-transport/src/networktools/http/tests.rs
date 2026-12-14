//! Loopback tests for the HTTP listener.

use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::{Duration, Instant};

use nyaterm_core::models::networktools::HttpSettings;

use super::server::HttpServer;
use crate::networktools::event::{NetworkToolEvent, RequestLog};

fn config(root: &std::path::Path) -> HttpSettings {
    HttpSettings {
        bind_address: "127.0.0.1".into(),
        port: 0,
        root_dir: root.to_string_lossy().into_owned(),
        io_timeout_secs: 2,
        idle_timeout_secs: 5,
        max_connections: 4,
        ..HttpSettings::default()
    }
}

fn start(settings: HttpSettings) -> (HttpServer, SocketAddr, Receiver<NetworkToolEvent>) {
    let (events, receiver) = sync_channel(256);
    let server = HttpServer::start(settings, events, 1).expect("bind loopback");
    let addr = server.local_addr();
    assert!(matches!(
        receiver.recv_timeout(Duration::from_secs(2)),
        Ok(NetworkToolEvent::Started { .. })
    ));
    (server, addr, receiver)
}

struct Response {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Response {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(field, _)| field.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

fn parse_response(bytes: &[u8]) -> Response {
    let split = bytes
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("response head terminator");
    let head = String::from_utf8_lossy(&bytes[..split]);
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .expect("status code");
    let headers = lines
        .filter_map(|line| {
            let (name, value) = line.split_once(':')?;
            Some((name.trim().to_string(), value.trim().to_string()))
        })
        .collect();
    Response {
        status,
        headers,
        body: bytes[split + 4..].to_vec(),
    }
}

fn raw_request(addr: SocketAddr, request: &str) -> Response {
    let mut stream = TcpStream::connect(addr).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).unwrap();
    parse_response(&bytes)
}

fn get(addr: SocketAddr, path: &str) -> Response {
    raw_request(
        addr,
        &format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n"),
    )
}

fn wait_for_request(events: &Receiver<NetworkToolEvent>) -> RequestLog {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Ok(NetworkToolEvent::Request { request, .. }) =
            events.recv_timeout(Duration::from_millis(200))
        {
            return request;
        }
    }
    panic!("request log event did not arrive");
}

#[test]
fn files_are_served_with_metadata_and_conditional_requests_validate() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("hello.txt"), b"hello http").unwrap();
    let (mut server, addr, events) = start(config(dir.path()));

    let response = get(addr, "/hello.txt");
    assert_eq!(response.status, 200);
    assert_eq!(response.body, b"hello http");
    assert_eq!(response.header("Content-Length"), Some("10"));
    assert_eq!(
        response.header("Content-Type"),
        Some("text/plain; charset=utf-8")
    );
    assert_eq!(response.header("Accept-Ranges"), Some("bytes"));
    let etag = response.header("ETag").expect("etag").to_string();
    let modified = response
        .header("Last-Modified")
        .expect("last modified")
        .to_string();

    let log = wait_for_request(&events);
    assert_eq!(log.method, "GET");
    assert_eq!(log.path, "/hello.txt");
    assert_eq!(log.status, 200);
    assert_eq!(log.bytes, 10);

    let head = raw_request(addr, "HEAD /hello.txt HTTP/1.1\r\nHost: localhost\r\n\r\n");
    assert_eq!(head.status, 200);
    assert!(head.body.is_empty());
    assert_eq!(head.header("Content-Length"), Some("10"));
    assert_eq!(head.header("ETag"), Some(etag.as_str()));

    let by_etag = raw_request(
        addr,
        &format!("GET /hello.txt HTTP/1.1\r\nHost: localhost\r\nIf-None-Match: {etag}\r\n\r\n"),
    );
    assert_eq!(by_etag.status, 304);
    assert!(by_etag.body.is_empty());
    assert_eq!(by_etag.header("ETag"), Some(etag.as_str()));

    let by_date = raw_request(
        addr,
        &format!(
            "GET /hello.txt HTTP/1.1\r\nHost: localhost\r\nIf-Modified-Since: {modified}\r\n\r\n"
        ),
    );
    assert_eq!(by_date.status, 304);

    server.stop();
}

#[test]
fn range_requests_return_partial_content_and_invalid_ranges_416() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("digits.txt"), b"0123456789").unwrap();
    let (mut server, addr, _events) = start(config(dir.path()));

    for (range, expected, content_range) in [
        ("bytes=2-5", "2345", "bytes 2-5/10"),
        ("bytes=7-", "789", "bytes 7-9/10"),
        ("bytes=-3", "789", "bytes 7-9/10"),
        ("bytes=0-999", "0123456789", "bytes 0-9/10"),
    ] {
        let response = raw_request(
            addr,
            &format!("GET /digits.txt HTTP/1.1\r\nHost: localhost\r\nRange: {range}\r\n\r\n"),
        );
        assert_eq!(response.status, 206, "{range}");
        assert_eq!(response.text(), expected, "{range}");
        assert_eq!(
            response.header("Content-Range"),
            Some(content_range),
            "{range}"
        );
        assert_eq!(
            response.header("Content-Length"),
            Some(expected.len().to_string().as_str()),
            "{range}"
        );
    }

    for range in ["bytes=20-30", "bytes=5-2", "bytes=-0", "bytes=0-1,4-5"] {
        let response = raw_request(
            addr,
            &format!("GET /digits.txt HTTP/1.1\r\nHost: localhost\r\nRange: {range}\r\n\r\n"),
        );
        assert_eq!(response.status, 416, "{range}");
        assert_eq!(
            response.header("Content-Range"),
            Some("bytes */10"),
            "{range}"
        );
    }

    // HEAD reports the full representation and ignores Range.
    let head = raw_request(
        addr,
        "HEAD /digits.txt HTTP/1.1\r\nHost: localhost\r\nRange: bytes=2-5\r\n\r\n",
    );
    assert_eq!(head.status, 200);
    assert_eq!(head.header("Content-Length"), Some("10"));
    assert!(head.body.is_empty());

    server.stop();
}

#[test]
fn directories_use_index_files_and_listing_is_switchable() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("index.html"), b"<h1>home</h1>").unwrap();
    fs::create_dir(dir.path().join("docs")).unwrap();
    fs::write(dir.path().join("docs/notes.txt"), b"notes").unwrap();

    let (mut server, addr, _events) = start(config(dir.path()));
    let root = get(addr, "/");
    assert_eq!(root.status, 200);
    assert_eq!(root.text(), "<h1>home</h1>");
    assert_eq!(
        root.header("Content-Type"),
        Some("text/html; charset=utf-8")
    );

    let redirect = get(addr, "/docs");
    assert_eq!(redirect.status, 301);
    assert_eq!(redirect.header("Location"), Some("/docs/"));

    let disabled = get(addr, "/docs/");
    assert_eq!(disabled.status, 403);
    server.stop();

    let mut settings = config(dir.path());
    settings.directory_listing = true;
    let (mut server, addr, _events) = start(settings);
    let listing = get(addr, "/docs/");
    assert_eq!(listing.status, 200);
    assert!(listing.text().contains("notes.txt"));
    assert!(listing.text().contains("Index of /docs/"));
    assert_eq!(
        listing.header("Content-Type"),
        Some("text/html; charset=utf-8")
    );
    server.stop();
}

#[test]
fn path_traversal_attempts_never_leave_the_root() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("secret.txt"), b"top secret").unwrap();
    let (mut server, addr, _events) = start(config(dir.path()));

    for path in [
        "/../secret.txt",
        "/%2e%2e/secret.txt",
        "/%2e%2e%2fsecret.txt",
        "/a/%2e%2e/%2e%2e/secret.txt",
        "/..%5csecret.txt",
        "/C:%5cWindows%5cwin.ini",
        "//server/share/secret.txt",
    ] {
        let response = get(addr, path);
        assert_eq!(response.status, 400, "{path}");
        assert!(!response.text().contains("top secret"), "{path}");
    }

    server.stop();
}

#[test]
fn unsupported_methods_are_refused_with_an_allow_header() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("file.txt"), b"data").unwrap();
    let (mut server, addr, _events) = start(config(dir.path()));

    for method in ["POST", "PUT", "DELETE", "OPTIONS"] {
        let response = raw_request(
            addr,
            &format!("{method} /file.txt HTTP/1.1\r\nHost: localhost\r\n\r\n"),
        );
        assert_eq!(response.status, 405, "{method}");
        assert_eq!(response.header("Allow"), Some("GET, HEAD"), "{method}");
        assert!(!response.text().contains("data"), "{method}");
    }

    server.stop();
}

#[test]
fn the_connection_cap_rejects_extra_clients_and_frees_the_slot() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("file.txt"), b"data").unwrap();
    let mut settings = config(dir.path());
    settings.max_connections = 1;
    let (mut server, addr, _events) = start(settings);

    let mut first = TcpStream::connect(addr).unwrap();
    // Hold the only slot with a partial request so the accept loop has taken
    // the connection before the second client arrives.
    first.write_all(b"GET /file.txt HTTP/1.1\r\n").unwrap();
    std::thread::sleep(Duration::from_millis(100));
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let response = raw_request(addr, "GET /file.txt HTTP/1.1\r\nHost: localhost\r\n\r\n");
        if response.status == 503 {
            break;
        }
        assert!(Instant::now() < deadline, "the cap never rejected a client");
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(first);

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let response = raw_request(addr, "GET /file.txt HTTP/1.1\r\nHost: localhost\r\n\r\n");
        if response.status == 200 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the freed connection slot was never reused"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    server.stop();
}

#[test]
fn an_idle_connection_is_closed_after_its_timeout() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = config(dir.path());
    settings.idle_timeout_secs = 1;
    let (mut server, addr, _events) = start(settings);

    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let before = Instant::now();
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).unwrap();
    assert!(before.elapsed() >= Duration::from_millis(700));
    assert_eq!(parse_response(&bytes).status, 408);

    server.stop();
}

#[test]
fn query_strings_are_not_echoed_into_the_request_log() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("file.txt"), b"data").unwrap();
    let (mut server, addr, events) = start(config(dir.path()));

    let response = get(addr, "/file.txt?token=super-secret&user=alice");
    assert_eq!(response.status, 200);
    let log = wait_for_request(&events);
    assert_eq!(log.path, "/file.txt");
    assert!(!log.path.contains("secret"));
    assert!(!log.path.contains("alice"));

    server.stop();
}

#[test]
fn stopping_releases_the_port_and_announces_it_once() {
    let dir = tempfile::tempdir().unwrap();
    let (mut server, addr, events) = start(config(dir.path()));

    let before = Instant::now();
    server.stop();
    assert!(before.elapsed() < Duration::from_secs(2));
    assert!(
        TcpListener::bind(addr).is_ok(),
        "the listener port must be free after stop"
    );
    let stopped = events
        .try_iter()
        .filter(|event| matches!(event, NetworkToolEvent::Stopped { .. }))
        .count();
    assert_eq!(stopped, 1);
}

#[test]
fn resume_requires_a_strong_match_even_when_size_and_mtime_are_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data");
    let replace = |bytes: &[u8]| {
        fs::write(&path, bytes).unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1700000000))
            .unwrap();
    };
    replace(b"abcdef");
    let (mut server, addr, _events) = start(config(dir.path()));
    let first = get(addr, "/data");
    let tag = first.header("ETag").unwrap();
    let resume = |validator: &str| {
        raw_request(
            addr,
            &format!(
                "GET /data HTTP/1.1\r\nHost: localhost\r\nRange: bytes=1-3\r\nIf-Range: {validator}\r\n\r\n"
            ),
        )
    };
    let matched = resume(tag);
    assert_eq!(matched.status, 206);
    assert_eq!(matched.body, b"bcd");
    assert_eq!(resume(&format!("W/{tag}")).status, 200);
    replace(b"ghijkl");
    let updated = resume(tag);
    assert_eq!(updated.status, 200);
    assert_eq!(updated.body, b"ghijkl");
    assert_ne!(updated.header("ETag"), Some(tag));
    assert_eq!(
        raw_request(
            addr,
            &format!("GET /data HTTP/1.1\r\nHost: localhost\r\nIf-None-Match: {tag}\r\n\r\n")
        )
        .status,
        200
    );
    server.stop();
}

#[test]
fn large_files_stream_ranges_without_a_speculative_strong_validator() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("big");
    fs::File::create(&path)
        .unwrap()
        .set_len(8 * 1024 * 1024)
        .unwrap();
    let (mut server, addr, _events) = start(config(dir.path()));
    let partial = raw_request(
        addr,
        "GET /big HTTP/1.1\r\nHost: localhost\r\nRange: bytes=-4\r\n\r\n",
    );
    assert_eq!(partial.status, 206);
    assert_eq!(partial.body, [0; 4]);
    assert!(partial.header("ETag").is_none());
    server.stop();
}
