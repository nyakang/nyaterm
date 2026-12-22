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

/// Effective TCP port of a stored URL: the explicit port when present and
/// valid, otherwise the default port of an `http`/`https` scheme.
pub fn browser_url_port(url: &str) -> Option<u16> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() {
        return None;
    }
    let (host, port) = split_host_port(authority).ok()?;
    if host.is_empty() {
        return None;
    }
    match port {
        Some(port) => port.parse::<u16>().ok().filter(|&value| value > 0),
        None if scheme.eq_ignore_ascii_case("https") => Some(443),
        None if scheme.eq_ignore_ascii_case("http") => Some(80),
        None => None,
    }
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
pub const EMBEDDED_HOST_IMPLEMENTED: bool =
    cfg!(any(windows, target_os = "macos", target_os = "linux"));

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

/// Whether an embedded webview on this platform can be told to use a proxy.
///
/// WebView2 takes `--proxy-server`, WebKitGTK takes `NetworkProxySettings`,
/// and macOS 14 added `WKWebsiteDataStore.proxyConfigurations`, which routes
/// the page through a Network.framework proxy configuration — exactly what the
/// loopback relay needs. Older macOS releases expose no per-webview proxy at
/// all, and Wayland has no embedded host, so a proxied connection on either of
/// them has to leave the app. Callers pass the OS major version so the policy
/// stays a pure function the desktop can drive from `ProcessInfo`.
pub const MACOS_EMBEDDED_PROXY_MIN_MAJOR: i64 = 14;

pub const fn platform_supports_embedded_proxy(
    platform: BrowserHostPlatform,
    macos_major: i64,
) -> bool {
    match platform {
        BrowserHostPlatform::Windows | BrowserHostPlatform::LinuxX11 => true,
        BrowserHostPlatform::MacOs => macos_major >= MACOS_EMBEDDED_PROXY_MIN_MAJOR,
        _ => false,
    }
}

/// Resolves a proxied connection's open mode, together with whether the proxy
/// is the reason it left the app.
///
/// Keeping this in the policy layer makes the macOS behavior testable on every
/// build: the desktop only has to say whether the connection saved a proxy,
/// and which OS it runs on.
pub fn resolve_proxied_open_mode(
    requested: BrowserOpenMode,
    platform: BrowserHostPlatform,
    runtime_available: bool,
    proxy_configured: bool,
    macos_major: i64,
) -> (BrowserOpenMode, bool) {
    let mode = resolve_open_mode(requested, platform, runtime_available);
    if proxy_configured
        && mode == BrowserOpenMode::Embedded
        && !platform_supports_embedded_proxy(platform, macos_major)
    {
        (BrowserOpenMode::External, true)
    } else {
        (mode, false)
    }
}

/// Proxy protocols an embedded page can be routed through.
///
/// The shared proxy catalog also holds `proxycommand` entries. Those describe a
/// process, not a socket, so they cannot be handed to a webview engine as a
/// proxy endpoint; they are reported as unsupported instead of being coerced
/// into an `http://` endpoint that silently goes nowhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserProxyScheme {
    Http,
    Https,
    Socks5,
    Socks4,
}

impl BrowserProxyScheme {
    /// URI scheme understood by Chromium / WebView2's `--proxy-server`.
    pub const fn as_chromium_scheme(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
            Self::Socks5 => "socks5",
            Self::Socks4 => "socks4",
        }
    }

    /// URI scheme understood by WebKitGTK's `NetworkProxySettings`.
    ///
    /// WebKitGTK treats a `socks://` endpoint as covering socks5, socks4a and
    /// socks4; the versioned schemes Chromium uses are not recognized there.
    pub const fn as_webkit_scheme(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
            Self::Socks5 | Self::Socks4 => "socks",
        }
    }
}

/// Why a shared proxy entry cannot be used by an embedded page.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BrowserProxyError {
    #[error("Unsupported browser proxy protocol")]
    UnsupportedProtocol,
    #[error("Command-based browser proxies are not supported for embedded pages yet")]
    CommandProxy,
    #[error("Command-based browser proxy has no command")]
    EmptyCommand,
    #[error("Browser proxy has no host")]
    MissingHost,
    #[error("Browser proxy has an invalid port")]
    InvalidPort,
}

