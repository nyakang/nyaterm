//! Filesystem directory reports shared by terminal parsing and transport filters.

/// Reserve eight bytes for the OSC introducer, command and ST terminator.
pub const MAX_DIRECTORY_PAYLOAD: usize = 64 * 1024 - 8;

/// Parse OSC 9;9 native paths without URI decoding or filesystem access.
pub fn parse_windows_directory(payload: &[u8]) -> Option<String> {
    if payload.len() > MAX_DIRECTORY_PAYLOAD {
        return None;
    }
    let value = std::str::from_utf8(payload).ok()?;
    let value = value
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(value);
    if value.chars().any(char::is_control) || value.contains('"') {
        return None;
    }
    let bytes = value.as_bytes();
    let drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'/' | b'\\');
    let unc = value.strip_prefix(r"\\").is_some_and(|rest| {
        let mut parts = rest.split(['\\', '/']);
        let server = parts.next().unwrap_or_default();
        let share = parts.next().unwrap_or_default();
        !server.is_empty() && !matches!(server, "." | "?") && !share.is_empty()
    });
    (drive || unc).then(|| value.to_string())
}

#[cfg(test)]
mod tests;
