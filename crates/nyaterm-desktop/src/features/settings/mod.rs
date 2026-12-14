//! Settings, security, diagnostics and update runtimes.

mod catalog;
mod config_runtime;
mod configuration_replacement;
pub(in crate::features) mod key_tools;
mod lock_diagnostics_runtime;
mod security_runtime;
mod security_state;
mod settings_runtime;
pub(in crate::features) mod spacing;
mod state;
pub(in crate::features) mod theme_designer;

pub(in crate::features) use settings_runtime::SettingsSaveKind;

pub(in crate::features) use security_state::{
    SecurityCatalogState, SecurityFeatureFocus, SecurityFeatureState,
};
pub(in crate::features) use state::{
    KeybindingPresentationState, KeybindingRecordingMode, KeywordHighlightPresentationState,
    SearchEngineMenu, SearchEnginePresentationState, SettingsDraftSnapshot, SettingsFeatureFocus,
    SettingsFeatureInit, SettingsFeatureState, SettingsPersistenceDomain,
    SettingsWorkspaceLayoutDraft, UiLayoutSettingsUpdate, WorkspaceLayoutPreferenceDraft,
};
pub(super) fn init_key_bindings(cx: &mut gpui::App) {
    // Let the picker controls receive raw keys instead of the enclosing dialog's
    // Confirm/Cancel actions. Escape outside the open menu still closes the form.
    cx.bind_keys([
        gpui::KeyBinding::new("enter", gpui::NoAction, Some("CredentialAccountPicker")),
        gpui::KeyBinding::new(
            "escape",
            gpui::NoAction,
            Some("CredentialAccountPickerMenu"),
        ),
    ]);
}
