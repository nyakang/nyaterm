use super::{StorageError, entity_key};
use crate::storage::{OTP_PREFIX, PASSWORD_PREFIX, SSH_KEY_PREFIX};
use nyaterm_core::sync_schema::SyncResourceId;
use nyaterm_core::sync_schema::dependencies::{MissingDependency, missing_dependency};
use nyaterm_core::{ProxyConfig, SessionsConfig, TunnelConfig};
use nyaterm_sync::application::DependencyIssue;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn issues(
    entities: &BTreeMap<String, Value>,
) -> Result<Vec<DependencyIssue>, StorageError> {
    let sessions: SessionsConfig = serde_json::from_value(entities["sessions"].clone())?;
    let proxies: Vec<ProxyConfig> = serde_json::from_value(entities["proxies"].clone())?;
    let tunnels: Vec<TunnelConfig> = serde_json::from_value(entities["tunnels"].clone())?;
    let identities: BTreeSet<String> =
        serde_json::from_value(entities["v4_local_auth_identities"].clone())?;
    let by_id: BTreeMap<_, _> = sessions
        .connections
        .iter()
        .map(|c| (c.id.as_str(), c))
        .collect();
    let routes: BTreeMap<_, _> = proxies.iter().map(|p| (p.id.as_str(), p)).collect();
    let mut result = Vec::new();
    let mut unavailable = BTreeSet::new();
    for c in &sessions.connections {
        if let Some(reason) = missing_dependency(
            c,
            |id| by_id.get(id).copied(),
            |id| routes.get(id).copied(),
            |kind, id| {
                identities.contains(&entity_key(
                    match kind {
                        MissingDependency::Key => SSH_KEY_PREFIX,
                        MissingDependency::Otp => OTP_PREFIX,
                        _ => PASSWORD_PREFIX,
                    },
                    id,
                ))
            },
        ) {
            unavailable.insert(c.id.as_str());
            result.push(DependencyIssue {
                resource: SyncResourceId::new("connection", &c.id),
                name: c.name.clone(),
                reason,
            });
        }
    }
    for tunnel in tunnels {
        if tunnel
            .connection_id
            .as_deref()
            .is_some_and(|id| !by_id.contains_key(id) || unavailable.contains(id))
        {
            result.push(DependencyIssue {
                resource: SyncResourceId::new("tunnel", &tunnel.id),
                name: tunnel.name.clone(),
                reason: MissingDependency::Connection,
            });
        }
    }
    Ok(result)
}
