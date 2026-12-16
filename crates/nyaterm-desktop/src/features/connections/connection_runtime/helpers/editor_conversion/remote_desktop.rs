use super::super::validation::ConnectionEditorValidationError;
use super::super::validation::parse_port;
use crate::models::ConnectionEditorPasswordSource;
use crate::models::ConnectionEditorState;
use crate::models::ConnectionKindTab;
use nyaterm_core::ConnectionType;
use nyaterm_core::models::connection::validation;

pub(super) fn restore(editor: &mut ConnectionEditorState, config: ConnectionType) {
    match config {
        ConnectionType::Rdp {
            host,
            port,
            username,
            domain,
            backend,
            security,
            display,
            clipboard,
            redirection,
            reconnect,
            swap_control_command,
        } => {
            editor.host = host;
            editor.port = port.to_string();
            editor.username = username;
            editor.domain = domain;
            editor.rdp_backend = backend;
            editor.rdp_security = security;
            editor.rdp_display = display;
            editor.rdp_clipboard = clipboard;
            editor.rdp_redirection = redirection;
            editor.rdp_reconnect = reconnect;
            editor.rdp_swap_control_command = swap_control_command;
        }
        ConnectionType::Spice {
            endpoint,
            username,
            settings,
        } => {
            editor.host = endpoint.host.expose_secret().to_owned();
            editor.username = username;
            editor.spice = crate::models::connections::spice::SpiceEditorDraft::from_saved(
                &endpoint, settings,
            );
        }
        ConnectionType::Vnc {
            username,
            host,
            port,
            security,
            display,
            clipboard,
            reconnect,
            shared,
            view_only,
        } => {
            editor.username = username;
            editor.host = host;
            editor.port = port.to_string();
            editor.vnc_security = security;
            editor.vnc_display = display;
            editor.vnc_clipboard = clipboard;
            editor.vnc_reconnect = reconnect;
            editor.vnc_shared = shared;
            editor.vnc_view_only = view_only;
        }
        _ => unreachable!("conversion dispatcher selects the protocol"),
    }
}

pub(super) fn build(
    editor: &ConnectionEditorState,
) -> Result<ConnectionType, ConnectionEditorValidationError> {
    Ok(match editor.kind {
        ConnectionKindTab::Rdp => {
            let host = editor.host.trim().to_string();
            if host.is_empty() {
                return Err(ConnectionEditorValidationError::HostRequired);
            }
            let port = parse_port(&editor.port)?;
            if !editor.uses_mstsc_rdp() && editor.username.trim().is_empty() {
                return Err(ConnectionEditorValidationError::UsernameRequired);
            }
            if !editor.uses_mstsc_rdp() {
                validation::validate_rdp_display(&editor.rdp_display)?;
                validation::validate_rdp_reconnect(editor.rdp_reconnect.max_attempts)?;
            }
            if editor.uses_mstsc_rdp() {
                if editor.proxy_id.is_some() || editor.proxy_jump_id.is_some() {
                    return Err(ConnectionEditorValidationError::RdpMstscRelayUnsupported);
                }
                crate::platform::mstsc::MstscTarget::new(&host, port)
                    .map_err(|_| ConnectionEditorValidationError::RdpMstscHostInvalid)?;
            }
            if matches!(editor.rdp_backend.as_str(), "windows" | "active-x") {
                validation::validate_native_rdp(
                    editor.proxy_id.is_some() || editor.proxy_jump_id.is_some(),
                    editor.rdp_security.windows_authentication.as_deref(),
                )?;
            }
            ConnectionType::Rdp {
                host,
                port,
                username: editor.username.trim().to_string(),
                domain: editor.domain.trim().to_string(),
                backend: editor.rdp_backend.clone(),
                security: editor.rdp_security.clone(),
                display: editor.rdp_display.clone(),
                clipboard: editor.rdp_clipboard.clone(),
                redirection: editor.rdp_redirection.clone(),
                reconnect: editor.rdp_reconnect.clone(),
                swap_control_command: editor.rdp_swap_control_command,
            }
        }
        ConnectionKindTab::Spice => {
            let (endpoint, settings) = editor
                .spice
                .build(&editor.host)
                .map_err(ConnectionEditorValidationError::SpiceInvalid)?;
            ConnectionType::Spice {
                endpoint,
                username: editor.username.trim().to_owned(),
                settings,
            }
        }
        ConnectionKindTab::Vnc => {
            let host = editor.host.trim().to_string();
            if host.is_empty() {
                return Err(ConnectionEditorValidationError::HostRequired);
            }
            let port = parse_port(&editor.port)?;
            validation::validate_vnc_username(&editor.username)?;
            validation::validate_vnc_reconnect(editor.vnc_reconnect.max_attempts)?;
            if editor.auth_mode == "password"
                && editor.vnc_security.mode != "none"
                && editor.password_source == ConnectionEditorPasswordSource::Direct
                && editor.password_edit == crate::models::ConnectionPasswordEdit::Replace
            {
                validation::validate_vnc_password_length(
                    &editor.vnc_security.mode,
                    editor.password.len(),
                )?;
            }
            ConnectionType::Vnc {
                username: editor.username.trim().to_owned(),
                host,
                port,
                security: editor.vnc_security.clone(),
                display: editor.vnc_display.clone(),
                clipboard: editor.vnc_clipboard.clone(),
                reconnect: editor.vnc_reconnect.clone(),
                shared: editor.vnc_shared,
                view_only: editor.vnc_view_only,
            }
        }
        _ => unreachable!("conversion dispatcher selects the protocol"),
    })
}
