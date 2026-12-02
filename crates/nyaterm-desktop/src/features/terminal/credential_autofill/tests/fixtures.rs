use crate::features::NyaTermApp;
use crate::features::terminal::credential_autofill::detection::CredentialAutofillRuntimeBacklog;
use crate::features::test_support::app_with_visible_local_session;
use crate::models::{CredentialAutofillTarget, SessionLaunchConfig};
use crate::test_support::TestConfigDir;
use gpui::{AppContext as _, TestAppContext};
use nyaterm_core::{
    AiExecutionProfile, ConnectionAuth, ConnectionPasswordSource, ConnectionType, SavedConnection,
};
use nyaterm_transport::SshSessionConfig;

pub(super) const SESSION_ID: &str = "credential-autofill-session";

pub(super) fn backlog(
    queued_output_bytes: usize,
    pending_session_events: usize,
    pending_terminal_frame_events: usize,
    queued_terminal_frame_events: usize,
    queued_terminal_frame_output_bytes: usize,
) -> CredentialAutofillRuntimeBacklog {
    CredentialAutofillRuntimeBacklog {
        queued_output_bytes,
        pending_session_events,
        pending_terminal_frame_events,
        queued_terminal_frame_events,
        queued_terminal_frame_output_bytes,
    }
}
pub(super) fn ssh_connection(username: &str, auth: Option<ConnectionAuth>) -> SavedConnection {
    SavedConnection {
        extensions: Default::default(),
        tags: Vec::new(),
        id: "conn-1".to_string(),
        name: "prod".to_string(),
        config: ConnectionType::Ssh {
            host: "host".into(),
            port: 22,
            username: username.to_string(),
            backspace_mode: "del".into(),
            ai_execution_profile: AiExecutionProfile::Auto,
            x11_forwarding: false,
            auth_agent_endpoint: None,
            auth_agent_policy: Default::default(),
            agent_forwarding_config: None,
            legacy_agent_forwarding: None,
            encoding: String::new(),
            dynamic_tab_title: false,
        },
        group_id: None,
        description: None,
        tree_order: None,
        sort_order: 0,
        icon: None,
        icon_auto_detect: None,
        auth,
        recording: None,
        ssh_algorithms: None,
        allow_short_rsa_host_keys: false,
        ssh_compatibility_mode: false,
        ssh_profile: Default::default(),
        terminal_type: None,
        sftp: Default::default(),
        network: None,
        post_login: None,
        asset: None,
        created_at_ms: None,
        updated_at_ms: None,
        last_used_at_ms: None,
    }
}
pub(super) fn account_password_auth() -> ConnectionAuth {
    ConnectionAuth {
        mode: "password".into(),
        account_id: Some("account-1".into()),
        password_source: Some(ConnectionPasswordSource::Account),
        ..Default::default()
    }
}
pub(super) fn app_with_account_backed_session(
    cx: &mut TestAppContext,
    root: &TestConfigDir,
    connection: SavedConnection,
    login_username: &str,
) -> gpui::Entity<NyaTermApp> {
    let app = app_with_visible_local_session(cx, root.path(), SESSION_ID);
    cx.update_entity(&app, |app, _| {
        let mut metadata = app
            .session
            .metadata(SESSION_ID)
            .cloned()
            .expect("fixture session metadata");
        metadata.source_connection_id = Some(connection.id.clone());
        metadata.launch_config = SessionLaunchConfig::Ssh(Box::new(SshSessionConfig {
            username: login_username.to_string(),
            ..SshSessionConfig::default()
        }));
        *app.session
            .metadata_mut(SESSION_ID)
            .expect("fixture session metadata") = metadata;
        app.connection_state
            .replace_loaded(vec![connection], Vec::new());
    });
    app
}
pub(super) fn test_saved_credential(
    id: &str,
) -> nyaterm_core::models::credentials::SavedCredential {
    use nyaterm_core::models::credentials::SavedCredential;
    SavedCredential {
        auth_source: Default::default(),
        account_id: None,
        account_ids: Vec::new(),
        id: id.into(),
        name: id.into(),
        sort_order: 0,
        username: "user".into(),
        password: None,
        has_password: true,
        username_prompt_regex: None,
        password_prompt_regex: Some("Password:".into()),
        enabled: true,
    }
}
pub(super) fn test_credential_target(id: &str) -> CredentialAutofillTarget {
    CredentialAutofillTarget::Vault(test_saved_credential(id).prompt_metadata(&[]))
}
