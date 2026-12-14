//! One HTTP connection: read a request, answer it and close.
//!
//! A session owns its socket and runs on its own thread. It never calls back
//! into GPUI: request facts leave through the bounded event channel. Every
//! blocking wait polls the service stop flag, so stopping never waits for a
//! negotiated timeout.

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::time::{Duration, Instant, SystemTime};

use nyaterm_core::models::networktools::{HTTP_INDEX_FILES, HttpSettings};

use super::date;
use super::listing;
use super::mime;
use super::path::{self, HttpPathError, Target};
use super::range;
use super::request::{self, MAX_HEADER_BYTES, Method, Request, RequestError};
use crate::networktools::event::{NetworkToolEvent, RequestLog};
use crate::networktools::registry::NetworkToolKind;
use crate::networktools::socket::{POLL, SessionSocket};

/// Body transfer buffer.
const IO_CHUNK: usize = 64 * 1024;
/// Bound the cost of validating a HEAD or a small range on a large file.
const SNAPSHOT_LIMIT: u64 = 1024 * 1024;
/// Longest URL path echoed in a request-log row.
const MAX_LOG_PATH: usize = 512;

pub(crate) struct SessionContext {
    pub kind: NetworkToolKind,
    pub generation: u64,
    pub root: PathBuf,
    pub config: HttpSettings,
    pub events: SyncSender<NetworkToolEvent>,
    pub stop: Arc<AtomicBool>,
}

enum HeadFailure {
    /// No complete request head arrived before the idle timeout.
    Idle,
    HeadTooLarge,
    Incomplete,
    Stopped,
    Disconnected,
    Io,
}

pub(crate) fn run(stream: TcpStream, peer: SocketAddr, ctx: SessionContext) {
    let _ = stream.set_nodelay(true);
    let io_timeout = Duration::from_secs(u64::from(ctx.config.io_timeout_secs));
    let Ok(mut stream) = SessionSocket::new(stream, io_timeout, &ctx.stop) else {
        return;
    };
    let started = Instant::now();
    let idle_timeout = Duration::from_secs(u64::from(ctx.config.idle_timeout_secs));

    let head = match read_head(&mut stream.stream, &ctx.stop, idle_timeout) {
        Ok(head) => head,
        Err(HeadFailure::Idle) => {
            let _ = respond_text(&mut stream, Method::Get, 408, &[], "Request timeout\n");
            return;
        }
        Err(HeadFailure::HeadTooLarge) => {
            let _ = respond_text(
                &mut stream,
                Method::Get,
                431,
                &[],
                "Request headers are too large\n",
            );
            return;
        }
        Err(HeadFailure::Incomplete | HeadFailure::Io) => {
            let _ = respond_text(&mut stream, Method::Get, 400, &[], "Bad request\n");
            return;
        }
        Err(HeadFailure::Stopped | HeadFailure::Disconnected) => return,
    };

    let request = match request::parse(&head) {
        Ok(request) => request,
        Err(RequestError::UnsupportedVersion) => {
            let _ = respond_text(
                &mut stream,
                Method::Get,
                505,
                &[],
                "HTTP version not supported\n",
            );
            return;
        }
        Err(RequestError::TooManyHeaders | RequestError::Malformed) => {
            let _ = respond_text(&mut stream, Method::Get, 400, &[], "Bad request\n");
            return;
        }
        Err(RequestError::BadTarget) => {
            let _ = respond_text(&mut stream, Method::Get, 400, &[], "Bad request\n");
            return;
        }
    };

    let (status, bytes) = serve(&mut stream, &ctx, &request);
    let _ = ctx.events.send(NetworkToolEvent::Request {
        kind: ctx.kind,
        generation: ctx.generation,
        request: RequestLog {
            method: request.raw_method.clone(),
            path: log_path(&request.target),
            status,
            bytes,
            duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            remote: peer.to_string(),
        },
    });
}