/// A proxy entry resolved into the parts a webview host can consume.
///
/// Credentials and commands stay as flags rather than being flattened into a
/// URL: the wire format deliberately rejects userinfo (it would end up in a
/// command line), and a later relay can consume these fields without changing
/// the connection format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserProxySpec {
    pub scheme: BrowserProxyScheme,
    /// Bracketed when the stored host is a bare IPv6 literal.
    pub host: String,
    pub port: u16,
    pub has_credentials: bool,
    pub is_command: bool,
}

impl BrowserProxySpec {
    pub fn from_proxy(
        proxy: &crate::models::network::ProxyConfig,
    ) -> Result<Self, BrowserProxyError> {
        let scheme = match proxy.protocol.trim().to_ascii_lowercase().as_str() {
            "http" => BrowserProxyScheme::Http,
            "https" => BrowserProxyScheme::Https,
            // `socks5h` is socks5 with DNS resolved at the proxy; `socks4a`
            // is socks4 with the same remote-DNS property.
            "socks5" | "socks5h" => BrowserProxyScheme::Socks5,
            "socks4" | "socks4a" => BrowserProxyScheme::Socks4,
            "proxycommand" => return Err(BrowserProxyError::CommandProxy),
            _ => return Err(BrowserProxyError::UnsupportedProtocol),
        };
        let raw_host = proxy.host.trim();
        if raw_host.is_empty() {
            return Err(BrowserProxyError::MissingHost);
        }
        if proxy.port == 0 {
            return Err(BrowserProxyError::InvalidPort);
        }
        let host = if raw_host.contains(':') && !raw_host.starts_with('[') {
            format!("[{raw_host}]")
        } else {
            raw_host.to_string()
        };
        Ok(Self {
            scheme,
            host,
            port: proxy.port,
            has_credentials: proxy
                .username
                .as_ref()
                .is_some_and(|name| !name.trim().is_empty())
                || proxy.password.is_some()
                || proxy.password_id.is_some(),
            is_command: proxy
                .command
                .as_ref()
                .is_some_and(|command| !command.trim().is_empty()),
        })
    }

    /// The endpoint passed over the wire to the helper processes.
    pub fn chromium_uri(&self) -> String {
        format!(
            "{}://{}:{}",
            self.scheme.as_chromium_scheme(),
            self.host,
            self.port
        )
    }

    /// The endpoint for WebKitGTK's `NetworkProxySettings`.
    pub fn webkit_uri(&self) -> String {
        format!(
            "{}://{}:{}",
            self.scheme.as_webkit_scheme(),
            self.host,
            self.port
        )
    }

    /// Whether this proxy can be handed to a webview engine *directly*.
    ///
    /// P1 routes embedded pages through a loopback relay instead, so a `false`
    /// answer no longer means the connection is unusable: it means the relay has
    /// to carry the credentials (or run the command) on the engine's behalf.
    pub fn supported_by_embedded(&self) -> bool {
        !self.has_credentials && !self.is_command
    }
}

/// Whether a shared proxy entry can be used by an embedded page at all.
///
/// Command-based entries have no socket to point an engine at, but the loopback
/// relay can still run their command per target, so they are valid here. This
/// is deliberately separate from [`BrowserProxySpec::from_proxy`], which only
/// describes a socket endpoint.
pub fn browser_proxy_routable(
    proxy: &crate::models::network::ProxyConfig,
) -> Result<(), BrowserProxyError> {
    match proxy.protocol.trim().to_ascii_lowercase().as_str() {
        "http" | "https" | "socks5" | "socks5h" | "socks4" | "socks4a" => {
            BrowserProxySpec::from_proxy(proxy).map(|_| ())
        }
        "proxycommand" => {
            if proxy
                .command
                .as_deref()
                .is_none_or(|command| command.trim().is_empty())
            {
                Err(BrowserProxyError::EmptyCommand)
            } else {
                Ok(())
            }
        }
        _ => Err(BrowserProxyError::UnsupportedProtocol),
    }
}

