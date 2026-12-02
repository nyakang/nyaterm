use nyaterm_core::SftpCwdFollowMode;
use nyaterm_core::SshAlgorithmMode;

// Keep the raw stored label until the user explicitly changes this field.
pub(super) fn encoding_to_editor_value(value: &str) -> String {
    value.to_string()
}

pub(super) fn editor_encoding_to_saved(value: &str) -> String {
    value.to_string()
}

pub(super) fn sftp_cwd_follow_mode_value(value: SftpCwdFollowMode) -> String {
    match value {
        SftpCwdFollowMode::Off => "off",
        SftpCwdFollowMode::ShellIntegration => "shell_integration",
        SftpCwdFollowMode::RcFile => "rc_file",
    }
    .to_string()
}

pub(super) fn parse_sftp_cwd_follow_mode(value: &str) -> SftpCwdFollowMode {
    match value {
        "off" => SftpCwdFollowMode::Off,
        "rc_file" => SftpCwdFollowMode::RcFile,
        _ => SftpCwdFollowMode::ShellIntegration,
    }
}

pub(super) fn ssh_algorithm_mode_value(value: SshAlgorithmMode) -> String {
    match value {
        SshAlgorithmMode::Compatible => "compatible",
        SshAlgorithmMode::Secure => "secure",
        SshAlgorithmMode::Custom => "custom",
    }
    .to_string()
}

pub(super) fn parse_ssh_algorithm_mode(value: &str) -> SshAlgorithmMode {
    match value {
        "secure" => SshAlgorithmMode::Secure,
        "custom" => SshAlgorithmMode::Custom,
        _ => SshAlgorithmMode::Compatible,
    }
}