fn serve(stream: &mut SessionSocket, ctx: &SessionContext, request: &Request) -> (u16, u64) {
    if request.method == Method::Other {
        return respond_text(
            stream,
            request.method,
            405,
            &[("Allow", "GET, HEAD".to_string())],
            "Method not allowed\n",
        );
    }
    let decoded = match path::decode(&request.target) {
        Ok(decoded) => decoded,
        Err(_) => return respond_text(stream, request.method, 400, &[], "Bad request\n"),
    };
    let target = match path::resolve(&ctx.root, &decoded) {
        Ok(target) => target,
        Err(HttpPathError::Invalid) => {
            return respond_text(stream, request.method, 400, &[], "Bad request\n");
        }
        Err(HttpPathError::NotFound) => {
            return respond_text(stream, request.method, 404, &[], "Not found\n");
        }
        Err(HttpPathError::Forbidden) => {
            return respond_text(stream, request.method, 403, &[], "Forbidden\n");
        }
        Err(HttpPathError::Io(_)) => {
            return respond_text(stream, request.method, 500, &[], "Internal server error\n");
        }
    };
    match target {
        Target::File(file) => serve_file(stream, ctx, request, &file),
        Target::Directory(directory) => serve_directory(stream, ctx, request, &directory, &decoded),
    }
}

fn serve_directory(
    stream: &mut SessionSocket,
    ctx: &SessionContext,
    request: &Request,
    directory: &std::path::Path,
    decoded: &str,
) -> (u16, u64) {
    // A directory is addressed with a trailing slash so relative links in an
    // index page resolve under it.
    if !decoded.ends_with('/') {
        let location = format!("{}/", path::encode_path(decoded));
        return respond_text(
            stream,
            request.method,
            301,
            &[("Location", location)],
            "Moved permanently\n",
        );
    }
    for index in HTTP_INDEX_FILES {
        let candidate = if decoded == "/" {
            format!("/{index}")
        } else {
            format!("{decoded}{index}")
        };
        if let Ok(Target::File(file)) = path::resolve(&ctx.root, &candidate) {
            return serve_file(stream, ctx, request, &file);
        }
    }
    if !ctx.config.directory_listing {
        return respond_text(
            stream,
            request.method,
            403,
            &[],
            "Directory listing is disabled\n",
        );
    }
    let html = match listing::render(directory, decoded) {
        Ok(html) => html,
        Err(_) => {
            return respond_text(stream, request.method, 500, &[], "Internal server error\n");
        }
    };
    respond_bytes(
        stream,
        request.method,
        200,
        &[("Content-Type", "text/html; charset=utf-8".to_string())],
        html.as_bytes(),
    )
}

