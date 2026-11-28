//! Translation settings presentation and connection-test admission. No credentials
//! are carried by the settings-panel projection.

use nyaterm_core::translation::TranslationSettings;

use crate::models::{TranslateInputField, TranslationSecretDraft};

use super::TranslationFeatureState;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::features) enum TranslationProvider {
    Google,
    Microsoft,
    Deepl,
    Baidu,
    Ali,
    Youdao,
}

impl TranslationProvider {
    pub(in crate::features) const ALL: [Self; 6] = [
        Self::Google,
        Self::Microsoft,
        Self::Deepl,
        Self::Baidu,
        Self::Ali,
        Self::Youdao,
    ];

    pub(in crate::features) fn id(self) -> &'static str {
        match self {
            Self::Google => "google",
            Self::Microsoft => "microsoft",
            Self::Deepl => "deepl",
            Self::Baidu => "baidu",
            Self::Ali => "ali",
            Self::Youdao => "youdao",
        }
    }

    pub(in crate::features) fn label_key(self) -> &'static str {
        match self {
            Self::Google => "translation.google",
            Self::Microsoft => "translation.microsoft",
            Self::Deepl => "translation.deepl",
            Self::Baidu => "translation.baidu",
            Self::Ali => "translation.ali",
            Self::Youdao => "translation.youdao",
        }
    }

    pub(in crate::features) fn mark(self) -> &'static str {
        match self {
            Self::Google => "G",
            Self::Microsoft => "M",
            Self::Deepl => "D",
            Self::Baidu => "百",
            Self::Ali => "阿",
            Self::Youdao => "有",
        }
    }

    pub(in crate::features) fn fields(self) -> &'static [TranslateInputField] {
        match self {
            Self::Google | Self::Microsoft => &[],
            Self::Deepl => &[TranslateInputField::DeeplApiKey],
            Self::Baidu => &[
                TranslateInputField::BaiduAppId,
                TranslateInputField::BaiduAppKey,
            ],
            Self::Ali => &[
                TranslateInputField::AliAppId,
                TranslateInputField::AliAppKey,
            ],
            Self::Youdao => &[
                TranslateInputField::YoudaoAppId,
                TranslateInputField::YoudaoAppKey,
            ],
        }
    }

    pub(in crate::features) fn requires_credentials(self) -> bool {
        !self.fields().is_empty()
    }

    fn credentials(self, settings: &TranslationSettings) -> (&str, &str) {
        match self {
            Self::Google | Self::Microsoft => ("", ""),
            Self::Deepl => ("", settings.deepl_api_key.expose_secret()),
            Self::Baidu => (
                &settings.baidu_app_id,
                settings.baidu_app_key.expose_secret(),
            ),
            Self::Ali => (&settings.ali_app_id, settings.ali_app_key.expose_secret()),
            Self::Youdao => (
                &settings.youdao_app_id,
                settings.youdao_app_key.expose_secret(),
            ),
        }
    }

    fn configured(self, settings: &TranslationSettings) -> bool {
        let (id, key) = self.credentials(settings);
        !self.requires_credentials()
            || (!key.trim().is_empty() && (self == Self::Deepl || !id.trim().is_empty()))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::features) enum TranslationTestStatus {
    #[default]
    Untested,
    Testing,
    Success,
    Failed,
}

#[derive(Clone, PartialEq)]
pub(in crate::features) struct TranslationProviderView {
    pub provider: TranslationProvider,
    pub configured: bool,
    pub has_secret: bool,
    pub has_saved_secret: bool,
    pub dirty: bool,
    pub test: TranslationTestStatus,
}

#[derive(Clone, Default, PartialEq)]
pub(in crate::features) struct TranslationSettingsView {
    pub target_language: String,
    pub expanded: Option<TranslationProvider>,
    pub test_running: bool,
    pub providers: Vec<TranslationProviderView>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::features::translation) struct TranslationTestToken {
    pub provider: TranslationProvider,
    revision: u64,
    request: u64,
}

