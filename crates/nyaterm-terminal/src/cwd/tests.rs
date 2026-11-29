use super::{MAX_DIRECTORY_PAYLOAD, parse_windows_directory};

#[test]
fn native_reports_preserve_literal_paths_and_require_absolute_filesystem_paths() {
    for path in [
        r"C:\",
        r"D:\中文 空格;100%\!literal! ",
        r"D:/O'Brien",
        r"\\server\share\folder",
        r"\\server\share",
    ] {
        assert_eq!(
            parse_windows_directory(path.as_bytes()).as_deref(),
            Some(path)
        );
        assert_eq!(
            parse_windows_directory(format!("\"{path}\"").as_bytes()).as_deref(),
            Some(path)
        );
    }
    for path in [
        "",
        "relative",
        "C:relative",
        "/root",
        r"\\server",
        r"\\\share",
        r"\\.\pipe\name",
        r"\\?\device",
        "C:\\x\ny",
        "C:\\x\0",
        "C:\\x\u{7f}",
        "\"C:\\x",
    ] {
        assert!(parse_windows_directory(path.as_bytes()).is_none());
    }
    assert!(parse_windows_directory(b"C:\\\xff").is_none());
    assert!(
        parse_windows_directory(format!("C:\\{}", "a".repeat(MAX_DIRECTORY_PAYLOAD)).as_bytes())
            .is_none()
    );
}
