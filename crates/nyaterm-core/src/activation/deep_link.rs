use std::net::IpAddr;
use std::str::FromStr as _;

use percent_encoding::percent_decode_str;
use thiserror::Error;
use url::{Host, Url};

use super::{ActivationRequest, RawActivationArg};
use crate::models::ssh_runtime::SshRuntimeMode;
use crate::models::workspace_manifest::ActivationOpenBehavior;
use crate::secret::SecretString;
use zeroize::Zeroizing;

pub const MAX_DEEP_LINK_BYTES: usize = 4 * 1024;
pub const MAX_ACTIVATION_ACTIONS: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActivationAction {
    Activate,
    Connect(ExternalConnectionRequest),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExternalConnectionRequest {
    Et {
        host: String,
        port: u16,
        username: Option<String>,
    },
    Mosh {
        host: String,
        port: u16,
        username: Option<String>,
    },
    SpiceFile {
        path: RawActivationArg,
    },
    Local {
        shell: Option<String>,
        cwd: Option<String>,
    },
    Ssh {
        host: String,
        port: u16,
        username: Option<String>,
        password: Option<SecretString>,
        runtime_mode: Option<SshRuntimeMode>,
    },
    Telnet {
        host: String,
        port: u16,
    },
}

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum ActivationParseError {
    #[error("too many activation arguments")]
    TooManyActions,
    #[error("activation argument is not valid text")]
    InvalidTextEncoding,
    #[error("activation argument is empty or contains unsafe text")]
    InvalidText,
    #[error("activation link exceeds the size limit")]
    LinkTooLong,
    #[error("activation link is not a valid URL")]
    InvalidUrl,
    #[error("activation link uses an unsupported scheme")]
    UnsupportedScheme,
    #[error("activation link contains credentials")]
    CredentialsNotAllowed,
    #[error("activation link contains an unsupported URL component")]
    UnsupportedComponent,
    #[error("activation link targets an unsupported action")]
    UnsupportedAction,
    #[error("activation link is missing a valid host")]
    InvalidHost,
    #[error("activation link contains an invalid username")]
    InvalidUsername,
    #[error("activation link contains an invalid port")]
    InvalidPort,
    #[error("activation link contains an invalid query parameter")]
    InvalidQuery,
    #[error("activation link repeats a query parameter")]
    DuplicateParameter,
    #[error("activation link contains an unknown query parameter")]
    UnknownParameter,
    #[error("invalid external invocation option")]
    InvalidOption,
    #[error("invalid --shell option for local session")]
    InvalidShell,
    #[error("--new-window and --reuse-window cannot be used together")]
    ConflictingWindowOptions,
    #[error("invalid SSH runtime mode")]
    InvalidMode,
}

pub fn parse_activation_request(
    request: &ActivationRequest,
) -> Result<Vec<ActivationAction>, ActivationParseError> {
    parse_activation_batch(request).into_iter().collect()
}

/// Parse independently so one rejected link cannot suppress other valid requests.
pub fn parse_activation_batch(
    request: &ActivationRequest,
) -> Vec<Result<ActivationAction, ActivationParseError>> {
    parse_activation_with_behavior(request).1
}

pub(super) fn parse_activation_with_behavior(
    request: &ActivationRequest,
) -> (
    ActivationOpenBehavior,
    Vec<Result<ActivationAction, ActivationParseError>>,
) {
    if request.args.len() > super::MAX_ACTIVATION_ARGS {
        return (
            ActivationOpenBehavior::ReuseMostRecent,
            vec![Err(ActivationParseError::TooManyActions)],
        );
    }
    let mut actions = Vec::new();
    let mut local = false;
    let mut reuse = false;
    let mut new_window = false;
    let mut cwd = None;
    let mut shell = None;
    let mut local_error = None;
    let mut args = request.args.iter().peekable();
    while let Some(arg) = args.next() {
        // Recognize the flag before decoding so an invalid inline value cannot
        // leave a valid --local action that silently starts the default shell.
        if match arg {
            RawActivationArg::Bytes(bytes) => bytes.starts_with(b"--shell="),
            RawActivationArg::Wide(units) => units.starts_with(&(*b"--shell=").map(u16::from)),
        } {
            if arg.encoded_len() > super::MAX_ACTIVATION_ARG_BYTES
                || activation_text(arg)
                    .and_then(|value| set_local_shell(&mut shell, value[8..].to_string()))
                    .is_err()
            {
                local_error = Some(ActivationParseError::InvalidShell);
            }
            continue;
        }
        if arg.encoded_len() > super::MAX_ACTIVATION_ARG_BYTES {
            actions.push(Err(ActivationParseError::LinkTooLong));
            continue;
        }
        if let Some(path) = arg.to_os_string().map(std::path::PathBuf::from)
            && path.is_absolute()
            && path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("vv"))
        {
            actions.push(Ok(ActivationAction::Connect(
                ExternalConnectionRequest::SpiceFile { path: arg.clone() },
            )));
            continue;
        }
        let text = match activation_text(arg) {
            Ok(text) => text,
            Err(error) => {
                actions.push(Err(error));
                continue;
            }
        };
        match text.as_str() {
            "--reuse-window" => {
                if reuse {
                    actions.push(Err(ActivationParseError::DuplicateParameter));
                }
                reuse = true;
            }
            "--new-window" => {
                if new_window {
                    actions.push(Err(ActivationParseError::DuplicateParameter));
                }
                new_window = true;
            }
            "--local" => {
                if local {
                    local_error = Some(ActivationParseError::DuplicateParameter);
                }
                local = true;
            }
            "--cwd" | "--shell" => {
                let value = if args.peek().is_some_and(|arg| {
                    activation_text(arg).is_ok_and(|text| text.starts_with("--"))
                }) {
                    Err(ActivationParseError::InvalidOption)
                } else {
                    args.next()
                        .ok_or(ActivationParseError::InvalidOption)
                        .and_then(activation_text)
                };
                let is_shell = text.as_str() == "--shell";
                let result = match value {
                    Ok(value) if is_shell => set_local_shell(&mut shell, value.to_string()),
                    Ok(value) => set_once(&mut cwd, value.to_string()),
                    Err(_) if is_shell => Err(ActivationParseError::InvalidShell),
                    Err(_) => Err(ActivationParseError::InvalidOption),
                };
                if let Err(error) = result {
                    local_error = Some(error);
                }
            }
            value if value.starts_with("--cwd=") => {
                if let Err(error) = set_once(&mut cwd, value[6..].to_string()) {
                    local_error = Some(error);
                }
            }
            _ => actions.push(parse_deep_link(&text)),
        }
    }
    // Window selection applies to the entire invocation, unlike individual links.
    // Do not execute any connection when its destination is contradictory.
    if new_window && reuse {
        return (
            ActivationOpenBehavior::ReuseMostRecent,
            vec![Err(ActivationParseError::ConflictingWindowOptions)],
        );
    }
    if shell.is_some() && !local {
        local_error = Some(ActivationParseError::InvalidShell);
    } else if cwd.is_some() && !local {
        local_error = Some(ActivationParseError::InvalidOption);
    }
    if let Some(error) = local_error {
        actions.push(Err(error));
    } else if local {
        actions.push(
            validate_cwd(cwd).map(|cwd| {
                ActivationAction::Connect(ExternalConnectionRequest::Local { shell, cwd })
            }),
        );
    }
    if actions.len() > MAX_ACTIVATION_ACTIONS {
        actions.truncate(MAX_ACTIVATION_ACTIONS);
        actions.insert(0, Err(ActivationParseError::TooManyActions));
    }
    if actions.is_empty() {
        actions.push(Ok(ActivationAction::Activate));
    }
    (
        if new_window {
            ActivationOpenBehavior::NewWindow
        } else {
            ActivationOpenBehavior::ReuseMostRecent
        },
        actions,
    )
}

