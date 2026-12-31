//! Catalog adapters; discovery, eligibility and credentials remain in desktop.

use crate::features::pages::connections::list::ConnectionEditorChoice;
use nyaterm_connections_gpui::editor_options::catalog::{
    self, AccountOption, JumpHostOption, OtpOption, ProxyOption, SerialPortOption, SshKeyOption,
};
use nyaterm_core::{ConnectionType, OtpEntry, ProxyConfig, SavedConnection, SavedPassword, SshKey};

pub(in crate::features) use nyaterm_connections_gpui::editor_options::protocol::{
    backspace_choices, baud_rate_choices, browser_open_mode_choices, data_bits_choices,
    encoding_choices, flow_control_choices, ftp_filename_encoding_choices,
    ftp_passive_mode_choices, ftp_security_mode_choices, ftp_tls_version_choices,
    local_ai_profile_choices, parity_choices, password_auth_choices_with_none_label,
    rdp_audio_choices, rdp_backend_choices, rdp_certificate_policy_choices,
    rdp_display_mode_choices, recording_mode_choices, sftp_cwd_follow_choices,
    sftp_filename_encoding_choices, sftp_pipeline_depth_choices, shell_choices,
    ssh_agent_endpoint_choices, ssh_agent_endpoint_value, ssh_agent_forwarding_policy_choices,
    ssh_algorithm_mode_choices, ssh_auth_choices, ssh_profile_choices, ssh_terminal_type_choices,
    stop_bits_choices, telnet_enter_choices, vnc_scale_choices, vnc_security_choices,
};

