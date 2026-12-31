//! In-memory route projection for editors. No credential resolution or transport I/O.
use std::collections::{HashMap, HashSet};

use crate::{ConnectionType, ProxyConfig, SavedConnection};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteHop {
    Proxy(String),
    Jump(String),
    MissingProxy,
    MissingJump,
    Cycle,
}

fn reference(id: Option<&str>) -> Option<&str> {
    id.filter(|id| !id.trim().is_empty())
}

/// A jump opens a direct channel to the next destination. Only the outermost
/// SSH connection dials from this machine and uses its own outbound proxy.
pub fn route_hops(
    connections: &[SavedConnection],
    proxies: &[ProxyConfig],
    current: Option<&str>,
    proxy: Option<&str>,
    jump: Option<&str>,
) -> Vec<RouteHop> {
    let mut hops = Vec::new();
    let mut seen: HashSet<_> = current.into_iter().collect();
    let mut proxy = reference(proxy);
    let mut jump = reference(jump);
    if jump.is_some() {
        let hosts: HashMap<_, _> = connections.iter().map(|c| (c.id.as_str(), c)).collect();
        while let Some(id) = jump {
            proxy = None;
            if !seen.insert(id) {
                hops.push(RouteHop::Cycle);
                break;
            }
            let Some(host) = hosts
                .get(id)
                .filter(|c| matches!(c.config, ConnectionType::Ssh { .. }))
            else {
                hops.push(RouteHop::MissingJump);
                break;
            };
            hops.push(RouteHop::Jump(host.name.clone()));
            let network = host.network.as_ref();
            proxy = reference(network.and_then(|n| n.proxy_id.as_deref()));
            jump = reference(network.and_then(|n| n.proxy_jump_id.as_deref()));
        }
    }
    if let Some(id) = proxy {
        hops.push(
            proxies
                .iter()
                .find(|p| p.id == id)
                .map_or(RouteHop::MissingProxy, |p| RouteHop::Proxy(p.name.clone())),
        );
    }
    hops.reverse();
    hops
}

/// Resolve shared tails once, including cycles in imported catalogs and
/// indirect references to any target of a batch edit.
pub fn eligible_jumps<'a>(
    connections: &'a [SavedConnection],
    targets: &[&str],
) -> HashSet<&'a str> {
    let hosts: HashMap<_, _> = connections
        .iter()
        .filter(|c| matches!(c.config, ConnectionType::Ssh { .. }))
        .map(|c| {
            (
                c.id.as_str(),
                reference(c.network.as_ref().and_then(|n| n.proxy_jump_id.as_deref())),
            )
        })
        .collect();
    let excluded: HashSet<_> = targets.iter().copied().collect();
    let mut eligible = HashSet::new();
    let mut visited = HashSet::new();
    let mut path = Vec::new();
    for &start in hosts.keys() {
        let mut next = Some(start);
        path.clear();
        while let Some(id) = next {
            if excluded.contains(id) || !visited.insert(id) {
                break;
            }
            let Some(&parent) = hosts.get(id) else { break };
            path.push(id);
            next = parent;
        }
        if next.is_none_or(|id| eligible.contains(id)) {
            eligible.extend(path.iter().copied());
        }
    }
    eligible
}

#[cfg(test)]
mod tests {
    use super::{RouteHop, eligible_jumps, route_hops};
    use crate::{ProxyConfig, SavedConnection};

    #[test]
    fn only_outer_proxy_precedes_jumps_in_dial_order() {
        let connections: Vec<SavedConnection> = serde_json::from_value(serde_json::json!([
            {"id":"a","name":"A","type":"ssh","host":"a","network":{"proxy_jump_id":"b","proxy_id":"unused"}},
            {"id":"b","name":"B","type":"ssh","host":"b","network":{"proxy_id":"office"}},
            {"id":"c","name":"C","type":"ssh","host":"c","network":{"proxy_jump_id":"c"}},
            {"id":"d","name":"D","type":"ssh","host":"d","network":{"proxy_jump_id":"missing"}}
        ])).unwrap();
        let proxies = [ProxyConfig {
            id: "office".into(),
            name: "Office".into(),
            ..Default::default()
        }];
        assert_eq!(
            route_hops(&connections, &proxies, None, Some("unused"), Some("a")),
            [
                RouteHop::Proxy("Office".into()),
                RouteHop::Jump("B".into()),
                RouteHop::Jump("A".into())
            ]
        );
        assert_eq!(
            route_hops(&connections, &[], Some("b"), None, Some("a"))[0],
            RouteHop::Cycle
        );
        assert_eq!(
            route_hops(&connections, &[], None, None, Some("d"))[0],
            RouteHop::MissingJump
        );
        assert_eq!(
            route_hops(&connections, &[], None, None, Some("b"))[0],
            RouteHop::MissingProxy
        );
        assert!(eligible_jumps(&connections, &["b"]).is_empty());
        assert_eq!(eligible_jumps(&connections, &[]).len(), 2);
    }
}
