use super::ConnectionEditorChoice;
use nyaterm_core::character_encoding::CharacterEncoding;
use nyaterm_core::{
    RecordingMode, SshAgentEndpoint, SshAgentForwardingPolicy, SshProfile, SshTerminalType,
    resolve_ssh_terminal_type,
};
use nyaterm_i18n::t;

pub fn password_auth_choices_with_none_label(
    selected: &str,
    protocol_requires_no_auth: bool,
    none_label: Option<&str>,
) -> Vec<ConnectionEditorChoice> {
    let none_selected = protocol_requires_no_auth || selected == "none";
    let mut password =
        ConnectionEditorChoice::new(Some("password".to_string()), t!("dialog.password"), false);
    password.disabled = protocol_requires_no_auth;
    password.selected = !none_selected;
    let mut choices = vec![
        password,
        ConnectionEditorChoice::new(
            Some("none".to_string()),
            none_label
                .map(|label| label.to_string())
                .unwrap_or_else(|| t!("dialog.noAuthentication").to_string()),
            none_selected,
        ),
    ];
    if none_label.is_some() {
        // A named no-auth entry (FTP anonymous) reads first.
        choices.reverse();
    }
    choices
}

pub fn ssh_auth_choices(selected: &str) -> Vec<ConnectionEditorChoice> {
    [
        ("none", t!("dialog.noAuthentication")),
        ("password", t!("dialog.password")),
        ("key", t!("dialog.privateKey")),
        ("agent", t!("dialog.sshAgent")),
    ]
    .into_iter()
    .map(|(value, label)| {
        ConnectionEditorChoice::new(Some(value.to_string()), label, selected == value)
    })
    .collect()
}

pub fn backspace_choices(selected: &str) -> Vec<ConnectionEditorChoice> {
    [
        ("del", t!("dialog.backspaceDel")),
        ("ctrl-h", t!("dialog.backspaceCtrlH")),
    ]
    .into_iter()
    .map(|(value, label)| {
        ConnectionEditorChoice::new(
            Some(value.to_string()),
            label,
            match value {
                "ctrl-h" => matches!(selected, "ctrl-h" | "bs" | "ctrl_h"),
                _ => !matches!(selected, "ctrl-h" | "bs" | "ctrl_h"),
            },
        )
    })
    .collect()
}

pub fn telnet_enter_choices(selected: &str) -> Vec<ConnectionEditorChoice> {
    [
        ("crlf", "CRLF (\\r\\n)"),
        ("cr", "CR (\\r)"),
        ("lf", "LF (\\n)"),
    ]
    .into_iter()
    .map(|(value, label)| {
        ConnectionEditorChoice::new(Some(value.to_string()), label, selected == value)
    })
    .collect()
}

pub fn sftp_pipeline_depth_choices(depth: Option<u32>) -> Vec<ConnectionEditorChoice> {
    std::iter::once(ConnectionEditorChoice::new(
        None,
        t!("dialog.sftpPipelineAutomatic"),
        depth.is_none(),
    ))
    .chain((4..=64).map(|value| {
        ConnectionEditorChoice::new(
            Some(value.to_string()),
            value.to_string(),
            depth == Some(value),
        )
    }))
    .collect()
}

pub fn encoding_choices(selected: &str) -> Vec<ConnectionEditorChoice> {
    std::iter::once("global")
        .chain(
            CharacterEncoding::ALL
                .into_iter()
                .map(|encoding| encoding.label()),
        )
        .map(|value| {
            let label = if value == "global" {
                t!("connection.encodingFollowGlobal").to_string()
            } else {
                value.to_string()
            };
            ConnectionEditorChoice::new(
                Some(value.to_string()),
                label,
                (value == "global"
                    && (selected.trim().is_empty()
                        || selected.trim().eq_ignore_ascii_case("global")))
                    || selected == value
                    || CharacterEncoding::parse(selected)
                        .is_ok_and(|encoding| encoding.label() == value),
            )
        })
        .collect()
}

