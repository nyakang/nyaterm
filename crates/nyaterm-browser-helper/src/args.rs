//! Helper command line.
//!
//! Parsed by hand rather than with a crate: the helper is spawned by the
//! application, never by a shell, and a hand-written parser keeps the accepted
//! surface small enough to test exhaustively — including the case where an
//! unknown argument must be refused instead of silently ignored.

use std::ffi::OsString;
use std::path::PathBuf;

/// Default profile directory when the application does not pass one.
///
/// Derived from `LOCALAPPDATA` rather than a home-directory convention because
/// WebView2 must be able to write it; falling back to the executable's directory
/// is the failure mode that makes a packaged install unable to open a tab.
fn default_user_data_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|value| !value.is_empty())
        .map(|base| PathBuf::from(base).join("NyaTerm").join("browser"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    /// Parent window handle in decimal, `0` to create a top-level window.
    pub parent: u64,
    pub user_data_dir: PathBuf,
    pub label: String,
    pub proxy: Option<String>,
    pub devtools: bool,
    /// Accept a server certificate the platform trust store rejects.
    ///
    /// The application decides this per connection, because an appliance
    /// console with a self-signed certificate is the case that needs it and no
    /// other page should inherit the relaxation.
    pub allow_invalid_certificates: bool,
}

impl Args {
    pub const USAGE: &'static str = "usage: nyaterm-browser-helper --parent-hwnd <handle> \
[--user-data-dir <path>] [--label <text>] [--proxy <url>] [--devtools] \
[--allow-invalid-certificates]";

    pub fn parse<I>(args: I) -> Result<Self, String>
    where
        I: IntoIterator<Item = OsString>,
    {
        let mut parent = None;
        let mut user_data_dir = None;
        let mut label = None;
        let mut proxy = None;
        let mut devtools = false;
        let mut allow_invalid_certificates = false;
        let mut iter = args.into_iter();
        while let Some(argument) = iter.next() {
            let flag = argument.to_string_lossy().to_string();
            match flag.as_str() {
                "--parent-hwnd" => {
                    let value = iter
                        .next()
                        .ok_or_else(|| "--parent-hwnd needs a value".to_string())?;
                    parent = Some(
                        value
                            .to_string_lossy()
                            .parse::<u64>()
                            .map_err(|_| "--parent-hwnd is not a window handle".to_string())?,
                    );
                }
                "--user-data-dir" => {
                    let value = iter
                        .next()
                        .ok_or_else(|| "--user-data-dir needs a value".to_string())?;
                    user_data_dir = Some(PathBuf::from(value));
                }
                "--label" => {
                    let value = iter.next().ok_or_else(|| "--label needs a value".to_string())?;
                    label = Some(value.to_string_lossy().to_string());
                }
                "--proxy" => {
                    let value = iter.next().ok_or_else(|| "--proxy needs a value".to_string())?;
                    proxy = Some(value.to_string_lossy().to_string());
                }
                "--devtools" => devtools = true,
                "--allow-invalid-certificates" => allow_invalid_certificates = true,
                other => return Err(format!("unknown argument `{other}`\n{}", Self::USAGE)),
            }
        }
        let parent = parent.ok_or_else(|| format!("--parent-hwnd is required\n{}", Self::USAGE))?;
        let user_data_dir = match user_data_dir {
            Some(path) => path,
            None => default_user_data_dir()
                .ok_or_else(|| "LOCALAPPDATA is unset; pass --user-data-dir".to_string())?,
        };
        Ok(Self {
            parent,
            user_data_dir,
            label: label.unwrap_or_else(|| "browser".to_string()),
            proxy,
            devtools,
            allow_invalid_certificates,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::PathBuf;

    use super::Args;

    fn parse(arguments: &[&str]) -> Result<Args, String> {
        Args::parse(arguments.iter().map(OsString::from))
    }

    #[test]
    fn a_minimal_command_line_gets_defaults() {
        let args = parse(&["--parent-hwnd", "6421234"]).expect("parse");
        assert_eq!(args.parent, 6_421_234);
        assert_eq!(args.label, "browser");
        assert!(args.proxy.is_none());
        assert!(!args.devtools);
        assert!(!args.allow_invalid_certificates);
        assert!(args.user_data_dir.ends_with("browser"));
    }

    #[test]
    fn every_supported_flag_is_read() {
        let args = parse(&[
            "--parent-hwnd",
            "0",
            "--user-data-dir",
            "C:/tmp/profile",
            "--label",
            "admin panel",
            "--proxy",
            "socks5://127.0.0.1:1080",
            "--devtools",
            "--allow-invalid-certificates",
        ])
        .expect("parse");
        assert_eq!(args.parent, 0);
        assert_eq!(args.user_data_dir, PathBuf::from("C:/tmp/profile"));
        assert_eq!(args.label, "admin panel");
        assert_eq!(args.proxy.as_deref(), Some("socks5://127.0.0.1:1080"));
        assert!(args.devtools);
        assert!(args.allow_invalid_certificates);
    }

    #[test]
    fn a_missing_parent_is_refused_rather_than_guessed() {
        let error = parse(&[]).expect_err("must refuse");
        assert!(error.contains("--parent-hwnd is required"));
    }

    #[test]
    fn an_unknown_flag_is_refused() {
        let error = parse(&["--parent-hwnd", "1", "--engine", "chromium"]).expect_err("must refuse");
        assert!(error.contains("unknown argument `--engine`"));
    }

    #[test]
    fn a_flag_without_its_value_is_refused() {
        let error = parse(&["--parent-hwnd"]).expect_err("must refuse");
        assert!(error.contains("--parent-hwnd needs a value"));
    }
}
