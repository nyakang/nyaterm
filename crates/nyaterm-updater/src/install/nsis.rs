use std::ffi::OsString;
use std::path::Path;

/// NSIS consumes the entire unquoted command line after /D=.
pub(super) fn directory_argument(directory: &Path) -> OsString {
    let mut argument = OsString::from("/D=");
    if let Some(path) = directory.to_str().and_then(ordinary_path) {
        argument.push(path);
    } else {
        argument.push(directory);
    }
    argument
}

fn ordinary_path(path: &str) -> Option<String> {
    let tail = path.strip_prefix(r"\\?\")?;
    let path = if let Some(share) = tail.strip_prefix(r"UNC\") {
        format!(r"\\{share}")
    } else if tail.as_bytes().first()?.is_ascii_alphabetic() && tail[1..].starts_with(r":\") {
        tail.to_owned()
    } else {
        return None;
    };
    // Legacy Win32 paths can lose trailing dots/spaces or exceed MAX_PATH.
    if path.encode_utf16().count() >= 260 || path.split('\\').any(|part| part.ends_with(['.', ' ']))
    {
        return None;
    }
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::directory_argument;
    use std::path::Path;

    #[test]
    fn nsis_receives_an_unquoted_directory_with_spaces() {
        for (directory, expected) in [
            (r"\\?\C:\应用\NyaTerm Preview", r"C:\应用\NyaTerm Preview"),
            (r"\\?\UNC\server\share\NyaTerm", r"\\server\share\NyaTerm"),
            (r"C:\Programs\NyaTerm", r"C:\Programs\NyaTerm"),
            (r"\\server\share\NyaTerm", r"\\server\share\NyaTerm"),
        ] {
            assert_eq!(
                directory_argument(Path::new(directory)),
                std::ffi::OsString::from(format!("/D={expected}"))
            );
        }
    }

    #[test]
    fn nsis_keeps_paths_requiring_verbatim_semantics() {
        let long = format!(r"\\?\C:\{}\NyaTerm", "目录".repeat(126));
        for directory in [
            r"\\?\Volume{abc}\NyaTerm",
            r"\\?\C:\dir.\NyaTerm",
            r"\\?\C:\dir \NyaTerm",
            &long,
        ] {
            assert_eq!(
                directory_argument(Path::new(directory)),
                std::ffi::OsString::from(format!("/D={directory}"))
            );
        }
    }
}
