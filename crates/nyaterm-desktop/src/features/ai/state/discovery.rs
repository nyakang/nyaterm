use super::AiFeatureState;
use crate::features::runtime_jobs::AiDiscoveryJobResult;
use futures::channel::mpsc::UnboundedReceiver;
#[cfg(test)]
use futures::channel::mpsc::UnboundedSender;
#[cfg(test)]
use rust_i18n::t;

/// Model discovery job and the model picker it feeds.
pub(super) struct AiDiscoveryState {
    #[cfg(test)]
    pub(super) tx: UnboundedSender<AiDiscoveryJobResult>,
    /// Taken once by `NyaTermApp::start_ai_discovery_event_drain`, which owns
    /// delivery from then on. `None` afterwards, so a second start is a no-op.
    pub(super) rx: Option<UnboundedReceiver<AiDiscoveryJobResult>>,
    pub(super) pending: bool,
    pub(super) menu_open: bool,
    pub(super) query: String,
    pub(super) index: usize,
}
impl AiFeatureState {
    #[cfg(test)]
    pub(in crate::features) fn discovery_is_pending(&self) -> bool {
        self.discovery.pending
    }

    pub(in crate::features) fn discovery_menu_is_open(&self) -> bool {
        self.discovery.menu_open
    }

    pub(in crate::features) fn discovery_query(&self) -> &str {
        &self.discovery.query
    }

    pub(in crate::features) fn discovery_index(&self) -> usize {
        self.discovery.index
    }

    pub(in crate::features) fn clamp_discovery_index(&mut self, len: usize) -> usize {
        if len == 0 {
            self.discovery.index = 0;
        } else {
            self.discovery.index = self.discovery.index.min(len - 1);
        }
        self.discovery.index
    }

    pub(in crate::features) fn set_discovery_index(&mut self, index: usize) {
        self.discovery.index = index;
    }

    pub(in crate::features) fn toggle_discovery_menu(&mut self, selected_index: usize) -> bool {
        self.discovery.menu_open = !self.discovery.menu_open;
        if self.discovery.menu_open {
            self.discovery.index = selected_index;
            self.history.open = false;
            self.panel.execution_menu_open = false;
            self.panel.reasoning_menu_open = false;
        } else {
            self.discovery.query.clear();
            self.discovery.index = 0;
        }
        self.discovery.menu_open
    }

    pub(in crate::features) fn close_discovery_menu(&mut self) {
        self.discovery.menu_open = false;
        self.discovery.query.clear();
        self.discovery.index = 0;
    }

    #[cfg(test)]
    pub(in crate::features) fn begin_discovery_job(
        &mut self,
    ) -> Option<UnboundedSender<AiDiscoveryJobResult>> {
        if self.discovery.pending {
            self.panel.status = t!("ai.status.discoveryRunning").to_string();
            return None;
        }
        self.discovery.pending = true;
        self.panel.status = t!("ai.status.discoveringModels").to_string();
        Some(self.discovery.tx.clone())
    }

    pub(in crate::features) fn take_discovery_event_receiver(
        &mut self,
    ) -> Option<UnboundedReceiver<AiDiscoveryJobResult>> {
        self.discovery.rx.take()
    }

    /// A discovery reply settles the job it belongs to.
    pub(in crate::features) fn note_discovery_event_delivered(&mut self) {
        self.discovery.pending = false;
    }

    pub(in crate::features) fn set_discovery_query(&mut self, query: String) {
        self.discovery.query = query;
        self.discovery.index = 0;
    }

    /// Returns whether the text field must also be cleared.
    pub(in crate::features) fn escape_discovery_search(&mut self, selected_index: usize) -> bool {
        if self.discovery.query.is_empty() {
            self.discovery.menu_open = false;
            false
        } else {
            self.discovery.query.clear();
            self.discovery.index = selected_index;
            true
        }
    }

    pub(in crate::features) fn move_discovery_index(&mut self, choice_count: usize, delta: isize) {
        if choice_count == 0 {
            return;
        }
        self.discovery.index = if delta < 0 {
            (self.discovery.index + choice_count - 1) % choice_count
        } else {
            (self.discovery.index + 1) % choice_count
        };
    }
}