pub fn ssh_profile_choices(profile: SshProfile) -> Vec<ConnectionEditorChoice> {
    [
        ("standard", t!("dialog.sshProfileStandard")),
        ("network_device", t!("dialog.sshProfileNetworkDevice")),
    ]
    .into_iter()
    .map(|(value, label)| {
        ConnectionEditorChoice::new(
            Some(value.to_string()),
            label,
            matches!(
                (profile, value),
                (SshProfile::Standard, "standard") | (SshProfile::NetworkDevice, "network_device")
            ),
        )
    })
    .collect()
}

pub fn terminal_type_values() -> [&'static str; 6] {
    ["xterm-256color", "xterm", "vt100", "vt220", "ansi", "linux"]
}

pub fn ssh_terminal_type_choices(
    profile: SshProfile,
    selected: Option<SshTerminalType>,
) -> Vec<ConnectionEditorChoice> {
    let effective_terminal = resolve_ssh_terminal_type(profile, selected);
    let mut choices = vec![ConnectionEditorChoice::new(
        None,
        t!(
            "dialog.sshTerminalTypeDefault",
            value = effective_terminal.as_str()
        ),
        selected.is_none(),
    )];
    choices.extend(terminal_type_values().into_iter().map(|value| {
        ConnectionEditorChoice::new(
            Some(value.to_string()),
            value,
            selected.is_some() && effective_terminal.as_str() == value,
        )
    }));
    choices
}

pub fn rdp_backend_choices(backend: &str, uses_mstsc: bool) -> Vec<ConnectionEditorChoice> {
    let mut choices = vec![ConnectionEditorChoice::new(
        Some("builtin".into()),
        t!("dialog.rdpBackendBuiltin"),
        matches!(backend, "builtin" | "internal" | "auto"),
    )];
    let mut windows_backend = ConnectionEditorChoice::new(
        Some("windows".into()),
        t!("dialog.rdpBackendWindows"),
        matches!(backend, "windows" | "active-x"),
    );
    windows_backend.disabled = !cfg!(windows);
    choices.push(windows_backend);
    let mut mstsc_backend = ConnectionEditorChoice::new(
        Some("mstsc".into()),
        t!("dialog.rdpBackendMstsc"),
        uses_mstsc,
    );
    mstsc_backend.disabled = !cfg!(windows);
    choices.push(mstsc_backend);
    if !matches!(
        backend,
        "auto" | "builtin" | "internal" | "windows" | "active-x" | "mstsc"
    ) {
        choices.push(ConnectionEditorChoice::new(
            Some(backend.to_string()),
            t!("dialog.rdpBackendUnsupported"),
            true,
        ));
    }
    choices
}

pub fn rdp_certificate_policy_choices(policy: &str) -> Vec<ConnectionEditorChoice> {
    [
        ("prompt", t!("dialog.rdpCertificatePrompt")),
        ("strict", t!("dialog.rdpCertificateStrict")),
        ("accept-temporarily", t!("dialog.rdpCertificateTemporary")),
    ]
    .into_iter()
    .map(|(value, label)| {
        let selected = match policy {
            "strict" | "reject_changed" | "reject-changed" => value == "strict",
            "insecure" | "accept-temporarily" => value == "accept-temporarily",
            _ => value == "prompt",
        };
        ConnectionEditorChoice::new(Some(value.to_string()), label, selected)
    })
    .collect()
}

pub fn rdp_display_mode_choices(mode: &str) -> Vec<ConnectionEditorChoice> {
    [
        ("fit-window", t!("dialog.rdpDisplayFitWindow")),
        ("fixed", t!("dialog.rdpDisplayFixed")),
    ]
    .into_iter()
    .map(|(value, label)| {
        let current = match mode {
            "fixed" | "native" => "fixed",
            _ => "fit-window",
        };
        ConnectionEditorChoice::new(Some(value.to_string()), label, current == value)
    })
    .collect()
}

pub fn rdp_audio_choices(mode: &str) -> Vec<ConnectionEditorChoice> {
    [
        ("no_audio", t!("dialog.rdpAudioNoAudio")),
        ("local", t!("dialog.rdpAudioLocal")),
        ("remote", t!("dialog.rdpAudioRemote")),
    ]
    .into_iter()
    .map(|(value, label)| {
        let current = match mode {
            "local" | "play_on_local" => "local",
            "remote" | "play_on_remote" => "remote",
            _ => "no_audio",
        };
        ConnectionEditorChoice::new(Some(value.to_string()), label, current == value)
    })
    .collect()
}

