#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectoryShell {
    Posix,
    PowerShell,
    Cmd,
    Nushell,
}

pub fn local_directory_shell(shell_path: Option<&str>, windows: bool) -> Option<DirectoryShell> {
    if !windows {
        return Some(DirectoryShell::Posix);
    }
    let default_shell = std::env::var("COMSPEC").ok();
    let executable = shell_path
        .or(default_shell.as_deref())?
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .trim()
        .split([' ', '"', '\''])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    match executable.as_str() {
        "powershell" | "powershell.exe" | "pwsh" | "pwsh.exe" => Some(DirectoryShell::PowerShell),
        "cmd" | "cmd.exe" => Some(DirectoryShell::Cmd),
        "nu" | "nu.exe" => Some(DirectoryShell::Nushell),
        "bash" | "bash.exe" | "sh" | "sh.exe" | "zsh" | "zsh.exe" | "wsl" | "wsl.exe" => {
            Some(DirectoryShell::Posix)
        }
        _ => None,
    }
}

pub fn valid_terminal_directory_path(path: &str) -> bool {
    !path.trim().is_empty() && !path.chars().any(char::is_control)
}

/// Quote a single literal path argument, including a bare filename. Reject
/// control characters and CMD expansions that quoting cannot make literal.
pub fn quote_path_for_shell(path: &str, shell: DirectoryShell) -> Option<String> {
    if path.is_empty() || path.chars().any(char::is_control) {
        return None;
    }
    match shell {
        DirectoryShell::Posix => Some(format!("'{}'", path.replace('\'', "'\\''"))),
        DirectoryShell::PowerShell => Some(format!("'{}'", path.replace('\'', "''"))),
        DirectoryShell::Nushell => Some(format!(
            "\"{}\"",
            path.replace('\\', "\\\\").replace('"', "\\\"")
        )),
        DirectoryShell::Cmd if !path.contains(['"', '%', '!']) => Some(format!("\"{path}\"")),
        DirectoryShell::Cmd => None,
    }
}

/// Format a literal path argument for interactive insertion. Plain POSIX paths
/// stay editable and eligible for completion; other paths retain shell-specific
/// quoting. Keep automatic directory commands on `quote_path_for_shell`.
pub fn format_path_for_terminal(path: &str, shell: DirectoryShell) -> Option<String> {
    if shell == DirectoryShell::Posix
        && !path.is_empty()
        && path
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_./-".contains(&byte))
    {
        Some(path.to_string())
    } else {
        quote_path_for_shell(path, shell)
    }
}

