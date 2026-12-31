//! Group headers retain counts while only expanded groups borrow row data.
use std::collections::HashMap;

use gpui::SharedString;
use nyaterm_core::{ProxyConfig, ProxyGroup, TunnelConfig, TunnelGroup};

use crate::models::NetworkTab;

pub struct Section<'a, G, T> {
    pub id: String,
    pub label: String,
    pub group: Option<&'a G>,
    pub item_count: usize,
    pub collapsed: bool,
    pub visible: Vec<&'a T>,
}

pub type TunnelSection<'a> = Section<'a, TunnelGroup, TunnelConfig>;
pub type ProxySection<'a> = Section<'a, ProxyGroup, ProxyConfig>;

pub fn tunnel_sections<'a>(
    tunnels: &'a [TunnelConfig],
    groups: &'a [TunnelGroup],
    ungrouped_label: impl Into<SharedString>,
    expanded: impl Fn(&str) -> bool,
) -> Vec<TunnelSection<'a>> {
    sections(
        NetworkTab::Tunnels,
        groups
            .iter()
            .map(|group| (group.id.as_str(), group.name.as_str(), group)),
        tunnels.iter().map(|item| (item.group_id.as_deref(), item)),
        ungrouped_label.into(),
        expanded,
    )
}

pub fn proxy_sections<'a>(
    proxies: &'a [ProxyConfig],
    groups: &'a [ProxyGroup],
    ungrouped_label: impl Into<SharedString>,
    expanded: impl Fn(&str) -> bool,
) -> Vec<ProxySection<'a>> {
    sections(
        NetworkTab::Proxies,
        groups
            .iter()
            .map(|group| (group.id.as_str(), group.name.as_str(), group)),
        proxies.iter().map(|item| (item.group_id.as_deref(), item)),
        ungrouped_label.into(),
        expanded,
    )
}

fn sections<'a, G, T>(
    tab: NetworkTab,
    groups: impl Iterator<Item = (&'a str, &'a str, &'a G)>,
    items: impl Iterator<Item = (Option<&'a str>, &'a T)>,
    ungrouped_label: SharedString,
    expanded: impl Fn(&str) -> bool,
) -> Vec<Section<'a, G, T>> {
    let header = |id: &str, label: &str, group| Section {
        id: id.to_owned(),
        label: label.to_owned(),
        group,
        item_count: 0,
        collapsed: !expanded(&tab.section_key(id)),
        visible: Vec::new(),
    };
    let mut indices = HashMap::new();
    let mut result = Vec::new();
    for (id, name, group) in groups {
        // Preserve the first match if a legacy catalog repeats an id.
        indices.entry(id).or_insert(result.len());
        result.push(header(id, name, Some(group)));
    }
    let mut ungrouped = header("__ungrouped__", &ungrouped_label, None);
    for (group_id, item) in items {
        let section = match group_id.and_then(|id| indices.get(id)) {
            Some(index) => &mut result[*index],
            None => &mut ungrouped,
        };
        section.item_count += 1;
        if !section.collapsed {
            section.visible.push(item);
        }
    }
    if ungrouped.item_count > 0 || result.is_empty() {
        result.push(ungrouped);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{proxy_sections, tunnel_sections};
    use nyaterm_core::{ProxyConfig, ProxyGroup, TunnelConfig, TunnelGroup};

    #[test]
    fn collapsed_headers_count_every_tunnel_without_allocating_rows() {
        let groups = [TunnelGroup {
            id: "g".into(),
            name: "Group".into(),
            sort_order: 0,
        }];
        let tunnels = vec![
            TunnelConfig {
                group_id: Some("g".into()),
                ..Default::default()
            };
            1000
        ];
        let closed = tunnel_sections(&tunnels, &groups, "Other", |_| false);
        assert_eq!(closed.len(), 1);
        assert_eq!(closed[0].item_count, 1000);
        assert!(closed[0].collapsed);
        assert_eq!(closed[0].visible.capacity(), 0);
        let open = tunnel_sections(&tunnels, &groups, "Other", |key| key == "tunnel:g");
        assert_eq!(open[0].visible.len(), 1000);
        for (row, original) in open[0].visible.iter().zip(&tunnels) {
            assert!(std::ptr::eq(*row, original));
        }
    }

    #[test]
    fn proxy_orphans_follow_empty_groups_and_preserve_catalog_order() {
        let groups = [ProxyGroup {
            id: "g".into(),
            name: "Group".into(),
            sort_order: 0,
        }];
        let proxies = [
            ProxyConfig {
                group_id: Some("gone".into()),
                ..Default::default()
            },
            ProxyConfig::default(),
        ];
        let rows = proxy_sections(&proxies, &groups, "Other", |key| {
            key == "proxy:__ungrouped__"
        });
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].item_count, 0);
        assert!(rows[0].collapsed);
        assert_eq!(rows[1].label, "Other");
        assert_eq!(rows[1].item_count, 2);
        assert!(std::ptr::eq(rows[1].visible[0], &proxies[0]));
        assert!(std::ptr::eq(rows[1].visible[1], &proxies[1]));
        let empty = proxy_sections(&[], &[], "Other", |_| true);
        assert_eq!(empty.len(), 1);
        assert!(empty[0].group.is_none());
        assert!(!empty[0].collapsed);
    }
}