fn activation_text(arg: &RawActivationArg) -> Result<Zeroizing<String>, ActivationParseError> {
    let text = match arg {
        RawActivationArg::Bytes(bytes) => String::from_utf8(bytes.clone())
            .map_err(|_| ActivationParseError::InvalidTextEncoding)?,
        RawActivationArg::Wide(units) => {
            String::from_utf16(units).map_err(|_| ActivationParseError::InvalidTextEncoding)?
        }
    };
    if text.len() > MAX_DEEP_LINK_BYTES {
        return Err(ActivationParseError::LinkTooLong);
    }
    if text.is_empty() || text.chars().any(char::is_control) {
        return Err(ActivationParseError::InvalidText);
    }
    Ok(Zeroizing::new(text))
}

fn set_local_shell(slot: &mut Option<String>, value: String) -> Result<(), ActivationParseError> {
    if value.trim().is_empty() || value.starts_with("--") || slot.is_some() {
        return Err(ActivationParseError::InvalidShell);
    }
    *slot = Some(value);
    Ok(())
}

fn validate_cwd(cwd: Option<String>) -> Result<Option<String>, ActivationParseError> {
    if cwd
        .as_ref()
        .is_some_and(|value| value.trim().is_empty() || value.chars().any(char::is_control))
    {
        return Err(ActivationParseError::InvalidText);
    }
    Ok(cwd)
}

