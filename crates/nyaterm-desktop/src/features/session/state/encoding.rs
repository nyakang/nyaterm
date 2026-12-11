//! Temporary encoding state follows the live session, never its saved connection.

use std::collections::HashMap;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use nyaterm_core::character_encoding::CharacterEncoding;
use nyaterm_terminal_runtime::session_event_bridge::SessionEncodingChange;

use super::SessionFeatureState;

#[derive(Default)]
pub(super) struct SessionEncodingState {
    pending: HashMap<String, PendingEncodingChange>,
}

struct PendingEncodingChange {
    token: String,
    input_instance: u64,
    temporary_encoding: Option<CharacterEncoding>,
    encoding: CharacterEncoding,
    cancelled: Arc<AtomicBool>,
}

impl Drop for PendingEncodingChange {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

impl SessionFeatureState {
    pub(in crate::features) fn encoding_change_is_pending(&self, id: &str) -> bool {
        self.encoding.pending.contains_key(id)
    }

    pub(super) fn clear_encoding_change(&mut self, id: &str) {
        self.encoding.pending.remove(id);
    }

    pub(in crate::features) fn begin_encoding_change(
        &mut self,
        id: &str,
        temporary_encoding: Option<CharacterEncoding>,
        encoding: CharacterEncoding,
    ) -> Option<(String, SessionEncodingChange)> {
        let input_instance = self.input_instance(id)?;
        if self.encoding_change_is_pending(id) {
            return None;
        }
        let token = format!("encoding:{}", uuid::Uuid::new_v4());
        let cancelled = Arc::new(AtomicBool::new(false));
        let request = self.event_bridge.prepare_encoding_change(
            id.to_owned(),
            token.clone(),
            encoding,
            cancelled.clone(),
        );
        self.encoding.pending.insert(
            id.to_owned(),
            PendingEncodingChange {
                token: token.clone(),
                input_instance,
                temporary_encoding,
                encoding,
                cancelled,
            },
        );
        Some((token, request))
    }

    pub(in crate::features) fn cancel_encoding_change(&mut self, id: &str, token: &str) -> bool {
        if self
            .encoding
            .pending
            .get(id)
            .is_some_and(|pending| pending.token == token)
        {
            self.clear_encoding_change(id);
            true
        } else {
            false
        }
    }

    pub(in crate::features) fn complete_encoding_change(
        &mut self,
        id: &str,
        token: &str,
    ) -> Option<CharacterEncoding> {
        let pending = self.encoding.pending.get(id)?;
        if pending.token != token {
            return None;
        }
        let pending = self.encoding.pending.remove(id)?;
        if self.input_instance(id) != Some(pending.input_instance) {
            return None;
        }
        self.metadata.get_mut(id)?.temporary_encoding = pending.temporary_encoding;
        Some(pending.encoding)
    }
}
