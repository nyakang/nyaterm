use std::time::Duration;

use nyaterm_core::{
    models::sessions::ConnectionPostLogin,
    quick_command_script::{QuickCommandChunk, plan_quick_command},
};

/// Workers own the clock. Each delay starts when the preceding write succeeds.
pub(crate) struct PostLogin {
    chunks: std::vec::IntoIter<QuickCommandChunk>,
}

impl PostLogin {
    pub(crate) fn new(config: Option<ConnectionPostLogin>) -> Self {
        let Some(config) = config.filter(|c| c.enabled && !c.command.trim().is_empty()) else {
            return Self {
                chunks: Vec::new().into_iter(),
            };
        };
        let mut chunks = if config.interpret_escapes {
            plan_quick_command(&config.command, true)
        } else {
            let mut text = config.command.replace("\r\n", "\r").replace('\n', "\r");
            if !text.ends_with('\r') {
                text.push('\r');
            }
            vec![QuickCommandChunk {
                bytes: text.into_bytes(),
                delay: Duration::ZERO,
            }]
        };
        if let Some(first) = chunks.first_mut() {
            first.delay += Duration::from_millis(config.delay_ms.min(60_000));
        }
        Self {
            chunks: chunks.into_iter(),
        }
    }

    pub(crate) fn delay(&self) -> Option<Duration> {
        self.chunks.as_slice().first().map(|chunk| chunk.delay)
    }

    pub(crate) fn take_bytes(&mut self) -> Vec<u8> {
        self.chunks.next().expect("armed post-login timer").bytes
    }

    pub(crate) fn cancel(&mut self) {
        self.chunks = Vec::new().into_iter();
    }
}

#[cfg(test)]
mod tests {
    use super::PostLogin;
    use nyaterm_core::models::sessions::ConnectionPostLogin;
    use std::time::Duration;

    fn schedule(command: &str, interpret_escapes: bool) -> PostLogin {
        PostLogin::new(Some(ConnectionPostLogin {
            enabled: true,
            command: command.into(),
            delay_ms: 500,
            interpret_escapes,
        }))
    }

    #[test]
    fn initial_and_script_delays_are_applied_once_and_cancellable() {
        let mut plan = schedule("\\pone\\r\\p\\p\ntwo\\n\\pthree", true);
        assert_eq!(plan.delay(), Some(Duration::from_millis(1500)));
        assert_eq!(plan.take_bytes(), b"one\r");
        assert_eq!(plan.delay(), Some(Duration::from_secs(2)));
        assert_eq!(plan.take_bytes(), b"two\n");
        plan.cancel();
        assert_eq!(plan.delay(), None);
        assert_eq!(schedule("  ", true).delay(), None);
    }

    #[test]
    fn legacy_normalization_and_script_final_return_are_distinct() {
        let mut plain = schedule("a\\p\r\nb\\n", false);
        assert_eq!(plain.delay(), Some(Duration::from_millis(500)));
        assert_eq!(plain.take_bytes(), b"a\\p\rb\\n\r");
        assert_eq!(plain.delay(), None);
        assert_eq!(schedule("a\\n", true).take_bytes(), b"a\n");
        assert_eq!(schedule("a", true).take_bytes(), b"a\r");
    }
}
