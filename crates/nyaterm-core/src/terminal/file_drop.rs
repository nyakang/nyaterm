//! Terminal external file-drop helpers (Tauri `terminalFileDrop.ts` parity).

use crate::completion::types::ShellDialect;

/// Format a single paste without letting a filename send terminal controls.
pub fn format_pasted_paths<'a>(
    paths: impl Iterator<Item = &'a str>,
    dialect: ShellDialect,
    local: bool,
) -> Option<String> {
    let mut quoted = Vec::new();
    for path in paths {
        if path.is_empty() || path.chars().any(char::is_control) {
            return None;
        }
        let arg = match dialect {
            ShellDialect::Cmd => {
                if path.contains(['"', '%', '!']) {
                    return None;
                }
                format!("\"{path}\"")
            }
            ShellDialect::PowerShell => format!("'{}'", path.replace('\'', "''")),
            ShellDialect::Fish => format!("'{}'", path.replace('\\', "\\\\").replace('\'', "\\'")),
            ShellDialect::Unknown if local && cfg!(windows) => quote_local_path(path),
            _ if local
                && path
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b)) =>
            {
                path.to_owned()
            }
            _ => format!("'{}'", path.replace('\'', "'\\''")),
        };
        quoted.push(arg);
    }
    (!quoted.is_empty()).then(|| quoted.join(" "))
}

/// Quote a local filesystem path for shell insertion.
pub fn quote_local_path(path: &str) -> String {
    if !path
        .chars()
        .any(|ch| matches!(ch, ' ' | '\t' | '\'' | '"' | '\\'))
    {
        return path.to_string();
    }
    if path.contains('\\') {
        return format!("\"{}\"", path.replace('"', "\\\""));
    }
    // POSIX single-quote escaping: close, escaped quote, reopen.
    format!("'{}'", path.replace('\'', "'\\''"))
}

/// Join quoted local paths with spaces for Local session drop paste.
pub fn format_local_terminal_drop_input(paths: &[String]) -> String {
    paths
        .iter()
        .map(|path| quote_local_path(path))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Overlay copy for terminal file-drop, matching Tauri session-type hints.
pub fn terminal_drop_overlay_copy(session_kind: &str) -> (&'static str, &'static str) {
    match session_kind {
        "Local" | "local" | "LocalPty" => (
            "Drop to insert file or folder paths",
            "File and folder paths will be inserted into the command line",
        ),
        _ => ("Drop files to upload", "Files only, uploaded via ZMODEM"),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ShellDialect, format_local_terminal_drop_input, format_pasted_paths, quote_local_path,
        terminal_drop_overlay_copy,
    };

    #[test]
    fn paths_preserve_order_and_reject_terminal_controls() {
        let paths = ["/目录/a b", "/it's $(x).png"];
        assert_eq!(
            format_pasted_paths(paths.into_iter(), ShellDialect::Bash, false).unwrap(),
            r"'/目录/a b' '/it'\''s $(x).png'"
        );
        for local in [true, false] {
            for invalid in ["/a\rb", "/a\nb", "/a\x1bb"] {
                assert!(
                    format_pasted_paths(["/ok", invalid].into_iter(), ShellDialect::Bash, local)
                        .is_none()
                );
            }
        }
        #[cfg(unix)]
        assert_eq!(
            format_pasted_paths(["/a;echo", "/dir"].into_iter(), ShellDialect::Bash, true).unwrap(),
            "'/a;echo' /dir"
        );
    }

    #[test]
    fn paste_respects_the_target_shell() {
        let path = r"C:\it's $file";
        assert_eq!(
            format_pasted_paths([path].into_iter(), ShellDialect::PowerShell, true).unwrap(),
            r"'C:\it''s $file'"
        );
        assert_eq!(
            format_pasted_paths([path].into_iter(), ShellDialect::Cmd, true).unwrap(),
            format!("\"{path}\"")
        );
        assert!(format_pasted_paths(["%NAME%"].into_iter(), ShellDialect::Cmd, true).is_none());
    }

    #[test]
    fn local_directory_paths_use_the_same_quoting_as_files_without_metadata() {
        assert_eq!(
            format_local_terminal_drop_input(&["/tmp/目录 with space/".into(), "/tmp/file".into()]),
            "'/tmp/目录 with space/' /tmp/file"
        );
    }

    #[test]
    fn quotes_paths_with_spaces() {
        assert_eq!(quote_local_path("/tmp/a b"), "'/tmp/a b'");
        assert_eq!(quote_local_path(r"C:\dir\file"), r#""C:\dir\file""#);
        assert_eq!(
            format_local_terminal_drop_input(&["/tmp/plain".into(), "/tmp/has space".into()]),
            "/tmp/plain '/tmp/has space'"
        );
    }

    #[test]
    fn overlay_copy_by_kind() {
        let (title, hint) = terminal_drop_overlay_copy("Local");
        assert!(title.contains("insert"));
        assert!(hint.contains("command line"));
        let (title, hint) = terminal_drop_overlay_copy("SSH");
        assert!(title.contains("upload"));
        assert!(hint.contains("ZMODEM"));
    }
}
