//! Runtime-only, authoritative session notices. No persistence or rendering.
use nyaterm_core::ai::sanitize_ai_diagnostic;
use nyaterm_transport::session_notice::SessionNotice;
use std::collections::HashMap;

#[derive(Clone, PartialEq, Eq)]
pub(in crate::features) enum SessionNoticeKind {
    Disconnected(String),
    Error(String),
    WriteFailed { context: String, error: String },
    OutputDropped(usize),
    Transport(SessionNotice),
}

impl SessionNoticeKind {
    fn bounded(mut self) -> Self {
        let text = match &mut self {
            Self::Disconnected(text) | Self::Error(text) => Some(text),
            Self::WriteFailed { error, .. } => Some(error),
            Self::Transport(SessionNotice::TmuxCommandFailed { message }) => Some(message),
            Self::Transport(SessionNotice::X11ServerUnavailable { display_target }) => {
                Some(display_target)
            }
            _ => None,
        };
        if let Some(text) = text {
            *text = sanitize_ai_diagnostic(text, 4096);
        }
        self
    }

    pub(in crate::features) fn category(&self) -> &'static str {
        match self {
            Self::Disconnected(_) => "disconnected",
            Self::Error(_) => "session-error",
            Self::WriteFailed { .. } => "write-failed",
            Self::OutputDropped(_) => "output-dropped",
            Self::Transport(notice) => notice.category(),
        }
    }
}

#[derive(Clone)]
pub(in crate::features) struct SessionNoticeEntry {
    pub kind: SessionNoticeKind,
    pub count: usize,
    dismissed: bool,
}

#[derive(Default)]
pub(in crate::features) struct SessionNotices {
    entries: Vec<SessionNoticeEntry>,
    pub expanded: bool,
    dismissed_connection: Option<ConnectionNoticePhase>,
}

/// Presentation identity only; connection state remains owned by session/start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::features) enum ConnectionNoticePhase {
    Disconnected,
    Reconnecting,
    Failed,
}

impl SessionNotices {
    pub(in crate::features) fn connection_is_visible(&self, phase: ConnectionNoticePhase) -> bool {
        self.dismissed_connection != Some(phase)
    }

    pub(in crate::features) fn visible(
        &self,
    ) -> impl DoubleEndedIterator<Item = &SessionNoticeEntry> {
        self.entries.iter().filter(|entry| !entry.dismissed)
    }

    pub(in crate::features) fn contains(&self, category: &str) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.kind.category() == category)
    }

    fn push(&mut self, kind: SessionNoticeKind) -> bool {
        if matches!(
            kind,
            SessionNoticeKind::Transport(
                SessionNotice::MoshNetwork { online: true, .. }
                    | SessionNotice::EtNetwork { online: true }
            )
        ) {
            let before = self.entries.len();
            self.entries
                .retain(|entry| entry.kind.category() != kind.category());
            return before != self.entries.len();
        }
        if let Some(index) = self
            .entries
            .iter()
            .position(|entry| entry.kind.category() == kind.category())
        {
            let entry = &mut self.entries[index];
            // Loss reports describe the same discontinuity category; accumulate
            // bytes without undoing the user's dismissal on every output burst.
            if let (
                SessionNoticeKind::OutputDropped(total),
                SessionNoticeKind::OutputDropped(bytes),
            ) = (&mut entry.kind, &kind)
            {
                *total = total.saturating_add(*bytes);
                entry.count = entry.count.saturating_add(1);
                return !entry.dismissed;
            }
            if entry.kind == kind {
                entry.count = entry.count.saturating_add(1);
                // Each reset is a new loss event, not a repeated status snapshot.
                if matches!(
                    kind,
                    SessionNoticeKind::Transport(SessionNotice::EtHistoryReset)
                ) {
                    entry.dismissed = false;
                }
                return !entry.dismissed;
            }
            self.entries.remove(index);
        }
        // One entry per typed category bounds growth even for repeating errors.
        self.entries.push(SessionNoticeEntry {
            kind,
            count: 1,
            dismissed: false,
        });
        self.dismissed_connection = None;
        true
    }
}

#[derive(Default)]
pub(in crate::features) struct SessionNoticeState {
    sessions: HashMap<String, SessionNotices>,
}

impl SessionNoticeState {
    pub(in crate::features) fn begin_reconnect(&mut self, session_id: &str) {
        let notices = self.sessions.entry(session_id.to_owned()).or_default();
        notices.dismissed_connection = None;
        notices.expanded = false;
    }

    pub(in crate::features) fn dismiss_all(
        &mut self,
        session_id: &str,
        connection: Option<ConnectionNoticePhase>,
    ) {
        let notices = self.sessions.entry(session_id.to_owned()).or_default();
        for entry in &mut notices.entries {
            entry.dismissed = true;
        }
        notices.dismissed_connection = connection;
        notices.expanded = false;
    }

    pub(in crate::features) fn push(&mut self, session_id: &str, kind: SessionNoticeKind) -> bool {
        self.sessions
            .entry(session_id.to_owned())
            .or_default()
            .push(kind.bounded())
    }

    pub(in crate::features) fn get(&self, session_id: &str) -> Option<&SessionNotices> {
        self.sessions.get(session_id)
    }

    pub(in crate::features) fn toggle_expanded(&mut self, session_id: &str) {
        let notices = self.sessions.entry(session_id.to_owned()).or_default();
        notices.expanded = !notices.expanded;
    }

    pub(in crate::features) fn take(&mut self, session_id: &str) -> Option<SessionNotices> {
        self.sessions.remove(session_id)
    }

    pub(in crate::features) fn insert(&mut self, session_id: String, notices: SessionNotices) {
        self.sessions.insert(session_id, notices);
    }

