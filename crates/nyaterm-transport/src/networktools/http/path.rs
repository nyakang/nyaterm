//! Filesystem boundary for the HTTP document root.
//!
//! The URL path is percent-decoded first, split into components, and every
//! component is validated before it is joined under the canonical root. The
//! result is canonicalized again and compared with the root prefix, so neither
//! encoded traversal nor a symbolic link can escape the served directory.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Longest decoded URL path the server accepts.
pub(crate) const MAX_PATH_BYTES: usize = 4096;

#[derive(Debug)]
pub(crate) enum HttpPathError {
    /// The path was not a plain relative path: traversal, a drive prefix, a
    /// backslash, a control byte, or invalid percent encoding.
    Invalid,
    NotFound,
    Forbidden,
    Io(io::Error),
}

impl fmt::Display for HttpPathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid => f.write_str("invalid request path"),
            Self::NotFound => f.write_str("no such file or directory"),
            Self::Forbidden => f.write_str("access denied"),
            Self::Io(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for HttpPathError {}

pub(crate) enum Target {
    File(PathBuf),
    Directory(PathBuf),
}

/// Canonicalize the configured root once when the server starts.
pub(crate) fn canonical_root(root: &Path) -> io::Result<PathBuf> {
    let canonical = fs::canonicalize(root)?;
    if !canonical.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            "HTTP root is not a directory",
        ));
    }
    Ok(canonical)
}

/// Percent-decode a request target path.
pub(crate) fn decode(raw: &str) -> Result<String, HttpPathError> {
    if raw.len() > MAX_PATH_BYTES {
        return Err(HttpPathError::Invalid);
    }
    let bytes = raw.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' => {
                let hex = bytes
                    .get(index + 1..index + 3)
                    .ok_or(HttpPathError::Invalid)?;
                let hex = std::str::from_utf8(hex).map_err(|_| HttpPathError::Invalid)?;
                let byte = u8::from_str_radix(hex, 16).map_err(|_| HttpPathError::Invalid)?;
                decoded.push(byte);
                index += 3;
            }
            byte => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    let decoded = String::from_utf8(decoded).map_err(|_| HttpPathError::Invalid)?;
    if decoded.len() > MAX_PATH_BYTES || decoded.contains('\0') {
        return Err(HttpPathError::Invalid);
    }
    Ok(decoded)
}

/// Resolve a decoded URL path to an entry inside the canonical root.
pub(crate) fn resolve(root: &Path, decoded: &str) -> Result<Target, HttpPathError> {
    if !decoded.starts_with('/') {
        return Err(HttpPathError::Invalid);
    }
    // An empty component means a doubled slash. On Windows that spelling can
    // address a UNC share, so it is refused instead of normalized away.
    if decoded.contains("//") {
        return Err(HttpPathError::Invalid);
    }
    let mut relative = PathBuf::new();
    for component in decoded.split('/').filter(|part| !part.is_empty()) {
        validate_component(component)?;
        relative.push(component);
    }
    let candidate = if relative.as_os_str().is_empty() {
        root.to_path_buf()
    } else {
        root.join(relative)
    };
    let resolved = fs::canonicalize(&candidate).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => HttpPathError::NotFound,
        io::ErrorKind::PermissionDenied => HttpPathError::Forbidden,
        _ => HttpPathError::Io(error),
    })?;
    if !resolved.starts_with(root) {
        return Err(HttpPathError::Invalid);
    }
    if resolved.is_dir() {
        Ok(Target::Directory(resolved))
    } else if resolved.is_file() {
        Ok(Target::File(resolved))
    } else {
        Err(HttpPathError::NotFound)
    }
}

fn validate_component(component: &str) -> Result<(), HttpPathError> {
    if component == "." || component == ".." {
        return Err(HttpPathError::Invalid);
    }
    if component.contains(['\\', ':', '/']) || component.chars().any(char::is_control) {
        return Err(HttpPathError::Invalid);
    }
    Ok(())
}

/// Percent-encode one path segment for a `Location` header or listing link.
pub(crate) fn encode_segment(segment: &str) -> String {
    let mut encoded = String::new();
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

/// Percent-encode a whole decoded path, keeping `/` separators.
pub(crate) fn encode_path(path: &str) -> String {
    let mut encoded = String::new();
    for (index, segment) in path.split('/').enumerate() {
        if index > 0 {
            encoded.push('/');
        }
        encoded.push_str(&encode_segment(segment));
    }
    if encoded.is_empty() {
        "/".to_string()
    } else {
        encoded
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{HttpPathError, Target, decode, encode_path, resolve};

    fn root() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        (dir, root)
    }

    #[test]
    fn percent_decoding_accepts_plain_paths_and_rejects_bad_escapes() {
        assert_eq!(decode("/a%20b/c.txt").unwrap(), "/a b/c.txt");
        assert_eq!(decode("/plain").unwrap(), "/plain");
        assert!(matches!(decode("/bad%2"), Err(HttpPathError::Invalid)));
        assert!(matches!(decode("/bad%ZZ"), Err(HttpPathError::Invalid)));
        assert!(matches!(decode("/bad%00x"), Err(HttpPathError::Invalid)));
    }

    #[test]
    fn traversal_spellings_are_refused_after_decoding() {
        let (_dir, root) = root();
        for raw in [
            "/../secret.txt",
            "/a/../../secret.txt",
            "/%2e%2e/secret.txt",
            "/%2e%2e%2fsecret.txt",
            "/a/%2E%2E/%2E%2E/secret.txt",
            "/..%5csecret.txt",
            "/C:%5cWindows%5cwin.ini",
            "//server/share/file",
            "/a/./b",
        ] {
            let decoded = decode(raw).unwrap_or_else(|_| raw.to_string());
            assert!(
                matches!(resolve(&root, &decoded), Err(HttpPathError::Invalid)),
                "{raw} should be refused"
            );
        }
    }

    #[test]
    fn files_and_directories_resolve_inside_the_root() {
        let (_dir, root) = root();
        fs::create_dir(root.join("docs")).unwrap();
        fs::write(root.join("docs/readme.txt"), b"data").unwrap();
        assert!(matches!(
            resolve(&root, "/docs/readme.txt").unwrap(),
            Target::File(path) if path == root.join("docs/readme.txt")
        ));
        assert!(matches!(
            resolve(&root, "/docs").unwrap(),
            Target::Directory(path) if path == root.join("docs")
        ));
        assert!(matches!(
            resolve(&root, "/").unwrap(),
            Target::Directory(path) if path == root
        ));
        assert!(matches!(
            resolve(&root, "/missing.txt"),
            Err(HttpPathError::NotFound)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_outside_the_root_is_refused() {
        let (_dir, root) = root();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("secret.txt"), b"secret").unwrap();
        std::os::unix::fs::symlink(outside.path(), root.join("link")).unwrap();
        assert!(matches!(
            resolve(&root, "/link/secret.txt"),
            Err(HttpPathError::Invalid)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_inside_the_root_stays_usable() {
        let (_dir, root) = root();
        fs::write(root.join("real.txt"), b"data").unwrap();
        std::os::unix::fs::symlink(root.join("real.txt"), root.join("link.txt")).unwrap();
        assert!(matches!(
            resolve(&root, "/link.txt").unwrap(),
            Target::File(path) if path == root.join("real.txt")
        ));
    }

    #[test]
    fn encoded_paths_round_trip_for_links_and_redirects() {
        assert_eq!(encode_path("/a b/c#d.txt"), "/a%20b/c%23d.txt");
        assert_eq!(encode_path("/"), "/");
        assert_eq!(encode_path(""), "/");
    }
}
