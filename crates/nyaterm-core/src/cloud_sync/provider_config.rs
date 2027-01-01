//! Cloud provider requirements and replacements for stored credentials.
//! Empty draft fields preserve the saved value. Whitespace is an explicit
//! replacement and is validated like any other submitted value.
use super::CloudSyncSettings;
use crate::SecretString;

#[derive(Clone, Default, PartialEq, Eq)]
pub struct CloudSyncSecretDraft {
    pub webdav_password: SecretString,
    pub s3_access_key_id: SecretString,
    pub s3_secret_access_key: SecretString,
    pub s3_session_token: SecretString,
    pub google_drive_access_token: SecretString,
    pub google_drive_refresh_token: SecretString,
    pub google_drive_client_secret: SecretString,
    pub onedrive_access_token: SecretString,
    pub onedrive_refresh_token: SecretString,
    pub onedrive_client_secret: SecretString,
    pub aliyun_drive_access_token: SecretString,
    pub aliyun_drive_refresh_token: SecretString,
    pub aliyun_drive_client_secret: SecretString,
    pub gitee_token: SecretString,
    pub github_token: SecretString,
}

impl std::fmt::Debug for CloudSyncSecretDraft {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("CloudSyncSecretDraft(<redacted>)")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderIssue {
    WebdavEndpointRequired,
    S3EndpointRequired,
    S3BucketRequired,
    S3CredentialsIncomplete,
    GiteeSnippetEndpointRequired,
    GiteeSnippetIdRequired,
    GiteeSnippetTokenRequired,
    DriveRefreshTokenRequired,
    DriveClientIdRequired,
    DriveClientSecretRequired,
    GithubGistRequired,
    GithubGistTokenRequired,
}

impl CloudSyncSecretDraft {
    pub fn resolve(&self, settings: &CloudSyncSettings) -> CloudSyncSettings {
        let mut next = settings.clone();
        if !self.webdav_password.is_empty() {
            next.webdav.password = Some(self.webdav_password.clone());
        }
        if !self.s3_access_key_id.is_empty() {
            next.s3.access_key_id = Some(self.s3_access_key_id.clone());
        }
        if !self.s3_secret_access_key.is_empty() {
            next.s3.secret_access_key = Some(self.s3_secret_access_key.clone());
        }
        if !self.s3_session_token.is_empty() {
            next.s3.session_token = Some(self.s3_session_token.clone());
        }
        if !self.google_drive_access_token.is_empty() {
            next.google_drive.access_token = Some(self.google_drive_access_token.clone());
        }
        if !self.google_drive_refresh_token.is_empty() {
            next.google_drive.refresh_token = Some(self.google_drive_refresh_token.clone());
        }
        if !self.google_drive_client_secret.is_empty() {
            next.google_drive.client_secret = Some(self.google_drive_client_secret.clone());
        }
        if !self.onedrive_access_token.is_empty() {
            next.onedrive.access_token = Some(self.onedrive_access_token.clone());
        }
        if !self.onedrive_refresh_token.is_empty() {
            next.onedrive.refresh_token = Some(self.onedrive_refresh_token.clone());
        }
        if !self.onedrive_client_secret.is_empty() {
            next.onedrive.client_secret = Some(self.onedrive_client_secret.clone());
        }
        if !self.aliyun_drive_access_token.is_empty() {
            next.aliyun_drive.access_token = Some(self.aliyun_drive_access_token.clone());
        }
        if !self.aliyun_drive_refresh_token.is_empty() {
            next.aliyun_drive.refresh_token = Some(self.aliyun_drive_refresh_token.clone());
        }
        if !self.aliyun_drive_client_secret.is_empty() {
            next.aliyun_drive.client_secret = Some(self.aliyun_drive_client_secret.clone());
        }
        if !self.gitee_token.is_empty() {
            next.gitee_snippet.access_token = Some(self.gitee_token.clone());
        }
        if !self.github_token.is_empty() {
            next.github_gist.access_token = Some(self.github_token.clone());
        }
        next
    }