pub fn vnc_security_choices(mode: &str) -> Vec<ConnectionEditorChoice> {
    [
        ("auto", t!("dialog.vncSecurityAuto")),
        ("none", t!("dialog.vncSecurityNone")),
        ("vnc-auth", t!("dialog.vncSecurityPassword")),
    ]
    .into_iter()
    .map(|(value, label)| {
        ConnectionEditorChoice::new(Some(value.to_string()), label, mode == value)
    })
    .collect()
}

pub fn vnc_scale_choices(scale_mode: &str) -> Vec<ConnectionEditorChoice> {
    [
        ("fit", t!("dialog.vncScaleFit")),
        ("stretch", t!("dialog.vncScaleStretch")),
        ("actual", t!("dialog.vncScaleActual")),
    ]
    .into_iter()
    .map(|(value, label)| {
        ConnectionEditorChoice::new(Some(value.to_string()), label, scale_mode == value)
    })
    .collect()
}

pub fn recording_mode_choices(mode: RecordingMode) -> Vec<ConnectionEditorChoice> {
    [
        ("transcript", t!("dialog.recordingModeTranscript")),
        ("raw", t!("dialog.recordingModeRaw")),
        ("asciicast", "Asciicast".into()),
    ]
    .into_iter()
    .map(|(value, label)| {
        ConnectionEditorChoice::new(
            Some(value.to_string()),
            label,
            matches!(
                (mode, value),
                (RecordingMode::Transcript, "transcript")
                    | (RecordingMode::Raw, "raw")
                    | (RecordingMode::Asciicast, "asciicast")
            ),
        )
    })
    .collect()
}

pub fn sftp_cwd_follow_choices(mode: &str) -> Vec<ConnectionEditorChoice> {
    [
        ("off", t!("dialog.sftpCwdFollowOff")),
        (
            "shell_integration",
            t!("dialog.sftpCwdFollowShellIntegration"),
        ),
        ("rc_file", t!("dialog.sftpCwdFollowRcFile")),
    ]
    .into_iter()
    .map(|(value, label)| {
        ConnectionEditorChoice::new(Some(value.to_string()), label, mode == value)
    })
    .collect()
}

pub fn ftp_passive_mode_choices(selected: &str) -> Vec<ConnectionEditorChoice> {
    [
        ("auto", t!("dialog.ftpPassiveAuto")),
        ("pasv", t!("dialog.ftpPassivePasv")),
        ("epsv", t!("dialog.ftpPassiveEpsv")),
    ]
    .into_iter()
    .map(|(value, label)| {
        ConnectionEditorChoice::new(
            Some(value.to_string()),
            label,
            selected.trim().eq_ignore_ascii_case(value),
        )
    })
    .collect()
}

pub fn ftp_security_mode_choices(selected: &str) -> Vec<ConnectionEditorChoice> {
    [
        ("none", t!("dialog.ftpSecurityNone")),
        ("explicit", t!("dialog.ftpSecurityExplicit")),
        ("implicit", t!("dialog.ftpSecurityImplicit")),
    ]
    .into_iter()
    .map(|(value, label)| {
        ConnectionEditorChoice::new(
            Some(value.to_string()),
            label,
            selected.trim().eq_ignore_ascii_case(value),
        )
    })
    .collect()
}

pub fn ftp_tls_version_choices(selected: &str) -> Vec<ConnectionEditorChoice> {
    [
        ("auto", t!("dialog.ftpTlsAuto")),
        ("ssl3", t!("dialog.ftpTlsSsl3")),
        ("tls10", t!("dialog.ftpTls10")),
        ("tls11", t!("dialog.ftpTls11")),
        ("tls12", t!("dialog.ftpTls12")),
        ("tls13", t!("dialog.ftpTls13")),
    ]
    .into_iter()
    .map(|(value, label)| {
        ConnectionEditorChoice::new(
            Some(value.to_string()),
            label,
            selected.trim().eq_ignore_ascii_case(value),
        )
    })
    .collect()
}