/// A stable identity for the proxy configuration of one browser connection.
///
/// An embedded page's proxy is fixed when its helper starts. When the user edits
/// the connection — or edits the shared proxy entry it points at — an open tab
/// has to be restarted for the new route to take effect. Hashing the fields that
/// affect routing (secrets included, but only in memory) lets the desktop detect
/// that change without keeping a second copy of the configuration.
///
/// `None` means the page needs no relay at all.
pub fn browser_proxy_fingerprint(
    network: Option<&crate::models::network::ConnectionNetwork>,
    proxy: Option<&crate::models::network::ProxyConfig>,
) -> Option<u64> {
    use std::hash::{Hash, Hasher};

    let network = network?;
    let proxy_id = network
        .proxy_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty());
    let jump_id = network
        .proxy_jump_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty());
    if proxy_id.is_none() && jump_id.is_none() {
        return None;
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    proxy_id.hash(&mut hasher);
    jump_id.hash(&mut hasher);
    if let Some(proxy) = proxy {
        proxy.protocol.trim().to_ascii_lowercase().hash(&mut hasher);
        proxy.host.trim().hash(&mut hasher);
        proxy.port.hash(&mut hasher);
        proxy.username.as_deref().hash(&mut hasher);
        proxy
            .password
            .as_ref()
            .map(|secret| secret.expose_secret())
            .hash(&mut hasher);
        proxy.password_id.as_deref().hash(&mut hasher);
        proxy.command.as_deref().hash(&mut hasher);
    }
    Some(hasher.finish())
}

#[cfg(test)]
mod tests {
    use super::{
        BrowserHostPlatform, BrowserOpenMode, BrowserProxyError, BrowserProxyScheme,
        BrowserProxySpec, BrowserUrlError, MACOS_EMBEDDED_PROXY_MIN_MAJOR, MAX_BROWSER_URL_LEN,
        browser_proxy_fingerprint, browser_proxy_routable, browser_url_host, browser_url_origin,
        browser_url_port, normalize_browser_url, platform_supports_embedded,
        platform_supports_embedded_proxy, resolve_open_mode, resolve_proxied_open_mode,
    };
    use crate::models::network::ProxyConfig;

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
        assert_eq!(browser_url_port(url), Some(8443));
        assert_eq!(browser_url_port("https://[::1]:8080/a"), Some(8080));
        assert_eq!(browser_url_port("https://[::1]/a"), Some(443));
        assert_eq!(browser_url_port("https://example.com"), Some(443));
        assert_eq!(browser_url_port("http://example.com/console"), Some(80));
        assert_eq!(browser_url_port("https://example.com:0"), None);
        assert_eq!(browser_url_port("https://example.com:70000"), None);
        assert_eq!(browser_url_port("not a url"), None);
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
            resolve_open_mode(
                BrowserOpenMode::Auto,
                BrowserHostPlatform::LinuxWayland,
                true
            ),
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