    /// Check just the selected provider without materializing a copy of the
    /// configuration or its credentials. The caller enforces the master lock.
    pub fn provider_issue(&self, settings: &CloudSyncSettings) -> Option<ProviderIssue> {
        match settings.provider.as_str() {
            "webdav" if settings.webdav.endpoint.trim().is_empty() => {
                Some(ProviderIssue::WebdavEndpointRequired)
            }
            "s3" if settings.s3.endpoint.trim().is_empty() => {
                Some(ProviderIssue::S3EndpointRequired)
            }
            "s3" if settings.s3.bucket.trim().is_empty() => Some(ProviderIssue::S3BucketRequired),
            "s3" if missing(&self.s3_access_key_id, &settings.s3.access_key_id)
                != missing(&self.s3_secret_access_key, &settings.s3.secret_access_key) =>
            {
                Some(ProviderIssue::S3CredentialsIncomplete)
            }
            "gitee_snippet" if settings.gitee_snippet.api_endpoint.trim().is_empty() => {
                Some(ProviderIssue::GiteeSnippetEndpointRequired)
            }
            "gitee_snippet" if settings.gitee_snippet.gist_id.trim().is_empty() => {
                Some(ProviderIssue::GiteeSnippetIdRequired)
            }
            "gitee_snippet" if missing(&self.gitee_token, &settings.gitee_snippet.access_token) => {
                Some(ProviderIssue::GiteeSnippetTokenRequired)
            }
            "google_drive" => drive_issue(
                missing(
                    &self.google_drive_refresh_token,
                    &settings.google_drive.refresh_token,
                ),
                settings.google_drive.client_id.as_deref(),
                missing(
                    &self.google_drive_client_secret,
                    &settings.google_drive.client_secret,
                ),
            ),
            "onedrive" => drive_issue(
                missing(
                    &self.onedrive_refresh_token,
                    &settings.onedrive.refresh_token,
                ),
                settings.onedrive.client_id.as_deref(),
                missing(
                    &self.onedrive_client_secret,
                    &settings.onedrive.client_secret,
                ),
            ),
            "aliyun_drive" => drive_issue(
                missing(
                    &self.aliyun_drive_refresh_token,
                    &settings.aliyun_drive.refresh_token,
                ),
                settings.aliyun_drive.client_id.as_deref(),
                missing(
                    &self.aliyun_drive_client_secret,
                    &settings.aliyun_drive.client_secret,
                ),
            ),
            "github_gist" if settings.github_gist.gist_id.trim().is_empty() => {
                Some(ProviderIssue::GithubGistRequired)
            }
            "github_gist" if missing(&self.github_token, &settings.github_gist.access_token) => {
                Some(ProviderIssue::GithubGistTokenRequired)
            }
            _ => None,
        }
    }
}

fn missing(draft: &SecretString, saved: &Option<SecretString>) -> bool {
    if draft.is_empty() {
        saved.as_deref().unwrap_or_default().trim().is_empty()
    } else {
        draft.trim().is_empty()
    }
}

fn drive_issue(
    refresh_missing: bool,
    client_id: Option<&str>,
    secret_missing: bool,
) -> Option<ProviderIssue> {
    if refresh_missing {
        Some(ProviderIssue::DriveRefreshTokenRequired)
    } else if client_id.unwrap_or_default().trim().is_empty() {
        Some(ProviderIssue::DriveClientIdRequired)
    } else if secret_missing {
        Some(ProviderIssue::DriveClientSecretRequired)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{CloudSyncSecretDraft, ProviderIssue};
    use crate::CloudSyncSettings;

    #[test]
    fn borrowed_checks_match_resolved_provider_configuration() {
        let mut saved = CloudSyncSettings::default();
        saved.s3.endpoint = "https://storage.example".into();
        saved.s3.bucket = "sample".into();
        saved.s3.access_key_id = Some("fixture".into());
        saved.google_drive.client_id = Some("client".into());
        saved.onedrive.client_id = Some("client".into());
        saved.aliyun_drive.client_id = Some("client".into());
        saved.gitee_snippet.api_endpoint = "https://snippet.example".into();
        saved.gitee_snippet.gist_id = "example".into();
        saved.github_gist.gist_id = "example".into();
        let empty = CloudSyncSecretDraft::default();
        let edits = CloudSyncSecretDraft {
            s3_secret_access_key: "fixture".into(),
            google_drive_refresh_token: "fixture".into(),
            google_drive_client_secret: "fixture".into(),
            onedrive_refresh_token: "fixture".into(),
            onedrive_client_secret: "fixture".into(),
            aliyun_drive_refresh_token: "fixture".into(),
            aliyun_drive_client_secret: "fixture".into(),
            gitee_token: "fixture".into(),
            github_token: "fixture".into(),
            ..Default::default()
        };
        for (provider, expected) in [
            ("s3", ProviderIssue::S3CredentialsIncomplete),
            ("google_drive", ProviderIssue::DriveRefreshTokenRequired),
            ("onedrive", ProviderIssue::DriveRefreshTokenRequired),
            ("aliyun_drive", ProviderIssue::DriveRefreshTokenRequired),
            ("gitee_snippet", ProviderIssue::GiteeSnippetTokenRequired),
            ("github_gist", ProviderIssue::GithubGistTokenRequired),
        ] {
            saved.provider = provider.into();
            assert_eq!(empty.provider_issue(&saved), Some(expected));
            let pending = edits.resolve(&saved);
            assert_eq!(edits.provider_issue(&saved), None);
            assert_eq!(empty.provider_issue(&pending), None);
            assert!(empty.resolve(&pending) == pending);
            assert_eq!(empty.provider_issue(&saved), Some(expected));
        }
        assert!(!format!("{edits:?}").contains("fixture"));
    }

    #[test]
    fn empty_edits_retain_saved_credentials_but_whitespace_replaces_them() {
        let mut saved = CloudSyncSettings {
            provider: "onedrive".into(),
            ..Default::default()
        };
        let mut edits = CloudSyncSecretDraft::default();
        saved.onedrive.refresh_token = Some("fixture".into());
        assert_eq!(
            edits.provider_issue(&saved),
            Some(ProviderIssue::DriveClientIdRequired)
        );
        saved.onedrive.client_id = Some("client".into());
        assert_eq!(
            edits.provider_issue(&saved),
            Some(ProviderIssue::DriveClientSecretRequired)
        );
        saved.onedrive.client_secret = Some("fixture".into());
        assert_eq!(edits.provider_issue(&saved), None);
        edits.onedrive_refresh_token = "  ".into();
        assert_eq!(
            edits.provider_issue(&saved),
            Some(ProviderIssue::DriveRefreshTokenRequired)
        );
        assert_eq!(
            CloudSyncSecretDraft::default().provider_issue(&edits.resolve(&saved)),
            edits.provider_issue(&saved)
        );
    }

    #[test]
    fn provider_specific_requirements_keep_the_original_error_order() {
        let mut saved = CloudSyncSettings::default();
        saved.gitee_snippet.api_endpoint.clear();
        let empty = CloudSyncSecretDraft::default();
        for (provider, expected) in [
            ("webdav", Some(ProviderIssue::WebdavEndpointRequired)),
            ("s3", Some(ProviderIssue::S3EndpointRequired)),
            ("github_gist", Some(ProviderIssue::GithubGistRequired)),
            (
                "gitee_snippet",
                Some(ProviderIssue::GiteeSnippetEndpointRequired),
            ),
            ("local_directory", None),
            ("future", None),
        ] {
            saved.provider = provider.into();
            assert_eq!(empty.provider_issue(&saved), expected);
        }
        saved.provider = "s3".into();
        saved.s3.endpoint = "https://storage.example".into();
        assert_eq!(
            empty.provider_issue(&saved),
            Some(ProviderIssue::S3BucketRequired)
        );
        saved.s3.bucket = "test".into();
        assert_eq!(empty.provider_issue(&saved), None);
    }
}