fn account_options(accounts: &[SavedPassword]) -> Vec<AccountOption> {
    accounts
        .iter()
        .map(|account| AccountOption {
            id: account.id.clone(),
            name: account.name.clone(),
            username: account.username.clone(),
            has_password: account.has_password,
        })
        .collect()
}
pub(in crate::features) fn ssh_key_choices(
    keys: &[SshKey],
    selected: Option<&str>,
) -> Vec<ConnectionEditorChoice> {
    let keys = keys
        .iter()
        .map(|key| SshKeyOption {
            id: key.id.clone(),
            name: key.name.clone(),
            key_file_path: key.key_file_path.clone(),
            cert_file_path: key.cert_file_path.clone(),
        })
        .collect::<Vec<_>>();
    catalog::ssh_key_choices(&keys, selected)
}
pub(in crate::features) fn password_choices(
    accounts: &[SavedPassword],
    selected: Option<&str>,
    none_selected: bool,
    missing_reference: Option<&str>,
) -> Vec<ConnectionEditorChoice> {
    catalog::password_choices(
        &account_options(accounts),
        selected,
        none_selected,
        missing_reference,
    )
}
pub(in crate::features) fn account_choices(
    accounts: &[SavedPassword],
    selected: Option<&str>,
    none_selected: bool,
    missing_reference: Option<&str>,
) -> Vec<ConnectionEditorChoice> {
    catalog::account_choices(
        &account_options(accounts),
        selected,
        none_selected,
        missing_reference,
    )
}
pub(in crate::features) fn otp_choices(
    entries: &[OtpEntry],
    selected: Option<&str>,
) -> Vec<ConnectionEditorChoice> {
    let entries = entries
        .iter()
        .map(|entry| OtpOption {
            id: entry.id.clone(),
            issuer: entry.issuer.clone(),
            username: entry.username.clone(),
            otp_type: entry.otp_type.clone(),
            algorithm: entry.algorithm.clone(),
            digits: entry.digits,
        })
        .collect::<Vec<_>>();
    catalog::otp_choices(&entries, selected)
}
pub(in crate::features) fn proxy_choices(
    proxies: &[ProxyConfig],
    selected: Option<&str>,
) -> Vec<ConnectionEditorChoice> {
    let proxies = proxies
        .iter()
        .map(|proxy| {
            let protocol = proxy.protocol.to_ascii_uppercase();
            let subtitle = if proxy.protocol == "proxycommand" {
                // Commands can include credentials. Keep them out of search and tooltips.
                protocol.clone()
            } else {
                [
                    format!("{} {}:{}", protocol, proxy.host, proxy.port),
                    proxy.username.clone().unwrap_or_default(),
                ]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" · ")
            };
            let search_text = [
                proxy.name.clone(),
                proxy.protocol.clone(),
                proxy.host.clone(),
                proxy.port.to_string(),
                proxy.username.clone().unwrap_or_default(),
            ]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
            ProxyOption {
                group_id: proxy.group_id.clone(),
                id: proxy.id.clone(),
                name: proxy.name.clone(),
                subtitle,
                search_text,
            }
        })
        .collect::<Vec<_>>();
    catalog::proxy_choices(&proxies, selected)
}
pub(in crate::features) fn proxy_jump_choices(
    connections: &[SavedConnection],
    excluded: &[&str],
    selected: Option<&str>,
) -> Vec<ConnectionEditorChoice> {
    let eligible = nyaterm_core::models::network::routes::eligible_jumps(connections, excluded);
    let candidates = connections
        .iter()
        .filter(|connection| eligible.contains(connection.id.as_str()))
        .map(|connection| {
            let ConnectionType::Ssh {
                host,
                port,
                username,
                ..
            } = &connection.config
            else {
                unreachable!("SSH candidates were filtered")
            };
            JumpHostOption {
                id: connection.id.clone(),
                name: connection.name.clone(),
                host: host.clone(),
                port: *port,
                username: username.clone(),
                group_id: connection.group_id.clone(),
            }
        })
        .collect::<Vec<_>>();
    catalog::proxy_jump_choices(&candidates, selected)
}
fn serial_options(ports: &[nyaterm_transport::SerialPortInfo]) -> Vec<SerialPortOption> {
    ports
        .iter()
        .map(|port| SerialPortOption {
            name: port.port_name.clone(),
            detail: port.detail(),
        })
        .collect()
}
pub(in crate::features) fn serial_port_choices(
    ports: &[nyaterm_transport::SerialPortInfo],
    in_use: &std::collections::HashSet<String>,
    selected: &str,
) -> Vec<ConnectionEditorChoice> {
    catalog::serial_port_choices(&serial_options(ports), in_use, selected)
}
pub(in crate::features) fn editor_serial_port_choices(
    ports: &[nyaterm_transport::SerialPortInfo],
    in_use: &std::collections::HashSet<String>,
    selected: &str,
    ask_at_connect: bool,
) -> Vec<ConnectionEditorChoice> {
    catalog::editor_serial_port_choices(
        &serial_options(ports),
        in_use,
        selected,
        ask_at_connect,
        crate::models::SERIAL_PORT_ASK_AT_CONNECT,
    )
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use nyaterm_transport::SerialPortInfo;

    use super::{
        editor_serial_port_choices, proxy_choices, proxy_jump_choices, serial_port_choices,
    };
    use crate::models::SERIAL_PORT_ASK_AT_CONNECT;
    use nyaterm_core::{ProxyConfig, SavedConnection};

    #[test]
    fn network_choices_preserve_group_ids_and_exclude_cyclic_jump_hosts() {
        let proxy: ProxyConfig = serde_json::from_value(serde_json::json!({
            "id": "proxy", "name": "Office", "group_id": "network",
            "protocol": "socks5", "host": "office.example", "port": 1080
        }))
        .unwrap();
        let choices = proxy_choices(&[proxy], Some("proxy"));
        assert!(choices[1].selected);
        assert_eq!(choices[1].group_id.as_deref(), Some("network"));
        assert_eq!(
            choices[1].subtitle.as_deref(),
            Some("SOCKS5 office.example:1080")
        );

        let connections: Vec<SavedConnection> = serde_json::from_value(serde_json::json!([
            {"id":"target", "name":"Target", "type":"ssh", "host":"target.example"},
            {"id":"cycle", "name":"Loop", "type":"ssh", "host":"loop.example", "network":{"proxy_jump_id":"target"}},
            {"id":"jump", "name":"Gateway", "type":"ssh", "host":"jump.example", "port":2222, "username":"ops", "group_id":"servers"}
        ])).unwrap();
        let choices = proxy_jump_choices(&connections, &["target"], Some("jump"));
        assert_eq!(choices.len(), 2);
        assert!(choices[0].value.is_none());
        assert!(choices[1].selected);
        assert_eq!(choices[1].group_id.as_deref(), Some("servers"));
        assert_eq!(
            choices[1].subtitle.as_deref(),
            Some("ops@jump.example:2222")
        );
    }

    #[test]
    fn proxy_commands_are_absent_from_display_and_search() {
        let proxy = ProxyConfig {
            protocol: "proxycommand".into(),
            command: Some("example --private".into()),
            ..Default::default()
        };
        let choices = proxy_choices(&[proxy], None);
        assert_eq!(choices[1].subtitle.as_deref(), Some("PROXYCOMMAND"));
        assert!(!choices[1].search_text.as_ref().unwrap().contains("private"));
    }

    fn port(name: &str) -> SerialPortInfo {
        SerialPortInfo {
            port_name: name.to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn the_device_dropdown_offers_deferring_ahead_of_the_enumerated_ports() {
        let ports = [port("COM3"), port("COM4")];
        let in_use = HashSet::from(["COM4".to_string()]);

        let deferred = editor_serial_port_choices(&ports, &in_use, "COM3", true);
        assert_eq!(
            deferred[0].value.as_deref(),
            Some(SERIAL_PORT_ASK_AT_CONNECT)
        );
        assert!(deferred[0].selected);
        // Deferring wins the display: the saved device is only a default now.
        assert!(deferred[1..].iter().all(|choice| !choice.selected));
        assert!(!deferred[1].disabled);
        assert!(
            deferred[2].disabled,
            "a busy port stays listed but unusable"
        );

        // Picking a device is an explicit choice, so the deferral loses the check.
        let explicit = editor_serial_port_choices(&ports, &in_use, "COM3", false);
        assert!(!explicit[0].selected);
        assert!(explicit[1].selected);
    }

    #[test]
    fn batch_editing_sets_a_device_and_never_defers_it() {
        let choices = serial_port_choices(&[port("COM3")], &HashSet::new(), "COM3");
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0].value.as_deref(), Some("COM3"));
    }
}
