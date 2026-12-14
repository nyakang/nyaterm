//! Generated directory listing HTML.
//!
//! Pure formatting: the session supplies the directory and the URL path it is
//! served under. Names are HTML-escaped for display and percent-encoded for
//! links, so a file name can never inject markup or break out of its href.

use std::fs;
use std::io;
use std::path::Path;

use nyaterm_core::assets::{AssetDisplayLabels, format_bytes as core_format_bytes};
use time::{OffsetDateTime, UtcOffset};

use super::path::encode_segment;

/// Leading marker shared by every row. A fixed-width icon column keeps the
/// name column aligned, while shape and color separate folders from files.
const FOLDER_ICON: &str = "<svg class=\"icon dir\" viewBox=\"0 0 16 16\" aria-hidden=\"true\"><path fill=\"currentColor\" d=\"M1.5 3.5h4.2l1.3 1.5h7.5v8h-13z\"/></svg>";
const FILE_ICON: &str = "<svg class=\"icon file\" viewBox=\"0 0 16 16\" aria-hidden=\"true\"><path fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.2\" d=\"M4 1.8h5l3 3v9.4H4z\"/><path fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.2\" d=\"M9 1.8v3h3\"/></svg>";
const PARENT_ICON: &str = "<svg class=\"icon up\" viewBox=\"0 0 16 16\" aria-hidden=\"true\"><path fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.4\" d=\"M8 12.5V4M4.2 7.5 8 3.5l3.8 4\"/></svg>";

struct Entry {
    name: String,
    is_dir: bool,
    len: u64,
    modified: Option<std::time::SystemTime>,
}

/// Render a listing for `directory`, addressed as `url_path` (always starting
/// and ending with `/`).
pub(crate) fn render(directory: &Path, url_path: &str) -> io::Result<String> {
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

    let title = format!("Index of {}", escape(url_path));
    let mut html = String::new();
    html.push_str("<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\">");
    html.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">");
    html.push_str("<title>");
    html.push_str(&title);
    html.push_str("</title><style>");
    html.push_str("body{font-family:system-ui,sans-serif;margin:1.5rem;color:#111827}");
    html.push_str("h1{font-size:1.1rem;margin:0 0 .8rem}");
    // Fixed layout plus an ellipsis on the name keeps the columns aligned and
    // prevents long names from collapsing the row in a narrow window.
    html.push_str("table{width:100%;border-collapse:collapse;table-layout:fixed}");
    html.push_str("th,td{padding:.3rem .4rem;text-align:left;vertical-align:middle}");
    html.push_str(
        "th{font-size:.75rem;font-weight:600;color:#6b7280;border-bottom:1px solid #d1d5db}",
    );
    html.push_str("td{border-bottom:1px solid #f3f4f6}");
    html.push_str("th.icon-cell,td.icon-cell{width:1.6rem;padding-right:0;text-align:center}");
    html.push_str(".icon{display:block;width:16px;height:16px;margin:0 auto}");
    html.push_str(".icon.dir{color:#d97706}.icon.file{color:#64748b}.icon.up{color:#2563eb}");
    html.push_str("td.name{overflow:hidden}");
    html.push_str("td.name a{display:block;max-width:100%;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;color:#1d4ed8;text-decoration:none}");
    html.push_str("td.name a:hover{text-decoration:underline}");
    html.push_str("th.size,td.size{width:6rem;text-align:right;white-space:nowrap}");
    html.push_str("td.size{color:#4b5563;font-variant-numeric:tabular-nums}");
    html.push_str("th.time,td.time{width:10rem;white-space:nowrap}");
    html.push_str("td.time{color:#6b7280}");
    html.push_str("@media(max-width:520px){th.time,td.time{display:none}}");
    html.push_str("</style></head><body><h1>");
    html.push_str(&title);
    html.push_str("</h1><table><thead><tr>");
    html.push_str("<th class=\"icon-cell\"></th><th>Name</th>");
    html.push_str("<th class=\"size\">Size</th><th class=\"time\">Modified</th>");
    html.push_str("</tr></thead><tbody>\n");
    if url_path != "/" {
        html.push_str("<tr><td class=\"icon-cell\">");
        html.push_str(PARENT_ICON);
        html.push_str("</td><td class=\"name\"><a href=\"../\">../</a></td>");
        html.push_str("<td class=\"size\">-</td><td class=\"time\"></td></tr>\n");
    }
    for entry in &entries {
        let display = escape(&entry.name);
        let mut href = encode_segment(&entry.name);
        let size = if entry.is_dir {
            href.push('/');
            "-".to_string()
        } else {
            format_bytes(entry.len)
        };
        html.push_str("<tr><td class=\"icon-cell\">");
        html.push_str(if entry.is_dir { FOLDER_ICON } else { FILE_ICON });
        html.push_str("</td><td class=\"name\"><a href=\"");
        html.push_str(&href);
        html.push_str("\">");
        html.push_str(&display);
        if entry.is_dir {
            html.push('/');
        }
        html.push_str("</a></td><td class=\"size\">");
        html.push_str(&size);
        html.push_str("</td><td class=\"time\">");
        html.push_str(&modified(entry.modified));
        html.push_str("</td></tr>\n");
    }
    html.push_str("</tbody></table></body></html>\n");
    Ok(html)
}

