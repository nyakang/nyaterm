//! Pure browser-connection policy: URL normalization and open-mode resolution.
//!
//! Nothing here starts a webview, spawns a process or calls a platform API. The
//! editor, the open path and the import path all call these functions, so a URL
//! the editor accepts can never be rejected at open time for a different reason,
//! and the decision "embedded or system browser" is testable on every platform.

/// Upper bound for a stored start URL. Longer values are almost always a pasted
/// document rather than an address, and some platforms truncate them silently.
pub const MAX_BROWSER_URL_LEN: usize = 8192;

/// Why a candidate URL cannot be used as a browser connection target.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BrowserUrlError {
    #[error("URL is empty")]
    Empty,
    #[error("URL is longer than {MAX_BROWSER_URL_LEN} bytes")]
    TooLong,
    #[error("URL contains control characters")]
    ControlCharacter,
    #[error("URL contains a backslash; use forward slashes")]
    Backslash,
    #[error("URL is missing a host")]
    MissingHost,
    #[error("scheme `{0}` is not allowed; only http and https are supported")]
    UnsupportedScheme(String),
    #[error("URL embeds credentials; store them as the connection account instead")]
    EmbeddedCredentials,
    #[error("URL has an invalid port")]
    InvalidPort,
}

/// Normalizes a user-entered URL into the form that gets stored and opened.
///
/// The returned string always carries an explicit `http` or `https` scheme, so a
/// later open never has to guess, and every other scheme is rejected here rather
/// than reaching a shell or a browser's URL handler.
pub fn normalize_browser_url(input: &str) -> Result<String, BrowserUrlError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(BrowserUrlError::Empty);
    }
    if trimmed.len() > MAX_BROWSER_URL_LEN {
        return Err(BrowserUrlError::TooLong);
    }
    if trimmed.chars().any(char::is_control) {
        return Err(BrowserUrlError::ControlCharacter);
    }
    // UNC paths and Windows drive paths both contain backslashes; neither is a
    // web address, and letting one through would hand a filesystem path to the
    // browser's URL handler.
    if trimmed.contains('\\') {
        return Err(BrowserUrlError::Backslash);
    }
    // Protocol-relative input has no host of its own to inherit here.
    if trimmed.starts_with("//") {
        return Err(BrowserUrlError::MissingHost);
    }

    let (scheme, rest) = split_scheme(trimmed)?;
    if rest.is_empty() {
        return Err(BrowserUrlError::MissingHost);
    }
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() {
        return Err(BrowserUrlError::MissingHost);
    }
    if authority.contains('@') {
        return Err(BrowserUrlError::EmbeddedCredentials);
    }
    validate_authority(authority)?;
    let normalized = format!("{scheme}://{rest}");
    let parsed = url::Url::parse(&normalized).map_err(|_| BrowserUrlError::MissingHost)?;
    if parsed.host_str().is_none() {
        return Err(BrowserUrlError::MissingHost);
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(BrowserUrlError::EmbeddedCredentials);
    }
    Ok(normalized)
}

/// Splits an input into a supported scheme and the remainder after `://`.
///
/// Inputs without a scheme are assumed to be HTTPS, which is what a user typing
/// `example.com` means. Anything that clearly names another scheme is rejected
/// instead of being coerced into HTTPS, so `javascript:alert(1)` never becomes a
/// navigable address.
fn split_scheme(input: &str) -> Result<(&'static str, &str), BrowserUrlError> {
    if let Some(index) = input.find("://") {
        let scheme = &input[..index];
        if scheme.is_empty() || !is_scheme_token(scheme) {
            return Err(BrowserUrlError::MissingHost);
        }
        return match scheme.to_ascii_lowercase().as_str() {
            "http" => Ok(("http", &input[index + 3..])),
            "https" => Ok(("https", &input[index + 3..])),
            other => Err(BrowserUrlError::UnsupportedScheme(other.to_string())),
        };
    }
    if let Some(index) = input.find(':') {
        let head = &input[..index];
        let port_like = input[index + 1..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit());
        // `example.com:8080` and `localhost:8080` are host:port, not `scheme:`.
        let host_and_port = port_like
            && (head.contains('.') || head.eq_ignore_ascii_case("localhost") || head == "[::1]");
        if is_scheme_token(head) && !host_and_port {
            return Err(BrowserUrlError::UnsupportedScheme(
                head.to_ascii_lowercase(),
            ));
        }
    }
    Ok(("https", input))
}