pub fn build_directory_change_command(
    path: &str,
    shell: DirectoryShell,
    windows_posix: bool,
) -> Option<String> {
    if !valid_terminal_directory_path(path) {
        return None;
    }
    match shell {
        DirectoryShell::PowerShell => Some(format!(
            "Set-Location -LiteralPath {}",
            quote_path_for_shell(path, shell)?
        )),
        // CMD cannot use UNC paths as its current directory. Do not silently
        // substitute pushd: it allocates a drive and changes the directory stack.
        DirectoryShell::Cmd if path.starts_with(r"\\") || path.starts_with("//") => None,
        DirectoryShell::Cmd => Some(format!("cd /d {}", quote_path_for_shell(path, shell)?)),
        DirectoryShell::Nushell => Some(format!("cd {}", quote_path_for_shell(path, shell)?)),
        DirectoryShell::Posix => {
            let path = if windows_posix {
                let bytes = path.as_bytes();
                if bytes.len() >= 3
                    && bytes[0].is_ascii_alphabetic()
                    && bytes[1] == b':'
                    && matches!(bytes[2], b'/' | b'\\')
                {
                    format!("/{}{}", (bytes[0] as char).to_ascii_lowercase(), &path[2..])
                        .replace('\\', "/")
                } else {
                    path.replace('\\', "/")
                }
            } else {
                path.to_string()
            };
            Some(format!("cd {}", quote_path_for_shell(&path, shell)?))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DirectoryShell, build_directory_change_command, format_path_for_terminal,
        local_directory_shell, quote_path_for_shell, valid_terminal_directory_path,
    };

    #[test]
    fn interactive_posix_paths_allow_continued_editing_and_completion() {
        for path in [
            "/home/Asahey",
            "/",
            "./notes",
            "../notes/",
            "report-1_2.txt",
        ] {
            assert_eq!(
                format_path_for_terminal(path, DirectoryShell::Posix).as_deref(),
                Some(path)
            );
        }
        assert_eq!(
            build_directory_change_command("/home/Asahey", DirectoryShell::Posix, false),
            Some("cd '/home/Asahey'".into())
        );
    }

    #[test]
    fn interactive_paths_preserve_literal_quoting_and_reject_controls() {
        for path in [
            "/home/My Files",
            "/home/O'Brien",
            "/tmp/$(echo x);&notes",
            "/tmp/`echo x`",
            "/tmp/*?[abc]",
            "/tmp/{a,b}",
            r"/tmp/a\b",
            "~/notes",
            "=notes",
            "#notes",
            "a=b",
            " notes ",
            "/home/中文",
        ] {
            assert_eq!(
                format_path_for_terminal(path, DirectoryShell::Posix),
                quote_path_for_shell(path, DirectoryShell::Posix)
            );
        }
        for shell in [
            DirectoryShell::Posix,
            DirectoryShell::PowerShell,
            DirectoryShell::Cmd,
            DirectoryShell::Nushell,
        ] {
            for path in ["", "x\nexit", "x\rexit", "x\0", "x\u{1b}"] {
                assert!(format_path_for_terminal(path, shell).is_none());
            }
        }
        for shell in [
            DirectoryShell::PowerShell,
            DirectoryShell::Cmd,
            DirectoryShell::Nushell,
        ] {
            for path in [
                "/home/Asahey",
                r"C:\Users\name",
                "a & b",
                "%TEMP%",
                "!TEMP!",
            ] {
                assert_eq!(
                    format_path_for_terminal(path, shell),
                    quote_path_for_shell(path, shell)
                );
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn interactive_posix_paths_round_trip_as_one_literal_argument() {
        use std::process::Command;

        for path in [
            "/home/Asahey",
            "./report-1_2.txt",
            "/home/My Files",
            "/home/O'Brien",
            "/tmp/$(exit 7); & notes",
            "/tmp/`exit 7`",
            "/tmp/*?[abc]{a,b}",
            r"/tmp/a\b",
            "~/notes",
            "a=b",
            " notes ",
            "/home/中文",
        ] {
            let formatted = format_path_for_terminal(path, DirectoryShell::Posix).unwrap();
            let script = format!(
                "expected=$1; set -- {formatted}; test \"$#\" -eq 1 && test \"$1\" = \"$expected\""
            );
            let output = Command::new("sh")
                .args(["-c", &script, "nyaterm-path-test", path])
                .output()
                .unwrap();
            assert!(output.status.success(), "path argument did not round trip");
        }
    }

    #[test]
    fn quotes_directory_paths_for_each_shell() {
        assert_eq!(
            build_directory_change_command("/tmp/O'Brien & sons", DirectoryShell::Posix, false),
            Some("cd '/tmp/O'\\''Brien & sons'".into())
        );
        assert_eq!(
            build_directory_change_command("C:\\Work\\O'Brien", DirectoryShell::PowerShell, false),
            Some("Set-Location -LiteralPath 'C:\\Work\\O''Brien'".into())
        );
        assert_eq!(
            build_directory_change_command("D:\\My Files", DirectoryShell::Cmd, false),
            Some("cd /d \"D:\\My Files\"".into())
        );
        assert_eq!(
            build_directory_change_command("C:\\My Files", DirectoryShell::Posix, true),
            Some("cd '/c/My Files'".into())
        );
        assert_eq!(
            build_directory_change_command(
                r"D:\O'Brien $env.PWD;100%",
                DirectoryShell::Nushell,
                false
            ),
            Some(r#"cd "D:\\O'Brien $env.PWD;100%""#.into())
        );
        assert!(
            build_directory_change_command(r"\\server\share", DirectoryShell::Cmd, false).is_none()
        );
        assert_eq!(
            quote_path_for_shell(r"\\server\share", DirectoryShell::Cmd),
            Some(r#""\\server\share""#.into())
        );
    }

    #[test]
    fn rejects_unsafe_or_unknown_paths_and_shells() {
        assert!(!valid_terminal_directory_path("/tmp/x\nwhoami"));
        assert_eq!(
            build_directory_change_command("/tmp/x\nwhoami", DirectoryShell::Posix, false),
            None
        );
        assert_eq!(
            build_directory_change_command("D:\\%TEMP%", DirectoryShell::Cmd, false),
            None
        );
        assert_eq!(
            build_directory_change_command("D:\\!TEMP!", DirectoryShell::Cmd, false),
            None
        );
        assert_eq!(
            local_directory_shell(Some("nu.exe"), true),
            Some(DirectoryShell::Nushell)
        );
        assert_eq!(
            local_directory_shell(Some("pwsh.exe"), true),
            Some(DirectoryShell::PowerShell)
        );
    }

    #[test]
    fn literal_path_arguments_quote_metacharacters_and_preserve_whitespace() {
        assert_eq!(
            quote_path_for_shell(" O'Brien $(echo x); & \\ ", DirectoryShell::Posix),
            Some("' O'\\''Brien $(echo x); & \\ '".into())
        );
        assert_eq!(
            quote_path_for_shell("O'Brien $env:USERPROFILE", DirectoryShell::PowerShell),
            Some("'O''Brien $env:USERPROFILE'".into())
        );
        assert_eq!(
            quote_path_for_shell("a & b", DirectoryShell::Cmd),
            Some("\"a & b\"".into())
        );
        for shell in [
            DirectoryShell::Posix,
            DirectoryShell::PowerShell,
            DirectoryShell::Cmd,
            DirectoryShell::Nushell,
        ] {
            for path in ["", "x\nexit", "x\rexit", "x\0", "x\u{1b}"] {
                assert!(quote_path_for_shell(path, shell).is_none());
            }
        }
        for path in ["%TEMP%", "!TEMP!", "a\"b"] {
            assert!(quote_path_for_shell(path, DirectoryShell::Cmd).is_none());
        }
        assert_eq!(
            local_directory_shell(Some("wsl.exe"), true),
            Some(DirectoryShell::Posix)
        );
    }
}