    pub(in crate::features) fn clear(&mut self, session_id: &str) {
        self.sessions.remove(session_id);
    }
}

#[cfg(test)]
mod tests {
    use super::{ConnectionNoticePhase, SessionNoticeKind, SessionNoticeState};
    use nyaterm_transport::session_notice::SessionNotice;

    #[test]
    fn et_recovery_preserves_history_loss_until_dismissed() {
        let mut state = SessionNoticeState::default();
        state.push(
            "et",
            SessionNoticeKind::Transport(SessionNotice::EtNetwork { online: false }),
        );
        state.push(
            "et",
            SessionNoticeKind::Transport(SessionNotice::EtHistoryReset),
        );
        state.push(
            "et",
            SessionNoticeKind::Transport(SessionNotice::EtNetwork { online: true }),
        );
        let notices = state.get("et").unwrap();
        assert_eq!(notices.visible().count(), 1);
        assert!(matches!(
            notices.visible().next().unwrap().kind,
            SessionNoticeKind::Transport(SessionNotice::EtHistoryReset)
        ));
        state.dismiss_all("et", None);
        state.push(
            "et",
            SessionNoticeKind::Transport(SessionNotice::EtNetwork { online: true }),
        );
        assert_eq!(state.get("et").unwrap().visible().count(), 0);
        assert!(state.push(
            "et",
            SessionNoticeKind::Transport(SessionNotice::EtHistoryReset)
        ));
        assert_eq!(state.get("et").unwrap().visible().count(), 1);
    }

    #[test]
    fn closing_connection_status_hides_only_that_phase_and_retry_reopens_it() {
        let mut state = SessionNoticeState::default();
        state.push("s1", SessionNoticeKind::Disconnected("offline".into()));
        state.push("s1", SessionNoticeKind::Error("read failed".into()));
        state.toggle_expanded("s1");
        state.dismiss_all("s1", Some(ConnectionNoticePhase::Disconnected));
        let notices = state.get("s1").unwrap();
        assert_eq!(notices.visible().count(), 0);
        assert!(!notices.expanded);
        assert!(!notices.connection_is_visible(ConnectionNoticePhase::Disconnected));
        state.begin_reconnect("s1");
        assert!(
            state
                .get("s1")
                .unwrap()
                .connection_is_visible(ConnectionNoticePhase::Reconnecting)
        );
        state.dismiss_all("s1", Some(ConnectionNoticePhase::Reconnecting));
        assert!(
            state
                .get("s1")
                .unwrap()
                .connection_is_visible(ConnectionNoticePhase::Failed)
        );
        state.dismiss_all("s1", Some(ConnectionNoticePhase::Failed));
        assert!(
            !state
                .get("s1")
                .unwrap()
                .connection_is_visible(ConnectionNoticePhase::Failed)
        );
        state.begin_reconnect("s1");
        assert!(
            state
                .get("s1")
                .unwrap()
                .connection_is_visible(ConnectionNoticePhase::Failed)
        );
        state.dismiss_all("s1", Some(ConnectionNoticePhase::Failed));
        state.push("s1", SessionNoticeKind::Error("new failure".into()));
        assert!(
            state
                .get("s1")
                .unwrap()
                .connection_is_visible(ConnectionNoticePhase::Failed)
        );
    }

    #[test]
    fn dismissed_repeats_stay_closed_but_changed_errors_reappear() {
        let mut state = SessionNoticeState::default();
        state.push("s1", SessionNoticeKind::Error("closed".into()));
        state.dismiss_all("s1", None);
        assert!(!state.push("s1", SessionNoticeKind::Error("closed".into())));
        assert_eq!(state.get("s1").unwrap().visible().count(), 0);
        state.push("s1", SessionNoticeKind::Error("unavailable".into()));
        assert_eq!(state.get("s1").unwrap().visible().count(), 1);
        assert_eq!(state.get("s1").unwrap().visible().next().unwrap().count, 1);
    }

    #[test]
    fn dropped_bytes_accumulate_without_reopening_dismissed_notice() {
        let mut state = SessionNoticeState::default();
        state.push("s1", SessionNoticeKind::OutputDropped(10));
        state.push("s1", SessionNoticeKind::OutputDropped(20));
        let entry = state.get("s1").unwrap().visible().next().unwrap();
        assert!(matches!(entry.kind, SessionNoticeKind::OutputDropped(30)));
        assert_eq!(entry.count, 2);
        state.dismiss_all("s1", None);
        assert!(!state.push("s1", SessionNoticeKind::OutputDropped(40)));
    }

    #[test]
    fn transfer_preserves_details_and_dismissals_without_mirroring_state() {
        let mut source = SessionNoticeState::default();
        source.push("s1", SessionNoticeKind::Error("closed".into()));
        source.push("s2", SessionNoticeKind::OutputDropped(5));
        source.dismiss_all("s1", None);
        let bundle = source.take("s1").unwrap();
        let mut target = SessionNoticeState::default();
        target.insert("s1".into(), bundle);
        assert!(source.get("s1").is_none());
        assert_eq!(source.get("s2").unwrap().visible().count(), 1);
        assert!(!target.push("s1", SessionNoticeKind::Error("closed".into())));
    }

    #[test]
    fn clearing_old_connection_preserves_new_connection_warnings() {
        let mut state = SessionNoticeState::default();
        state.push("old", SessionNoticeKind::Disconnected("closed".into()));
        state.push("new", SessionNoticeKind::Error("warning".into()));
        state.clear("old");
        assert!(state.get("old").is_none());
        assert_eq!(state.get("new").unwrap().visible().count(), 1);
    }
}
