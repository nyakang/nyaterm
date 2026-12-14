//! HTTP/1.x request-line and header parsing.
//!
//! Parsing is pure: the session owns the socket and decides what a request
//! means, never how it is spelled. Only origin-form and absolute-form targets
//! are accepted; a target that is not a path is rejected before any filesystem
//! work happens.

/// Longest accepted request head, including the terminating blank line.
pub(crate) const MAX_HEADER_BYTES: usize = 16 * 1024;
/// Longest accepted request target before percent-decoding.
pub(crate) const MAX_TARGET_BYTES: usize = 4096;
/// Upper bound on parsed header fields, to keep one client from pinning memory.
const MAX_HEADER_FIELDS: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Method {
    Get,
    Head,
    /// Any other verb is refused with 405, but is still parsed so the request
    /// can be logged and answered with an `Allow` header.
    Other,
}

#[derive(Debug)]
pub(crate) struct Request {
    pub method: Method,
    pub raw_method: String,
    /// Origin-form target without its query string and without percent-decoding.
    pub target: String,
    headers: Vec<(String, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RequestError {
    /// The request line or a header field is not well formed.
    Malformed,
    /// The request target is missing or not a path.
    BadTarget,
    /// Only HTTP/1.0 and HTTP/1.1 are understood.
    UnsupportedVersion,
    /// One header field outgrew [`MAX_HEADER_FIELDS`].
    TooManyHeaders,
}

/// Parse a request head whose terminating blank line has already been removed.
pub(crate) fn parse(head: &[u8]) -> Result<Request, RequestError> {
    let text = std::str::from_utf8(head).map_err(|_| RequestError::Malformed)?;
    let mut lines = text
        .split("\r\n")
        .flat_map(|line| line.split('\n'))
        .filter(|line| !line.is_empty());
    let request_line = lines.next().ok_or(RequestError::Malformed)?;
    let mut parts = request_line.split_whitespace();
    let raw_method = parts.next().ok_or(RequestError::Malformed)?;
    let raw_target = parts.next().ok_or(RequestError::Malformed)?;
    let version = parts.next().ok_or(RequestError::Malformed)?;
    if parts.next().is_some() {
        return Err(RequestError::Malformed);
    }
    if raw_target.len() > MAX_TARGET_BYTES {
        return Err(RequestError::BadTarget);
    }
    if version != "HTTP/1.1" && version != "HTTP/1.0" {
        return Err(RequestError::UnsupportedVersion);
    }
    let method = match raw_method {
        "GET" => Method::Get,
        "HEAD" => Method::Head,
        _ => Method::Other,
    };
    let target = origin_target(raw_target)?;
    let mut headers = Vec::new();
    for line in lines {
        if headers.len() >= MAX_HEADER_FIELDS {
            return Err(RequestError::TooManyHeaders);
        }
        let (name, value) = line.split_once(':').ok_or(RequestError::Malformed)?;
        let name = name.trim();
        if name.is_empty() || name.chars().any(char::is_whitespace) {
            return Err(RequestError::Malformed);
        }
        headers.push((name.to_ascii_lowercase(), value.trim().to_string()));
    }
    Ok(Request {
        method,
        raw_method: raw_method.to_string(),
        target,
        headers,
    })
}

/// Extract the path from an origin-form or absolute-form target, dropping the
/// query string. The fragment is not part of a valid request target and is
/// dropped as well.
fn origin_target(raw: &str) -> Result<String, RequestError> {
    let without_query = raw.split(['?', '#']).next().unwrap_or("");
    let path = for_scheme(without_query, "http://")
        .or_else(|| for_scheme(without_query, "https://"))
        .unwrap_or(without_query);
    if !path.starts_with('/') {
        return Err(RequestError::BadTarget);
    }
    if path.len() > MAX_TARGET_BYTES {
        return Err(RequestError::BadTarget);
    }
    Ok(path.to_string())
}

fn for_scheme<'a>(raw: &'a str, scheme: &str) -> Option<&'a str> {
    let rest = raw.strip_prefix(scheme)?;
    // Absolute-form: http://host/path. A missing path means the root.
    match rest.find('/') {
        Some(index) => Some(&rest[index..]),
        None => Some("/"),
    }
}

