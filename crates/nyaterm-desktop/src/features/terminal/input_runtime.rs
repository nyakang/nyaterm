use gpui::Context;

use crate::features::NyaTermApp;
use crate::models::AiInputField;

impl NyaTermApp {
    /// Apply an edit from one of the AI settings inputs.
    pub(in crate::features) fn apply_ai_input(
        &mut self,
        field: AiInputField,
        text: String,
        cx: &mut Context<Self>,
    ) {
        self.ai.apply_settings_input(field, text);
        // These fields update the settings config directly. Persistence is
        // deferred until Apply while the settings page owns a draft.
        if !matches!(
            field,
            AiInputField::Model | AiInputField::BaseUrl | AiInputField::ApiKey
        ) {
            self.persist_ai_settings_now(cx);
        } else {
            cx.notify();
        }
    }
}
