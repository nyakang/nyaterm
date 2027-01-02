use crate::features::NyaTermApp;
use nyaterm_core::SavedConnection;
use nyaterm_core::sync_schema::dependencies::{MissingDependency, missing_dependency};
use nyaterm_i18n::t;

impl NyaTermApp {
    pub(in crate::features) fn connection_dependency_warning(
        &self,
        connection: &SavedConnection,
    ) -> Option<String> {
        missing_dependency(
            connection,
            |id| self.connection_state.connection_by_id(id),
            |id| self.tunnel_state.proxies().iter().find(|p| p.id == id),
            |kind, id| match kind {
                MissingDependency::Key => self.security.ssh_keys().iter().any(|key| key.id == id),
                MissingDependency::Account => {
                    self.security.passwords().iter().any(|entry| entry.id == id)
                }
                MissingDependency::Otp => self
                    .security
                    .otp_entries()
                    .iter()
                    .any(|entry| entry.id == id),
                _ => false,
            },
        )
        .map(|issue| t!(issue.label_key()).to_string())
    }
}
