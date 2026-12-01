//! Login identity restrictions, independent of Agent forwarding policy.
use std::collections::HashSet;

use serde::{Deserialize, Serialize};

pub const MAX_SSH_AGENT_AUTH_IDENTITIES: usize = 1024;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum SshAgentAuthPolicy {
    #[default]
    All,
    Allowlist {
        fingerprints: Vec<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SshAgentAuthPolicyError {
    Empty,
    TooManyIdentities,
    InvalidFingerprint,
    DuplicateFingerprint,
}

impl SshAgentAuthPolicy {
    pub fn is_all(&self) -> bool {
        matches!(self, Self::All)
    }

    pub fn allows(&self, fingerprint: &str) -> bool {
        match self {
            Self::All => true,
            Self::Allowlist { fingerprints } => fingerprints.iter().any(|item| item == fingerprint),
        }
    }

    pub fn validate(&self) -> Result<(), SshAgentAuthPolicyError> {
        let Self::Allowlist { fingerprints } = self else {
            return Ok(());
        };
        if fingerprints.is_empty() {
            return Err(SshAgentAuthPolicyError::Empty);
        }
        if fingerprints.len() > MAX_SSH_AGENT_AUTH_IDENTITIES {
            return Err(SshAgentAuthPolicyError::TooManyIdentities);
        }
        let mut seen = HashSet::new();
        for fingerprint in fingerprints {
            let parsed = fingerprint
                .parse::<ssh_key::Fingerprint>()
                .map_err(|_| SshAgentAuthPolicyError::InvalidFingerprint)?;
            if !fingerprint.starts_with("SHA256:") || parsed.to_string() != *fingerprint {
                return Err(SshAgentAuthPolicyError::InvalidFingerprint);
            }
            if !seen.insert(fingerprint) {
                return Err(SshAgentAuthPolicyError::DuplicateFingerprint);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_SSH_AGENT_AUTH_IDENTITIES, SshAgentAuthPolicy, SshAgentAuthPolicyError};
    use crate::models::connection::ConnectionType;

    fn fingerprint() -> String {
        format!("SHA256:{}", "A".repeat(43))
    }

    #[test]
    fn old_ssh_and_mosh_connections_default_to_all_identities() {
        for kind in ["ssh", "mosh", "et"] {
            let connection: ConnectionType = serde_json::from_value(serde_json::json!({
                "type": kind, "host": "example.test"
            }))
            .unwrap();
            let ConnectionType::Ssh {
                auth_agent_policy, ..
            } = connection.ssh_bootstrap_config()
            else {
                panic!("SSH bootstrap expected")
            };
            assert!(auth_agent_policy.is_all());
            assert!(
                serde_json::to_value(connection)
                    .unwrap()
                    .get("auth_agent_policy")
                    .is_none()
            );
        }
    }

    #[test]
    fn login_allowlist_round_trips_and_survives_mosh_bootstrap() {
        for kind in ["ssh", "mosh", "et"] {
            let value = serde_json::json!({
                "type": kind, "host": "example.test",
                "auth_agent_policy": {"mode": "allowlist", "fingerprints": [fingerprint()]}
            });
            let connection: ConnectionType = serde_json::from_value(value).unwrap();
            let restored: ConnectionType =
                serde_json::from_value(serde_json::to_value(&connection).unwrap()).unwrap();
            assert_eq!(connection, restored);
            let ConnectionType::Ssh {
                auth_agent_policy, ..
            } = restored.ssh_bootstrap_config()
            else {
                panic!("SSH bootstrap expected")
            };
            assert_eq!(auth_agent_policy.validate(), Ok(()));
            assert!(auth_agent_policy.allows(&fingerprint()));
            assert!(!auth_agent_policy.allows("unselected"));
        }
    }

    #[test]
    fn invalid_allowlists_fail_closed() {
        for (fingerprints, expected) in [
            (vec![], SshAgentAuthPolicyError::Empty),
            (
                vec!["not-a-fingerprint".into()],
                SshAgentAuthPolicyError::InvalidFingerprint,
            ),
            (
                vec![format!("{}=", fingerprint())],
                SshAgentAuthPolicyError::InvalidFingerprint,
            ),
            (
                vec![fingerprint(), fingerprint()],
                SshAgentAuthPolicyError::DuplicateFingerprint,
            ),
            (
                vec![fingerprint(); MAX_SSH_AGENT_AUTH_IDENTITIES + 1],
                SshAgentAuthPolicyError::TooManyIdentities,
            ),
        ] {
            assert_eq!(
                SshAgentAuthPolicy::Allowlist { fingerprints }.validate(),
                Err(expected)
            );
        }
        assert!(
            !SshAgentAuthPolicy::Allowlist {
                fingerprints: vec![]
            }
            .allows(&fingerprint())
        );
        assert!(serde_json::from_str::<SshAgentAuthPolicy>(r#"{"mode":"unknown"}"#).is_err());
        assert!(serde_json::from_str::<SshAgentAuthPolicy>(r#"{"mode":"allowlist"}"#).is_err());
    }
}
