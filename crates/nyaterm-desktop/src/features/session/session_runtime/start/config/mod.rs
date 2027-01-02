use crate::features::NyaTermApp;
use crate::features::session::session_runtime::start::config::ssh::build_ssh_session_config_with_context;
use crate::features::session::{
    AgentPromptBroker, CredentialPromptBroker, HostKeyPromptBroker, NativeOtpProvider,
};
use nyaterm_core::SavedConnection;
use nyaterm_store::StoreBlockingClient;
use nyaterm_transport::SshSessionConfig;
use std::sync::Arc;

#[derive(Clone)]
pub(in crate::features) struct SshSessionConfigBuildContext {
    pub(in crate::features) relay_policy: crate::features::session::docker_relay::Policy,
    pub attempt: nyaterm_transport::connection_attempt::ConnectionAttempt,
    pub(in crate::features) store: StoreBlockingClient,
    pub(in crate::features) host_key_policy: String,
    /// Connection tests may validate trust but never change it, including on jump hosts.
    pub(in crate::features) persist_known_hosts: bool,
    pub(in crate::features) x11_display: String,
    pub(in crate::features) default_encoding: String,
    pub(in crate::features) keep_alive_interval_secs: u32,
    pub(in crate::features) keep_alive_mode:
        nyaterm_core::terminal::connection_input::KeepaliveMode,
    pub(in crate::features) terminal_shell_integration: bool,
    pub(in crate::features) host_key_prompts: Arc<HostKeyPromptBroker>,
    pub(in crate::features) credential_prompts: Arc<CredentialPromptBroker>,
    pub(in crate::features) agent_prompts: Arc<AgentPromptBroker>,
    pub(in crate::features) security_keys: Arc<nyaterm_transport::security_key::SecurityKeyService>,
    pub(in crate::features) otp_provider: Arc<NativeOtpProvider>,
}
impl NyaTermApp {
    pub(in crate::features) fn ssh_session_config_build_context(
        &self,
    ) -> SshSessionConfigBuildContext {
        let keep_alive_interval_secs =
            if self.settings.summary().terminal_keep_alive_mode == "disabled" {
                0
            } else {
                self.settings.summary().terminal_keep_alive_interval
            };
        let applied = self
            .settings
            .settings_draft_snapshot()
            .map_or_else(|| self.settings.summary(), |draft| &draft.settings);
        self.session
            .relay_policy
            .publish(applied.docker_relay.clone());
        SshSessionConfigBuildContext {
            relay_policy: self.session.relay_policy.clone(),
            attempt: Default::default(),
            store: self.store_blocking_client(),
            host_key_policy: self.settings.summary().host_key_policy.clone(),
            persist_known_hosts: true,
            x11_display: self.settings.summary().x11_display.clone(),
            default_encoding: self.settings.summary().interaction_default_encoding.clone(),
            keep_alive_interval_secs,
            keep_alive_mode: nyaterm_core::terminal::connection_input::KeepaliveMode::parse(
                &self.settings.summary().terminal_keep_alive_mode,
            ),
            terminal_shell_integration: true,
            host_key_prompts: self.session.prompts.host_key_broker(),
            credential_prompts: self.session.prompts.credential_broker(),
            agent_prompts: self.session.prompts.agent_broker(),
            security_keys: self.session.security_keys.clone(),
            otp_provider: self.session.prompts.otp_provider(),
        }
    }
}
impl SshSessionConfigBuildContext {
    pub(in crate::features) fn build_config(
        &self,
        connection: &SavedConnection,
    ) -> Result<SshSessionConfig, String> {
        build_ssh_session_config_with_context(connection, &mut Vec::new(), self)
    }
}

pub(super) mod credentials;
mod remote_desktop;
pub(super) mod routes;
pub(super) mod ssh;
#[cfg(test)]
mod tests;