fn serve_file(
    stream: &mut SessionSocket,
    ctx: &SessionContext,
    request: &Request,
    file_path: &std::path::Path,
) -> (u16, u64) {
    let mut file = match File::open(file_path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            return respond_text(stream, request.method, 403, &[], "Forbidden\n");
        }
        Err(_) => return respond_text(stream, request.method, 404, &[], "Not found\n"),
    };
    let metadata = match file.metadata() {
        Ok(metadata) if metadata.is_file() => metadata,
        _ => return respond_text(stream, request.method, 500, &[], "Cannot read file\n"),
    };
    let len = metadata.len();
    let modified = metadata.modified().ok();
    let last_modified = modified.map(date::format);
    let mut headers = vec![("Accept-Ranges", "bytes".to_string())];
    // A strong validator must identify the actual bytes sent. Larger files
    // stream directly and have no strong validator, even if mtime is known.
    let mut snapshot = Vec::new();
    let etag = if len <= SNAPSHOT_LIMIT {
        snapshot.resize(len as usize, 0);
        if file.read_exact(&mut snapshot).is_err() {
            return respond_text(stream, request.method, 500, &[], "Cannot read file\n");
        }
        let tag = format!("\"{}\"", URL_SAFE_NO_PAD.encode(Sha256::digest(&snapshot)));
        headers.push(("ETag", tag.clone()));
        Some(tag)
    } else {
        None
    };
    if let Some(last_modified) = &last_modified {
        headers.push(("Last-Modified", last_modified.clone()));
    }

    // Conditional requests are checked before Range, so a validated cache hit
    // never turns into a partial response.
    let not_modified = match request.header("if-none-match") {
        Some(inm) => inm.trim() == "*" || etag.as_ref().is_some_and(|tag| etag_matches(inm, tag)),
        None => request
            .header("if-modified-since")
            .and_then(date::parse)
            .zip(modified)
            .is_some_and(|(since, time)| seconds(time) <= seconds(since)),
    };
    if not_modified {
        let _ = write_headers(stream, 304, None, &headers);
        return (304, 0);
    }

    // A filesystem timestamp alone cannot prove that bytes have not changed
    // within the same second. Only an exact strong entity tag permits resuming.
    let can_resume = request
        .header("if-range")
        .is_none_or(|value| etag.as_deref() == Some(value.trim()));
    let (status, start, end, content_length) = match request.header("range").filter(|_| can_resume)
    {
        Some(value) if request.method == Method::Get => {
            match range::parse(value).and_then(|spec| range::resolve(spec, len)) {
                Ok((start, end)) => (206, start, end, end - start + 1),
                Err(_) => {
                    headers.push(("Content-Range", format!("bytes */{len}")));
                    return respond_text(
                        stream,
                        request.method,
                        416,
                        &headers,
                        "Range not satisfiable\n",
                    );
                }
            }
        }
        // HEAD ignores Range and reports the full representation length.
        _ => (200, 0, len.saturating_sub(1), len),
    };
    if status == 206 {
        headers.push(("Content-Range", format!("bytes {start}-{end}/{len}")));
    }
    headers.push(("Content-Type", mime::content_type(file_path).to_string()));

    if etag.is_none() && start > 0 && file.seek(SeekFrom::Start(start)).is_err() {
        return respond_text(stream, request.method, 500, &[], "Cannot seek file\n");
    }
    if etag.is_some() {
        let part = &snapshot[start as usize..(start + content_length) as usize];
        return respond_bytes(stream, request.method, status, &headers, part);
    }
    if write_headers(stream, status, Some(content_length), &headers).is_err()
        || request.method == Method::Head
    {
        return (status, 0);
    }
    let mut buffer = vec![0u8; IO_CHUNK];
    let mut remaining = content_length;
    let mut sent = 0u64;
    while remaining > 0 {
        if ctx.stop.load(Ordering::Relaxed) {
            break;
        }
        let want = usize::try_from(remaining.min(IO_CHUNK as u64)).unwrap_or(IO_CHUNK);
        let read = match file.read(&mut buffer[..want]) {
            Ok(0) => break,
            Ok(read) => read,
            Err(_) => break,
        };
        if stream.write_all(&buffer[..read]).is_err() {
            break;
        }
        remaining -= read as u64;
        sent += read as u64;
    }
    (status, sent)
}

fn respond_text(
    stream: &mut SessionSocket,
    method: Method,
    status: u16,
    headers: &[(&str, String)],
    text: &str,
) -> (u16, u64) {
    let mut headers = headers.to_vec();
    headers.push(("Content-Type", "text/plain; charset=utf-8".to_string()));
    respond_bytes(stream, method, status, &headers, text.as_bytes())
}

fn respond_bytes(
    stream: &mut SessionSocket,
    method: Method,
    status: u16,
    headers: &[(&str, String)],
    body: &[u8],
) -> (u16, u64) {
    if write_headers(stream, status, Some(body.len() as u64), headers).is_err() {
        return (status, 0);
    }
    if method != Method::Get || body.is_empty() {
        return (status, 0);
    }
    match stream.write_all(body) {
        Ok(()) => (status, body.len() as u64),
        Err(_) => (status, 0),
    }
}

