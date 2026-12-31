use crate::models::QuickSwitchItem;
use nyaterm_core::{
    ConnectionType,
    quick_switch::{QuickSwitchSearchIndex as Index, QuickSwitchSearchRecord},
};

#[derive(Default)]
pub(in crate::features) struct QuickSwitchSearchIndex {
    items: Vec<QuickSwitchItem>,
    index: Index,
}
impl QuickSwitchSearchIndex {
    pub(in crate::features) fn new(items: Vec<QuickSwitchItem>) -> Self {
        let records = items
            .iter()
            .map(|item| QuickSwitchSearchRecord {
                title: item.title(),
                subtitle: item.subtitle(),
                endpoint: match item {
                    QuickSwitchItem::Session { endpoint, .. }
                    | QuickSwitchItem::Connection { endpoint, .. } => {
                        endpoint.as_ref().map(|(host, port)| (host.as_str(), *port))
                    }
                    _ => None,
                },
                active: matches!(
                    item,
                    QuickSwitchItem::Session { active: true, .. }
                        | QuickSwitchItem::Pending { active: true, .. }
                ),
                detail: match item {
                    QuickSwitchItem::Connection { description, .. } => description.as_deref(),
                    QuickSwitchItem::Pending { search_detail, .. } => search_detail.as_deref(),
                    _ => None,
                },
            })
            .collect::<Vec<_>>();
        let index = Index::new(&records);
        Self { items, index }
    }
    pub(in crate::features) fn is_empty(&self) -> bool {
        self.index.is_empty()
    }
    pub(in crate::features) fn replace_if_changed(&mut self, items: Vec<QuickSwitchItem>) -> bool {
        if self.items == items {
            return false;
        }
        *self = Self::new(items);
        true
    }

    pub(in crate::features) fn search_with_saved(
        &self,
        saved: &Self,
        query: &str,
    ) -> Vec<QuickSwitchItem> {
        self.index
            .search_with_saved(&saved.index, query)
            .into_iter()
            .map(|i| {
                if i < self.items.len() {
                    self.items[i].clone()
                } else {
                    saved.items[i - self.items.len()].clone()
                }
            })
            .collect()
    }
}
#[cfg(test)]
pub(super) fn filter_quick_switch_items(
    items: Vec<QuickSwitchItem>,
    query: &str,
) -> Vec<QuickSwitchItem> {
    QuickSwitchSearchIndex::new(items).search_with_saved(&QuickSwitchSearchIndex::default(), query)
}

pub(super) fn connection_endpoint(config: &ConnectionType) -> Option<(String, u16)> {
    let (host, port) = match config {
        ConnectionType::Et { host, port, .. }
        | ConnectionType::Mosh { host, port, .. }
        | ConnectionType::Ssh { host, port, .. }
        | ConnectionType::Sftp { host, port, .. }
        | ConnectionType::Telnet { host, port, .. }
        | ConnectionType::Rdp { host, port, .. }
        | ConnectionType::Vnc { host, port, .. }
        | ConnectionType::Ftp { host, port, .. } => Some((host.as_str(), *port)),
        // A browser target is not a host:port pair this search indexes.
        ConnectionType::Browser { .. } => None,
        ConnectionType::Adb {
            device: nyaterm_core::models::android::AdbDeviceSelector::Tcp { host, port },
            ..
        } => Some((host.as_str(), *port)),
        ConnectionType::Spice {
            endpoint, settings, ..
        } => {
            let port = if settings.security.require_tls {
                endpoint.tls_port
            } else {
                endpoint.port.or(endpoint.tls_port)
            };
            port.map(|port| (endpoint.host.expose_secret(), port))
        }
        ConnectionType::Adb { .. }
        | ConnectionType::LocalTerminal { .. }
        | ConnectionType::Serial { .. } => None,
    }?;
    Some((host.to_owned(), port))
}

#[cfg(test)]
mod tests {
    use super::{QuickSwitchSearchIndex, filter_quick_switch_items};
    use crate::models::QuickSwitchItem;

    fn session(title: &str, host: Option<&str>, port: u16) -> QuickSwitchItem {
        QuickSwitchItem::Session {
            id: title.into(),
            title: title.into(),
            subtitle: "SSH - abc123".into(),
            active: false,
            endpoint: host.map(|host| (host.into(), port)),
        }
    }

    fn titles(items: Vec<QuickSwitchItem>, query: &str) -> Vec<String> {
        filter_quick_switch_items(items, query)
            .iter()
            .map(|item| item.title().to_owned())
            .collect()
    }

