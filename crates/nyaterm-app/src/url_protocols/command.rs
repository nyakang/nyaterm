use std::borrow::Cow;
use std::path::Path;

pub(super) fn command(executable: &Path) -> String {
    format!("\"{}\" \"%1\"", shell_path(&executable.to_string_lossy()))
}

pub(super) fn icon(executable: &Path) -> String {
    format!("\"{}\",0", shell_path(&executable.to_string_lossy()))
}

pub(super) fn owns_command(value: &str, executable: &Path) -> bool {
    let Some((path, arguments)) = value.strip_prefix('"').and_then(|s| s.split_once('"')) else {
        return false;
    };
    // Accept the old verbatim spelling as well, without matching other installs
    // or commands that append options or use a different argument placeholder.
    arguments == " \"%1\"" && shell_path(path) == shell_path(&executable.to_string_lossy())
}

fn shell_path(path: &str) -> Cow<'_, str> {
    let Some(rest) = path.strip_prefix(r"\\?\") else {
        return Cow::Borrowed(path);
    };
    let (tail, unc) = if let Some(tail) = rest.strip_prefix(r"UNC\") {
        (tail, true)
    } else if rest.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && rest.as_bytes().get(1..3) == Some(b":\\")
    {
        (&rest[3..], false)
    } else {
        // Device/volume namespaces have no equivalent ordinary Shell path.
        return Cow::Borrowed(path);
    };
    // Verbatim paths may name files that ordinary Win32 paths cannot represent.
    // Do not change their meaning by trimming dots/spaces or resolving segments.
    if tail.contains(['/', ':'])
        || tail
            .split('\\')
            .any(|component| component.is_empty() || component.ends_with(['.', ' ']))
        || (unc && tail.split('\\').count() < 3)
    {
        return Cow::Borrowed(path);
    }
    if unc {
        Cow::Owned(format!(r"\\{tail}"))
    } else {
        Cow::Borrowed(rest)
    }
}

#[cfg(test)]
mod tests {
    use super::{command, icon, owns_command};
    use std::path::Path;

    #[test]
    fn shell_commands_support_verbatim_drive_and_unc_paths() {
        for (input, expected) in [
            (
                r"C:\Program Files\NyaTerm\NyaTerm.exe",
                r"C:\Program Files\NyaTerm\NyaTerm.exe",
            ),
            (
                r"\\?\C:\Program Files\NyaTerm\NyaTerm.exe",
                r"C:\Program Files\NyaTerm\NyaTerm.exe",
            ),
            (r"\\?\C:\用户\NyaTerm.exe", r"C:\用户\NyaTerm.exe"),
            (r"\\server\share\NyaTerm.exe", r"\\server\share\NyaTerm.exe"),
            (
                r"\\?\UNC\server\share\NyaTerm.exe",
                r"\\server\share\NyaTerm.exe",
            ),
        ] {
            assert_eq!(command(Path::new(input)), format!("\"{expected}\" \"%1\""));
            assert_eq!(icon(Path::new(input)), format!("\"{expected}\",0"));
        }
    }

    #[test]
    fn cleanup_recognizes_legacy_paths_but_preserves_other_handlers() {
        for (normal, legacy) in [
            (r"C:\NyaTerm\NyaTerm.exe", r"\\?\C:\NyaTerm\NyaTerm.exe"),
            (
                r"\\server\share\NyaTerm.exe",
                r"\\?\UNC\server\share\NyaTerm.exe",
            ),
        ] {
            for executable in [normal, legacy] {
                for registered in [normal, legacy] {
                    let value = format!("\"{registered}\" \"%1\"");
                    assert!(owns_command(&value, Path::new(executable)));
                    assert!(!owns_command(
                        &format!("{value} --local"),
                        Path::new(executable)
                    ));
                    assert!(!owns_command(
                        &value.replace("%1", "%*"),
                        Path::new(executable)
                    ));
                }
                assert!(!owns_command(
                    r#""C:\Other\NyaTerm.exe" "%1""#,
                    Path::new(executable),
                ));
            }
        }
    }

    #[test]
    fn verbatim_only_names_and_device_namespaces_are_preserved() {
        for path in [
            r"\\?\Volume{123}\NyaTerm.exe",
            r"\\.\C:\NyaTerm.exe",
            r"\\?\C:\folder.\NyaTerm.exe",
            r"\\?\C:\folder \NyaTerm.exe",
            r"\\?\C:\folder\..\NyaTerm.exe",
            r"\\?\UNC\server\share\folder.\NyaTerm.exe",
        ] {
            assert_eq!(command(Path::new(path)), format!("\"{path}\" \"%1\""));
        }
    }
}