fn write_headers(
    stream: &mut SessionSocket,
    status: u16,
    content_length: Option<u64>,
    headers: &[(&str, String)],
) -> io::Result<()> {
    let mut head = format!("HTTP/1.1 {status} {}\r\n", status_text(status));
    head.push_str("Date: ");
    head.push_str(&date::format(SystemTime::now()));
    head.push_str("\r\nServer: NyaTerm\r\n");
    if let Some(length) = content_length {
        head.push_str(&format!("Content-Length: {length}\r\n"));
    }
    for (name, value) in headers {
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    head.push_str("Connection: close\r\n\r\n");
    stream.write_all(head.as_bytes())
}

fn status_text(status: u16) -> &'static str {
    match status {
        200 => "OK",
        206 => "Partial Content",
        301 => "Moved Permanently",
        304 => "Not Modified",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        416 => "Range Not Satisfiable",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        505 => "HTTP Version Not Supported",
        _ => "Internal Server Error",
    }
}

fn seconds(time: SystemTime) -> u64 {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

/// Match an `If-None-Match` list. `*` matches any current representation.
fn etag_matches(header: &str, etag: &str) -> bool {
    header.split(',').any(|candidate| {
        let candidate = candidate.trim();
        candidate == "*" || candidate.strip_prefix("W/").unwrap_or(candidate) == etag
    })
}

/// Read one complete request head, rechecking the stop flag and the idle
/// deadline between reads so a silent client cannot outlive its timeout.
fn read_head(
    stream: &mut TcpStream,
    stop: &AtomicBool,
    idle_timeout: Duration,
) -> Result<Vec<u8>, HeadFailure> {
    let deadline = Instant::now() + idle_timeout;
    let mut buffer = Vec::new();
    loop {
        if buffer.len() > MAX_HEADER_BYTES {
            return Err(HeadFailure::HeadTooLarge);
        }
        if let Some(end) = head_end(&buffer) {
            buffer.truncate(end);
            return Ok(buffer);
        }
        if stop.load(Ordering::Relaxed) {
            return Err(HeadFailure::Stopped);
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(HeadFailure::Idle);
        }
        stream
            .set_read_timeout(Some(remaining.min(POLL)))
            .map_err(|_| HeadFailure::Io)?;
        let mut chunk = [0u8; 2048];
        match stream.read(&mut chunk) {
            Ok(0) => {
                return if buffer.is_empty() {
                    Err(HeadFailure::Disconnected)
                } else {
                    Err(HeadFailure::Incomplete)
                };
            }
            Ok(read) => buffer.extend_from_slice(&chunk[..read]),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return Err(HeadFailure::Io),
        }
    }
}

/// Index just before the blank line that ends the request head.
fn head_end(buffer: &[u8]) -> Option<usize> {
    if let Some(position) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
        return Some(position);
    }
    buffer.windows(2).position(|window| window == b"\n\n")
}

/// The path as shown in the request log: no query string, no control bytes and
/// bounded in length.
fn log_path(target: &str) -> String {
    let path = path::decode(target).unwrap_or_else(|_| target.to_string());
    let mut cleaned = String::new();
    for character in path.chars() {
        if cleaned.len() >= MAX_LOG_PATH {
            break;
        }
        cleaned.push(if character.is_control() {
            '?'
        } else {
            character
        });
    }
    cleaned
}

#[cfg(test)]
mod tests {
    use super::{etag_matches, head_end, log_path};

    #[test]
    fn the_head_ends_before_its_blank_line() {
        assert_eq!(head_end(b"GET / HTTP/1.1\r\nHost: a\r\n\r\n"), Some(23));
        assert_eq!(head_end(b"GET / HTTP/1.1\n\n"), Some(14));
        assert_eq!(head_end(b"GET / HTTP/1.1\r\n"), None);
    }

    #[test]
    fn etags_match_exactly_lists_wildcards_and_weak_forms() {
        assert!(etag_matches("*", "\"a\""));
        assert!(etag_matches("\"a\", \"b\"", "\"b\""));
        assert!(etag_matches("W/\"a\"", "\"a\""));
        assert!(!etag_matches("\"c\"", "\"b\""));
    }

    #[test]
    fn logged_paths_drop_the_query_and_bound_control_bytes() {
        assert_eq!(log_path("/a/b"), "/a/b");
        assert_eq!(log_path("/a%20b"), "/a b");
        assert!(log_path("/a\nb").contains('?'));
        let long = format!("/{}", "x".repeat(2000));
        assert!(log_path(&long).len() <= 512);
    }
}