pub fn parse_deep_link(text: &str) -> Result<ActivationAction, ActivationParseError> {
    if text.len() > MAX_DEEP_LINK_BYTES {
        return Err(ActivationParseError::LinkTooLong);
    }
    if text.is_empty() || text.trim() != text || text.chars().any(char::is_control) {
        return Err(ActivationParseError::InvalidText);
    }
    let url = Url::parse(text).map_err(|_| ActivationParseError::InvalidUrl)?;
    if !text
        .split_once(':')
        .is_some_and(|(_, rest)| rest.starts_with("//"))
    {
        return Err(ActivationParseError::UnsupportedScheme);
    }
    if matches!(url.scheme(), "ssh" | "telnet" | "mosh" | "et") {
        validate_connection_path(text)?;
    }
    match url.scheme() {
        "file" => {
            if url.query().is_some()
                || url.fragment().is_some()
                || url
                    .host_str()
                    .is_some_and(|host| !host.is_empty() && host != "localhost")
            {
                return Err(ActivationParseError::UnsupportedComponent);
            }
            let path = url
                .to_file_path()
                .map_err(|_| ActivationParseError::InvalidUrl)?;
            if !path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("vv"))
            {
                return Err(ActivationParseError::UnsupportedAction);
            }
            Ok(ActivationAction::Connect(
                ExternalConnectionRequest::SpiceFile {
                    path: RawActivationArg::from_os_string(path.into_os_string()),
                },
            ))
        }
        "et" => {
            if url.password().is_some() || url.query().is_some() || url.fragment().is_some() {
                return Err(ActivationParseError::UnsupportedComponent);
            }
            let rewritten = format!("ssh://{}", &text[5..]);
            let ssh_url = Url::parse(&rewritten).map_err(|_| ActivationParseError::InvalidHost)?;
            let ActivationAction::Connect(ExternalConnectionRequest::Ssh {
                host,
                port,
                username,
                ..
            }) = parse_ssh_url(&rewritten, &ssh_url)?
            else {
                unreachable!()
            };
            Ok(ActivationAction::Connect(ExternalConnectionRequest::Et {
                host,
                port,
                username,
            }))
        }
        "mosh" => {
            if url.password().is_some() || url.query().is_some() || url.fragment().is_some() {
                return Err(ActivationParseError::UnsupportedComponent);
            }
            let rewritten = format!("ssh://{}", &text[7..]);
            let ssh_url = Url::parse(&rewritten).map_err(|_| ActivationParseError::InvalidHost)?;
            let ActivationAction::Connect(ExternalConnectionRequest::Ssh {
                host,
                port,
                username,
                ..
            }) = parse_ssh_url(&rewritten, &ssh_url)?
            else {
                unreachable!()
            };
            Ok(ActivationAction::Connect(ExternalConnectionRequest::Mosh {
                host,
                port,
                username,
            }))
        }
        "ssh" => parse_ssh_url(text, &url),
        "telnet" => parse_telnet_url(text, &url),
        "nyaterm" => parse_nyaterm_url(&url),
        "nyaterm-preview" => parse_nyaterm_url(&url),
        _ => Err(ActivationParseError::UnsupportedScheme),
    }
}

fn parse_ssh_url(text: &str, url: &Url) -> Result<ActivationAction, ActivationParseError> {
    reject_common_suffix(url)?;
    let authority = authority(text, "ssh://")?;
    if authority.ends_with(':') {
        return Err(ActivationParseError::InvalidPort);
    }
    let password = authority
        .rsplit_once('@')
        .and_then(|(userinfo, _)| userinfo.split_once(':'))
        .map(|(_, password)| strict_percent_decode(password))
        .transpose()?
        .map(SecretString::new);
    let mut runtime_mode = None;
    if url.query().is_some() {
        for (key, value) in strict_query_pairs(url.query())? {
            if key != "mode" {
                return Err(ActivationParseError::UnknownParameter);
            }
            set_once(
                &mut runtime_mode,
                SshRuntimeMode::parse(&value).ok_or(ActivationParseError::InvalidMode)?,
            )?;
        }
    }
    let username = if authority.contains('@') {
        Some(validate_url_username(url.username())?)
    } else {
        None
    };
    let host = normalize_url_host(url)?;
    let port = url_port(url, 22)?;
    Ok(ActivationAction::Connect(ExternalConnectionRequest::Ssh {
        host,
        port,
        username,
        password,
        runtime_mode,
    }))
}

fn parse_telnet_url(text: &str, url: &Url) -> Result<ActivationAction, ActivationParseError> {
    reject_common_suffix(url)?;
    if url.query().is_some() {
        return Err(ActivationParseError::UnsupportedComponent);
    }
    let authority = authority(text, "telnet://")?;
    if authority.ends_with(':') {
        return Err(ActivationParseError::InvalidPort);
    }
    if authority.contains('@') || !url.username().is_empty() || url.password().is_some() {
        return Err(ActivationParseError::CredentialsNotAllowed);
    }
    let host = normalize_url_host(url)?;
    let port = url_port(url, 23)?;
    Ok(ActivationAction::Connect(
        ExternalConnectionRequest::Telnet { host, port },
    ))
}

fn parse_nyaterm_url(url: &Url) -> Result<ActivationAction, ActivationParseError> {
    reject_common_suffix(url)?;
    if !url.username().is_empty() || url.password().is_some() || url.port().is_some() {
        return Err(ActivationParseError::CredentialsNotAllowed);
    }
    if !url
        .host_str()
        .is_some_and(|host| host.eq_ignore_ascii_case("connect"))
    {
        return Err(ActivationParseError::UnsupportedAction);
    }
    match url.path().to_ascii_lowercase().as_str() {
        "/ssh" => parse_nyaterm_ssh_query(url.query()),
        "/telnet" => parse_nyaterm_telnet_query(url.query()),
        "/local" => {
            let mut cwd = None;
            if url.query().is_some() {
                for (key, value) in strict_query_pairs(url.query())? {
                    if key != "cwd" {
                        return Err(ActivationParseError::UnknownParameter);
                    }
                    set_once(&mut cwd, value)?;
                }
            }
            Ok(ActivationAction::Connect(
                ExternalConnectionRequest::Local {
                    shell: None,
                    cwd: validate_cwd(cwd)?,
                },
            ))
        }
        _ => Err(ActivationParseError::UnsupportedAction),
    }
}

