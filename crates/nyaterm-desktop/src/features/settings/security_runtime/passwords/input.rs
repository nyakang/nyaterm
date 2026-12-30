use gpui::{Context, Modifiers, Window};
use nyaterm_core::SecretString;
use nyaterm_i18n::t;

use crate::features::NyaTermApp;
use crate::models::SecurityUnlockAction;

use super::SecurityPasswordLoadAction;

impl NyaTermApp {
    pub(super) fn bind_account_password_keys(&mut self, cx: &mut Context<Self>) {
        let app = cx.weak_entity();
        // The placeholder is not editable text. Like the connection password
        // field, deletion must run before the input consumes its bound action.
        let subscription = cx.intercept_keystrokes(move |event, window, cx| {
            if !matches!(event.keystroke.key.as_str(), "backspace" | "delete")
                || event.keystroke.modifiers != Modifiers::default()
            {
                return;
            }
            let handled = app
                .update(cx, |app, cx| {
                    if app.security.screen_locked()
                        || app.security.editor_busy()
                        || !app.security.account_password_is_stored()
                    {
                        return false;
                    }
                    let Some(input) = app.existing_text_input("security.editor.pw-value") else {
                        return false;
                    };
                    if !input.read(cx).component_focus_handle(cx).is_focused(window)
                        || !input.read(cx).value(cx).is_empty()
                        || input.update(cx, |input, cx| input.is_composing(window, cx))
                    {
                        return false;
                    }
                    app.apply_security_editor_input("pw-value", String::new(), cx);
                    true
                })
                .unwrap_or(false);
            if handled {
                cx.stop_propagation();
            }
        });
        self.security
            .set_account_password_key_subscription(subscription);
    }

    pub(in crate::features) fn toggle_account_password_visibility(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.security.editor_busy() || self.security.password_editor().is_none() {
            return;
        }
        let Some(input) = self.existing_text_input("security.editor.pw-value") else {
            return;
        };
        if !input.read(cx).is_masked() {
            self.security.invalidate_account_password_reveal();
            input.update(cx, |input, cx| input.hide_secret(cx));
        } else if !self.security.account_password_is_stored() {
            // A new draft belongs to this input and needs no saved-secret access.
            self.security.invalidate_account_password_reveal();
            input.update(cx, |input, cx| input.set_masked(false, cx));
        } else if let Some((editor_generation, revision)) =
            self.security.begin_account_password_reveal()
        {
            if !self.require_security_secrets_unlocked(
                window,
                cx,
                Some(SecurityUnlockAction::RevealAccountPassword {
                    editor_generation,
                    revision,
                }),
            ) {
                return;
            }
            self.reveal_account_password_after_unlock((editor_generation, revision), cx);
        }
        cx.notify();
    }

    pub(in crate::features) fn reveal_account_password_after_unlock(
        &mut self,
        token: (u64, u64),
        cx: &mut Context<Self>,
    ) {
        if self.security_secrets_locked() || !self.security.account_password_reveal_matches(token) {
            return;
        }
        if let Some(input) = self.existing_text_input("security.editor.pw-value")
            && !input.read(cx).value(cx).is_empty()
        {
            input.update(cx, |input, cx| input.set_masked(false, cx));
            cx.notify();
            return;
        }
        let Some(id) = self
            .security
            .password_editor()
            .and_then(|editor| editor.id.clone())
        else {
            return;
        };
        self.load_security_password(id, SecurityPasswordLoadAction::Edit(token), cx);
    }

    pub(super) fn complete_account_password_reveal(
        &mut self,
        token: (u64, u64),
        result: Result<Option<SecretString>, String>,
        cx: &mut Context<Self>,
    ) {
        if self.security_secrets_locked() || !self.security.account_password_reveal_matches(token) {
            return;
        }
        let Some(input) = self.existing_text_input("security.editor.pw-value") else {
            return;
        };
        // Marked IME text can precede the Changed event that invalidates the token.
        if !input.read(cx).value(cx).is_empty() {
            return;
        }
        match result {
            Ok(Some(value)) if !value.is_empty() => {
                // Loading is not an edit: saving only a name must keep the stored
                // secret, and a delayed response must never replace a newer draft.
                input.update(cx, |input, cx| {
                    input.set_content_silent(value.expose_secret(), cx);
                    input.set_masked(false, cx);
                });
                if let Some(editor) = self.security.password_editor_mut() {
                    editor.error = None;
                    editor.error_field = None;
                }
            }
            _ => {
                if let Some(editor) = self.security.password_editor_mut() {
                    editor.error = Some(t!("authForm.connectionPasswordUnavailable").to_string());
                    editor.error_field = None;
                }
            }
        }
        cx.notify();
    }
}