pub fn browser_open_mode_choices(selected: &str) -> Vec<ConnectionEditorChoice> {
    use nyaterm_core::browser::BrowserOpenMode;
    // The parsed enum decides the selection, but the stored string is what the
    // draft keeps: an unknown value from a newer build still reads as `auto`
    // here without being rewritten.
    let effective = BrowserOpenMode::from_stored(selected);
    [
        (
            BrowserOpenMode::STORED_AUTO,
            t!("dialog.browserOpenModeAuto"),
        ),
        (
            BrowserOpenMode::STORED_EMBEDDED,
            t!("dialog.browserOpenModeEmbedded"),
        ),
        (
            BrowserOpenMode::STORED_EXTERNAL,
            t!("dialog.browserOpenModeExternal"),
        ),
    ]
    .into_iter()
    .map(|(value, label)| {
        ConnectionEditorChoice::new(
            Some(value.to_string()),
            label,
            effective.as_stored() == value,
        )
    })
    .collect()
}

pub fn ftp_filename_encoding_choices(selected: &str) -> Vec<ConnectionEditorChoice> {
    let selected = CharacterEncoding::parse(selected)
        .map(|encoding| encoding.label().to_string())
        .unwrap_or_else(|_| selected.trim().to_string());
    CharacterEncoding::ALL
        .into_iter()
        .map(|encoding| {
            let label = encoding.label().to_string();
            ConnectionEditorChoice::new(
                Some(label.clone()),
                label.clone(),
                selected.eq_ignore_ascii_case(&label),
            )
        })
        .collect()
}

pub fn sftp_filename_encoding_choices(selected: &str) -> Vec<ConnectionEditorChoice> {
    std::iter::once("terminal")
        .chain(
            CharacterEncoding::ALL
                .into_iter()
                .map(|encoding| encoding.label()),
        )
        .map(|value| {
            let label = if value == "terminal" {
                t!("dialog.sftpFilenameEncodingFollowTerminal").to_string()
            } else {
                value.to_string()
            };
            ConnectionEditorChoice::new(
                Some(value.to_string()),
                label,
                (value == "terminal"
                    && (selected.trim().is_empty()
                        || ["terminal", "global"]
                            .iter()
                            .any(|follow| selected.trim().eq_ignore_ascii_case(follow))))
                    || selected == value
                    || CharacterEncoding::parse(selected)
                        .is_ok_and(|encoding| encoding.label() == value),
            )
        })
        .collect()
}

pub fn ssh_algorithm_mode_choices(selected: &str) -> Vec<ConnectionEditorChoice> {
    [
        ("compatible", t!("dialog.algorithmModeCompatible")),
        ("secure", t!("dialog.algorithmModeSecure")),
        ("custom", t!("dialog.algorithmModeCustom")),
    ]
    .into_iter()
    .map(|(value, label)| {
        ConnectionEditorChoice::new(Some(value.to_string()), label, selected == value)
    })
    .collect()
}

pub fn baud_rate_choices(selected: &str) -> Vec<ConnectionEditorChoice> {
    [
        "9600", "19200", "38400", "57600", "115200", "230400", "460800", "921600",
    ]
    .into_iter()
    .map(|value| {
        ConnectionEditorChoice::new(
            Some(value.to_string()),
            value.to_string(),
            selected == value,
        )
    })
    .collect()
}

pub fn data_bits_choices(selected: &str) -> Vec<ConnectionEditorChoice> {
    ["5", "6", "7", "8"]
        .into_iter()
        .map(|value| {
            ConnectionEditorChoice::new(
                Some(value.to_string()),
                value.to_string(),
                selected == value,
            )
        })
        .collect()
}

pub fn parity_choices(selected: &str) -> Vec<ConnectionEditorChoice> {
    [
        ("none", t!("dialog.parityNone")),
        ("odd", t!("dialog.parityOdd")),
        ("even", t!("dialog.parityEven")),
        ("mark", t!("dialog.parityMark")),
        ("space", t!("dialog.paritySpace")),
    ]
    .into_iter()
    .map(|(value, label)| {
        ConnectionEditorChoice::new(Some(value.to_string()), label, selected == value)
    })
    .collect()
}

pub fn flow_control_choices(selected: &str) -> Vec<ConnectionEditorChoice> {
    [
        ("none", t!("dialog.serialFlowControlNone")),
        ("software", t!("dialog.serialFlowControlSoftware")),
        ("hardware", t!("dialog.serialFlowControlHardware")),
    ]
    .into_iter()
    .map(|(value, label)| {
        ConnectionEditorChoice::new(Some(value.to_string()), label, selected == value)
    })
    .collect()
}