fn parse_nyaterm_ssh_query(query: Option<&str>) -> Result<ActivationAction, ActivationParseError> {
    let mut host = None;
    let mut port = None;
    let mut username = None;
    let mut runtime_mode = None;
    for (key, value) in strict_query_pairs(query)? {
        match key.as_str() {
            "host" => set_once(&mut host, normalize_external_host(&value)?)?,
            "port" => set_once(&mut port, parse_port(&value)?)?,
            "username" => set_once(&mut username, validate_query_username(value)?)?,
            "mode" => set_once(
                &mut runtime_mode,
                SshRuntimeMode::parse(&value).ok_or(ActivationParseError::InvalidMode)?,
            )?,
            _ => return Err(ActivationParseError::UnknownParameter),
        }
    }
    Ok(ActivationAction::Connect(ExternalConnectionRequest::Ssh {
        host: host.ok_or(ActivationParseError::InvalidHost)?,
        port: port.unwrap_or(22),
        username,
        password: None,
        runtime_mode,
    }))
}

fn parse_nyaterm_telnet_query(
    query: Option<&str>,
) -> Result<ActivationAction, ActivationParseError> {
    let mut host = None;
    let mut port = None;
    for (key, value) in strict_query_pairs(query)? {
        match key.as_str() {
            "host" => set_once(&mut host, normalize_external_host(&value)?)?,
            "port" => set_once(&mut port, parse_port(&value)?)?,
            _ => return Err(ActivationParseError::UnknownParameter),
        }
    }
    Ok(ActivationAction::Connect(
        ExternalConnectionRequest::Telnet {
            host: host.ok_or(ActivationParseError::InvalidHost)?,
            port: port.unwrap_or(23),
        },
    ))
}

fn reject_common_suffix(url: &Url) -> Result<(), ActivationParseError> {
    if url.fragment().is_some() {
        return Err(ActivationParseError::UnsupportedComponent);
    }
    Ok(())
}

fn validate_connection_path(text: &str) -> Result<(), ActivationParseError> {
    let (_, rest) = text
        .split_once("://")
        .ok_or(ActivationParseError::UnsupportedScheme)?;
    let suffix = &rest[rest.find(['/', '?', '#']).unwrap_or(rest.len())..];
    let path = suffix.split(['?', '#']).next().unwrap_or_default();
    // Shell/browser activation may add a root slash. Check the original path:
    // URL normalization would also turn /command/.. or /%2e into that slash.
    if !matches!(path, "" | "/") {
        return Err(ActivationParseError::UnsupportedComponent);
    }
    Ok(())
}

fn authority<'a>(text: &'a str, prefix: &str) -> Result<&'a str, ActivationParseError> {
    let (scheme, rest) = text
        .split_once("://")
        .ok_or(ActivationParseError::UnsupportedScheme)?;
    if !scheme.eq_ignore_ascii_case(prefix.trim_end_matches("://")) {
        return Err(ActivationParseError::UnsupportedScheme);
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    if authority.is_empty() {
        return Err(ActivationParseError::InvalidHost);
    }
    Ok(authority)
}

fn normalize_url_host(url: &Url) -> Result<String, ActivationParseError> {
    let host = url.host().ok_or(ActivationParseError::InvalidHost)?;
    normalize_host(host)
}

pub fn normalize_external_host(value: &str) -> Result<String, ActivationParseError> {
    validate_plain_text(value, 253).map_err(|_| ActivationParseError::InvalidHost)?;
    if value.contains(['/', '\\', '@', '?', '#']) {
        return Err(ActivationParseError::InvalidHost);
    }
    let value = value
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .unwrap_or(value);
    if let Ok(address) = IpAddr::from_str(value) {
        return Ok(address.to_string());
    }
    normalize_host(Host::parse(value).map_err(|_| ActivationParseError::InvalidHost)?)
}

fn normalize_host<S: AsRef<str>>(host: Host<S>) -> Result<String, ActivationParseError> {
    let value = match host {
        Host::Domain(domain) => domain.as_ref().to_lowercase(),
        Host::Ipv4(address) => address.to_string(),
        Host::Ipv6(address) => address.to_string(),
    };
    validate_plain_text(&value, 253).map_err(|_| ActivationParseError::InvalidHost)?;
    Ok(value)
}

fn validate_url_username(value: &str) -> Result<String, ActivationParseError> {
    validate_query_username(strict_percent_decode(value)?)
}

fn validate_query_username(value: String) -> Result<String, ActivationParseError> {
    validate_plain_text(&value, 128).map_err(|_| ActivationParseError::InvalidUsername)?;
    Ok(value)
}

fn validate_plain_text(value: &str, max_bytes: usize) -> Result<(), ()> {
    if value.is_empty()
        || value.len() > max_bytes
        || value.trim() != value
        || value.chars().any(char::is_control)
    {
        return Err(());
    }
    Ok(())
}

fn url_port(url: &Url, default: u16) -> Result<u16, ActivationParseError> {
    match url.port() {
        Some(0) => Err(ActivationParseError::InvalidPort),
        Some(port) => Ok(port),
        None => Ok(default),
    }
}

fn parse_port(value: &str) -> Result<u16, ActivationParseError> {
    value
        .parse::<u16>()
        .ok()
        .filter(|port| *port > 0)
        .ok_or(ActivationParseError::InvalidPort)
}

