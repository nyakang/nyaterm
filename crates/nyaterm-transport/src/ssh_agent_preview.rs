//! Login previews enumerate the same endpoint and key fingerprints as authentication.
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::ssh_agent::{AGENT_CONNECTION_TIMEOUT, connect_agent_client_with_environment_until};
use crate::{
    ShellEnvironmentCache, SshAgentEndpoint, SshAgentEndpointPreviewError,
    SshAgentEndpointPreviewErrorCode, SshAgentIdentityPreview, SshAgentIdentityPreviewResponse,
};

pub fn preview_login_identities_blocking(
    endpoint: &SshAgentEndpoint,
) -> SshAgentIdentityPreviewResponse {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(_) => return failed(SshAgentEndpointPreviewErrorCode::ConnectFailed),
    };
    runtime.block_on(preview_login_identities(
        endpoint,
        ShellEnvironmentCache::global(),
    ))
}

pub async fn preview_login_identities(
    endpoint: &SshAgentEndpoint,
    environment: Arc<ShellEnvironmentCache>,
) -> SshAgentIdentityPreviewResponse {
    let deadline = Instant::now() + AGENT_CONNECTION_TIMEOUT;
    let mut agent = match tokio::time::timeout(
        AGENT_CONNECTION_TIMEOUT,
        connect_agent_client_with_environment_until(endpoint, Some(environment), deadline),
    )
    .await
    {
        Ok(Ok(agent)) => agent,
        _ => return failed(SshAgentEndpointPreviewErrorCode::ConnectFailed),
    };
    let identities =
        match tokio::time::timeout(Duration::from_secs(5), agent.request_identities()).await {
            Ok(Ok(identities)) => identities,
            _ => return failed(SshAgentEndpointPreviewErrorCode::IdentityEnumerationFailed),
        };
    let limit = nyaterm_core::models::connection::agent_auth::MAX_SSH_AGENT_AUTH_IDENTITIES;
    let truncated = identities.len() > limit;
    let mut seen = std::collections::HashSet::new();
    let identities = identities
        .iter()
        .filter_map(|identity| {
            let key = identity.public_key();
            let fingerprint = key.fingerprint(russh::keys::HashAlg::Sha256).to_string();
            seen.insert(fingerprint.clone())
                .then(|| SshAgentIdentityPreview {
                    fingerprint,
                    algorithm: key.algorithm().to_string(),
                    comment: identity.comment().chars().take(4096).collect(),
                    source: "external_agent".into(),
                    custom_endpoint_index: Some(0),
                })
        })
        .take(limit)
        .collect();
    SshAgentIdentityPreviewResponse {
        identities,
        endpoint_errors: Vec::new(),
        truncated,
    }
}

fn failed(code: SshAgentEndpointPreviewErrorCode) -> SshAgentIdentityPreviewResponse {
    SshAgentIdentityPreviewResponse {
        identities: Vec::new(),
        endpoint_errors: vec![SshAgentEndpointPreviewError {
            custom_endpoint_index: 0,
            endpoint_type: "login".into(),
            code,
        }],
        truncated: false,
    }
}