fn is_scheme_token(value: &str) -> bool {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// Validates the authority component without rewriting it, so the stored URL
/// keeps whatever host spelling the user chose.
fn validate_authority(authority: &str) -> Result<(), BrowserUrlError> {
    let (host, port) = split_host_port(authority)?;
    if host.is_empty() {
        return Err(BrowserUrlError::MissingHost);
    }
    if host.chars().any(char::is_whitespace) {
        return Err(BrowserUrlError::MissingHost);
    }
    if let Some(port) = port {
        let value = port
            .parse::<u32>()
            .map_err(|_| BrowserUrlError::InvalidPort)?;
        if value == 0 || value > u16::MAX as u32 {
            return Err(BrowserUrlError::InvalidPort);
        }
    }
    Ok(())
}

fn split_host_port(authority: &str) -> Result<(&str, Option<&str>), BrowserUrlError> {
    if let Some(close) = authority.find(']') {
        // Bracketed IPv6 literal; only the text after the bracket can be a port.
        let after = &authority[close + 1..];
        if after.is_empty() {
            return Ok((&authority[..=close], None));
        }
        let port = after
            .strip_prefix(':')
            .ok_or(BrowserUrlError::InvalidPort)?;
        return Ok((&authority[..=close], Some(port)));
    }
    match authority.rsplit_once(':') {
        Some((host, port)) => Ok((host, Some(port))),
        None => Ok((authority, None)),
    }
}

/// Host of a stored URL, without userinfo or port.
///
/// Used where a connection is shown or logged: the path and query may carry
/// session tokens, so only the host is safe to display or persist in logs.
pub fn browser_url_host(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() {
        return None;
    }
    let host = match authority.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => host,
        _ => authority,
    };
    (!host.is_empty()).then_some(host)
}

/// Scheme plus authority of a stored URL, without any path.
///
/// This is the unit Auto-Type compares against the browser's address bar.
pub fn browser_url_origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    (!authority.is_empty()).then(|| format!("{scheme}://{authority}"))
}

/// How a browser connection should be opened.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BrowserOpenMode {
    /// Embedded when this build can host a webview, otherwise the system browser.
    #[default]
    Auto,
    Embedded,
    External,
}

impl BrowserOpenMode {
    pub const STORED_AUTO: &'static str = "auto";
    pub const STORED_EMBEDDED: &'static str = "embedded";
    pub const STORED_EXTERNAL: &'static str = "external";

    /// Reads a stored value. Unknown and empty values mean `auto`.
    ///
    /// The stored string itself is preserved by the caller, so a value written
    /// by a newer build survives a round trip through this one.
    pub fn from_stored(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            Self::STORED_EMBEDDED => Self::Embedded,
            Self::STORED_EXTERNAL => Self::External,
            _ => Self::Auto,
        }
    }

    pub fn as_stored(self) -> &'static str {
        match self {
            Self::Auto => Self::STORED_AUTO,
            Self::Embedded => Self::STORED_EMBEDDED,
            Self::External => Self::STORED_EXTERNAL,
        }
    }
}

/// Where the browser connection will be opened, as far as policy is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserHostPlatform {
    Windows,
    MacOs,
    LinuxX11,
    LinuxWayland,
}

/// Whether this build can host a webview inside its own window.
///
/// Windows embeds WebView2 through a helper child window, macOS embeds
/// WKWebView in process, and Linux X11 embeds a webkit2gtk helper window via
/// `XReparentWindow`. Wayland has no way to embed a foreign surface, so it
/// stays `false` and `auto` degrades to the system browser there instead of
/// failing when the connection is opened.
pub const fn platform_supports_embedded(platform: BrowserHostPlatform) -> bool {
    matches!(
        platform,
        BrowserHostPlatform::Windows | BrowserHostPlatform::MacOs | BrowserHostPlatform::LinuxX11
    )
}

/// The platform this process is running on.
///
/// A Wayland session is reported separately because its protocol has no way to
/// embed a foreign surface, so the answer differs from X11 on the same build.
pub fn host_platform() -> BrowserHostPlatform {
    if cfg!(target_os = "windows") {
        BrowserHostPlatform::Windows
    } else if cfg!(target_os = "macos") {
        BrowserHostPlatform::MacOs
    } else if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        BrowserHostPlatform::LinuxWayland
    } else {
        BrowserHostPlatform::LinuxX11
    }
}