    #[test]
    fn a_proxy_without_a_webview_proxy_api_opens_in_the_system_browser() {
        let macos_14 = MACOS_EMBEDDED_PROXY_MIN_MAJOR;
        let macos_13 = macos_14 - 1;
        assert!(platform_supports_embedded_proxy(
            BrowserHostPlatform::Windows,
            0
        ));
        assert!(platform_supports_embedded_proxy(
            BrowserHostPlatform::LinuxX11,
            0
        ));
        assert!(platform_supports_embedded_proxy(
            BrowserHostPlatform::MacOs,
            macos_14
        ));
        assert!(!platform_supports_embedded_proxy(
            BrowserHostPlatform::MacOs,
            macos_13
        ));
        assert!(!platform_supports_embedded_proxy(
            BrowserHostPlatform::LinuxWayland,
            macos_14
        ));

        assert_eq!(
            resolve_proxied_open_mode(
                BrowserOpenMode::Auto,
                BrowserHostPlatform::Windows,
                true,
                true,
                0
            ),
            (BrowserOpenMode::Embedded, false)
        );
        assert_eq!(
            resolve_proxied_open_mode(
                BrowserOpenMode::Auto,
                BrowserHostPlatform::LinuxX11,
                true,
                true,
                0
            ),
            (BrowserOpenMode::Embedded, false)
        );
        for requested in [BrowserOpenMode::Auto, BrowserOpenMode::Embedded] {
            assert_eq!(
                resolve_proxied_open_mode(
                    requested,
                    BrowserHostPlatform::MacOs,
                    true,
                    true,
                    macos_13
                ),
                (BrowserOpenMode::External, true),
                "{requested:?}"
            );
        }
        // macOS 14 routes an embedded page through its per-webview proxy
        // configuration, so a proxied connection embeds with no fallback.
        for requested in [BrowserOpenMode::Auto, BrowserOpenMode::Embedded] {
            assert_eq!(
                resolve_proxied_open_mode(
                    requested,
                    BrowserHostPlatform::MacOs,
                    true,
                    true,
                    macos_14
                ),
                (BrowserOpenMode::Embedded, false),
                "{requested:?}"
            );
        }
        // No proxy: macOS still embeds, and an explicit external choice is not
        // reported as a proxy fallback. Wayland was already external anyway.
        assert_eq!(
            resolve_proxied_open_mode(
                BrowserOpenMode::Auto,
                BrowserHostPlatform::MacOs,
                true,
                false,
                macos_14
            ),
            (BrowserOpenMode::Embedded, false)
        );
        assert_eq!(
            resolve_proxied_open_mode(
                BrowserOpenMode::External,
                BrowserHostPlatform::MacOs,
                true,
                true,
                macos_14
            ),
            (BrowserOpenMode::External, false)
        );
        assert_eq!(
            resolve_proxied_open_mode(
                BrowserOpenMode::Auto,
                BrowserHostPlatform::LinuxWayland,
                true,
                true,
                macos_14
            ),
            (BrowserOpenMode::External, false)
        );
    }

    fn proxy(protocol: &str) -> ProxyConfig {
        ProxyConfig {
            protocol: protocol.to_string(),
            host: "proxy.internal".to_string(),
            port: 1080,
            ..Default::default()
        }
    }

    #[test]
    fn a_socket_proxy_becomes_one_endpoint_per_engine() {
        for (stored, scheme, chromium, webkit) in [
            (
                "http",
                BrowserProxyScheme::Http,
                "http://proxy.internal:1080",
                "http://proxy.internal:1080",
            ),
            (
                "https",
                BrowserProxyScheme::Https,
                "https://proxy.internal:1080",
                "https://proxy.internal:1080",
            ),
            (
                "socks5",
                BrowserProxyScheme::Socks5,
                "socks5://proxy.internal:1080",
                "socks://proxy.internal:1080",
            ),
            (
                "socks5h",
                BrowserProxyScheme::Socks5,
                "socks5://proxy.internal:1080",
                "socks://proxy.internal:1080",
            ),
            (
                "socks4",
                BrowserProxyScheme::Socks4,
                "socks4://proxy.internal:1080",
                "socks://proxy.internal:1080",
            ),
        ] {
            let spec = BrowserProxySpec::from_proxy(&proxy(stored)).unwrap();
            assert_eq!(spec.scheme, scheme, "{stored}");
            assert_eq!(spec.chromium_uri(), chromium, "{stored}");
            assert_eq!(spec.webkit_uri(), webkit, "{stored}");
            assert!(spec.supported_by_embedded(), "{stored}");
        }
    }

    #[test]
    fn an_ipv6_proxy_host_stays_bracketed() {
        let mut entry = proxy("socks5");
        entry.host = "2001:db8::1".to_string();
        let spec = BrowserProxySpec::from_proxy(&entry).unwrap();
        assert_eq!(spec.chromium_uri(), "socks5://[2001:db8::1]:1080");
        assert_eq!(spec.webkit_uri(), "socks://[2001:db8::1]:1080");
    }

