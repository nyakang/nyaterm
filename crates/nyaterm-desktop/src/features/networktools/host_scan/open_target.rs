//! Turning an open cell into a session.
//!
//! A scan mostly rediscovers devices the user already has connections for, so
//! clicking an open port first looks for the saved connection that already
//! dials that address with that connection type. Creating a second connection
//! for the same host would split later edits between two entries and duplicate
//! the list, so the prefilled editor is only the fallback.

use std::collections::HashMap;
use std::net::Ipv4Addr;

use gpui::Context;
use nyaterm_connections_gpui::models::ConnectionKindTab;
use nyaterm_core::models::connection_batch::ConnectionBatchKind;
use nyaterm_core::{ConnectionType, SavedConnection};
use nyaterm_i18n::t;

use crate::features::NyaTermApp;
use crate::features::session::SavedConnectionStartOptions;

pub(in crate::features) use nyaterm_networktools_gpui::tables::host_scan::HostScanTarget;

/// Open the saved connection for this endpoint, or the prefilled editor.
///
/// The session is started without a window on purpose: this runs from the scan
/// window, and handing focus to a terminal that belongs to another window would
/// focus nothing. The scan window keeps focus and the new tab appears behind it.
pub(in crate::features) fn open_target(
    app: &mut NyaTermApp,
    target: &HostScanTarget,
    cx: &mut Context<NyaTermApp>,
) {
    if let Some(connection) = matching_saved_connection(app.connection_state.connections(), target)
    {
        let name = connection.name.clone();
        app.continue_saved_connection_start(connection, SavedConnectionStartOptions::default(), cx);
        app.shell.set_status(
            t!("networktools.hostScan.openedExisting", name = name.as_str()).to_string(),
        );
        cx.notify();
        return;
    }

    let kind = ConnectionKindTab::from_batch_kind(target.kind);
    // A browser connection carries a URL instead of a host and port, so the
    // seeded field differs by kind.
    let browser = kind == ConnectionKindTab::Browser;
    let seed = crate::models::ConnectionEditorSeed {
        kind,
        host: (!browser).then(|| target.ip.to_string()),
        url: browser.then(|| {
            let scheme = if target.port == 443 { "https" } else { "http" };
            format!("{scheme}://{}", target.ip)
        }),
        port: Some(target.port),
        name: Some(match target.hostname.as_deref() {
            Some(hostname) => format!("{hostname} ({})", kind.label()),
            None => format!("{} ({})", target.ip, kind.label()),
        }),
    };
    app.open_connection_editor_prefilled(seed, cx);
}

/// The saved connection that already dials the scanned endpoint.
///
/// Matching looks at the connection type, the stored address and the port only.
/// Neither the connection's display name nor the name the scan resolved takes
/// part, so reuse does not depend on reverse DNS answering. The first match
/// wins, which is the least surprising choice when a catalog holds several
/// entries for one endpoint.
pub(in crate::features) fn matching_saved_connection(
    connections: &[SavedConnection],
    target: &HostScanTarget,
) -> Option<SavedConnection> {
    let endpoint = (target.kind, target.ip, target.port);
    connections
        .iter()
        .find(|connection| saved_endpoint(&connection.config) == Some(endpoint))
        .cloned()
}

type EndpointNames = HashMap<(ConnectionBatchKind, Ipv4Addr, u16), String>;

/// Reuse labels between result frames. Clicks still resolve against the live catalog.
#[derive(Default)]
pub(in crate::features::networktools) struct EndpointLabels {
    revision: Option<u64>,
    names: std::rc::Rc<EndpointNames>,
}

impl EndpointLabels {
    pub(in crate::features::networktools) fn read(
        &mut self,
        state: &crate::features::connections::ConnectionFeatureState,
    ) -> std::rc::Rc<EndpointNames> {
        let revision = state.catalog_revisions().0;
        if self.revision != Some(revision) {
            self.names = std::rc::Rc::new(existing_endpoints(state.connections()));
            self.revision = Some(revision);
        }
        self.names.clone()
    }
}

/// Name of the saved connection behind every endpoint.
///
/// The cells are pure presentation and cannot read the catalog themselves, so
/// the window builds this once per catalog revision to decide between "open" and "new".
/// The key is the same triple [`matching_saved_connection`] compares, and the
/// first connection for an endpoint wins, so the tooltip can never promise a
/// different connection than the click opens.
fn existing_endpoints(
    connections: &[SavedConnection],
) -> HashMap<(ConnectionBatchKind, Ipv4Addr, u16), String> {
    let mut endpoints = HashMap::new();
    for connection in connections {
        let Some(endpoint) = saved_endpoint(&connection.config) else {
            continue;
        };
        endpoints
            .entry(endpoint)
            .or_insert_with(|| connection.name.clone());
    }
    endpoints
}

