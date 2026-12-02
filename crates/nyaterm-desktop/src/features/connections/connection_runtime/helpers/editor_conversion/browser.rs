use super::super::validation::ConnectionEditorValidationError;
use crate::models::ConnectionEditorState;
use crate::models::ConnectionKindTab;
use nyaterm_core::ConnectionType;

pub(super) fn restore(editor: &mut ConnectionEditorState, config: ConnectionType) {
    match config {
        // Browser login and certificate policy are restored independently of host/port.
        ConnectionType::Browser {
            username,
            allow_invalid_certificates,
            ..
        } => {
            editor.username = username;
            editor.browser_allow_invalid_certificates = allow_invalid_certificates;
        }
        _ => unreachable!("conversion dispatcher selects the protocol"),
    }
}

pub(super) fn build(
    editor: &ConnectionEditorState,
) -> Result<ConnectionType, ConnectionEditorValidationError> {
    Ok(match editor.kind {
        ConnectionKindTab::Browser => {
            // Validation happens here rather than in the UI so an imported or
            // pasted address can never reach storage unnormalized.
            let url = nyaterm_core::browser::normalize_browser_url(&editor.browser_url)
                .map_err(|error| ConnectionEditorValidationError::BrowserUrl(error.to_string()))?;
            ConnectionType::Browser {
                url,
                open_mode: editor.browser_open_mode.clone(),
                username: editor.username.trim().to_string(),
                auto_type: Default::default(),
                allow_invalid_certificates: editor.browser_allow_invalid_certificates,
            }
        }
        _ => unreachable!("conversion dispatcher selects the protocol"),
    })
}