#[derive(Default)]
pub(super) struct TranslationSettingsState {
    open: bool,
    expanded: Option<TranslationProvider>,
    tests: [TranslationTestStatus; 6],
    revisions: [u64; 6],
    next_request: u64,
    // Retained across invalidation/closing until the worker settles, so edits
    // cannot admit an unbounded succession of concurrent HTTP requests.
    in_flight: Option<TranslationTestToken>,
}

impl TranslationSettingsState {
    pub(super) fn invalidate(&mut self, provider: TranslationProvider) {
        let index = provider as usize;
        self.revisions[index] += 1;
        self.tests[index] = TranslationTestStatus::Untested;
    }

    pub(super) fn invalidate_all(&mut self) {
        for provider in TranslationProvider::ALL {
            self.invalidate(provider);
        }
    }
}

impl TranslationFeatureState {
    pub(in crate::features) fn settings_input_values(&self) -> [(TranslateInputField, String); 7] {
        let settings = &self.settings;
        let secret_draft = &self.secret_draft;
        [
            (
                TranslateInputField::DeeplApiKey,
                secret_draft.deepl_api_key.expose_secret().to_owned(),
            ),
            (
                TranslateInputField::BaiduAppId,
                settings.baidu_app_id.clone(),
            ),
            (
                TranslateInputField::BaiduAppKey,
                secret_draft.baidu_app_key.expose_secret().to_owned(),
            ),
            (TranslateInputField::AliAppId, settings.ali_app_id.clone()),
            (
                TranslateInputField::AliAppKey,
                secret_draft.ali_app_key.expose_secret().to_owned(),
            ),
            (
                TranslateInputField::YoudaoAppId,
                settings.youdao_app_id.clone(),
            ),
            (
                TranslateInputField::YoudaoAppKey,
                secret_draft.youdao_app_key.expose_secret().to_owned(),
            ),
        ]
    }

    pub(in crate::features) fn open_settings_editor(&mut self) {
        self.settings_ui.open = true;
    }

    pub(in crate::features) fn close_settings_editor(&mut self) {
        self.settings_ui.open = false;
        self.settings_ui.expanded = None;
        self.settings_ui.invalidate_all();
    }

    pub(in crate::features) fn toggle_settings_provider(&mut self, provider: TranslationProvider) {
        if provider.requires_credentials() {
            self.settings_ui.expanded =
                (self.settings_ui.expanded != Some(provider)).then_some(provider);
        }
    }

    pub(in crate::features) fn settings_view(
        &self,
        baseline: Option<(&TranslationSettings, &TranslationSecretDraft)>,
    ) -> TranslationSettingsView {
        let pending = self.pending_settings();
        TranslationSettingsView {
            target_language: pending.target_language.clone(),
            expanded: self.settings_ui.expanded,
            test_running: self.settings_ui.in_flight.is_some(),
            providers: TranslationProvider::ALL
                .into_iter()
                .map(|provider| {
                    let has_secret = !provider.credentials(&pending).1.is_empty();
                    let dirty = baseline.is_some_and(|(settings, draft)| {
                        provider.credentials(&self.settings) != provider.credentials(settings)
                            || provider.fields().iter().any(|field| match field {
                                TranslateInputField::DeeplApiKey => {
                                    self.secret_draft.deepl_api_key != draft.deepl_api_key
                                }
                                TranslateInputField::BaiduAppKey => {
                                    self.secret_draft.baidu_app_key != draft.baidu_app_key
                                }
                                TranslateInputField::AliAppKey => {
                                    self.secret_draft.ali_app_key != draft.ali_app_key
                                }
                                TranslateInputField::YoudaoAppKey => {
                                    self.secret_draft.youdao_app_key != draft.youdao_app_key
                                }
                                _ => false,
                            })
                    });
                    TranslationProviderView {
                        provider,
                        configured: provider.configured(&pending),
                        has_secret,
                        has_saved_secret: !provider.credentials(&self.settings).1.is_empty(),
                        dirty,
                        test: self.settings_ui.tests[provider as usize],
                    }
                })
                .collect(),
        }
    }