/// Thin wrapper around the shared core formatter so callers can keep the
/// plain `u64 -> String` shape the transport layer uses.
fn format_bytes(bytes: u64) -> String {
    core_format_bytes(Some(bytes), &AssetDisplayLabels::default())
}

/// Modified time rendered in the same local-wall-clock style used elsewhere in
/// the application: HH:MM for files touched today, MM-DD HH:MM for anything
/// earlier this year, and YYYY-MM-DD HH:MM otherwise. A missing timestamp is
/// shown as an empty cell.
fn modified(time: Option<std::time::SystemTime>) -> String {
    let Some(time) = time else {
        return String::new();
    };
    let offset = UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC);
    let time = OffsetDateTime::from(time).to_offset(offset);
    let now = OffsetDateTime::now_utc().to_offset(offset);
    let date = time.date();
    let today = now.date();
    let clock = format!("{:02}:{:02}", time.hour(), time.minute());
    if date == today {
        clock
    } else if date.year() == today.year() {
        format!("{:02}-{:02} {clock}", u8::from(date.month()), date.day())
    } else {
        format!(
            "{:04}-{:02}-{:02} {clock}",
            date.year(),
            u8::from(date.month()),
            date.day()
        )
    }
}

fn escape(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            other => escaped.push(other),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use std::fs;

    use time::{OffsetDateTime, UtcOffset};

    use super::{modified, render};

    #[test]
    fn listings_link_children_and_escape_hostile_names() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("docs")).unwrap();
        fs::write(dir.path().join("a b.txt"), b"x").unwrap();
        // `&` is legal on every supported filesystem, unlike `<` and `>`.
        fs::write(dir.path().join("a&b.txt"), b"x").unwrap();
        let html = render(dir.path(), "/share/").unwrap();
        assert!(html.contains("Index of /share/"));
        assert!(html.contains("<a href=\"docs/\">docs/</a>"));
        assert!(html.contains("<a href=\"a%20b.txt\">a b.txt</a>"));
        assert!(html.contains("<a href=\"a%26b.txt\">a&amp;b.txt</a>"));
        assert!(html.contains("<a href=\"../\">../</a>"));
    }

    #[test]
    fn every_row_starts_with_the_same_fixed_width_icon_column() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("docs")).unwrap();
        fs::write(dir.path().join("note.txt"), b"x").unwrap();
        let html = render(dir.path(), "/share/").unwrap();
        assert!(html.contains("table-layout:fixed"));
        assert!(html.contains("<thead>"));
        assert!(html.contains("th.icon-cell,td.icon-cell{width:1.6rem"));
        assert!(html.contains("td.name{overflow:hidden}"));
        // The parent, the directory and the file all lead with the same cell.
        assert_eq!(html.matches("<td class=\"icon-cell\">").count(), 3);
        assert!(html.contains("class=\"icon up\""));
        assert!(html.contains("class=\"icon dir\""));
        assert!(html.contains("class=\"icon file\""));
        // Directory rows keep their trailing slash after the icon.
        assert!(html.contains("\">docs/</a>"));
        assert!(html.contains("\">note.txt</a>"));
    }

    #[test]
    fn the_root_listing_has_no_parent_link() {
        let dir = tempfile::tempdir().unwrap();
        let html = render(dir.path(), "/").unwrap();
        assert!(!html.contains("href=\"../\""));
    }

    #[test]
    fn file_sizes_use_the_apps_iec_format() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("tiny.txt"), b"hi").unwrap();
        fs::write(dir.path().join("kib.txt"), vec![0u8; 1536]).unwrap();
        fs::write(dir.path().join("mib.bin"), vec![0u8; 1024 * 1024 + 1]).unwrap();
        let html = render(dir.path(), "/").unwrap();
        assert!(html.contains(">2 B<"));
        assert!(html.contains(">1.5 KiB<"));
        assert!(html.contains(">1.0 MiB<"));
    }

    #[test]
    fn modified_time_renders_today_year_and_older_in_local_wall_clock() {
        let today = OffsetDateTime::now_utc().to_offset(UtcOffset::UTC);
        let today_rendered = modified(Some(today.into()));
        assert_eq!(today_rendered.len(), 5, "HH:MM branch");
        assert_eq!(&today_rendered[2..3], ":");

        let older = today.replace_year(today.year() - 1).unwrap();
        let rendered = modified(Some(older.into()));
        assert_eq!(rendered.len(), 16, "YYYY-MM-DD HH:MM branch");
        assert!(rendered.starts_with(&older.year().to_string()));
    }
}