/// The connection type, address and port a stored connection dials.
///
/// A connection saved with a host name has no address to compare against a
/// scan result, so it never matches and its cell keeps offering to create a
/// new connection.
fn saved_endpoint(config: &ConnectionType) -> Option<(ConnectionBatchKind, Ipv4Addr, u16)> {
    let (kind, host, port) = match config {
        ConnectionType::Ssh { host, port, .. }
        | ConnectionType::Telnet { host, port, .. }
        | ConnectionType::Rdp { host, port, .. }
        | ConnectionType::Vnc { host, port, .. }
        | ConnectionType::Ftp { host, port, .. } => (
            ConnectionBatchKind::from_config(config),
            host.as_str(),
            *port,
        ),
        // A browser stores a URL, so its port is the one the URL implies.
        ConnectionType::Browser { url, .. } => (
            ConnectionBatchKind::Browser,
            nyaterm_core::browser::browser_url_host(url)?,
            browser_port(url),
        ),
        // SPICE keeps its address in a secret wrapper this crate cannot read
        // without pulling in the secrecy API, and the remaining kinds own no
        // TCP port a scan could have opened.
        _ => return None,
    };
    Some((kind, host.trim().parse().ok()?, port))
}

/// The connection type, host and port a stored connection dials, as text.
///
/// Unlike [`saved_endpoint`] the address stays exactly the text the user saved,
/// so a connection stored with a host name can match a terminal link that
/// spells the same name. Nothing is resolved: matching never blocks on DNS.
/// SPICE keeps its address in a secret wrapper and the remaining kinds own no
/// TCP endpoint at all, so they never match.
fn text_endpoint(config: &ConnectionType) -> Option<(ConnectionBatchKind, String, u16)> {
    let (kind, host, port) = match config {
        ConnectionType::Ssh { host, port, .. }
        | ConnectionType::Telnet { host, port, .. }
        | ConnectionType::Rdp { host, port, .. }
        | ConnectionType::Vnc { host, port, .. }
        | ConnectionType::Ftp { host, port, .. }
        | ConnectionType::Sftp { host, port, .. } => (
            ConnectionBatchKind::from_config(config),
            host.clone(),
            *port,
        ),
        // A browser stores a URL, so its port is the one the URL implies.
        ConnectionType::Browser { url, .. } => (
            ConnectionBatchKind::Browser,
            nyaterm_core::browser::browser_url_host(url)?.to_string(),
            browser_port(url),
        ),
        _ => return None,
    };
    Some((kind, host.trim().to_ascii_lowercase(), port))
}

/// The saved connection that already dials a terminal `host:port` link.
///
/// The type the port implies breaks ties: a `22` link prefers the saved SSH
/// connection over a saved SFTP one on the same address. Without such a tie the
/// first connection in catalog order wins, which is the least surprising choice
/// when several entries share one endpoint.
pub(in crate::features) fn matching_connection_for_text_endpoint(
    connections: &[SavedConnection],
    host: &str,
    port: u16,
    kind_hint: Option<ConnectionBatchKind>,
) -> Option<SavedConnection> {
    let host = host.trim().to_ascii_lowercase();
    let mut first = None;
    for connection in connections {
        let Some((kind, saved_host, saved_port)) = text_endpoint(&connection.config) else {
            continue;
        };
        if saved_port != port || saved_host != host {
            continue;
        }
        if Some(kind) == kind_hint {
            return Some(connection.clone());
        }
        if first.is_none() {
            first = Some(connection.clone());
        }
    }
    first
}

/// The port a stored browser URL implies: an explicit one wins over the scheme
/// default, exactly like a browser would read it.
fn browser_port(url: &str) -> u16 {
    let Some((scheme, rest)) = url.split_once("://") else {
        return 0;
    };
    let authority = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .trim();
    if let Some((_, port)) = authority.rsplit_once(':')
        && let Ok(port) = port.parse::<u16>()
    {
        return port;
    }
    if scheme.eq_ignore_ascii_case("https") {
        443
    } else {
        80
    }
}

#[cfg(test)]
mod tests {
    use super::{browser_port, saved_endpoint};
    use nyaterm_core::models::connection_batch::ConnectionBatchKind;
    use nyaterm_core::{ConnectionType, SavedConnection};
    use std::net::Ipv4Addr;

    fn config(json: serde_json::Value) -> ConnectionType {
        serde_json::from_value(json).expect("connection config fixture")
    }

    /// The key the scan table looks up for one scanned endpoint.
    fn scanned(
        kind: ConnectionBatchKind,
        port: u16,
    ) -> Option<(ConnectionBatchKind, Ipv4Addr, u16)> {
        Some((kind, Ipv4Addr::new(10, 0, 0, 5), port))
    }