    pub(in crate::features::translation) fn begin_connection_test(
        &mut self,
        provider: TranslationProvider,
    ) -> Option<(TranslationTestToken, TranslationSettings)> {
        let settings = self.pending_settings();
        if !self.settings_ui.open
            || self.settings_ui.in_flight.is_some()
            || !provider.configured(&settings)
        {
            return None;
        }
        self.settings_ui.next_request += 1;
        let token = TranslationTestToken {
            provider,
            revision: self.settings_ui.revisions[provider as usize],
            request: self.settings_ui.next_request,
        };
        self.settings_ui.in_flight = Some(token);
        self.settings_ui.tests[provider as usize] = TranslationTestStatus::Testing;
        Some((token, settings))
    }

    pub(in crate::features::translation) fn finish_connection_test(
        &mut self,
        token: TranslationTestToken,
        succeeded: bool,
    ) {
        if self.settings_ui.in_flight != Some(token) {
            return;
        }
        self.settings_ui.in_flight = None;
        if self.settings_ui.open
            && self.settings_ui.revisions[token.provider as usize] == token.revision
        {
            self.settings_ui.tests[token.provider as usize] = if succeeded {
                TranslationTestStatus::Success
            } else {
                TranslationTestStatus::Failed
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use nyaterm_core::translation::TranslationSettings;

    use crate::features::translation::state::TranslationFeatureState;
    use crate::models::{TranslateInputField, TranslationSecretDraft};

    use super::{TranslationProvider, TranslationTestStatus};

    fn editor() -> TranslationFeatureState {
        let mut state = TranslationFeatureState::new(TranslationSettings::default());
        state.open_settings_editor();
        state
    }

    fn status(
        state: &TranslationFeatureState,
        provider: TranslationProvider,
    ) -> TranslationTestStatus {
        state
            .settings_view(None)
            .providers
            .into_iter()
            .find(|row| row.provider == provider)
            .unwrap()
            .test
    }

    #[test]
    fn translation_editor_expands_one_provider_and_retains_unapplied_credentials() {
        let mut state = editor();
        assert!(state.settings_view(None).expanded.is_none());
        state.toggle_settings_provider(TranslationProvider::Deepl);
        state.edit_input(TranslateInputField::DeeplApiKey, "draft-key".into());
        state.toggle_settings_provider(TranslationProvider::Baidu);
        assert_eq!(
            state.settings_view(None).expanded,
            Some(TranslationProvider::Baidu)
        );
        state.toggle_settings_provider(TranslationProvider::Baidu);
        assert!(state.settings_view(None).expanded.is_none());
        assert_eq!(
            state.pending_settings().deepl_api_key.expose_secret(),
            "draft-key"
        );
        state.close_settings_editor();
        state.open_settings_editor();
        assert!(state.settings_view(None).expanded.is_none());
    }

    #[test]
    fn translation_test_admission_uses_drafts_requires_complete_fields_and_preserves_saved_keys() {
        let mut state = editor();
        assert!(
            state
                .begin_connection_test(TranslationProvider::Baidu)
                .is_none()
        );
        state.edit_input(TranslateInputField::BaiduAppKey, "new-key".into());
        let row = state
            .settings_view(None)
            .providers
            .into_iter()
            .find(|row| row.provider == TranslationProvider::Baidu)
            .unwrap();
        assert!(row.has_secret);
        assert!(!row.configured);
        assert!(
            state
                .begin_connection_test(TranslationProvider::Baidu)
                .is_none()
        );
        state.edit_input(TranslateInputField::BaiduAppId, "app".into());
        state.select_target_language("ja");
        let (token, settings) = state
            .begin_connection_test(TranslationProvider::Baidu)
            .unwrap();
        assert_eq!(settings.baidu_app_key.expose_secret(), "new-key");
        assert_eq!(settings.target_language, "ja");
        assert!(
            state
                .begin_connection_test(TranslationProvider::Google)
                .is_none()
        );
        state.finish_connection_test(token, true);
        state.replace_settings(settings, TranslationSecretDraft::default());
        let (_, settings) = state
            .begin_connection_test(TranslationProvider::Baidu)
            .unwrap();
        assert_eq!(settings.baidu_app_key.expose_secret(), "new-key");
    }

    #[test]
    fn translation_test_results_are_invalidated_by_edits_clear_language_and_close() {
        for action in ["edit", "clear", "language", "replace", "close"] {
            let mut state = editor();
            state.edit_input(TranslateInputField::DeeplApiKey, "key".into());
            let (token, settings) = state
                .begin_connection_test(TranslationProvider::Deepl)
                .unwrap();
            match action {
                "edit" => state.edit_input(TranslateInputField::DeeplApiKey, "replacement".into()),
                "clear" => state.clear_secret("deepl"),
                "language" => state.select_target_language("ja"),
                "replace" => state.replace_settings(settings, TranslationSecretDraft::default()),
                "close" => {
                    state.close_settings_editor();
                    state.open_settings_editor();
                }
                _ => unreachable!(),
            }
            // Invalidating a request must not free its physical worker slot.
            assert!(
                state
                    .begin_connection_test(TranslationProvider::Google)
                    .is_none()
            );
            state.finish_connection_test(token, true);
            assert_eq!(
                status(&state, TranslationProvider::Deepl),
                TranslationTestStatus::Untested,
                "{action}"
            );
            assert!(!state.settings_view(None).test_running);
            assert!(
                state
                    .begin_connection_test(TranslationProvider::Google)
                    .is_some()
            );
        }
    }

    #[test]
    fn translation_failure_allows_retry_and_unrelated_edits_do_not_invalidate_success() {
        let mut state = editor();
        let (first, _) = state
            .begin_connection_test(TranslationProvider::Google)
            .unwrap();
        state.finish_connection_test(first, false);
        assert_eq!(
            status(&state, TranslationProvider::Google),
            TranslationTestStatus::Failed
        );
        let (retry, _) = state
            .begin_connection_test(TranslationProvider::Google)
            .unwrap();
        state.finish_connection_test(first, true);
        assert!(state.settings_view(None).test_running);
        state.edit_input(TranslateInputField::DeeplApiKey, "unrelated".into());
        state.finish_connection_test(retry, true);
        assert_eq!(
            status(&state, TranslationProvider::Google),
            TranslationTestStatus::Success
        );
        assert!(!state.is_pending());
        assert!(state.result_snapshot().is_none());
    }

    #[test]
    fn translation_clear_is_a_reversible_draft_and_keeps_the_app_id() {
        let original = TranslationSettings {
            baidu_app_id: "app".into(),
            baidu_app_key: "saved-key".into(),
            ..TranslationSettings::default()
        };
        let baseline_draft = TranslationSecretDraft::default();
        let mut state = TranslationFeatureState::new(original.clone());
        state.clear_secret("baidu");
        let view = state.settings_view(Some((&original, &baseline_draft)));
        let row = view
            .providers
            .iter()
            .find(|row| row.provider == TranslationProvider::Baidu)
            .unwrap();
        assert!(row.dirty);
        assert!(!row.configured);
        assert!(!row.has_secret);
        assert_eq!(state.pending_settings().baidu_app_id, "app");
        state.replace_settings(original.clone(), baseline_draft.clone());
        let view = state.settings_view(Some((&original, &baseline_draft)));
        let row = view
            .providers
            .iter()
            .find(|row| row.provider == TranslationProvider::Baidu)
            .unwrap();
        assert!(!row.dirty);
        assert!(row.configured);
        assert!(row.has_saved_secret);
        assert_eq!(row.test, TranslationTestStatus::Untested);
    }
}
