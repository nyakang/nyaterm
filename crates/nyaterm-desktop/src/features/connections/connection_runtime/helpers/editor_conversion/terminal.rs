use super::super::text::non_empty_optional;
use super::super::text::non_empty_or;
use super::super::validation::ConnectionEditorValidationError;
use super::super::validation::parse_port;
use super::values::editor_encoding_to_saved;
use super::values::encoding_to_editor_value;
use crate::models::ConnectionEditorState;
use crate::models::ConnectionKindTab;
use nyaterm_core::AiExecutionProfile;
use nyaterm_core::ConnectionType;
use nyaterm_core::TelnetAutoLoginConfig;
use nyaterm_core::agent_capture::local::LocalCommandShell;
use nyaterm_core::models::connection::validation;

pub(super) fn restore(editor: &mut ConnectionEditorState, config: ConnectionType) {
    match config {
        ConnectionType::LocalTerminal {
            shell_path,
            shell_args,
            working_dir,
            ai_execution_profile,
            encoding,
            ..
        } => {
            editor.local_ai_execution_profile =
                LocalCommandShell::from_program(&shell_path).setting(ai_execution_profile);
            editor.shell_path = shell_path;
            editor.shell_args = shell_args;
            editor.working_dir = working_dir.unwrap_or_default();
            editor.encoding = encoding_to_editor_value(&encoding);
        }
        ConnectionType::Telnet {
            host,
            port,
            username,
            raw_tcp_cli,
            enter_mode,
            local_echo,
            local_line_edit,
            force_character_at_a_time,
            send_naws,
            send_sga,
            keep_alive_interval_secs,
            backspace_mode,
            encoding,
            ..
        } => {
            editor.host = host;
            editor.port = port.to_string();
            editor.username = username;
            editor.raw_tcp_cli = raw_tcp_cli;
            editor.telnet_enter_mode = enter_mode;
            editor.local_echo = local_echo;
            editor.local_line_edit = local_line_edit;
            editor.force_character_at_a_time = force_character_at_a_time;
            editor.send_naws = send_naws;
            editor.send_sga = send_sga;
            editor.telnet_keep_alive_interval_secs = keep_alive_interval_secs.to_string();
            editor.backspace_mode = backspace_mode;
            editor.encoding = encoding_to_editor_value(&encoding);
        }
        ConnectionType::Serial {
            port_name,
            baud_rate,
            data_bits,
            parity,
            flow_control,
            stop_bits,
            connect_prompt,
            backspace_mode,
            encoding,
            disable_raw_colors,
            ..
        } => {
            editor.serial_port = port_name;
            editor.baud_rate = baud_rate.to_string();
            editor.serial_prompt_port = connect_prompt.port;
            editor.serial_prompt_baud_rate = connect_prompt.baud_rate;
            editor.data_bits = data_bits.to_string();
            editor.parity = parity;
            editor.flow_control = flow_control;
            editor.stop_bits = stop_bits;
            editor.backspace_mode = backspace_mode;
            editor.encoding = encoding_to_editor_value(&encoding);
            editor.disable_raw_colors = disable_raw_colors;
        }
        _ => unreachable!("conversion dispatcher selects the protocol"),
    }
}