fn strict_query_pairs(query: Option<&str>) -> Result<Vec<(String, String)>, ActivationParseError> {
    let query = query.ok_or(ActivationParseError::InvalidQuery)?;
    if query.is_empty() {
        return Err(ActivationParseError::InvalidQuery);
    }
    query
        .split('&')
        .map(|pair| {
            let (key, value) = pair
                .split_once('=')
                .ok_or(ActivationParseError::InvalidQuery)?;
            if key.is_empty() || value.is_empty() || value.contains('+') {
                return Err(ActivationParseError::InvalidQuery);
            }
            Ok((strict_percent_decode(key)?, strict_percent_decode(value)?))
        })
        .collect()
}

fn strict_percent_decode(value: &str) -> Result<String, ActivationParseError> {
    let bytes = value.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len()
                || !bytes[index + 1].is_ascii_hexdigit()
                || !bytes[index + 2].is_ascii_hexdigit()
            {
                return Err(ActivationParseError::InvalidQuery);
            }
            index += 3;
        } else {
            index += 1;
        }
    }
    let decoded = percent_decode_str(value)
        .decode_utf8()
        .map_err(|_| ActivationParseError::InvalidQuery)?
        .into_owned();
    if decoded.chars().any(char::is_control) {
        return Err(ActivationParseError::InvalidQuery);
    }
    Ok(decoded)
}

