//! Persisted theme preferences and device-local system appearance resolution.

use serde::{Deserialize, Serialize};

use crate::models::settings::AppSettingsSummary;
use crate::themes::{DEFAULT_THEME_ID, is_builtin};

/// Resolved tile gradient stops and monochrome mark color for an [`AppIconColor`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppIconColors {
    pub gradient: [u32; 2],
    pub mark: u32,
}

/// Device-local brand preference. Keep future values through unrelated edits.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum AppIconColor {
    #[default]
    Theme,
    Mint,
    Blue,
    Red,
    Violet,
    Orange,
    Pink,
    Graphite,
    BlackGold,
    Unknown(String),
}

impl AppIconColor {
    pub const CHOICES: [Self; 9] = [
        Self::Theme,
        Self::Mint,
        Self::Blue,
        Self::Red,
        Self::Violet,
        Self::Orange,
        Self::Pink,
        Self::Graphite,
        Self::BlackGold,
    ];

    pub fn as_str(&self) -> &str {
        match self {
            Self::Theme => "theme",
            Self::Mint => "mint",
            Self::Blue => "blue",
            Self::Red => "red",
            Self::Violet => "violet",
            Self::Orange => "orange",
            Self::Pink => "pink",
            Self::Graphite => "graphite",
            Self::BlackGold => "black_gold",
            Self::Unknown(raw) => raw,
        }
    }

    pub fn gradient(&self, theme: [u32; 2]) -> [u32; 2] {
        match self {
            Self::Theme | Self::Unknown(_) => theme,
            Self::Mint => [0x34d399, 0x059669],
            Self::Blue => [0x60a5fa, 0x2563eb],
            Self::Red => [0xf44336, 0xc62828],
            Self::Violet => [0xa78bfa, 0x7c3aed],
            Self::Orange => [0xfb923c, 0xea580c],
            Self::Pink => [0xf9a8d4, 0xdb2777],
            Self::Graphite => [0x94a3b8, 0x475569],
            Self::BlackGold => [0x332f29, 0x11100e],
        }
    }

    pub fn mark(&self) -> u32 {
        match self {
            Self::BlackGold => 0xf5c451,
            _ => 0xffffff,
        }
    }

    pub fn colors(&self, theme: [u32; 2]) -> AppIconColors {
        AppIconColors {
            gradient: self.gradient(theme),
            mark: self.mark(),
        }
    }
}

impl From<String> for AppIconColor {
    fn from(raw: String) -> Self {
        Self::CHOICES
            .into_iter()
            .find(|color| color.as_str() == raw)
            .unwrap_or(Self::Unknown(raw))
    }
}

impl From<AppIconColor> for String {
    fn from(color: AppIconColor) -> Self {
        color.as_str().to_owned()
    }
}

pub const DEFAULT_LIGHT_THEME_ID: &str = "github-light";

/// Preserve future modes during unrelated settings edits; render them manually.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum ThemeMode {
    #[default]
    Manual,
    System,
    Unknown(String),
}

impl ThemeMode {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Manual => "manual",
            Self::System => "system",
            Self::Unknown(value) => value,
        }
    }
}

impl From<String> for ThemeMode {
    fn from(value: String) -> Self {
        match value.as_str() {
            "manual" => Self::Manual,
            "system" => Self::System,
            _ => Self::Unknown(value),
        }
    }
}

impl From<ThemeMode> for String {
    fn from(value: ThemeMode) -> Self {
        value.as_str().to_owned()
    }
}

/// Runtime input only: never persisted, backed up, or synchronized.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SystemAppearance {
    Light,
    #[default]
    Dark,
}

pub fn default_light_theme() -> String {
    DEFAULT_LIGHT_THEME_ID.into()
}

pub fn default_dark_theme() -> String {
    DEFAULT_THEME_ID.into()
}

/// Missing custom themes fall back to the matching built-in without rewriting
/// their saved ids, so a subsequently restored catalog can resolve them again.
pub fn effective_theme_id(settings: &AppSettingsSummary, system: SystemAppearance) -> &str {
    if settings.theme_mode != ThemeMode::System {
        return &settings.theme;
    }
    let (id, fallback) = match system {
        SystemAppearance::Light => (settings.light_theme.as_str(), DEFAULT_LIGHT_THEME_ID),
        SystemAppearance::Dark => (settings.dark_theme.as_str(), DEFAULT_THEME_ID),
    };
    if is_builtin(id) || settings.custom_themes.resolve(id).is_some() {
        id
    } else {
        fallback
    }
}

#[test]
fn app_icon_color_round_trips_and_only_theme_or_unknown_follow_appearance() {
    let mut legacy = serde_json::to_value(AppSettingsSummary::default()).unwrap();
    legacy.as_object_mut().unwrap().remove("app_icon_color");
    assert_eq!(
        serde_json::from_value::<AppSettingsSummary>(legacy)
            .unwrap()
            .app_icon_color,
        AppIconColor::Theme
    );
    for value in AppIconColor::CHOICES
        .into_iter()
        .chain([AppIconColor::Unknown("future".into())])
    {
        let saved = serde_json::to_value(&value).unwrap();
        assert_eq!(saved, value.as_str());
        assert_eq!(
            serde_json::from_value::<AppIconColor>(saved).unwrap(),
            value
        );
        assert_eq!(
            value.colors([1, 2]) != value.colors([3, 4]),
            matches!(value, AppIconColor::Theme | AppIconColor::Unknown(_))
        );
        assert_eq!(
            value.mark() != 0xffffff,
            matches!(value, AppIconColor::BlackGold)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{SystemAppearance, ThemeMode, effective_theme_id};
    use crate::models::settings::AppSettingsSummary;

    #[test]
    fn legacy_settings_keep_the_manual_theme() {
        let mut raw = serde_json::to_value(AppSettingsSummary::default()).unwrap();
        let object = raw.as_object_mut().unwrap();
        for key in ["theme_mode", "light_theme", "dark_theme"] {
            object.remove(key);
        }
        object.insert("theme".into(), "dracula".into());
        let settings: AppSettingsSummary = serde_json::from_value(raw).unwrap();
        assert_eq!(settings.theme_mode, ThemeMode::Manual);
        for appearance in [SystemAppearance::Light, SystemAppearance::Dark] {
            assert_eq!(effective_theme_id(&settings, appearance), "dracula");
        }
    }

    #[test]
    fn automatic_resolution_preserves_manual_and_missing_custom_theme_preferences() {
        let mut settings = AppSettingsSummary {
            theme: "dracula".into(),
            theme_mode: ThemeMode::System,
            light_theme: "missing-custom".into(),
            dark_theme: "nord".into(),
            ..Default::default()
        };
        let before = settings.clone();
        assert_eq!(
            effective_theme_id(&settings, SystemAppearance::Light),
            "github-light"
        );
        assert_eq!(
            effective_theme_id(&settings, SystemAppearance::Dark),
            "nord"
        );
        assert_eq!(settings, before);
        settings.theme_mode = ThemeMode::Manual;
        assert_eq!(
            effective_theme_id(&settings, SystemAppearance::Light),
            "dracula"
        );
    }

    #[test]
    fn future_modes_round_trip_and_use_the_saved_manual_theme() {
        let mode: ThemeMode = serde_json::from_str("\"scheduled\"").unwrap();
        assert_eq!(serde_json::to_value(&mode).unwrap(), "scheduled");
        let settings = AppSettingsSummary {
            theme_mode: mode,
            theme: "nord".into(),
            ..Default::default()
        };
        assert_eq!(
            effective_theme_id(&settings, SystemAppearance::Light),
            "nord"
        );
    }
}
