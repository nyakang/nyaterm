use nyaterm_core::completion::types::ShellDialect;
use nyaterm_core::models::ssh_runtime::SshRuntimeMode;
use nyaterm_transport::SshSessionConfig;

use crate::features::NyaTermApp;
use crate::models::session::{SessionLaunchConfig, StartupCommandOrigin, StartupCommandRequest};

fn supports_directory_inheritance(config: &SshSessionConfig, dialect: ShellDialect) -> bool {
    config.effective_runtime_mode() == SshRuntimeMode::Standard
        && !config.is_network_device()
        && !config.ssh_compatibility_mode
        && !config
            .post_login
            .as_ref()
            .is_some_and(|command| command.enabled && !command.command.trim().is_empty())
        && matches!(
            dialect,
            ShellDialect::Bash | ShellDialect::Zsh | ShellDialect::Fish
        )
}

impl NyaTermApp {
    pub(in crate::features) fn session_supports_directory_inheritance(
        &self,
        session_id: &str,
    ) -> bool {
        let Some(metadata) = self.session.metadata(session_id) else {
            return false;
        };
        let SessionLaunchConfig::Ssh(config) = &metadata.launch_config else {
            return false;
        };
        !metadata.disconnected
            && metadata
                .ssh_runtime_mode()
                .is_none_or(|mode| mode == SshRuntimeMode::Standard)
            && !self.session.start_reconnect_is_pending(session_id)
            && !self.tmux.is_control_session(session_id)
            && self.tmux.pane_for_session(session_id).is_none()
            && self
                .commands
                .command_context(session_id)
                .is_some_and(|context| supports_directory_inheritance(config, context.dialect))
    }

    pub(super) fn inherited_directory_startup_command(
        &self,
        source: &str,
    ) -> Option<StartupCommandRequest> {
        if !self.settings.summary().terminal_duplicate_inherit_cwd
            || !self.session_supports_directory_inheritance(source)
        {
            return None;
        }
        let cwd = self.session.cwd(source)?;
        if !cwd.starts_with('/') {
            return None;
        }
        Some(StartupCommandRequest {
            command: nyaterm_transport::build_ssh_reconnect_cwd_command(cwd)?,
            delay_ms: u64::from(
                self.settings
                    .summary()
                    .interaction_duplicate_session_command_delay_ms,
            ),
            origin: StartupCommandOrigin::InheritedDirectory { input_token: None },
        })
    }
}

#[cfg(test)]
mod tests;