    #[test]
    fn unsupported_and_unusable_proxies_are_reported_not_coerced() {
        assert_eq!(
            BrowserProxySpec::from_proxy(&proxy("proxycommand")),
            Err(BrowserProxyError::CommandProxy)
        );
        assert_eq!(
            BrowserProxySpec::from_proxy(&proxy("telnet")),
            Err(BrowserProxyError::UnsupportedProtocol)
        );
        let mut missing_host = proxy("http");
        missing_host.host = "  ".to_string();
        assert_eq!(
            BrowserProxySpec::from_proxy(&missing_host),
            Err(BrowserProxyError::MissingHost)
        );
        let mut zero_port = proxy("http");
        zero_port.port = 0;
        assert_eq!(
            BrowserProxySpec::from_proxy(&zero_port),
            Err(BrowserProxyError::InvalidPort)
        );

        let mut authenticated = proxy("http");
        authenticated.username = Some("user".to_string());
        assert!(
            !BrowserProxySpec::from_proxy(&authenticated)
                .unwrap()
                .supported_by_embedded()
        );
        let mut command = proxy("http");
        command.command = Some("ssh -D 1080 bastion".to_string());
        assert!(
            !BrowserProxySpec::from_proxy(&command)
                .unwrap()
                .supported_by_embedded()
        );
    }

    #[test]
    fn the_relay_accepts_every_shared_proxy_shape() {
        for protocol in ["http", "https", "socks5", "socks5h", "socks4", "socks4a"] {
            assert!(
                browser_proxy_routable(&proxy(protocol)).is_ok(),
                "{protocol}"
            );
        }
        // Credentials are no longer a configuration error: the relay keeps them
        // in memory instead of putting them in a URL or a command line.
        let mut authenticated = proxy("http");
        authenticated.username = Some("user".into());
        authenticated.password = Some("secret".into());
        assert!(browser_proxy_routable(&authenticated).is_ok());

        let mut command = proxy("proxycommand");
        assert_eq!(
            browser_proxy_routable(&command),
            Err(BrowserProxyError::EmptyCommand)
        );
        command.command = Some("ssh -W %h:%p bastion".into());
        assert!(browser_proxy_routable(&command).is_ok());
        assert_eq!(
            browser_proxy_routable(&proxy("telnet")),
            Err(BrowserProxyError::UnsupportedProtocol)
        );
    }

    #[test]
    fn a_proxy_fingerprint_tracks_every_routing_field() {
        use crate::models::network::ConnectionNetwork;

        let network = ConnectionNetwork {
            proxy_id: Some("proxy-1".into()),
            proxy_jump_id: None,
            host_key_alias: None,
        };
        let baseline = browser_proxy_fingerprint(Some(&network), Some(&proxy("socks5")));
        assert!(baseline.is_some());
        assert_eq!(
            baseline,
            browser_proxy_fingerprint(Some(&network), Some(&proxy("socks5")))
        );
        // No proxy and no jump means no relay is needed.
        assert_eq!(
            browser_proxy_fingerprint(Some(&ConnectionNetwork::default()), None),
            None
        );
        assert_eq!(browser_proxy_fingerprint(None, None), None);
        // A jump host alone still needs a relay.
        let jump_only = ConnectionNetwork {
            proxy_id: None,
            proxy_jump_id: Some("jump-1".into()),
            host_key_alias: None,
        };
        assert!(browser_proxy_fingerprint(Some(&jump_only), None).is_some());

        let mut entry = proxy("socks5");
        entry.host = "other.internal".into();
        assert_ne!(
            baseline,
            browser_proxy_fingerprint(Some(&network), Some(&entry))
        );
        let mut entry = proxy("socks5");
        entry.password = Some("changed".into());
        assert_ne!(
            baseline,
            browser_proxy_fingerprint(Some(&network), Some(&entry))
        );
        let different_jump = ConnectionNetwork {
            proxy_id: Some("proxy-1".into()),
            proxy_jump_id: Some("jump-2".into()),
            host_key_alias: None,
        };
        assert_ne!(
            baseline,
            browser_proxy_fingerprint(Some(&different_jump), Some(&proxy("socks5")))
        );
    }
}
