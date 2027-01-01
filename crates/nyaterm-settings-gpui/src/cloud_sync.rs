use gpui::{AnyElement, SharedString, div, prelude::*};
use nyaterm_i18n::t;
use nyaterm_ui::NyaSelectOption;
use std::sync::{Arc, OnceLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloudSyncInputField {
    RemoteRoot,
    DeviceName,
    WebdavEndpoint,
    WebdavRoot,
    WebdavUsername,
    WebdavPassword,
    S3Endpoint,
    S3Bucket,
    S3Region,
    S3Root,
    S3AccessKeyId,
    S3SecretAccessKey,
    S3SessionToken,
    GoogleDriveRoot,
    GoogleDriveAccessToken,
    GoogleDriveRefreshToken,
    GoogleDriveClientId,
    GoogleDriveClientSecret,
    OneDriveRoot,
    OneDriveAccessToken,
    OneDriveRefreshToken,
    OneDriveClientId,
    OneDriveClientSecret,
    AliyunDriveRoot,
    AliyunDriveType,
    AliyunDriveAccessToken,
    AliyunDriveRefreshToken,
    AliyunDriveClientId,
    AliyunDriveClientSecret,
    GiteeEndpoint,
    GiteeGistId,
    GiteeToken,
    GithubGistId,
}

impl CloudSyncInputField {
    /// Every variant, so a text-input id can be mapped back to its field.
    pub const ALL: [Self; 33] = [
        Self::RemoteRoot,
        Self::DeviceName,
        Self::WebdavEndpoint,
        Self::WebdavRoot,
        Self::WebdavUsername,
        Self::WebdavPassword,
        Self::S3Endpoint,
        Self::S3Bucket,
        Self::S3Region,
        Self::S3Root,
        Self::S3AccessKeyId,
        Self::S3SecretAccessKey,
        Self::S3SessionToken,
        Self::GoogleDriveRoot,
        Self::GoogleDriveAccessToken,
        Self::GoogleDriveRefreshToken,
        Self::GoogleDriveClientId,
        Self::GoogleDriveClientSecret,
        Self::OneDriveRoot,
        Self::OneDriveAccessToken,
        Self::OneDriveRefreshToken,
        Self::OneDriveClientId,
        Self::OneDriveClientSecret,
        Self::AliyunDriveRoot,
        Self::AliyunDriveType,
        Self::AliyunDriveAccessToken,
        Self::AliyunDriveRefreshToken,
        Self::AliyunDriveClientId,
        Self::AliyunDriveClientSecret,
        Self::GiteeEndpoint,
        Self::GiteeGistId,
        Self::GiteeToken,
        Self::GithubGistId,
    ];

    /// The stable part of this field's text-input id.
    pub fn input_key(self) -> &'static str {
        match self {
            Self::RemoteRoot => "remote-root",
            Self::DeviceName => "device-name",
            Self::WebdavEndpoint => "webdav-endpoint",
            Self::WebdavRoot => "webdav-root",
            Self::WebdavUsername => "webdav-username",
            Self::WebdavPassword => "webdav-password",
            Self::S3Endpoint => "s3-endpoint",
            Self::S3Bucket => "s3-bucket",
            Self::S3Region => "s3-region",
            Self::S3Root => "s3-root",
            Self::S3AccessKeyId => "s3-access-key-id",
            Self::S3SecretAccessKey => "s3-secret-access-key",
            Self::S3SessionToken => "s3-session-token",
            Self::GoogleDriveRoot => "google-drive-root",
            Self::GoogleDriveAccessToken => "google-drive-access-token",
            Self::GoogleDriveRefreshToken => "google-drive-refresh-token",
            Self::GoogleDriveClientId => "google-drive-client-id",
            Self::GoogleDriveClientSecret => "google-drive-client-secret",
            Self::OneDriveRoot => "one-drive-root",
            Self::OneDriveAccessToken => "one-drive-access-token",
            Self::OneDriveRefreshToken => "one-drive-refresh-token",
            Self::OneDriveClientId => "one-drive-client-id",
            Self::OneDriveClientSecret => "one-drive-client-secret",
            Self::AliyunDriveRoot => "aliyun-drive-root",
            Self::AliyunDriveType => "aliyun-drive-type",
            Self::AliyunDriveAccessToken => "aliyun-drive-access-token",
            Self::AliyunDriveRefreshToken => "aliyun-drive-refresh-token",
            Self::AliyunDriveClientId => "aliyun-drive-client-id",
            Self::AliyunDriveClientSecret => "aliyun-drive-client-secret",
            Self::GiteeEndpoint => "gitee-endpoint",
            Self::GiteeGistId => "gitee-gist-id",
            Self::GiteeToken => "gitee-token",
            Self::GithubGistId => "github-gist-id",
        }
    }

    /// The field an input id names, or `None` if it names no field here.
    pub fn from_input_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|field| field.input_key() == key)
    }

    /// Whether this field holds a secret, and so is masked and never shown back.
    pub fn is_secret(self) -> bool {
        let key = self.input_key();
        key.contains("password")
            || key.contains("token")
            || key.contains("secret")
            || key.contains("access-key-id")
    }
}

