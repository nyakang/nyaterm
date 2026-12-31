//! Edits to external agent sources. Authorization and identity policy are separate.
use super::{
    MAX_SSH_AGENT_FORWARDING_ENDPOINTS, SshAgentEndpoint as Endpoint, SshAgentForwardingSources,
};

pub enum Edit {
    Add,
    Remove(usize),
    Move(usize, i8),
    Replace(usize, Endpoint),
    Environment(usize, String),
    Socket(usize, String),
}

impl Edit {
    pub fn apply(self, sources: &mut SshAgentForwardingSources) -> bool {
        let endpoints = &mut sources.external_agent_endpoints;
        match self {
            Self::Add if endpoints.len() < MAX_SSH_AGENT_FORWARDING_ENDPOINTS => {
                endpoints.push(Endpoint::Auto);
                sources.external_agent = true;
            }
            Self::Remove(i) if i < endpoints.len() => {
                endpoints.remove(i);
            }
            Self::Move(i, direction) if i < endpoints.len() && direction != 0 => {
                let Some(to) = i
                    .checked_add_signed(direction.signum() as isize)
                    .filter(|&to| to < endpoints.len())
                else {
                    return false;
                };
                endpoints.swap(i, to);
            }
            Self::Replace(i, next) => {
                let Some(current) = endpoints.get_mut(i) else {
                    return false;
                };
                if std::mem::discriminant(current) == std::mem::discriminant(&next) {
                    return false;
                }
                *current = next;
            }
            Self::Environment(i, value) => {
                let Some(Endpoint::Environment { variable }) = endpoints.get_mut(i) else {
                    return false;
                };
                *variable = value;
            }
            Self::Socket(i, value) => {
                let Some(Endpoint::UnixSocket { path }) = endpoints.get_mut(i) else {
                    return false;
                };
                *path = value;
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{Edit, Endpoint, MAX_SSH_AGENT_FORWARDING_ENDPOINTS, SshAgentForwardingSources};

    #[test]
    fn edits_preserve_values_and_reject_stale_types_and_indices() {
        let mut sources = SshAgentForwardingSources::default();
        assert!(Edit::Add.apply(&mut sources));
        assert!(sources.external_agent);
        assert!(
            Edit::Replace(
                0,
                Endpoint::Environment {
                    variable: "FIRST".into()
                }
            )
            .apply(&mut sources)
        );
        assert!(
            !Edit::Replace(
                0,
                Endpoint::Environment {
                    variable: "DEFAULT".into()
                }
            )
            .apply(&mut sources)
        );
        assert!(Edit::Add.apply(&mut sources));
        assert!(Edit::Move(0, 1).apply(&mut sources));
        assert!(!Edit::Environment(0, "STALE".into()).apply(&mut sources));
        assert!(!Edit::Socket(1, "/tmp/stale".into()).apply(&mut sources));
        assert_eq!(
            sources.external_agent_endpoints[1],
            Endpoint::Environment {
                variable: "FIRST".into()
            }
        );
        assert!(!Edit::Move(usize::MAX, -1).apply(&mut sources));
        assert!(!Edit::Move(1, 1).apply(&mut sources));
        assert!(!Edit::Move(0, -1).apply(&mut sources));
        assert!(Edit::Remove(1).apply(&mut sources));
        assert!(!Edit::Remove(1).apply(&mut sources));
        assert_eq!(sources.external_agent_endpoints, [Endpoint::Auto]);
    }

    #[test]
    fn endpoint_limit_matches_the_configuration_contract() {
        let mut sources = SshAgentForwardingSources::default();
        for _ in 0..MAX_SSH_AGENT_FORWARDING_ENDPOINTS {
            assert!(Edit::Add.apply(&mut sources));
        }
        assert!(!Edit::Add.apply(&mut sources));
        assert_eq!(
            sources.external_agent_endpoints.len(),
            MAX_SSH_AGENT_FORWARDING_ENDPOINTS
        );
    }
}
