//! Permissions for NyaTerm tools offered to one embedded agent profile.
use super::ExternalAgentProfile;
use crate::ai::{AgentCommandExecutionMode, AiPermissionMode};
use nyaterm_mcp_protocol::tool;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    Deny,
    Ask,
    Smart,
    Allow,
}

impl Rule {
    pub fn command_mode(self) -> Option<AgentCommandExecutionMode> {
        match self {
            Self::Deny => None,
            Self::Ask => Some(AgentCommandExecutionMode::ConfirmEach),
            Self::Smart => Some(AgentCommandExecutionMode::Smart),
            Self::Allow => Some(AgentCommandExecutionMode::Auto),
        }
    }

    pub fn permission_mode(self) -> AiPermissionMode {
        match self {
            Self::Deny => AiPermissionMode::Observer,
            Self::Ask => AiPermissionMode::Confirm,
            Self::Smart => AiPermissionMode::Auto,
            Self::Allow => AiPermissionMode::FullAccess,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Commands,
    Output,
    StopJobs,
    OpenSessions,
    ReadFiles,
    ChangeFiles,
    DeleteFiles,
}

impl Operation {
    pub const ALL: [Self; 7] = [
        Self::Commands,
        Self::Output,
        Self::StopJobs,
        Self::OpenSessions,
        Self::ReadFiles,
        Self::ChangeFiles,
        Self::DeleteFiles,
    ];

    pub fn for_tool(name: &str) -> Option<Self> {
        Some(match name {
            tool::TERMINAL_START | tool::TERMINAL_EXECUTE => Self::Commands,
            tool::TERMINAL_RECENT_OUTPUT | tool::OUTPUT_READ => Self::Output,
            tool::TERMINAL_STOP => Self::StopJobs,
            tool::SESSION_OPEN => Self::OpenSessions,
            tool::SFTP_HOME
            | tool::SFTP_LIST
            | tool::SFTP_STAT
            | tool::SFTP_READ_TEXT
            | tool::SFTP_READ_IMAGE => Self::ReadFiles,
            tool::SFTP_WRITE_TEXT | tool::SFTP_MKDIR | tool::SFTP_RENAME | tool::SFTP_CHMOD => {
                Self::ChangeFiles
            }
            tool::SFTP_DELETE => Self::DeleteFiles,
            // Metadata, owned-job polling and public-only transfers keep host rules.
            _ => return None,
        })
    }

    pub fn rules(self) -> &'static [Rule] {
        match self {
            Self::Commands | Self::ChangeFiles => {
                &[Rule::Deny, Rule::Ask, Rule::Smart, Rule::Allow]
            }
            _ => &[Rule::Deny, Rule::Ask, Rule::Allow],
        }
    }
}

/// Store the actual rules once. A mixture that matches no preset is Custom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentPermissions {
    pub commands: Rule,
    pub output: Rule,
    pub stop_jobs: Rule,
    pub open_sessions: Rule,
    pub read_files: Rule,
    pub change_files: Rule,
    pub delete_files: Rule,
}

impl AgentPermissions {
    pub const fn preset(mode: &AiPermissionMode) -> Self {
        match mode {
            AiPermissionMode::Observer => Self {
                output: Rule::Ask,
                read_files: Rule::Ask,
                ..Self::uniform(Rule::Deny)
            },
            AiPermissionMode::Confirm => Self::uniform(Rule::Ask),
            AiPermissionMode::Auto => Self {
                commands: Rule::Smart,
                change_files: Rule::Smart,
                delete_files: Rule::Ask,
                ..Self::uniform(Rule::Allow)
            },
            AiPermissionMode::FullAccess => Self::uniform(Rule::Allow),
        }
    }

    const fn uniform(rule: Rule) -> Self {
        Self {
            commands: rule,
            output: rule,
            stop_jobs: rule,
            open_sessions: rule,
            read_files: rule,
            change_files: rule,
            delete_files: rule,
        }
    }

    pub fn matching_preset(self) -> Option<AiPermissionMode> {
        [
            AiPermissionMode::Observer,
            AiPermissionMode::Confirm,
            AiPermissionMode::Auto,
            AiPermissionMode::FullAccess,
        ]
        .into_iter()
        .find(|mode| self == Self::preset(mode))
    }

    pub fn rule(self, operation: Operation) -> Rule {
        match operation {
            Operation::Commands => self.commands,
            Operation::Output => self.output,
            Operation::StopJobs => self.stop_jobs,
            Operation::OpenSessions => self.open_sessions,
            Operation::ReadFiles => self.read_files,
            Operation::ChangeFiles => self.change_files,
            Operation::DeleteFiles => self.delete_files,
        }
    }

    pub fn set(&mut self, operation: Operation, rule: Rule) {
        if !operation.rules().contains(&rule) {
            return;
        }
        match operation {
            Operation::Commands => self.commands = rule,
            Operation::Output => self.output = rule,
            Operation::StopJobs => self.stop_jobs = rule,
            Operation::OpenSessions => self.open_sessions = rule,
            Operation::ReadFiles => self.read_files = rule,
            Operation::ChangeFiles => self.change_files = rule,
            Operation::DeleteFiles => self.delete_files = rule,
        }
    }