/// Stable input identities and translated labels only. The host supplies
/// existing controls without reading credential values during rendering.
pub fn provider_fields(
    provider: &str,
    width: f32,
    mut input: impl FnMut(CloudSyncInputField, SharedString) -> AnyElement,
) -> AnyElement {
    use CloudSyncInputField as Field;
    let fields: &[(Field, &str)] = match provider {
        "webdav" => &[
            (Field::WebdavEndpoint, "settings.webdavEndpoint"),
            (Field::WebdavRoot, "settings.providerRoot"),
            (Field::WebdavUsername, "dialog.username"),
            (Field::WebdavPassword, "dialog.password"),
        ],
        "s3" => &[
            (Field::S3Endpoint, "settings.s3Endpoint"),
            (Field::S3Bucket, "settings.s3Bucket"),
            (Field::S3Region, "settings.s3Region"),
            (Field::S3Root, "settings.providerRoot"),
            (Field::S3AccessKeyId, "settings.s3AccessKeyId"),
            (Field::S3SecretAccessKey, "settings.s3SecretAccessKey"),
            (Field::S3SessionToken, "settings.s3SessionToken"),
        ],
        "google_drive" => &[
            (Field::GoogleDriveRoot, "settings.providerRoot"),
            (Field::GoogleDriveAccessToken, "settings.driveAccessToken"),
            (Field::GoogleDriveRefreshToken, "settings.driveRefreshToken"),
            (Field::GoogleDriveClientId, "settings.driveClientId"),
            (Field::GoogleDriveClientSecret, "settings.driveClientSecret"),
        ],
        "onedrive" => &[
            (Field::OneDriveRoot, "settings.providerRoot"),
            (Field::OneDriveAccessToken, "settings.driveAccessToken"),
            (Field::OneDriveRefreshToken, "settings.driveRefreshToken"),
            (Field::OneDriveClientId, "settings.driveClientId"),
            (Field::OneDriveClientSecret, "settings.driveClientSecret"),
        ],
        "aliyun_drive" => &[
            (Field::AliyunDriveRoot, "settings.providerRoot"),
            (Field::AliyunDriveType, "settings.aliyunDriveType"),
            (Field::AliyunDriveAccessToken, "settings.driveAccessToken"),
            (Field::AliyunDriveRefreshToken, "settings.driveRefreshToken"),
            (Field::AliyunDriveClientId, "settings.driveClientId"),
            (Field::AliyunDriveClientSecret, "settings.driveClientSecret"),
        ],
        "gitee_snippet" => &[
            (Field::GiteeEndpoint, "settings.giteeSnippetApiEndpoint"),
            (Field::GiteeGistId, "settings.giteeSnippetId"),
            (Field::GiteeToken, "settings.giteeSnippetAccessToken"),
        ],
        _ => return div().into_any_element(),
    };
    let grid = div()
        .grid()
        .grid_cols(if width >= 620. { 2 } else { 1 })
        .gap_x_4()
        .gap_y_3()
        .children(
            fields
                .iter()
                .map(|&(field, key)| input(field, t!(key).into())),
        );
    match provider {
        "google_drive" => grid.id("cloud-google-drive-fields").into_any_element(),
        "onedrive" => grid.id("cloud-onedrive-fields").into_any_element(),
        _ => grid.into_any_element(),
    }
}

const PROVIDERS: [(&str, &str); 7] = [
    ("webdav", "WebDAV"),
    ("s3", "S3 Compatible"),
    ("gitee_snippet", "Gitee Snippet"),
    ("github_gist", "GitHub Gist"),
    ("google_drive", "Google Drive"),
    ("onedrive", "OneDrive"),
    ("aliyun_drive", "AliyunDrive"),
];

/// These product names do not depend on locale or on the active draft.
pub fn provider_options() -> Arc<[NyaSelectOption]> {
    static OPTIONS: OnceLock<Arc<[NyaSelectOption]>> = OnceLock::new();
    OPTIONS
        .get_or_init(|| {
            PROVIDERS
                .into_iter()
                .map(|(id, label)| NyaSelectOption::new(id, label))
                .collect()
        })
        .clone()
}

pub fn provider_label(provider: &str) -> &'static str {
    PROVIDERS
        .into_iter()
        .find_map(|(id, label)| (provider == id).then_some(label))
        .unwrap_or("-")
}

#[cfg(test)]
mod tests {
    use super::{CloudSyncInputField, provider_fields, provider_label, provider_options};
    use gpui::{IntoElement, div};
    #[test]
    fn every_provider_control_keeps_a_unique_reversible_input_id() {
        let mut keys = std::collections::HashSet::new();
        for (provider, count) in [
            ("webdav", 4),
            ("s3", 7),
            ("google_drive", 5),
            ("onedrive", 5),
            ("aliyun_drive", 6),
            ("gitee_snippet", 3),
        ] {
            let before = keys.len();
            let _ = provider_fields(provider, 600., |field, _| {
                assert!(keys.insert(field.input_key()));
                assert_eq!(
                    CloudSyncInputField::from_input_key(field.input_key()),
                    Some(field)
                );
                div().into_any_element()
            });
            assert_eq!(keys.len() - before, count);
        }
        assert_eq!(keys.len() + 3, CloudSyncInputField::ALL.len());
        assert_eq!(
            CloudSyncInputField::ALL
                .iter()
                .filter(|field| field.is_secret())
                .count(),
            14
        );
    }

    #[test]
    fn provider_catalog_keeps_stable_order_and_fallback_label() {
        let options = provider_options();
        assert!(std::sync::Arc::ptr_eq(&options, &provider_options()));
        assert_eq!(
            options.iter().map(|o| o.value()).collect::<Vec<_>>(),
            [
                "webdav",
                "s3",
                "gitee_snippet",
                "github_gist",
                "google_drive",
                "onedrive",
                "aliyun_drive"
            ]
        );
        for option in options.iter() {
            assert_eq!(provider_label(option.value()), option.label().as_ref());
        }
        assert_eq!(provider_label("github_gist"), "GitHub Gist");
        assert_eq!(provider_label("future-provider"), "-");
    }
}