pub fn stop_bits_choices(selected: &str) -> Vec<ConnectionEditorChoice> {
    ["1", "1.5", "2"]
        .into_iter()
        .map(|value| {
            ConnectionEditorChoice::new(
                Some(value.to_string()),
                value.to_string(),
                selected == value,
            )
        })
        .collect()
}

pub fn ssh_agent_forwarding_policy_choices(
    policy: &SshAgentForwardingPolicy,
) -> Vec<ConnectionEditorChoice> {
    vec![
        ConnectionEditorChoice::new(
            Some("allowlist".to_string()),
            t!("dialog.sshAgentPolicyAllowlist"),
            matches!(policy, SshAgentForwardingPolicy::Allowlist { .. }),
        ),
        ConnectionEditorChoice::new(
            Some("all".to_string()),
            t!("dialog.sshAgentPolicyAll"),
            matches!(policy, SshAgentForwardingPolicy::All),
        ),
    ]
}

/// Initial value for a newly selected endpoint type.
pub fn ssh_agent_endpoint(value: &str) -> Option<SshAgentEndpoint> {
    Some(match value {
        "auto" => SshAgentEndpoint::Auto,
        "environment" => SshAgentEndpoint::Environment {
            variable: "SSH_AUTH_SOCK".to_string(),
        },
        "pageant" => SshAgentEndpoint::Pageant,
        "windows_openssh" => SshAgentEndpoint::WindowsOpenSsh,
        "unix_socket" => SshAgentEndpoint::UnixSocket {
            path: String::new(),
        },
        _ => return None,
    })
}

pub fn ssh_agent_endpoint_value(endpoint: &SshAgentEndpoint) -> &'static str {
    match endpoint {
        SshAgentEndpoint::Auto => "auto",
        SshAgentEndpoint::Environment { .. } => "environment",
        SshAgentEndpoint::UnixSocket { .. } => "unix_socket",
        SshAgentEndpoint::WindowsOpenSsh => "windows_openssh",
        SshAgentEndpoint::Pageant => "pageant",
    }
}

pub fn ssh_agent_endpoint_choices(endpoint: &SshAgentEndpoint) -> Vec<ConnectionEditorChoice> {
    let selected = ssh_agent_endpoint_value(endpoint);
    let mut choices = vec![ConnectionEditorChoice::new(
        Some("auto".to_string()),
        t!("dialog.sshAgentAuto"),
        selected == "auto",
    )];
    if cfg!(unix) {
        choices.extend([
            ConnectionEditorChoice::new(
                Some("environment".to_string()),
                t!("dialog.sshAgentEnvironment"),
                selected == "environment",
            ),
            ConnectionEditorChoice::new(
                Some("unix_socket".to_string()),
                t!("dialog.sshAgentUnixSocket"),
                selected == "unix_socket",
            ),
        ]);
    }
    if cfg!(windows) {
        choices.extend([
            ConnectionEditorChoice::new(
                Some("windows_openssh".to_string()),
                t!("dialog.sshAgentWindowsOpenSsh"),
                selected == "windows_openssh",
            ),
            ConnectionEditorChoice::new(
                Some("pageant".to_string()),
                t!("dialog.sshAgentPageant"),
                selected == "pageant",
            ),
        ]);
    }
    if !nyaterm_core::ssh_agent_endpoint_supported_on_current_platform(endpoint) {
        let label = match endpoint {
            SshAgentEndpoint::Environment { .. } => t!("dialog.sshAgentEnvironment"),
            SshAgentEndpoint::UnixSocket { .. } => t!("dialog.sshAgentUnixSocket"),
            SshAgentEndpoint::Pageant => t!("dialog.sshAgentPageant"),
            SshAgentEndpoint::WindowsOpenSsh => t!("dialog.sshAgentWindowsOpenSsh"),
            SshAgentEndpoint::Auto => t!("dialog.sshAgentAuto"),
        };
        choices.push(ConnectionEditorChoice::new(
            Some(selected.to_string()),
            format!("{} ({})", label, t!("dialog.sshAgentUnavailableOnPlatform")),
            true,
        ));
    }
    choices
}

