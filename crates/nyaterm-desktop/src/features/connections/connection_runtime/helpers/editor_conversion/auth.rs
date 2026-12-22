use crate::models::ConnectionEditorPasswordSource;
use crate::models::ConnectionEditorState;
use crate::models::ConnectionKindTab;
use nyaterm_core::ConnectionAuth;

pub(super) fn build(editor: &ConnectionEditorState) -> Option<ConnectionAuth> {
    match editor.kind {
        // A browser connection carries the same two answers every other kind
        // does — which method signs in, and where the secret lives — so it
        // shares this arm instead of dropping both on save. Its only modes are
        // `password` and `none`; the arms below filter the rest out by kind.
        ConnectionKindTab::Ssh
        | ConnectionKindTab::Sftp
        | ConnectionKindTab::Telnet
        | ConnectionKindTab::Rdp
        | ConnectionKindTab::Vnc
        | ConnectionKindTab::Spice
        | ConnectionKindTab::Ftp
        | ConnectionKindTab::Browser => {
            // The SFTP connection type authenticates through the SSH transport,
            // so it keeps the same method choices and the same retained
            // credentials as SSH; only its file-only session differs.
            let ssh_credentials = matches!(
                editor.kind,
                ConnectionKindTab::Ssh | ConnectionKindTab::Sftp
            );
            // Whitespace is part of the secret, including at either end.
            let entered_password = editor.password.clone();
            let existing = editor.existing_password.clone();
            let active_mode =
                if editor.kind == ConnectionKindTab::Vnc && editor.vnc_security.mode == "none" {
                    "none"
                } else {
                    editor.auth_mode.as_str()
                };
            let mode = match active_mode {
                "password" => "password".to_string(),
                "agent" if ssh_credentials => "agent".to_string(),
                "key"
                    if ssh_credentials
                        && editor
                            .key_id
                            .as_deref()
                            .is_some_and(|value| !value.trim().is_empty()) =>
                {
                    "key".to_string()
                }
                _ => "none".to_string(),
            };
            // SSH authentication tabs choose what to use, not what to retain.
            let retain_ssh_credentials = ssh_credentials;
            let (password, has_password) = if (mode == "password" || retain_ssh_credentials)
                && editor.password_source == ConnectionEditorPasswordSource::Direct
            {
                match editor.password_edit {
                    crate::models::ConnectionPasswordEdit::Remove => (None, false),
                    crate::models::ConnectionPasswordEdit::Keep => {
                        let has_password = existing.is_some() && editor.existing_password_locked;
                        (existing, has_password)
                    }
                    crate::models::ConnectionPasswordEdit::Replace => (
                        Some(entered_password).filter(|value| !value.is_empty()),
                        false,
                    ),
                }
            } else {
                (None, false)
            };
            Some(ConnectionAuth {
                account_id: editor
                    .kind
                    .uses_account_identity()
                    .then(|| editor.account_id.clone())
                    .flatten(),
                password_source: editor.kind.uses_account_identity().then_some(
                    if (mode == "password" || retain_ssh_credentials)
                        && editor.password_source == ConnectionEditorPasswordSource::Saved
                    {
                        nyaterm_core::models::credentials::ConnectionPasswordSource::Account
                    } else {
                        nyaterm_core::models::credentials::ConnectionPasswordSource::Connection
                    },
                ),
                // An account-identity protocol keeps its reference in
                // `account_id`; the legacy slot survives only for a record that
                // had no explicit account, which restore preserves one-to-one.
                password_id: (mode == "password" || retain_ssh_credentials)
                    .then(|| editor.password_id.clone())
                    .flatten(),
                username_source: (editor.kind.uses_account_identity()
                    && editor
                        .account_id
                        .as_ref()
                        .is_some_and(|id| !id.trim().is_empty())
                    && editor.username_source
                        == nyaterm_core::ConnectionUsernameSource::Connection)
                    .then_some(nyaterm_core::ConnectionUsernameSource::Connection),
                password,
                key_id: (mode == "key" || retain_ssh_credentials)
                    .then(|| {
                        editor
                            .key_id
                            .clone()
                            .filter(|value| !value.trim().is_empty())
                    })
                    .flatten(),
                otp_id: (editor.kind == ConnectionKindTab::Ssh)
                    .then(|| {
                        editor
                            .otp_id
                            .clone()
                            .filter(|value| !value.trim().is_empty())
                    })
                    .flatten(),
                auto_fill_otp: editor.kind == ConnectionKindTab::Ssh && editor.auto_fill_otp,
                has_password,
                mode,
            })
        }
        _ => None,
    }
}
