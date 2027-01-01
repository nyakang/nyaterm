use nyaterm_core::{ProxyGroup, TunnelGroup};

pub(super) fn network_group_label<T>(group_id: Option<&str>, groups: &[T]) -> String
where
    T: NetworkGroupLike,
{
    group_id
        .and_then(|id| groups.iter().find(|group| group.network_group_id() == id))
        .map(|group| group.network_group_name().to_string())
        .unwrap_or_else(|| "Ungrouped".to_string())
}

pub(super) trait NetworkGroupLike {
    fn network_group_id(&self) -> &str;
    fn network_group_name(&self) -> &str;
}

impl NetworkGroupLike for TunnelGroup {
    fn network_group_id(&self) -> &str {
        &self.id
    }

    fn network_group_name(&self) -> &str {
        &self.name
    }
}

impl NetworkGroupLike for ProxyGroup {
    fn network_group_id(&self) -> &str {
        &self.id
    }

    fn network_group_name(&self) -> &str {
        &self.name
    }
}