    pub fn requires_confirmation(self, previous: Self) -> bool {
        self != previous
            && (self == Self::preset(&AiPermissionMode::FullAccess)
                || [
                    Operation::Commands,
                    Operation::ChangeFiles,
                    Operation::DeleteFiles,
                ]
                .into_iter()
                .any(|op| self.rule(op) == Rule::Allow && previous.rule(op) != Rule::Allow))
    }
}

impl ExternalAgentProfile {
    pub fn permissions(&self, shared: &AiPermissionMode) -> AgentPermissions {
        // A shared read-only restriction always wins over a saved override.
        if *shared == AiPermissionMode::Observer {
            return AgentPermissions::preset(shared);
        }
        self.tool_permissions.unwrap_or_else(|| {
            let mut permissions = AgentPermissions::preset(shared);
            if let Some(mode) = &self.terminal_command_policy {
                permissions.commands = match mode {
                    AgentCommandExecutionMode::ConfirmEach => Rule::Ask,
                    AgentCommandExecutionMode::Smart => Rule::Smart,
                    AgentCommandExecutionMode::Auto => Rule::Allow,
                };
            }
            permissions
        })
    }

    pub fn copy_permissions_from(&mut self, other: &Self) {
        self.terminal_command_policy
            .clone_from(&other.terminal_command_policy);
        self.tool_permissions = other.tool_permissions;
    }

    pub fn reset_permissions(&mut self) {
        self.terminal_command_policy = None;
        self.tool_permissions = None;
    }
}

#[cfg(test)]
mod tests {
    use super::{AgentPermissions, Operation, Rule};
    use crate::ai::external_agents::ExternalAgentProfile;
    use crate::ai::{AgentCommandExecutionMode, AiPermissionMode};
    use nyaterm_mcp_protocol::{MCP_TOOL_REGISTRY, tool, transfers};

    #[test]
    fn every_agent_operation_has_an_explicit_policy_category() {
        for entry in MCP_TOOL_REGISTRY {
            let host_only = matches!(
                entry.tool,
                tool::GET_ENVIRONMENT
                    | tool::CONNECTION_LIST
                    | tool::SESSION_GET
                    | tool::TERMINAL_POLL
            ) || transfers::is_transfer_tool(entry.tool);
            assert_eq!(
                Operation::for_tool(entry.tool).is_none(),
                host_only,
                "{}",
                entry.tool
            );
        }
        assert_eq!(
            Operation::for_tool(tool::SFTP_LIST),
            Some(Operation::ReadFiles)
        );
        assert_eq!(
            Operation::for_tool(tool::SFTP_DELETE),
            Some(Operation::DeleteFiles)
        );
    }

    #[test]
    fn presets_round_trip_and_legacy_overrides_do_not_grant_other_access() {
        let mut profile = ExternalAgentProfile::new("one".into(), "codex");
        for mode in [
            AiPermissionMode::Observer,
            AiPermissionMode::Confirm,
            AiPermissionMode::Auto,
            AiPermissionMode::FullAccess,
        ] {
            let permissions = profile.permissions(&mode);
            assert_eq!(permissions.matching_preset(), Some(mode));
            for op in Operation::ALL {
                assert!(op.rules().contains(&permissions.rule(op)));
            }
        }
        profile.terminal_command_policy = Some(AgentCommandExecutionMode::Auto);
        let mut mixed = profile.permissions(&AiPermissionMode::Confirm);
        assert_eq!(mixed.matching_preset(), None);
        assert_eq!(mixed.commands, Rule::Allow);
        assert_eq!(mixed.read_files, Rule::Ask);
        assert_eq!(mixed.delete_files, Rule::Ask);
        mixed.set(Operation::ReadFiles, Rule::Allow);
        mixed.set(Operation::DeleteFiles, Rule::Deny);
        profile.tool_permissions = Some(mixed);
        let bytes = serde_json::to_vec(&profile).unwrap();
        let saved: ExternalAgentProfile = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(saved.permissions(&AiPermissionMode::Confirm), mixed);
        assert_eq!(
            saved
                .permissions(&AiPermissionMode::Observer)
                .matching_preset(),
            Some(AiPermissionMode::Observer)
        );
        let full = AgentPermissions::preset(&AiPermissionMode::FullAccess);
        assert!(full.requires_confirmation(mixed));
        assert!(!mixed.requires_confirmation(full));
        for operation in [
            Operation::Commands,
            Operation::ChangeFiles,
            Operation::DeleteFiles,
        ] {
            let default = AgentPermissions::preset(&AiPermissionMode::Confirm);
            let mut custom = default;
            custom.set(operation, Rule::Allow);
            assert!(custom.requires_confirmation(default));
        }
    }
}