pub(super) fn build(
    editor: &ConnectionEditorState,
) -> Result<ConnectionType, ConnectionEditorValidationError> {
    Ok(match editor.kind {
        ConnectionKindTab::Local => {
            let shell_path = editor.shell_path.trim().to_string();
            if shell_path.is_empty() {
                return Err(ConnectionEditorValidationError::ShellPathRequired);
            }
            ConnectionType::LocalTerminal {
                ai_execution_profile: LocalCommandShell::from_program(&shell_path)
                    .setting(editor.local_ai_execution_profile),
                shell_path,
                shell_args: editor.shell_args.trim().to_string(),
                working_dir: non_empty_optional(&editor.working_dir),
                encoding: editor_encoding_to_saved(&editor.encoding),
                dynamic_tab_title: editor.dynamic_tab_title,
            }
        }
        ConnectionKindTab::Telnet => {
            let host = editor.host.trim().to_string();
            if host.is_empty() {
                return Err(ConnectionEditorValidationError::HostRequired);
            }
            let port = parse_port(&editor.port)?;
            ConnectionType::Telnet {
                host,
                port,
                username: editor.username.trim().to_string(),
                ai_execution_profile: AiExecutionProfile::Auto,
                backspace_mode: nyaterm_core::terminal::connection_input::BackspaceMode::parse(
                    &editor.backspace_mode,
                )
                .persistence_id()
                .to_string(),
                raw_tcp_cli: editor.raw_tcp_cli,
                enter_mode: non_empty_or(editor.telnet_enter_mode.clone(), "cr"),
                local_echo: editor.local_echo,
                local_line_edit: editor.local_line_edit,
                force_character_at_a_time: editor.force_character_at_a_time,
                send_naws: editor.send_naws,
                send_sga: editor.send_sga,
                keep_alive_interval_secs: editor
                    .telnet_keep_alive_interval_secs
                    .trim()
                    .parse::<u32>()
                    .map_err(|_| ConnectionEditorValidationError::TelnetKeepAliveIntervalInvalid)?,
                auto_login: TelnetAutoLoginConfig {
                    enabled: editor.telnet_auto_login_enabled,
                    send_wake_enter: editor.telnet_auto_login_send_wake_enter,
                    timeout_ms: editor
                        .telnet_auto_login_timeout_ms
                        .trim()
                        .parse::<u64>()
                        .unwrap_or(60_000)
                        .clamp(100, 600_000),
                    username_prompt_regex: non_empty_optional(
                        &editor.telnet_auto_login_username_prompt_regex,
                    ),
                    password_prompt_regex: non_empty_optional(
                        &editor.telnet_auto_login_password_prompt_regex,
                    ),
                    success_prompt_regex: non_empty_optional(
                        &editor.telnet_auto_login_success_prompt_regex,
                    ),
                    failure_prompt_regex: non_empty_optional(
                        &editor.telnet_auto_login_failure_prompt_regex,
                    ),
                    max_retries: editor
                        .telnet_auto_login_max_retries
                        .trim()
                        .parse::<u8>()
                        .unwrap_or(0),
                },
                encoding: editor_encoding_to_saved(&editor.encoding),
            }
        }
        ConnectionKindTab::Serial => {
            let port_name = editor.serial_port.trim().to_string();
            // A deferred port is chosen at connect time; only a connection that
            // never asks needs the device up front.
            if port_name.is_empty() && !editor.serial_prompt_port {
                return Err(ConnectionEditorValidationError::SerialPortRequired);
            }
            let baud_rate = editor
                .baud_rate
                .trim()
                .parse::<u32>()
                .map_err(|_| ConnectionEditorValidationError::BaudRateInvalid)?;
            validation::validate_baud_rate(baud_rate)?;
            let data_bits = editor
                .data_bits
                .trim()
                .parse::<u8>()
                .unwrap_or(8)
                .clamp(5, 8);
            ConnectionType::Serial {
                port_name,
                baud_rate,
                data_bits,
                parity: non_empty_or(editor.parity.clone(), "none"),
                flow_control: editor.flow_control,
                stop_bits: non_empty_or(editor.stop_bits.clone(), "1"),
                connect_prompt: nyaterm_core::models::connection::SerialConnectPrompt {
                    port: editor.serial_prompt_port,
                    baud_rate: editor.serial_prompt_baud_rate,
                },
                ai_execution_profile: AiExecutionProfile::Auto,
                backspace_mode: nyaterm_core::terminal::connection_input::BackspaceMode::parse(
                    &editor.backspace_mode,
                )
                .persistence_id()
                .to_string(),
                encoding: editor_encoding_to_saved(&editor.encoding),
                disable_raw_colors: editor.disable_raw_colors,
            }
        }
        _ => unreachable!("conversion dispatcher selects the protocol"),
    })
}
