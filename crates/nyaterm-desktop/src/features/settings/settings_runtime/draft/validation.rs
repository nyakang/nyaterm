use crate::features::NyaTermApp;
use nyaterm_i18n::t;

impl NyaTermApp {
    pub(in crate::features) fn pending_settings_cloud_error(&self) -> Option<String> {
        let settings = self.cloud_sync.pending_settings();
        if !settings.enabled {
            return None;
        }
        let master_password = self.settings.master_password();
        if !master_password.enabled {
            return Some(t!("settings.syncEnableMasterPasswordFirst").to_string());
        }
        if !self.settings.summary().has_master_password && master_password.draft.is_empty() {
            return Some(t!("settings.syncMasterPasswordRequired").to_string());
        }
        let missing_key = match settings.provider.as_str() {
            "webdav" if settings.webdav.endpoint.trim().is_empty() => {
                Some("settings.webdavEndpointRequired")
            }
            "s3" if settings.s3.endpoint.trim().is_empty() => Some("settings.s3EndpointRequired"),
            "s3" if settings.s3.bucket.trim().is_empty() => Some("settings.s3BucketRequired"),
            "s3" if settings
                .s3
                .access_key_id
                .as_deref()
                .unwrap_or("")
                .trim()
                .is_empty()
                != settings
                    .s3
                    .secret_access_key
                    .as_deref()
                    .unwrap_or("")
                    .trim()
                    .is_empty() =>
            {
                Some("settings.s3CredentialsIncomplete")
            }
            "gitee_snippet" if settings.gitee_snippet.api_endpoint.trim().is_empty() => {
                Some("settings.giteeSnippetEndpointRequired")
            }
            "gitee_snippet" if settings.gitee_snippet.gist_id.trim().is_empty() => {
                Some("settings.giteeSnippetIdRequired")
            }
            "gitee_snippet"
                if settings
                    .gitee_snippet
                    .access_token
                    .as_deref()
                    .unwrap_or("")
                    .trim()
                    .is_empty() =>
            {
                Some("settings.giteeSnippetTokenRequired")
            }
            "google_drive" => drive_validation_key(
                settings.google_drive.refresh_token.as_deref(),
                settings.google_drive.client_id.as_deref(),
                settings.google_drive.client_secret.as_deref(),
            ),
            "onedrive" => drive_validation_key(
                settings.onedrive.refresh_token.as_deref(),
                settings.onedrive.client_id.as_deref(),
                settings.onedrive.client_secret.as_deref(),
            ),
            "aliyun_drive" => drive_validation_key(
                settings.aliyun_drive.refresh_token.as_deref(),
                settings.aliyun_drive.client_id.as_deref(),
                settings.aliyun_drive.client_secret.as_deref(),
            ),
            "github_gist" if settings.github_gist.gist_id.trim().is_empty() => {
                Some("settings.githubGistRequired")
            }
            "github_gist"
                if settings
                    .github_gist
                    .access_token
                    .as_deref()
                    .unwrap_or("")
                    .trim()
                    .is_empty() =>
            {
                Some("settings.githubGistTokenRequired")
            }
            _ => None,
        };
        missing_key.map(|key| t!(key).to_string())
    }

    /// Reasons the settings draft must not be persisted right now.
    ///
    /// The master-password case is the one the report cares about: enabling the
    /// switch with no stored password and no draft leaves nothing to save, so the
    /// post-apply rebase which reads `has_master_password` from disk would turn the
    /// switch back off. Block instead of silently reverting.
    pub(in crate::features) fn pending_settings_validation_error(&self) -> Option<String> {
        let settings = self.settings.summary();
        if nyaterm_core::terminal::connection_input::parse_shell_args(
            settings.default_local_shell_args.expose_secret(),
        )
        .is_err()
        {
            return Some(t!("dialog.shellArgsUnclosedQuote").to_string());
        }
        if let Some(error) = self.pending_settings_cloud_error() {
            return Some(error);
        }
        if let Some(error) = self.ai_provider_validation_error() {
            return Some(error);
        }
        if let Some(error) = self.ai.agent_settings_validation_error() {
            return Some(error);
        }
        let master_password = self.settings.master_password();
        if master_password.enabled
            && !self.settings.summary().has_master_password
            && master_password.draft.is_empty()
        {
            return Some(t!("settings.masterPasswordEnterBeforeEnabling").to_string());
        }
        None
    }
}

fn drive_validation_key(
    refresh_token: Option<&str>,
    client_id: Option<&str>,
    client_secret: Option<&str>,
) -> Option<&'static str> {
    if refresh_token.unwrap_or("").trim().is_empty() {
        return Some("settings.driveRefreshTokenRequired");
    }
    if client_id.unwrap_or("").trim().is_empty() {
        return Some("settings.driveClientIdRequired");
    }
    if client_secret.unwrap_or("").trim().is_empty() {
        return Some("settings.driveClientSecretRequired");
    }
    None
}
