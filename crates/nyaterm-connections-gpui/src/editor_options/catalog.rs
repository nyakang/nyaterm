use super::ConnectionEditorChoice;
use rust_i18n::t;

// These projections deliberately omit passwords, private keys, OTP seeds and tokens.
#[derive(Clone)]
pub struct AccountOption {
    pub id: String,
    pub name: String,
    pub username: String,
    pub has_password: bool,
}
#[derive(Clone)]
pub struct SshKeyOption {
    pub id: String,
    pub name: String,
    pub key_file_path: Option<String>,
    pub cert_file_path: Option<String>,
}
#[derive(Clone)]
pub struct OtpOption {
    pub id: String,
    pub issuer: String,
    pub username: String,
    pub otp_type: String,
    pub algorithm: String,
    pub digits: u8,
}
#[derive(Clone)]
pub struct ProxyOption {
    pub id: String,
    pub name: String,
    pub subtitle: String,
    pub search_text: String,
}
#[derive(Clone)]
pub struct JumpHostOption {
    pub id: String,
    pub name: String,
    pub host: String,
    pub username: String,
    pub group_path: String,
    pub port: u16,
}
#[derive(Clone)]
pub struct SerialPortOption {
    pub name: String,
    pub detail: Option<String>,
}

pub fn ssh_key_choices(
    keys: &[SshKeyOption],
    selected: Option<&str>,
) -> Vec<ConnectionEditorChoice> {
    let mut choices = vec![ConnectionEditorChoice::new(
        None,
        t!("dialog.none"),
        selected.is_none(),
    )];
    choices.extend(keys.iter().map(|key| {
        let search_text = [Some(key.name.as_str()), key.key_file_path.as_deref()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
        let subtitle = key
            .key_file_path
            .clone()
            .or_else(|| key.cert_file_path.clone());
        let mut choice = ConnectionEditorChoice::new(
            Some(key.id.clone()),
            key.name.clone(),
            selected == Some(key.id.as_str()),
        )
        .search_text(search_text);
        if let Some(subtitle) = subtitle {
            choice = choice.subtitle(subtitle);
        }
        choice
    }));
    choices
}

/// Saved-password select: a plain entry list plus a stale-reference entry for
/// an id that is no longer in the password catalog.
pub fn password_choices(
    passwords: &[AccountOption],
    selected: Option<&str>,
    none_selected: bool,
    missing_reference: Option<&str>,
) -> Vec<ConnectionEditorChoice> {
    let mut choices = vec![ConnectionEditorChoice::new(
        None,
        t!("dialog.none"),
        none_selected,
    )];
    choices.extend(passwords.iter().map(|password| {
        ConnectionEditorChoice::new(
            Some(password.id.clone()),
            password.name.clone(),
            selected == Some(password.id.as_str()),
        )
        .subtitle(password.username.clone())
    }));
    if let Some(id) = missing_reference.filter(|id| !passwords.iter().any(|entry| entry.id == *id))
    {
        choices.push(ConnectionEditorChoice::new(
            Some(id.to_string()),
            t!("passwordManager.missingAccount"),
            true,
        ));
    }
    choices
}

/// Account select: the same catalog, but the empty entry means a manually
/// entered identity and each entry reports the saved-password state.
pub fn account_choices(
    passwords: &[AccountOption],
    selected: Option<&str>,
    none_selected: bool,
    missing_reference: Option<&str>,
) -> Vec<ConnectionEditorChoice> {
    let mut choices = password_choices(passwords, selected, none_selected, missing_reference);
    if let Some(choice) = choices.first_mut().filter(|choice| choice.value.is_none()) {
        choice.label = t!("authForm.manualIdentity").to_string();
    }
    for choice in choices.iter_mut().filter(|choice| choice.value.is_some()) {
        let Some(id) = choice.value.as_deref() else {
            continue;
        };
        let Some(account) = passwords.iter().find(|entry| entry.id == id) else {
            continue;
        };
        let username = account.username.trim();
        let username = if username.is_empty() {
            t!("authForm.accountUsernameFallback").to_string()
        } else {
            username.to_string()
        };
        let password_status = if account.has_password {
            t!("authForm.passwordSaved")
        } else {
            t!("authForm.passwordNotSaved")
        };
        choice.subtitle = Some(format!("{username} · {password_status}"));
    }
    choices
}

pub fn otp_choices(entries: &[OtpOption], selected: Option<&str>) -> Vec<ConnectionEditorChoice> {
    let mut choices = vec![ConnectionEditorChoice::new(
        None,
        t!("dialog.noOtp"),
        selected.is_none(),
    )];
    choices.extend(entries.iter().map(|entry| {
        let label = if entry.issuer.is_empty() {
            entry.username.clone()
        } else if entry.username.is_empty() {
            entry.issuer.clone()
        } else {
            format!("{} ({})", entry.issuer, entry.username)
        };
        let subtitle = [
            entry.otp_type.to_ascii_uppercase(),
            entry.algorithm.clone(),
            entry.digits.to_string(),
        ]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
        let search_text = [
            entry.issuer.as_str(),
            entry.username.as_str(),
            entry.otp_type.as_str(),
            entry.algorithm.as_str(),
        ]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
        ConnectionEditorChoice::new(
            Some(entry.id.clone()),
            label,
            selected == Some(entry.id.as_str()),
        )
        .search_text(search_text)
        .subtitle(subtitle)
    }));
    choices
}

pub fn proxy_choices(
    proxies: &[ProxyOption],
    selected: Option<&str>,
) -> Vec<ConnectionEditorChoice> {
    let mut choices = vec![ConnectionEditorChoice::new(
        None,
        t!("dialog.noProxy"),
        selected.is_none(),
    )];
    choices.extend(proxies.iter().map(|proxy| {
        ConnectionEditorChoice::new(
            Some(proxy.id.clone()),
            proxy.name.clone(),
            selected == Some(proxy.id.as_str()),
        )
        .search_text(proxy.search_text.clone())
        .subtitle(proxy.subtitle.clone())
    }));
    choices
}

pub fn proxy_jump_choices(
    connections: &[JumpHostOption],
    selected: Option<&str>,
) -> Vec<ConnectionEditorChoice> {
    let mut choices = vec![ConnectionEditorChoice::new(
        None,
        t!("dialog.noProxyJump"),
        selected.is_none(),
    )];
    choices.extend(connections.iter().map(|connection| {
        let host_port = format!("{}:{}", connection.host, connection.port);
        let subtitle = [
            connection.group_path.as_str(),
            host_port.as_str(),
            connection.username.as_str(),
        ]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
        let search_text = [
            connection.name.as_str(),
            connection.host.as_str(),
            connection.username.as_str(),
            connection.group_path.as_str(),
        ]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
        ConnectionEditorChoice::new(
            Some(connection.id.clone()),
            connection.name.clone(),
            selected == Some(connection.id.as_str()),
        )
        .search_text(search_text)
        .subtitle(subtitle)
    }));
    choices
}

pub fn serial_port_choices(
    ports: &[SerialPortOption],
    in_use: &std::collections::HashSet<String>,
    selected: &str,
) -> Vec<ConnectionEditorChoice> {
    let mut choices = Vec::new();
    if !selected.is_empty() && !ports.iter().any(|port| port.name == selected) {
        let mut choice =
            ConnectionEditorChoice::new(Some(selected.to_string()), selected.to_string(), true);
        if in_use.contains(selected) {
            choice.disabled = true;
            choice.label = format!("{selected} · {}", t!("dialog.serialPortInUse"));
        }
        choices.push(choice);
    }
    choices.extend(ports.iter().map(|port| {
        let mut choice = ConnectionEditorChoice::new(
            Some(port.name.clone()),
            port.name.clone(),
            selected == port.name,
        );
        if let Some(detail) = port.detail.clone() {
            choice = choice
                .search_text(format!("{} {detail}", port.name))
                .subtitle(detail);
        }
        if in_use.contains(&port.name) {
            choice.disabled = true;
            choice.label = format!("{} · {}", port.name, t!("dialog.serialPortInUse"));
        }
        choice
    }));
    choices
}

/// Editor port list: the device list plus the option that defers the choice.
///
/// Picking a device is an explicit decision, so the saved port is only shown as
/// selected while nothing is deferred.
pub fn editor_serial_port_choices(
    ports: &[SerialPortOption],
    in_use: &std::collections::HashSet<String>,
    selected: &str,
    ask_at_connect: bool,
    ask_value: &str,
) -> Vec<ConnectionEditorChoice> {
    let mut choices = vec![ConnectionEditorChoice::new(
        Some(ask_value.to_string()),
        t!("dialog.askAtConnect").to_string(),
        ask_at_connect,
    )];
    let selected = if ask_at_connect { "" } else { selected };
    choices.extend(serial_port_choices(ports, in_use, selected));
    choices
}

#[cfg(test)]
mod tests {
    use super::{AccountOption, SerialPortOption, account_choices, editor_serial_port_choices};
    use std::collections::HashSet;

    #[test]
    fn account_metadata_keeps_a_missing_reference_visible() {
        let accounts = [AccountOption {
            id: "account".into(),
            name: "Server".into(),
            username: "user".into(),
            has_password: true,
        }];
        let choices = account_choices(&accounts, Some("removed"), false, Some("removed"));
        assert_eq!(choices.len(), 3);
        assert_eq!(choices[1].value.as_deref(), Some("account"));
        assert!(choices[1].subtitle.as_ref().unwrap().contains("user"));
        assert_eq!(choices[2].value.as_deref(), Some("removed"));
        assert!(choices[2].selected);
    }

    #[test]
    fn deferred_serial_choice_preserves_busy_ports_without_selecting_a_device() {
        let ports = [SerialPortOption {
            name: "COM4".into(),
            detail: Some("USB adapter".into()),
        }];
        let choices = editor_serial_port_choices(
            &ports,
            &HashSet::from(["COM4".into()]),
            "COM4",
            true,
            "deferred",
        );
        assert_eq!(choices[0].value.as_deref(), Some("deferred"));
        assert!(choices[0].selected);
        assert!(!choices[1].selected);
        assert!(choices[1].disabled);
        assert_eq!(choices[1].subtitle.as_deref(), Some("USB adapter"));
    }
}
