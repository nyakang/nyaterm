//! Directory listing formatting for `LIST` and `NLST`.
//!
//! Clients parse the traditional `ls -l` columns, so the format is fixed here
//! instead of being built ad hoc in the session. Formatting is pure; the
//! session only supplies the entries it read.

use std::fs;
use std::io;
use std::path::Path;
use std::time::SystemTime;

use time::OffsetDateTime;

pub(crate) struct Entry {
    pub name: String,
    pub is_dir: bool,
    pub len: u64,
    pub modified: Option<SystemTime>,
}

/// Read one directory, sorted by name with directories first so the listing is
/// stable between requests.
pub(crate) fn collect(directory: &Path) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for item in fs::read_dir(directory)? {
        let item = item?;
        let name = item.file_name().to_string_lossy().into_owned();
        let metadata = match item.metadata() {
            Ok(metadata) => metadata,
            Err(_) => continue,
        };
        entries.push(Entry {
            name,
            is_dir: metadata.is_dir(),
            len: metadata.len(),
            modified: metadata.modified().ok(),
        });
    }
    entries.sort_by(|left, right| {
        right
            .is_dir
            .cmp(&left.is_dir)
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
            .then_with(|| left.name.cmp(&right.name))
    });
    Ok(entries)
}

/// `LIST` output: unix columns, one CRLF-terminated line per entry.
pub(crate) fn format_list(entries: &[Entry]) -> String {
    let mut out = String::new();
    for entry in entries {
        out.push_str(mode(entry.is_dir));
        out.push_str(" 1 owner group ");
        out.push_str(&format!("{:>12} ", entry.len));
        out.push_str(&format_modified(entry.modified));
        out.push(' ');
        out.push_str(&entry.name);
        out.push_str("\r\n");
    }
    out
}

/// `NLST` output: names only, one per line.
pub(crate) fn format_names(entries: &[Entry]) -> String {
    let mut out = String::new();
    for entry in entries {
        out.push_str(&entry.name);
        out.push_str("\r\n");
    }
    out
}

fn mode(is_dir: bool) -> &'static str {
    if is_dir { "drwxr-xr-x" } else { "-rw-r--r--" }
}

fn format_modified(modified: Option<SystemTime>) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let Some(modified) = modified else {
        return "Jan  1 00:00".to_string();
    };
    let time = OffsetDateTime::from(modified);
    let month = MONTHS[usize::from(u8::from(time.month())) - 1];
    format!(
        "{month} {:>2} {:02}:{:02}",
        time.day(),
        time.hour(),
        time.minute()
    )
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::SystemTime;

    use super::{Entry, collect, format_list, format_names};

    fn entry(name: &str, is_dir: bool, len: u64) -> Entry {
        Entry {
            name: name.to_string(),
            is_dir,
            len,
            modified: Some(SystemTime::UNIX_EPOCH),
        }
    }

    #[test]
    fn list_lines_carry_the_columns_clients_parse() {
        let listing = format_list(&[entry("docs", true, 0), entry("readme.txt", false, 42)]);
        let lines = listing.split("\r\n").collect::<Vec<_>>();
        assert_eq!(lines.len(), 3);
        assert!(lines[0].starts_with("drwxr-xr-x 1 owner group"));
        assert!(lines[0].ends_with("docs"));
        assert!(lines[1].starts_with("-rw-r--r-- 1 owner group"));
        assert!(lines[1].contains("          42 "));
        assert!(lines[1].ends_with("readme.txt"));
        assert_eq!(lines[2], "");
    }

    #[test]
    fn a_missing_timestamp_still_produces_a_parseable_column() {
        let listing = format_list(&[Entry {
            name: "unknown.bin".into(),
            is_dir: false,
            len: 0,
            modified: None,
        }]);
        assert!(listing.contains("Jan  1 00:00 unknown.bin"));
    }

    #[test]
    fn names_only_listing_has_one_name_per_line() {
        let names = format_names(&[entry("b.txt", false, 1), entry("a.txt", false, 1)]);
        assert_eq!(names, "b.txt\r\na.txt\r\n");
    }

    #[test]
    fn directories_are_listed_before_files_and_sorted_by_name() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("zeta")).unwrap();
        fs::create_dir(dir.path().join("Alpha")).unwrap();
        fs::write(dir.path().join("b.txt"), b"b").unwrap();
        fs::write(dir.path().join("A.txt"), b"a").unwrap();
        let entries = collect(dir.path()).unwrap();
        let names = entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(names, ["Alpha", "zeta", "A.txt", "b.txt"]);
        assert!(entries[0].is_dir);
        assert_eq!(entries[3].len, 1);
    }
}