/// Whether this build ships a webview host at all.
///
/// [`platform_supports_embedded`] says what the platform layer *could* do; this
/// says what this build actually implements. Windows ships the WebView2
/// helper, macOS hosts WKWebView in process, and Linux X11 ships the
/// webkit2gtk helper. Wayland has no host, so `auto` and an explicit
/// `embedded` both end up in the system browser there — and the editor says
/// so instead of promising a tab it cannot create.
pub const EMBEDDED_HOST_IMPLEMENTED: bool = cfg!(any(windows, target_os = "macos", target_os = "linux"));

/// Whether a connection opened on this machine right now would get a webview.
///
/// Two facts decide it, and the caller must supply the second: this build has a
/// host for the platform (see [`EMBEDDED_HOST_IMPLEMENTED`]), *and* the helper
/// binary is actually installed and the webview runtime is present. Only the
/// desktop layer can answer the second one, which is why it is a parameter
/// instead of a policy constant.
pub fn embedded_supported_here(runtime_available: bool) -> bool {
    EMBEDDED_HOST_IMPLEMENTED && runtime_available && platform_supports_embedded(host_platform())
}

/// Resolves the requested mode into the one that will actually be used.
pub fn resolve_open_mode(
    requested: BrowserOpenMode,
    platform: BrowserHostPlatform,
    runtime_available: bool,
) -> BrowserOpenMode {
    let embedded_available = platform_supports_embedded(platform) && runtime_available;
    match requested {
        BrowserOpenMode::Auto if embedded_available => BrowserOpenMode::Embedded,
        BrowserOpenMode::Auto => BrowserOpenMode::External,
        BrowserOpenMode::Embedded if !embedded_available => BrowserOpenMode::External,
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BrowserHostPlatform, BrowserOpenMode, BrowserUrlError, MAX_BROWSER_URL_LEN,
        browser_url_host, browser_url_origin, normalize_browser_url, platform_supports_embedded,
        resolve_open_mode,
    };

    fn normalized(input: &str) -> String {
        normalize_browser_url(input).expect("expected a valid url")
    }

    #[test]
    fn bare_hosts_get_an_https_scheme() {
        assert_eq!(normalized("example.com"), "https://example.com");
        assert_eq!(normalized("  example.com  "), "https://example.com");
        assert_eq!(
            normalized("example.com:8443/admin"),
            "https://example.com:8443/admin"
        );
        assert_eq!(
            normalized("localhost:3000/status"),
            "https://localhost:3000/status"
        );
    }

    #[test]
    fn http_is_kept_and_the_scheme_is_normalized() {
        assert_eq!(normalized("http://example.com"), "http://example.com");
        assert_eq!(normalized("HTTPS://Example.com/A"), "https://Example.com/A");
    }

    #[test]
    fn path_query_and_fragment_are_preserved() {
        assert_eq!(
            normalized("example.com/a/b?x=1#top"),
            "https://example.com/a/b?x=1#top"
        );
    }

    #[test]
    fn ipv6_literals_are_accepted() {
        assert_eq!(normalized("[::1]:8080"), "https://[::1]:8080");
        assert_eq!(normalized("[2001:db8::1]"), "https://[2001:db8::1]");
    }

    #[test]
    fn empty_and_oversized_inputs_are_rejected() {
        assert_eq!(normalize_browser_url("   "), Err(BrowserUrlError::Empty));
        let long = format!("https://example.com/{}", "a".repeat(MAX_BROWSER_URL_LEN));
        assert_eq!(normalize_browser_url(&long), Err(BrowserUrlError::TooLong));
    }

    #[test]
    fn control_characters_and_backslashes_are_rejected() {
        assert_eq!(
            normalize_browser_url("example.com/\r\nHost: evil"),
            Err(BrowserUrlError::ControlCharacter)
        );
        assert_eq!(
            normalize_browser_url("example.com\0"),
            Err(BrowserUrlError::ControlCharacter)
        );
        assert_eq!(
            normalize_browser_url(r"\\server\share"),
            Err(BrowserUrlError::Backslash)
        );
        assert_eq!(
            normalize_browser_url(r"C:\Windows\System32"),
            Err(BrowserUrlError::Backslash)
        );
    }

    #[test]
    fn dangerous_schemes_are_rejected_by_name() {
        for (input, scheme) in [
            ("javascript:alert(1)", "javascript"),
            ("file:///etc/passwd", "file"),
            ("data:text/html,<b>x</b>", "data"),
            ("vbscript:msgbox(1)", "vbscript"),
            ("about:blank", "about"),
            ("chrome://settings", "chrome"),
            ("ms-settings:network", "ms-settings"),
        ] {
            assert_eq!(
                normalize_browser_url(input),
                Err(BrowserUrlError::UnsupportedScheme(scheme.to_string())),
                "{input}"
            );
        }
    }

    #[test]
    fn embedded_credentials_are_rejected() {
        assert_eq!(
            normalize_browser_url("https://user:pass@example.com"),
            Err(BrowserUrlError::EmbeddedCredentials)
        );
        assert_eq!(
            normalize_browser_url("example.com@evil.test"),
            Err(BrowserUrlError::EmbeddedCredentials)
        );
    }

    #[test]
    fn missing_host_and_bad_ports_are_rejected() {
        assert_eq!(
            normalize_browser_url("https://"),
            Err(BrowserUrlError::MissingHost)
        );
        assert_eq!(
            normalize_browser_url("//example.com"),
            Err(BrowserUrlError::MissingHost)
        );
        assert_eq!(
            normalize_browser_url("https://example.com:abc"),
            Err(BrowserUrlError::InvalidPort)
        );
        assert_eq!(
            normalize_browser_url("https://example.com:70000"),
            Err(BrowserUrlError::InvalidPort)
        );
        assert_eq!(
            normalize_browser_url("https://example.com:0"),
            Err(BrowserUrlError::InvalidPort)
        );
    }

    #[test]
    fn stored_open_mode_preserves_unknown_values_as_auto() {
        assert_eq!(BrowserOpenMode::from_stored(""), BrowserOpenMode::Auto);
        assert_eq!(BrowserOpenMode::from_stored("AUTO"), BrowserOpenMode::Auto);
        assert_eq!(
            BrowserOpenMode::from_stored(" embedded "),
            BrowserOpenMode::Embedded
        );
        assert_eq!(
            BrowserOpenMode::from_stored("external"),
            BrowserOpenMode::External
        );
        assert_eq!(
            BrowserOpenMode::from_stored("some-future-mode"),
            BrowserOpenMode::Auto
        );
        assert_eq!(
            BrowserOpenMode::Embedded.as_stored(),
            BrowserOpenMode::STORED_EMBEDDED
        );
    }

    #[test]
    fn host_and_origin_drop_the_path_so_tokens_never_reach_logs() {
        let url = "https://admin.example.com:8443/ui/login?token=secret";
        assert_eq!(browser_url_host(url), Some("admin.example.com"));
        assert_eq!(
            browser_url_origin(url),
            Some("https://admin.example.com:8443".to_string())
        );
        assert_eq!(browser_url_host("https://[::1]:8080/a"), Some("[::1]"));
        assert_eq!(browser_url_host("https://example.com"), Some("example.com"));
        assert_eq!(browser_url_host("not a url"), None);
    }

    #[test]
    fn wayland_still_degrades_but_the_rest_can_host_a_webview() {
        assert!(platform_supports_embedded(BrowserHostPlatform::Windows));
        assert!(platform_supports_embedded(BrowserHostPlatform::MacOs));
        assert!(platform_supports_embedded(BrowserHostPlatform::LinuxX11));
        // The protocol has no way to embed a foreign surface on Wayland.
        assert!(!platform_supports_embedded(
            BrowserHostPlatform::LinuxWayland
        ));
    }

    #[test]
    fn a_missing_runtime_degrades_embedded_to_the_system_browser() {
        // The editor's promise must match what opening would actually do: a
        // build can support embedding and still be unable to start a webview.
        assert!(!super::embedded_supported_here(false));
    }

    #[test]
    fn auto_degrades_to_the_system_browser_when_embedding_is_unavailable() {
        let win = BrowserHostPlatform::Windows;
        assert_eq!(
            resolve_open_mode(BrowserOpenMode::Auto, win, true),
            BrowserOpenMode::Embedded
        );
        assert_eq!(
            resolve_open_mode(BrowserOpenMode::Auto, win, false),
            BrowserOpenMode::External
        );
        assert_eq!(
            resolve_open_mode(BrowserOpenMode::Auto, BrowserHostPlatform::LinuxWayland, true),
            BrowserOpenMode::External
        );
        // An explicit embedded request never silently becomes embedded on a
        // platform that cannot host a view.
        assert_eq!(
            resolve_open_mode(
                BrowserOpenMode::Embedded,
                BrowserHostPlatform::LinuxWayland,
                true
            ),
            BrowserOpenMode::External
        );
        assert_eq!(
            resolve_open_mode(BrowserOpenMode::External, win, true),
            BrowserOpenMode::External
        );
    }
}
