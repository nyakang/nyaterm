use super::{
    CommandShell, RiskAssessment, SftpRiskOperation, assess_command_risk_for_shell,
    assess_sftp_risk,
};
use crate::ai::RiskLevel;
use nyaterm_mcp_protocol::{
    PathArgs, SftpChmodArgs, SftpMkdirArgs, SftpRenameArgs, SftpWriteTextArgs, TerminalExecuteArgs,
    tool,
};
use serde_json::Value;

pub fn assess_tool_risk(tool_name: &str, arguments: &Value) -> Option<RiskAssessment> {
    assess_tool_risk_for_shell(tool_name, arguments, CommandShell::Unknown)
}

pub fn assess_tool_risk_for_shell(
    tool_name: &str,
    arguments: &Value,
    shell: CommandShell,
) -> Option<RiskAssessment> {
    match tool_name {
        tool::SFTP_DOWNLOAD => Some(RiskAssessment {
            level: RiskLevel::High,
            reason: "download writes remote file contents to the local Host filesystem".into(),
            auto_executable: false,
        }),
        tool::SFTP_UPLOAD => Some(RiskAssessment {
            level: RiskLevel::High,
            reason: "upload reads a local Host file and sends its contents to the remote target"
                .into(),
            auto_executable: false,
        }),
        tool::SFTP_TRANSFER_CANCEL => Some(RiskAssessment {
            level: RiskLevel::Medium,
            reason: "cancel the client's own file transfer".into(),
            auto_executable: true,
        }),
        tool::SESSION_OPEN => Some(RiskAssessment {
            level: RiskLevel::Medium,
            reason: "opening a saved connection changes live session state".to_string(),
            auto_executable: true,
        }),
        tool::TERMINAL_START => {
            serde_json::from_value::<nyaterm_mcp_protocol::TerminalStartArgs>(arguments.clone())
                .ok()
                .map(|args| assess_command_risk_for_shell(&args.command, shell))
        }
        tool::TERMINAL_STOP => Some(RiskAssessment {
            level: RiskLevel::Medium,
            reason: "interrupting the owned terminal job".into(),
            auto_executable: true,
        }),
        tool::TERMINAL_EXECUTE => serde_json::from_value::<TerminalExecuteArgs>(arguments.clone())
            .ok()
            .map(|args| assess_command_risk_for_shell(&args.command, shell)),
        tool::SFTP_WRITE_TEXT => serde_json::from_value::<SftpWriteTextArgs>(arguments.clone())
            .ok()
            .map(|args| {
                assess_sftp_risk(
                    SftpRiskOperation::Write,
                    &args.path,
                    None,
                    args.force.unwrap_or(false),
                    None,
                )
            }),
        tool::SFTP_MKDIR => serde_json::from_value::<SftpMkdirArgs>(arguments.clone())
            .ok()
            .map(|args| {
                assess_sftp_risk(
                    SftpRiskOperation::Mkdir,
                    &args.path,
                    None,
                    false,
                    args.mode.as_deref(),
                )
            }),
        tool::SFTP_RENAME => serde_json::from_value::<SftpRenameArgs>(arguments.clone())
            .ok()
            .map(|args| {
                assess_sftp_risk(
                    SftpRiskOperation::Rename,
                    &args.old_path,
                    Some(&args.new_path),
                    false,
                    None,
                )
            }),
        tool::SFTP_DELETE => serde_json::from_value::<PathArgs>(arguments.clone())
            .ok()
            .map(|args| assess_sftp_risk(SftpRiskOperation::Delete, &args.path, None, false, None)),
        tool::SFTP_CHMOD => serde_json::from_value::<SftpChmodArgs>(arguments.clone())
            .ok()
            .map(|args| {
                assess_sftp_risk(
                    SftpRiskOperation::Chmod,
                    &args.path,
                    None,
                    false,
                    Some(&args.mode),
                )
            }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{assess_tool_risk, assess_tool_risk_for_shell};
    use crate::ai::AiPermissionMode;
    use crate::capabilities::CommandShell;
    use crate::capabilities::{PolicyDecision, decide_policy};
    use nyaterm_mcp_protocol::{definition_for_tool, tool};
    use serde_json::json;

    #[test]
    fn terminal_risk_uses_executor_context_not_caller_shell_hints() {
        for name in [tool::TERMINAL_EXECUTE, tool::TERMINAL_START] {
            let mut arguments = json!({"command": "git 2>&1 status"});
            assert!(!assess_tool_risk(name, &arguments).unwrap().auto_executable);
            assert!(
                assess_tool_risk_for_shell(name, &arguments, CommandShell::Posix)
                    .unwrap()
                    .auto_executable
            );
            arguments["shell"] = json!("sh");
            assert!(assess_tool_risk(name, &arguments).is_none());
        }
    }

    #[test]
    fn reading_a_local_file_for_upload_requires_approval_even_for_ordinary_remote_paths() {
        let risk = assess_tool_risk(
            tool::SFTP_UPLOAD,
            &json!({"localPath":"/tmp/file","remotePath":"/tmp/file"}),
        );
        let access = definition_for_tool(tool::SFTP_UPLOAD).unwrap().access;
        for (mode, expected) in [
            (AiPermissionMode::Observer, PolicyDecision::Deny),
            (AiPermissionMode::Auto, PolicyDecision::RequireApproval),
            (AiPermissionMode::Confirm, PolicyDecision::RequireApproval),
            (AiPermissionMode::FullAccess, PolicyDecision::Allow),
        ] {
            assert_eq!(decide_policy(&mode, access, risk.as_ref()), expected);
        }
    }
    #[test]
    fn writing_a_local_file_for_download_requires_approval_even_without_overwrite() {
        let risk = assess_tool_risk(
            tool::SFTP_DOWNLOAD,
            &json!({"localPath":"/tmp/file","remotePath":"/tmp/file"}),
        );
        let access = definition_for_tool(tool::SFTP_DOWNLOAD).unwrap().access;
        for (mode, expected) in [
            (AiPermissionMode::Observer, PolicyDecision::Deny),
            (AiPermissionMode::Auto, PolicyDecision::RequireApproval),
            (AiPermissionMode::Confirm, PolicyDecision::RequireApproval),
            (AiPermissionMode::FullAccess, PolicyDecision::Allow),
        ] {
            assert_eq!(decide_policy(&mode, access, risk.as_ref()), expected);
        }
    }
}