pub fn local_ai_profile_choices(
    program: &str,
    selected: nyaterm_core::AiExecutionProfile,
) -> Vec<ConnectionEditorChoice> {
    use nyaterm_core::AiExecutionProfile;
    use nyaterm_core::agent_capture::local::LocalCommandShell;
    let shell = LocalCommandShell::from_program(program);
    let selected = shell.setting(selected);
    [
        (
            AiExecutionProfile::Auto,
            "auto",
            t!("dialog.localAiAuto").to_string(),
        ),
        (AiExecutionProfile::Posix, "posix", "POSIX".into()),
        (
            AiExecutionProfile::Powershell,
            "powershell",
            "PowerShell".into(),
        ),
        (AiExecutionProfile::Cmd, "cmd", "CMD".into()),
        (
            AiExecutionProfile::SendOnly,
            "send_only",
            t!("dialog.localAiSendOnly").to_string(),
        ),
        (
            AiExecutionProfile::Disabled,
            "disabled",
            t!("dialog.disabled").to_string(),
        ),
    ]
    .into_iter()
    .filter(|(profile, _, _)| shell.setting(*profile) == *profile)
    .map(|(profile, value, label)| {
        ConnectionEditorChoice::new(Some(value.into()), label, selected == profile)
    })
    .collect()
}

pub fn shell_choices(selected: &str) -> Vec<ConnectionEditorChoice> {
    [
        ("powershell.exe", t!("dialog.shellPowerShell")),
        ("pwsh.exe", "PowerShell 7".into()),
        ("cmd.exe", t!("dialog.shellCmd")),
        ("bash", t!("dialog.shellBash")),
        ("wsl.exe", t!("dialog.shellWsl")),
        ("wt.exe", t!("dialog.shellWindowsTerminal")),
    ]
    .into_iter()
    .map(|(value, label)| {
        ConnectionEditorChoice::new(Some(value.to_string()), label, selected == value)
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::{local_ai_profile_choices, password_auth_choices_with_none_label, shell_choices};
    use nyaterm_core::AiExecutionProfile;

    #[test]
    fn local_shell_choices_support_pwsh_and_legacy_profile_repair() {
        assert!(
            shell_choices("pwsh.exe")
                .iter()
                .any(|choice| choice.selected && choice.label == "PowerShell 7")
        );
        for (program, configured, expected) in [
            ("pwsh.exe", AiExecutionProfile::Posix, "auto"),
            ("launcher", AiExecutionProfile::Posix, "posix"),
            ("pwsh.exe", AiExecutionProfile::Disabled, "disabled"),
            ("pwsh.exe", AiExecutionProfile::SendOnly, "send_only"),
        ] {
            let choices = local_ai_profile_choices(program, configured);
            let selected: Vec<_> = choices.iter().filter(|choice| choice.selected).collect();
            assert_eq!(selected.len(), 1);
            assert_eq!(selected[0].value.as_deref(), Some(expected));
        }
    }

    #[test]
    fn ftp_anonymous_login_leads_the_password_tab() {
        let choices =
            password_auth_choices_with_none_label("password", false, Some("Anonymous login"));
        assert_eq!(choices[0].value.as_deref(), Some("none"));
        assert_eq!(choices[1].value.as_deref(), Some("password"));
        assert!(choices[1].selected);
        assert_eq!(
            choices[1].label.as_str(),
            nyaterm_i18n::t!("dialog.password").as_ref()
        );

        let unnamed = password_auth_choices_with_none_label("password", false, None);
        assert_eq!(unnamed[0].value.as_deref(), Some("password"));
        assert_eq!(unnamed[1].value.as_deref(), Some("none"));
    }
}

#[cfg(test)]
mod endpoint_tests {
    use super::{ssh_agent_endpoint, ssh_agent_endpoint_value};

    #[test]
    fn supported_endpoint_choices_round_trip() {
        for id in [
            "auto",
            "environment",
            "unix_socket",
            "pageant",
            "windows_openssh",
        ] {
            assert_eq!(
                ssh_agent_endpoint_value(&ssh_agent_endpoint(id).unwrap()),
                id
            );
        }
        assert!(ssh_agent_endpoint("unknown").is_none());
    }
}