impl Request {
    /// Last value for a header. Repeated fields are legal; the last one wins
    /// for the single-value headers this server reads.
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .rev()
            .find(|(field, _)| field.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::{Method, RequestError, parse};

    fn head(text: &str) -> Vec<u8> {
        text.as_bytes().to_vec()
    }

    #[test]
    fn request_line_and_headers_are_parsed_case_insensitively() {
        let request = parse(&head(
            "GET /docs/index.html HTTP/1.1\r\nHost: example\r\nRange: bytes=0-9\r\n",
        ))
        .unwrap();
        assert_eq!(request.method, Method::Get);
        assert_eq!(request.raw_method, "GET");
        assert_eq!(request.target, "/docs/index.html");
        assert_eq!(request.header("host"), Some("example"));
        assert_eq!(request.header("RANGE"), Some("bytes=0-9"));
        assert_eq!(request.header("missing"), None);
    }

    #[test]
    fn head_and_other_methods_are_distinguishable() {
        assert_eq!(
            parse(&head("HEAD / HTTP/1.0")).unwrap().method,
            Method::Head
        );
        assert_eq!(
            parse(&head("DELETE / HTTP/1.1")).unwrap().method,
            Method::Other
        );
        assert_eq!(
            parse(&head("get / HTTP/1.1")).unwrap().method,
            Method::Other
        );
    }

    #[test]
    fn the_query_string_never_reaches_the_target() {
        let request = parse(&head("GET /a/b?token=secret&x=1 HTTP/1.1")).unwrap();
        assert_eq!(request.target, "/a/b");
        assert!(!request.target.contains("secret"));
    }

    #[test]
    fn absolute_form_targets_keep_only_their_path() {
        assert_eq!(
            parse(&head("GET http://example.test/a/b HTTP/1.1"))
                .unwrap()
                .target,
            "/a/b"
        );
        assert_eq!(
            parse(&head("GET http://example.test HTTP/1.1"))
                .unwrap()
                .target,
            "/"
        );
        assert_eq!(
            parse(&head("GET https://example.test/a?q=1 HTTP/1.1"))
                .unwrap()
                .target,
            "/a"
        );
    }

    #[test]
    fn malformed_requests_are_rejected_before_io() {
        assert!(matches!(parse(&head("")), Err(RequestError::Malformed)));
        assert!(matches!(
            parse(&head("GET / HTTP/1.1 extra")),
            Err(RequestError::Malformed)
        ));
        assert!(matches!(
            parse(&head("GET / HTTP/2.0")),
            Err(RequestError::UnsupportedVersion)
        ));
        assert!(matches!(
            parse(&head("GET relative HTTP/1.1")),
            Err(RequestError::BadTarget)
        ));
        assert!(matches!(
            parse(&head("GET / HTTP/1.1\r\nBroken")),
            Err(RequestError::Malformed)
        ));
        assert!(matches!(
            parse(&head("GET / HTTP/1.1\r\nBad Name: value")),
            Err(RequestError::Malformed)
        ));
    }

    #[test]
    fn too_many_header_fields_are_refused() {
        let mut text = String::from("GET / HTTP/1.1\r\n");
        for index in 0..101 {
            text.push_str(&format!("X-{index}: value\r\n"));
        }
        assert!(matches!(
            parse(text.as_bytes()),
            Err(RequestError::TooManyHeaders)
        ));
    }

    #[test]
    fn repeated_fields_keep_the_last_value() {
        let request = parse(&head(
            "GET / HTTP/1.1\r\nIf-None-Match: \"a\"\r\nIf-None-Match: \"b\"\r\n",
        ))
        .unwrap();
        assert_eq!(request.header("if-none-match"), Some("\"b\""));
    }
}