    #[test]
    fn independent_indexes_track_endpoint_and_pending_changes_and_resolve_saved_ids() {
        let saved = QuickSwitchSearchIndex::new(vec![QuickSwitchItem::Connection {
            id: "saved-id".into(),
            title: "server".into(),
            subtitle: "SSH".into(),
            endpoint: Some(("203.0.113.17".into(), 2222)),
            description: Some("production".into()),
        }]);
        let mut live = QuickSwitchSearchIndex::default();
        let row = session("server", Some("203.0.113.17"), 22);
        assert!(live.replace_if_changed(vec![row.clone()]));
        assert!(!live.replace_if_changed(vec![row]));
        assert!(live.replace_if_changed(vec![session("server", Some("203.0.113.17"), 2222)]));
        let both = live.search_with_saved(&saved, ":2222");
        assert_eq!(
            both.iter().map(QuickSwitchItem::id).collect::<Vec<_>>(),
            ["session:server", "connection:saved-id"]
        );
        let pending = |failed| QuickSwitchItem::Pending {
            request_id: "server".into(),
            title: "server".into(),
            subtitle: "SSH".into(),
            active: false,
            failed,
            search_detail: failed.then(|| "expired".into()),
        };
        assert!(live.replace_if_changed(vec![pending(false)]));
        assert!(live.replace_if_changed(vec![pending(true)]));
        assert_eq!(
            live.search_with_saved(&saved, "expired")[0].id(),
            "session:server"
        );
        assert_eq!(
            live.search_with_saved(&saved, "production")[0].id(),
            "connection:saved-id"
        );
    }

    #[test]
    fn numeric_ip_matching_is_contiguous_and_does_not_fallback_to_fuzzy() {
        let items = vec![
            session("target", Some("10.26.21.28"), 22),
            session("other", Some("10.26.113.28"), 22),
        ];
        assert_eq!(titles(items, "2128"), ["target"]);
        assert!(titles(vec![session("other", Some("10.26.113.28"), 22)], "2128").is_empty());
        assert_eq!(
            titles(vec![session("second", Some("192.168.2.128"), 22)], "2128"),
            ["second"]
        );
    }

    #[test]
    fn dotted_address_preserves_segment_boundaries() {
        let items = vec![
            session("target", Some("10.26.21.28"), 22),
            session("false-positive", Some("10.2.62.1"), 22),
        ];
        assert_eq!(titles(items, "10.26.21"), ["target"]);
    }

    #[test]
    fn digits_do_not_match_across_unrelated_fields_or_session_ids() {
        let mut split = session("node2", None, 22);
        if let QuickSwitchItem::Session { subtitle, .. } = &mut split {
            *subtitle = "128".into();
        }
        let items = vec![
            split,
            session("node2128", None, 22),
            session("regular", Some("10.26.113.28"), 22),
        ];
        assert_eq!(titles(items, "2128"), ["node2128"]);
    }

    #[test]
    fn port_matches_exactly_and_supports_explicit_syntax() {
        let items = vec![
            session("port22", Some("10.1.1.1"), 22),
            session("port2222", Some("10.1.1.2"), 2222),
        ];
        assert_eq!(titles(items.clone(), ":2222"), ["port2222"]);
        assert_eq!(titles(items, "10.1.1.2:2222"), ["port2222"]);
    }

    #[test]
    fn name_fuzzy_and_multiple_and_terms_are_supported() {
        let items = vec![
            session("production", Some("10.26.21.28"), 22),
            session("proxy", Some("10.26.113.28"), 22),
        ];
        assert_eq!(titles(items.clone(), "prd"), ["production"]);
        assert_eq!(titles(items, "prod 2128"), ["production"]);
    }

    #[test]
    fn mixed_name_and_digits_never_fuzzy_match_scattered_numbers() {
        let items = vec![
            session("node2x1x2x8", None, 22),
            session("node2128", None, 22),
        ];
        assert_eq!(titles(items, "node2128"), ["node2128"]);
    }

    #[test]
    fn relevance_then_active_then_catalog_order() {
        let mut active = session("prod", None, 22);
        if let QuickSwitchItem::Session { active: flag, .. } = &mut active {
            *flag = true;
        }
        let items = vec![
            session("production", None, 22),
            active,
            session("product", None, 22),
        ];
        assert_eq!(titles(items, "prod"), ["prod", "production", "product"]);
    }

    #[test]
    fn empty_query_preserves_catalog_order_and_nonempty_limits_results() {
        let items = (0..60)
            .map(|i| session(&format!("node-{i}"), None, 22))
            .collect::<Vec<_>>();
        assert_eq!(filter_quick_switch_items(items.clone(), " ").len(), 50);
        assert_eq!(filter_quick_switch_items(items, "node").len(), 50);
    }

    #[test]
    fn ipv6_full_address_matches_equivalent_canonical_form() {
        assert_eq!(
            titles(
                vec![session("ipv6", Some("2001:0db8::1"), 22)],
                "2001:db8::1"
            ),
            ["ipv6"]
        );
    }
}
