//! The SSH handler outlives login. Its weak reference prevents late messages
//! from reaching a different hop or keeping server text alive after login.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

use crate::SshSessionConfig;
use crate::ssh_authentication::SshAuthMessages;

pub(crate) struct AuthSession<'a> {
    pub(super) config: &'a SshSessionConfig,
    messages: Arc<Mutex<SshAuthMessages>>,
    changing_password: AtomicBool,
}

pub(crate) struct AuthReceiver(Weak<Mutex<SshAuthMessages>>);

impl<'a> AuthSession<'a> {
    pub(crate) fn new(config: &'a SshSessionConfig) -> Self {
        Self {
            config,
            messages: Default::default(),
            changing_password: AtomicBool::new(false),
        }
    }

    pub(crate) fn receiver(&self) -> AuthReceiver {
        AuthReceiver(Arc::downgrade(&self.messages))
    }

    pub(super) fn take_messages(&self) -> SshAuthMessages {
        std::mem::take(&mut *self.messages.lock().unwrap())
    }

    pub(super) fn remember(&self, name: &str, instructions: &str) {
        let mut messages = self.messages.lock().unwrap();
        append(&mut messages.instructions, name);
        append(&mut messages.instructions, instructions);
    }

    pub(super) fn begin_password_change(&self) {
        self.changing_password.store(true, Ordering::Relaxed);
    }

    pub(super) fn changing_password(&self) -> bool {
        self.changing_password.load(Ordering::Relaxed)
    }
}

impl AuthReceiver {
    pub(crate) fn banner(&self, text: &str) {
        if let Some(messages) = self.0.upgrade() {
            append(&mut messages.lock().unwrap().banner, text);
        }
    }

    pub(crate) fn disconnect(&self, text: &str) {
        if let Some(messages) = self.0.upgrade() {
            messages.lock().unwrap().disconnect = display_text(text);
        }
    }
}

const MAX_CHARS: usize = 1024;

pub(super) fn display_text(text: &str) -> String {
    let text = text
        .chars()
        .filter(|c| {
            *c == '\n'
                || (!c.is_control()
                    && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        })
        .take(MAX_CHARS)
        .collect::<String>();
    text.trim().to_owned()
}

fn append(target: &mut String, text: &str) {
    let text = display_text(text);
    if text.is_empty() || target == &text {
        return;
    }
    if target.chars().count() + text.chars().count() >= MAX_CHARS {
        // Prefer the most recent explanation to an earlier greeting.
        target.clear();
    }
    if !target.is_empty() {
        target.push('\n');
    }
    target.push_str(&text);
}

#[cfg(test)]
mod tests {
    use super::{AuthSession, MAX_CHARS};
    use crate::SshSessionConfig;

    #[test]
    fn server_text_is_bounded_redacted_and_scoped_to_a_single_hop() {
        let config = SshSessionConfig::default();
        let jump = AuthSession::new(&config);
        let target = AuthSession::new(&config);
        let handler = jump.receiver();
        handler.banner(&"跳".repeat(MAX_CHARS + 10));
        handler.disconnect("\u{202e}Account locked\u{0007}\r\n");
        jump.remember("", "Password expired");
        let messages = jump.take_messages();
        assert_eq!(messages.banner.chars().count(), MAX_CHARS);
        assert_eq!(messages.disconnect, "Account locked");
        assert!(!format!("{messages:?}").contains("locked"));
        assert!(jump.take_messages().is_empty());
        drop(jump);
        handler.banner("late");
        assert!(target.take_messages().is_empty());
    }
}
