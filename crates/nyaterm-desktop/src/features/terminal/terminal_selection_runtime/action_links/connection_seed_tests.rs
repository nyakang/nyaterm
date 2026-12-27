use nyaterm_connections_gpui::models::ConnectionKindTab;
use nyaterm_core::models::connection_batch::ConnectionBatchKind;

use super::action_link_connection_seed;

#[test]
fn an_ssh_seed_carries_the_host_and_port_and_no_url() {
    let seed = action_link_connection_seed(ConnectionBatchKind::Ssh, "nas.lan", 22);
    assert_eq!(seed.kind, ConnectionKindTab::Ssh);
    assert_eq!(seed.host.as_deref(), Some("nas.lan"));
    assert_eq!(seed.url, None);
    assert_eq!(seed.port, Some(22));
    assert_eq!(seed.name.as_deref(), Some("nas.lan (SSH)"));
}

#[test]
fn a_browser_seed_carries_the_url_its_port_implies() {
    let https = action_link_connection_seed(ConnectionBatchKind::Browser, "nas.lan", 443);
    assert_eq!(https.kind, ConnectionKindTab::Browser);
    assert_eq!(https.host, None);
    assert_eq!(https.url.as_deref(), Some("https://nas.lan"));
    assert_eq!(https.port, Some(443));

    let http = action_link_connection_seed(ConnectionBatchKind::Browser, "nas.lan", 80);
    assert_eq!(http.url.as_deref(), Some("http://nas.lan"));

    // A port the scheme does not imply is kept in the URL.
    let custom = action_link_connection_seed(ConnectionBatchKind::Browser, "nas.lan", 8080);
    assert_eq!(custom.url.as_deref(), Some("http://nas.lan:8080"));
}
