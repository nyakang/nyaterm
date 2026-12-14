use gpui::Context;

use crate::features::NyaTermApp;

mod credentials;
mod delete;
mod jobs;
mod key_tools;
mod keys;
mod known_hosts;
mod otp;
mod password_send;
mod passwords;
mod public_key;
mod reorder;
mod unlock;

impl NyaTermApp {
    /// Apply an edit from one of the security editors' inputs.
    ///
    /// `id` is what follows `security.editor.` in the field id, which names the
    /// editor and the field: `key-name`, `otp-secret`, `cred-pass-re`.
    pub(in crate::features) fn apply_security_editor_input(
        &mut self,
        id: &str,
        text: String,
        cx: &mut Context<Self>,
    ) {
        if self.security.editor_busy() {
            return;
        }
        if self.security.apply_editor_input(id, text) {
            match id {
                "key-data" => self.reset_text_input("security.editor.key-path", "", cx),
                "key-path" => self.reset_text_input("security.editor.key-data", "", cx),
                "key-cert-data" => self.reset_text_input("security.editor.key-cert-path", "", cx),
                "key-cert-path" => self.reset_text_input("security.editor.key-cert-data", "", cx),
                "key-gen-passphrase"
                    if self
                        .security
                        .key_editor()
                        .is_some_and(|editor| editor.generate_passphrase.is_empty()) =>
                {
                    self.forget_text_inputs("security.editor.key-gen-confirm");
                }
                _ => {}
            }
            cx.notify();
        }
    }
}