fn set_once<T>(slot: &mut Option<T>, value: T) -> Result<(), ActivationParseError> {
    if slot.replace(value).is_some() {
        return Err(ActivationParseError::DuplicateParameter);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        ActivationAction, ActivationParseError, ExternalConnectionRequest, MAX_ACTIVATION_ACTIONS,
        parse_activation_request, parse_deep_link,
    };
    use crate::ActivationOpenBehavior;
    use crate::models::ssh_runtime::SshRuntimeMode;
    use crate::{ActivationRequest, RawActivationArg};

    fn invocation(args: &[&str]) -> ActivationRequest {
        ActivationRequest::from_os_args([9; 16], args.iter().map(std::ffi::OsString::from))
    }

    #[test]
    fn encoded_userinfo_is_decoded_once_and_never_debugged() {
        let action =
            parse_deep_link("SSH://domain%5Cuser%40realm:p%40ss%2521@[2001:db8::1]:2222?mode=sftp")
                .unwrap();
        assert!(!format!("{action:?}").contains("p@ss%21"));
        let ActivationAction::Connect(ExternalConnectionRequest::Ssh {
            host,
            port,
            username,
            password,
            runtime_mode,
        }) = action
        else {
            panic!("expected SSH");
        };
        assert_eq!(host, "2001:db8::1");
        assert_eq!(port, 2222);
        assert_eq!(username.as_deref(), Some("domain\\user@realm"));
        assert_eq!(password.unwrap().expose_secret(), "p@ss%21");
        assert_eq!(runtime_mode, Some(SshRuntimeMode::Sftp));
        let raw = invocation(&["ssh://user:do-not-log@example.com"]);
        assert!(!format!("{raw:?}").contains("do-not-log"));
        assert!(!format!("{:?}", raw.parse()).contains("do-not-log"));
        assert!(matches!(
            parse_deep_link("ssh://user:@host"),
            Ok(ActivationAction::Connect(ExternalConnectionRequest::Ssh {
                password: Some(_),
                ..
            }))
        ));
    }

    #[test]
    fn routing_and_execution_share_options_and_keep_valid_batch_items() {
        let parsed = invocation(&[
            "--reuse-window",
            "ssh://host",
            "ssh://host?command=id",
            "telnet://host",
        ])
        .parse();
        assert_eq!(
            parsed.open_behavior,
            ActivationOpenBehavior::ReuseMostRecent
        );
        assert_eq!(parsed.actions.len(), 3);
        assert!(parsed.actions[0].is_ok());
        assert!(parsed.actions[1].is_err());
        assert!(parsed.actions[2].is_ok());
        assert_eq!(
            invocation(&[]).parse().open_behavior,
            ActivationOpenBehavior::ReuseMostRecent
        );
        assert_eq!(
            invocation(&["ssh://host"]).parse().open_behavior,
            ActivationOpenBehavior::ReuseMostRecent
        );
        assert_eq!(
            invocation(&["--reuse-window"]).parse().actions,
            vec![Ok(ActivationAction::Activate)]
        );
    }

    #[test]
    fn explicit_new_window_routes_activation_and_connections_to_a_new_workspace() {
        for args in [
            vec!["--new-window"],
            vec!["--new-window", "ssh://host"],
            vec!["telnet://host", "--new-window"],
            vec!["--new-window", "--local", "--cwd", "C:\\中文 目录"],
        ] {
            let parsed = invocation(&args).parse();
            assert_eq!(parsed.open_behavior, ActivationOpenBehavior::NewWindow);
            assert!(parsed.actions.iter().all(Result::is_ok));
            let wide = ActivationRequest {
                request_id: [7; 16],
                args: args
                    .iter()
                    .map(|arg| RawActivationArg::Wide(arg.encode_utf16().collect()))
                    .collect(),
            }
            .parse();
            assert_eq!(wide.open_behavior, parsed.open_behavior);
            assert_eq!(wide.actions, parsed.actions);
        }
        assert_eq!(
            invocation(&["--new-window"]).parse().actions,
            vec![Ok(ActivationAction::Activate)]
        );
        let mixed = invocation(&["--new-window", "ssh://host", "ssh://host?command=id"]).parse();
        assert_eq!(mixed.open_behavior, ActivationOpenBehavior::NewWindow);
        assert!(mixed.actions[0].is_ok());
        assert!(mixed.actions[1].is_err());
    }

    #[test]
    fn conflicting_window_options_reject_the_entire_invocation_in_either_order() {
        for args in [
            vec!["--new-window", "--reuse-window", "ssh://host"],
            vec!["telnet://host", "--reuse-window", "--local", "--new-window"],
        ] {
            let parsed = invocation(&args).parse();
            assert!(parsed.has_conflicting_window_options());
            assert_eq!(
                parsed.open_behavior,
                ActivationOpenBehavior::ReuseMostRecent
            );
            assert_eq!(
                parsed.actions,
                vec![Err(ActivationParseError::ConflictingWindowOptions)]
            );
            assert_eq!(
                parse_activation_request(&invocation(&args)),
                Err(ActivationParseError::ConflictingWindowOptions)
            );
            let wide = ActivationRequest {
                request_id: [8; 16],
                args: args
                    .iter()
                    .map(|arg| RawActivationArg::Wide(arg.encode_utf16().collect()))
                    .collect(),
            }
            .parse();
            assert_eq!(wide.actions, parsed.actions);
        }
    }

    #[test]
    fn local_shell_is_a_single_cli_program_and_never_a_link_parameter() {
        for program in ["pwsh.exe", r"C:\Program Files\中文\bash.exe", "/bin/zsh"] {
            let inline = format!("--shell={program}");
            for args in [
                vec![
                    "--reuse-window",
                    "--local",
                    "--shell",
                    program,
                    "--cwd",
                    r"D:\Projects",
                ],
                vec![&inline, "--cwd=D:\\Projects", "--local"],
            ] {
                let parsed = invocation(&args).parse();
                assert_eq!(
                    parsed.open_behavior,
                    ActivationOpenBehavior::ReuseMostRecent
                );
                assert_eq!(
                    parsed.actions,
                    vec![Ok(ActivationAction::Connect(
                        ExternalConnectionRequest::Local {
                            shell: Some(program.into()),
                            cwd: Some(r"D:\Projects".into()),
                        }
                    ))]
                );
            }
        }
        for key in ["shell", "args", "command"] {
            assert_eq!(
                parse_deep_link(&format!("nyaterm://connect/local?{key}=example")),
                Err(ActivationParseError::UnknownParameter)
            );
        }
    }

    #[test]
    fn invalid_shell_rejects_only_the_local_start() {
        for args in [
            vec!["--shell", "pwsh.exe"],
            vec!["--local", "--shell"],
            vec!["--local", "--shell", "--cwd=x"],
            vec!["--local", "--shell="],
            vec!["--local", "--shell", "  "],
            vec!["--local", "--shell", "bad\nshell"],
            vec!["--local", "--shell=bad\nshell"],
            vec!["--local", "--shell=x", "--shell", "y"],
        ] {
            let mut batch = vec!["ssh://host"];
            batch.extend(args);
            assert!(matches!(
                invocation(&batch).parse().actions.as_slice(),
                [
                    Ok(ActivationAction::Connect(
                        ExternalConnectionRequest::Ssh { .. }
                    )),
                    Err(ActivationParseError::InvalidShell)
                ]
            ));
        }
    }

    #[test]
    fn local_invocation_preserves_spaces_unicode_and_literal_directory() {
        let expected = ActivationAction::Connect(ExternalConnectionRequest::Local {
            shell: None,
            cwd: Some("C:\\中文 目录".into()),
        });
        assert_eq!(
            parse_activation_request(&invocation(&["--local", "--cwd", "C:\\中文 目录"])),
            Ok(vec![expected.clone()])
        );
        assert_eq!(
            parse_activation_request(&invocation(&[
                "--cwd=C:\\中文 目录",
                "--local",
                "--reuse-window"
            ])),
            Ok(vec![expected.clone()])
        );
        assert_eq!(
            parse_deep_link(
                "NYATERM://CONNECT/LOCAL?cwd=C%3A%5C%E4%B8%AD%E6%96%87%20%E7%9B%AE%E5%BD%95"
            ),
            Ok(expected)
        );
        for args in [
            vec!["--cwd", "x"],
            vec!["--local", "--cwd="],
            vec!["--local", "--cwd"],
            vec!["--cwd", "--local"],
            vec!["--local", "--local"],
            vec!["--local", "--cwd=x", "--cwd=y"],
            vec!["--reuse-window", "--reuse-window"],
            vec!["--new-window", "--new-window"],
        ] {
            assert!(parse_activation_request(&invocation(&args)).is_err());
        }
    }

    #[test]
    fn all_modes_and_strict_rejections_apply_to_both_ssh_url_forms() {
        for mode in ["standard", "terminal", "sftp"] {
            for link in [
                format!("ssh://host?mode={mode}"),
                format!("nyaterm-preview://connect/ssh?host=host&mode={mode}"),
            ] {
                assert!(matches!(
                    parse_deep_link(&link),
                    Ok(ActivationAction::Connect(ExternalConnectionRequest::Ssh {
                        runtime_mode: Some(_),
                        ..
                    }))
                ));
            }
        }
        for link in [
            "ssh://a:%FF@host",
            "ssh://a:%GG@host",
            "ssh://a%00@host",
            "ssh://host?mode=bad",
            "ssh://host?mode=sftp&mode=terminal",
            "ssh://host?proxy=x",
            "ssh://host?private_key=x",
            "ssh://host?forward=x",
            "nyaterm://connect/local?cwd=",
            "nyaterm://connect/local?command=id",
        ] {
            assert!(parse_deep_link(link).is_err());
        }
        assert!(matches!(
            parse_deep_link(&format!("ssh://{}", "x".repeat(super::MAX_DEEP_LINK_BYTES))),
            Err(ActivationParseError::LinkTooLong)
        ));
    }

    #[test]
    fn empty_request_activates_without_connecting() {
        let request = ActivationRequest {
            request_id: [1; 16],
            args: Vec::new(),
        };
        assert_eq!(
            parse_activation_request(&request),
            Ok(vec![ActivationAction::Activate])
        );
    }

    #[test]
    fn parses_strict_ssh_telnet_and_nyaterm_links() {
        assert_eq!(
            parse_deep_link("ssh://alice@example.com:2200"),
            Ok(ActivationAction::Connect(ExternalConnectionRequest::Ssh {
                host: "example.com".to_string(),
                port: 2200,
                username: Some("alice".to_string()),
                password: None,
                runtime_mode: None,
            }))
        );
        assert_eq!(
            parse_deep_link("telnet://[2001:db8::1]"),
            Ok(ActivationAction::Connect(
                ExternalConnectionRequest::Telnet {
                    host: "2001:db8::1".to_string(),
                    port: 23,
                }
            ))
        );
        assert_eq!(
            parse_deep_link("nyaterm://connect/ssh?host=example.com&port=22&username=deploy"),
            Ok(ActivationAction::Connect(ExternalConnectionRequest::Ssh {
                host: "example.com".to_string(),
                port: 22,
                username: Some("deploy".to_string()),
                password: None,
                runtime_mode: None,
            }))
        );
        assert_eq!(
            parse_deep_link("nyaterm://connect/telnet?host=example.com"),
            Ok(ActivationAction::Connect(
                ExternalConnectionRequest::Telnet {
                    host: "example.com".to_string(),
                    port: 23,
                }
            ))
        );
    }

    #[test]
    fn connection_root_slashes_preserve_targets_and_ssh_options() {
        for scheme in ["telnet", "ssh", "mosh", "et"] {
            for authority in [
                "192.0.2.1:32769",
                "example.com",
                "[2001:db8::1]",
                "[2001:db8::1]:32769",
            ] {
                let link = format!("{scheme}://{authority}");
                let expected = parse_deep_link(&link).unwrap();
                assert_eq!(parse_deep_link(&format!("{link}/")), Ok(expected));
            }
        }
        for link in [
            "SSH://alice:p%40ss@example.com:2222",
            "ssh://alice@[2001:db8::1]:2222",
        ] {
            assert_eq!(
                parse_deep_link(&format!("{link}/?mode=sftp")),
                Ok(parse_deep_link(&format!("{link}?mode=sftp")).unwrap()),
            );
        }
    }

    #[test]
    fn root_slash_compatibility_does_not_accept_paths_or_unsupported_components() {
        for scheme in ["telnet", "ssh", "mosh", "et"] {
            for suffix in [
                "/command",
                "//",
                "/.",
                "/..",
                "/command/..",
                "/%2e",
                "/%2E%2e",
                "/%2f",
                "/?command=id",
                "/#fragment",
            ] {
                let link = format!("{scheme}://example.com{suffix}");
                assert!(parse_deep_link(&link).is_err(), "accepted {link}");
            }
            for authority in ["example.com:0", "example.com:", "example.com:65536"] {
                let link = format!("{scheme}://{authority}/");
                assert!(parse_deep_link(&link).is_err(), "accepted {link}");
            }
        }
        for link in [
            "telnet://alice@example.com/",
            "telnet://alice:password@example.com/",
            "telnet://example.com/?",
            "mosh://alice:password@example.com/",
            "et://alice:password@example.com/",
            "mosh://example.com/?mode=sftp",
            "et://example.com/?mode=sftp",
        ] {
            assert!(parse_deep_link(link).is_err(), "accepted {link}");
        }
    }

    #[test]
    fn shell_telnet_root_slash_parses_in_native_argument_encodings() {
        let link = "telnet://192.0.2.1:32769/";
        for arg in [
            RawActivationArg::Bytes(link.as_bytes().to_vec()),
            RawActivationArg::Wide(link.encode_utf16().collect()),
        ] {
            let request = ActivationRequest {
                request_id: [8; 16],
                args: vec![arg],
            };
            assert_eq!(
                parse_activation_request(&request),
                Ok(vec![ActivationAction::Connect(
                    ExternalConnectionRequest::Telnet {
                        host: "192.0.2.1".into(),
                        port: 32769,
                    }
                )]),
            );
        }
    }

    #[test]
    fn preview_scheme_reuses_connection_validation_without_relaxing_security() {
        for suffix in [
            "connect/ssh?host=example.com&port=2200&username=deploy",
            "connect/telnet?host=example.com",
        ] {
            assert_eq!(
                parse_deep_link(&format!("nyaterm-preview://{suffix}")),
                parse_deep_link(&format!("nyaterm://{suffix}"))
            );
            assert!(parse_deep_link(&format!("nyaterm-preview://{suffix}")).is_ok());
        }
        for suffix in [
            "user:password@connect/ssh?host=example.com",
            "connect/ssh?host=a&host=b",
            "connect/ssh?host=a&command=id",
            "connect/ssh?host=a&password=secret",
            "connect/ssh?host=%00example.com",
            "connect/ssh?host=%GG",
            "connect/ssh?host=example.com%2Fother",
            "connect/ssh?host=a&port=0",
            "connect/ssh?host=a&port=65536",
            "connect/rdp?host=a",
            "connect/telnet?host=a&username=user",
            "connect/ssh?host=a#fragment",
        ] {
            let stable = parse_deep_link(&format!("nyaterm://{suffix}"));
            assert!(stable.is_err());
            assert_eq!(
                parse_deep_link(&format!("nyaterm-preview://{suffix}")),
                stable
            );
        }
        assert!(parse_deep_link("NYATERM-PREVIEW://connect/ssh?host=a").is_ok());
    }

    #[test]
    fn raw_byte_and_wide_arguments_share_the_same_parser() {
        let expected = ActivationAction::Connect(ExternalConnectionRequest::Ssh {
            host: "example.com".to_string(),
            port: 22,
            username: None,
            password: None,
            runtime_mode: None,
        });
        for arg in [
            RawActivationArg::Bytes(b"ssh://example.com".to_vec()),
            RawActivationArg::Wide("ssh://example.com".encode_utf16().collect()),
        ] {
            let request = ActivationRequest {
                request_id: [2; 16],
                args: vec![arg],
            };
            assert_eq!(
                parse_activation_request(&request),
                Ok(vec![expected.clone()])
            );
        }
    }

    #[test]
    fn rejects_credentials_suffixes_and_noncanonical_schemes() {
        for link in [
            "telnet://alice@example.com",
            "ssh://example.com/command",
            "ssh://example.com?command=id",
            "ssh://example.com:0",
            "ssh://example.com:",
            "telnet://example.com:0",
            "telnet://example.com#fragment",
            "https://example.com",
            "nyaterm://user@connect/ssh?host=example.com",
        ] {
            assert!(parse_deep_link(link).is_err(), "accepted {link}");
        }
    }

    #[test]
    fn rejects_unknown_duplicate_and_unsafe_query_values() {
        assert_eq!(
            parse_deep_link("nyaterm://connect/ssh?host=a&host=b"),
            Err(ActivationParseError::DuplicateParameter)
        );
        for link in [
            "nyaterm://connect/ssh?host=a&password=secret",
            "nyaterm://connect/ssh?host=a&command=id",
            "nyaterm://connect/ssh?host=%00example.com",
            "nyaterm://connect/ssh?host=%GG",
            "nyaterm://connect/ssh?host=example.com%2Fother",
            "nyaterm://connect/rdp?host=example.com",
            "nyaterm://connect/telnet?host=a&username=user",
        ] {
            assert!(parse_deep_link(link).is_err(), "accepted {link}");
        }
    }

    #[test]
    fn rejects_invalid_os_text_and_action_floods() {
        let invalid_bytes = ActivationRequest {
            request_id: [3; 16],
            args: vec![RawActivationArg::Bytes(vec![0xff])],
        };
        assert_eq!(
            parse_activation_request(&invalid_bytes),
            Err(ActivationParseError::InvalidTextEncoding)
        );
        let invalid_wide = ActivationRequest {
            request_id: [4; 16],
            args: vec![RawActivationArg::Wide(vec![0xd800])],
        };
        assert_eq!(
            parse_activation_request(&invalid_wide),
            Err(ActivationParseError::InvalidTextEncoding)
        );
        let flooded = ActivationRequest {
            request_id: [5; 16],
            args: vec![
                RawActivationArg::Bytes(b"ssh://example.com".to_vec());
                MAX_ACTIVATION_ACTIONS + 1
            ],
        };
        assert_eq!(
            parse_activation_request(&flooded),
            Err(ActivationParseError::TooManyActions)
        );
    }
}

#[cfg(test)]
mod spice_tests {
    use crate::activation::{
        ActivationAction, ActivationRequest, ExternalConnectionRequest, parse_deep_link,
    };
    #[test]
    fn spice_activation_accepts_native_paths_and_local_file_urls_without_exposing_them() {
        let path = std::env::temp_dir().join("private-ticket.vv");
        let request = ActivationRequest::from_os_args([0; 16], [path.clone().into_os_string()]);
        let action = request.parse().actions.remove(0).unwrap();
        assert!(matches!(
            action,
            ActivationAction::Connect(ExternalConnectionRequest::SpiceFile { .. })
        ));
        assert!(!format!("{action:?}").contains("private-ticket"));
        let url = url::Url::from_file_path(&path).unwrap();
        assert_eq!(parse_deep_link(url.as_str()).unwrap(), action);
        assert!(parse_deep_link("file://remote-host/private.vv").is_err());
        assert!(parse_deep_link(&format!("{url}?password=hidden")).is_err());
        assert!(parse_deep_link("file:///tmp/unsafe.exe").is_err());
    }
}