    #[test]
    fn a_saved_connection_on_the_same_address_and_port_matches() {
        let ssh = config(serde_json::json!({
            "type": "ssh",
            "host": "10.0.0.5",
            "port": 2222,
            "username": "root",
        }));
        assert_eq!(
            saved_endpoint(&ssh),
            scanned(ConnectionBatchKind::Ssh, 2222)
        );
        // The same address on another port is a different connection.
        assert_ne!(saved_endpoint(&ssh), scanned(ConnectionBatchKind::Ssh, 22));
    }

    #[test]
    fn another_protocol_on_the_same_address_and_port_does_not_match() {
        let telnet = config(serde_json::json!({
            "type": "telnet",
            "host": "10.0.0.5",
            "port": 22,
        }));
        assert_ne!(
            saved_endpoint(&telnet),
            scanned(ConnectionBatchKind::Ssh, 22)
        );
        assert_eq!(
            saved_endpoint(&telnet),
            scanned(ConnectionBatchKind::Telnet, 22)
        );
    }

    #[test]
    fn a_connection_saved_with_a_host_name_has_no_address_to_match() {
        let ssh = config(serde_json::json!({
            "type": "ssh",
            "host": "nas.lan",
            "port": 22,
            "username": "root",
        }));
        assert_eq!(saved_endpoint(&ssh), None);
    }

    #[test]
    fn browser_urls_map_back_to_the_scanned_endpoint() {
        let browser = config(serde_json::json!({
            "type": "browser",
            "url": "https://10.0.0.5/console",
        }));
        assert_eq!(
            saved_endpoint(&browser),
            scanned(ConnectionBatchKind::Browser, 443)
        );
        assert_ne!(
            saved_endpoint(&browser),
            scanned(ConnectionBatchKind::Browser, 80)
        );

        let named = config(serde_json::json!({
            "type": "browser",
            "url": "https://nas.lan",
        }));
        assert_eq!(saved_endpoint(&named), None);
    }

    #[test]
    fn a_browser_url_port_comes_from_the_url_then_the_scheme() {
        assert_eq!(browser_port("https://10.0.0.5"), 443);
        assert_eq!(browser_port("http://10.0.0.5/console"), 80);
        assert_eq!(browser_port("http://10.0.0.5:8080/admin"), 8080);
        assert_eq!(browser_port("HTTPS://10.0.0.5"), 443);
        assert_eq!(browser_port("not a url"), 0);
    }

    fn saved(name: &str, mut value: serde_json::Value) -> SavedConnection {
        value["id"] = serde_json::json!(name);
        value["name"] = serde_json::json!(name);
        serde_json::from_value(value).expect("saved connection fixture")
    }

    #[test]
    fn a_link_matches_a_connection_spelled_the_same_way_on_the_same_port() {
        let ssh = saved(
            "nas",
            serde_json::json!({
                "type": "ssh",
                "host": " NAS.LAN ",
                "port": 22,
                "username": "root",
            }),
        );
        let all = std::slice::from_ref(&ssh);
        assert_eq!(
            super::matching_connection_for_text_endpoint(
                all,
                "nas.lan",
                22,
                Some(ConnectionBatchKind::Ssh)
            )
            .map(|connection| connection.name),
            Some("nas".to_string())
        );
        // The same name on another port is a different endpoint.
        assert_eq!(
            super::matching_connection_for_text_endpoint(all, "nas.lan", 2222, None),
            None
        );
        // A different host never matches.
        assert_eq!(
            super::matching_connection_for_text_endpoint(all, "other.lan", 22, None),
            None
        );
    }

    #[test]
    fn the_port_hint_breaks_ties_between_types_on_one_endpoint() {
        let sftp = saved(
            "sftp",
            serde_json::json!({"type": "sftp", "host": "10.0.0.5", "port": 22}),
        );
        let ssh = saved(
            "ssh",
            serde_json::json!({
                "type": "ssh",
                "host": "10.0.0.5",
                "port": 22,
                "username": "root",
            }),
        );
        let all = vec![sftp, ssh];
        assert_eq!(
            super::matching_connection_for_text_endpoint(
                &all,
                "10.0.0.5",
                22,
                Some(ConnectionBatchKind::Ssh)
            )
            .map(|connection| connection.name),
            Some("ssh".to_string())
        );
        // Without a hint the first catalog entry wins.
        assert_eq!(
            super::matching_connection_for_text_endpoint(&all, "10.0.0.5", 22, None)
                .map(|connection| connection.name),
            Some("sftp".to_string())
        );
    }

    #[test]
    fn a_browser_connection_matches_the_endpoint_its_url_implies() {
        let browser = saved(
            "console",
            serde_json::json!({"type": "browser", "url": "https://NAS.lan:8443/console"}),
        );
        let all = std::slice::from_ref(&browser);
        assert_eq!(
            super::matching_connection_for_text_endpoint(all, "nas.lan", 8443, None)
                .map(|connection| connection.name),
            Some("console".to_string())
        );
        assert_eq!(
            super::matching_connection_for_text_endpoint(all, "nas.lan", 443, None),
            None
        );
    }
}
