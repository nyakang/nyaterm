//! Device-local participation policy. Exclusion is never evidence of deletion.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{SyncFieldId, SyncProjection, SyncScope, SyncValues};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloudSyncCategory {
    Connections,
    Proxies,
    Tunnels,
    Commands,
    Notes,
    Themes,
    Credentials,
    SshKeys,
    Totp,
    AiConfiguration,
    AiSecrets,
    Keybindings,
    Monitoring,
}

impl CloudSyncCategory {
    pub const ALL: [Self; 13] = [
        Self::Connections,
        Self::Proxies,
        Self::Tunnels,
        Self::Commands,
        Self::Notes,
        Self::Themes,
        Self::Credentials,
        Self::SshKeys,
        Self::Totp,
        Self::AiConfiguration,
        Self::AiSecrets,
        Self::Keybindings,
        Self::Monitoring,
    ];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Connections => "connections",
            Self::Proxies => "proxies",
            Self::Tunnels => "tunnels",
            Self::Commands => "commands",
            Self::Notes => "notes",
            Self::Themes => "themes",
            Self::Credentials => "credentials",
            Self::SshKeys => "ssh_keys",
            Self::Totp => "totp",
            Self::AiConfiguration => "ai_configuration",
            Self::AiSecrets => "ai_secrets",
            Self::Keybindings => "keybindings",
            Self::Monitoring => "monitoring",
        }
    }

    pub const fn default_enabled(self) -> bool {
        matches!(
            self,
            Self::Connections
                | Self::Proxies
                | Self::Tunnels
                | Self::Commands
                | Self::Notes
                | Self::Themes
                | Self::Monitoring
        )
    }

    pub fn for_kind(kind: &str) -> Option<Self> {
        Some(match kind {
            "connection" | "connection_group" | "connection_icon" => Self::Connections,
            "proxy" | "proxy_group" => Self::Proxies,
            "tunnel" | "tunnel_group" => Self::Tunnels,
            "command" | "command_category" => Self::Commands,
            "note" | "note_folder" => Self::Notes,
            "theme" => Self::Themes,
            "password" | "credential" | "inline_secret" => Self::Credentials,
            "key" => Self::SshKeys,
            "otp" => Self::Totp,
            "ai_provider" | "ai_profile" | "ai_model" | "ai_action" | "ai_preference" => {
                Self::AiConfiguration
            }
            "ai_secret" => Self::AiSecrets,
            "keybinding" => Self::Keybindings,
            "monitoring_dashboard" => Self::Monitoring,
            _ => return None,
        })
    }
}

/// Unknown choices survive an older writer, but never authorize unknown data.
/// Explicit false values must survive saves: dropping them re-enables core data.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CloudSyncSelection(BTreeMap<String, bool>);

impl CloudSyncSelection {
    pub fn only(category: CloudSyncCategory) -> Self {
        let mut selection = Self::default();
        for candidate in CloudSyncCategory::ALL {
            selection.set(candidate, candidate == category);
        }
        selection
    }

    pub fn all() -> Self {
        let mut selection = Self::default();
        for category in CloudSyncCategory::ALL {
            selection.set(category, true);
        }
        selection
    }

    /// Replace participating kinds, preserving excluded local data verbatim.
    /// In particular, absence in a filtered projection is not a deletion of an
    /// excluded resource.
    pub fn overlay(&self, local: &SyncValues, selected: &SyncValues) -> SyncValues {
        let mut result = local.clone();
        result.retain(|key, _| {
            SyncFieldId::from_key(key).is_none_or(|field| !self.includes(&field.resource.kind))
        });
        result.extend(
            selected
                .iter()
                .filter(|(key, _)| {
                    SyncFieldId::from_key(key)
                        .is_some_and(|field| self.includes(&field.resource.kind))
                })
                .map(|(key, value)| (key.clone(), value.clone())),
        );
        result
    }

    pub fn enabled(&self, category: CloudSyncCategory) -> bool {
        self.0
            .get(category.key())
            .copied()
            .unwrap_or(category.default_enabled())
    }

    pub fn set(&mut self, category: CloudSyncCategory, enabled: bool) {
        self.0.insert(category.key().into(), enabled);
    }

    pub fn includes(&self, kind: &str) -> bool {
        CloudSyncCategory::for_kind(kind).is_some_and(|category| self.enabled(category))
    }

    pub fn is_empty(&self) -> bool {
        CloudSyncCategory::ALL
            .into_iter()
            .all(|category| !self.enabled(category))
    }

    pub fn has_extensions(&self) -> bool {
        CloudSyncCategory::ALL
            .into_iter()
            .any(|category| !category.default_enabled() && self.enabled(category))
    }

    /// Adapter for the released broad projection. Fine-grained filtering must
    /// still happen before reading secrets and before capture/materialization.
    pub fn scope(&self) -> SyncScope {
        SyncScope {
            secrets: [
                CloudSyncCategory::Credentials,
                CloudSyncCategory::SshKeys,
                CloudSyncCategory::Totp,
                CloudSyncCategory::AiSecrets,
            ]
            .into_iter()
            .any(|category| self.enabled(category)),
            ai: self.enabled(CloudSyncCategory::AiConfiguration),
            keybindings: self.enabled(CloudSyncCategory::Keybindings),
            ..Default::default()
        }
    }

    pub fn filter_values(&self, values: &mut SyncValues) {
        values.retain(|key, _| {
            SyncFieldId::from_key(key).is_some_and(|field| self.includes(&field.resource.kind))
        });
    }

    pub fn filter_projection(&self, projection: &mut SyncProjection) {
        self.filter_values(&mut projection.values);
        projection.complete.retain(|kind| self.includes(kind));
        projection
            .edited
            .retain(|field| self.includes(&field.resource.kind));
    }
}

#[cfg(test)]
mod tests {
    use super::{CloudSyncCategory, CloudSyncSelection};
    use crate::sync_schema::{CORE_KINDS, SECRET_KINDS, SyncProjection};
    use serde_json::json;

    #[test]
    fn defaults_preserve_core_without_enabling_legacy_secret_scopes() {
        let settings: crate::CloudSyncSettings = serde_json::from_value(
            json!({"v4_scope":{"secrets":true,"ai":true,"keybindings":true}}),
        )
        .unwrap();
        for kind in CORE_KINDS {
            assert!(settings.selection.includes(kind));
        }
        for kind in SECRET_KINDS {
            assert!(!settings.selection.includes(kind));
        }
        assert!(!settings.selection.has_extensions());
    }

    #[test]
    fn exclusion_removes_completeness_and_preserves_unknown_choices() {
        let mut selection: CloudSyncSelection =
            serde_json::from_value(json!({"notes":false,"future":true})).unwrap();
        let mut projection = SyncProjection::default();
        projection
            .record("note", "n", &json!({"title":"draft"}))
            .unwrap();
        selection.filter_projection(&mut projection);
        assert!(projection.values.is_empty());
        assert!(!projection.complete.contains("note"));
        assert!(!selection.includes("future"));
        selection.set(CloudSyncCategory::Totp, true);
        let saved = serde_json::to_value(&selection).unwrap();
        assert_eq!(saved["future"], true);
        assert_eq!(saved["notes"], false);
        assert!(selection.has_extensions());
        for category in CloudSyncCategory::ALL {
            selection.set(category, false);
        }
        assert!(selection.is_empty());
    }
}
