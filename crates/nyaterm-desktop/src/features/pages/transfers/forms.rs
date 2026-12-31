pub(in crate::features) mod create;
pub(in crate::features) mod move_prompt;

use crate::features::session::SessionFeatureState;
use nyaterm_files::file_browser::FileBrowserBackendKind;

/// A dialog can outlive its original session, even when a reconnect keeps the same ID.
struct BrowserOrigin {
    session: Option<String>,
    instance: Option<u64>,
    backend: FileBrowserBackendKind,
}

impl BrowserOrigin {
    fn capture(sessions: &SessionFeatureState) -> Self {
        Self {
            session: sessions.active_id_owned(),
            instance: sessions
                .active_id()
                .and_then(|id| sessions.input_instance(id)),
            backend: sessions
                .active_file_browser_backend()
                .unwrap_or(FileBrowserBackendKind::Remote),
        }
    }

    fn current(&self, sessions: &SessionFeatureState) -> bool {
        self.session.as_deref() == sessions.active_id()
            && self.instance
                == self
                    .session
                    .as_deref()
                    .and_then(|id| sessions.input_instance(id))
            && self.backend
                == sessions
                    .active_file_browser_backend()
                    .unwrap_or(FileBrowserBackendKind::Remote)
    }
}

#[cfg(test)]
mod tests;
