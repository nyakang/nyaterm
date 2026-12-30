use super::errors::rdp_error_should_retry_with_nla;
use crate::features::NyaTermApp;
use crate::features::shell::status::ShellStatus;
use gpui::AppContext as _;
use gpui::Context;
use gpui::IntoElement as _;
use nyaterm_remote_desktop::RdpErrorKind;
use nyaterm_remote_desktop::RemoteDesktopViewState;
use nyaterm_remote_desktop::VncError;
use nyaterm_remote_desktop::VncSessionConfig;
use nyaterm_remote_desktop::{RdpBackend, RdpError};
use nyaterm_store::StoreDomain;
use nyaterm_store::store_request;
use std::time::Duration;
use std::time::Instant;

/// Explicit user recovery changes only the next launch, never the saved connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::features::remote_desktop) enum RemoteDesktopRecovery {
    Retry,
    RdpPassword,
    RdpBackend(RdpBackend),
}

impl RemoteDesktopRecovery {
    fn apply(self, config: &mut crate::models::SessionLaunchConfig) {
        if let crate::models::SessionLaunchConfig::Rdp(config) = config {
            match self {
                Self::Retry => {}
                Self::RdpPassword => config.session.password = None,
                Self::RdpBackend(backend) => {
                    config.session.backend = backend;
                    if backend == RdpBackend::Windows {
                        // The explicitly selected system component negotiates
                        // CredSSP support and obtains credentials itself.
                        config.session.use_nla = true;
                    }
                }
            }
            config.session.normalize_backend_settings();
        }
    }
}

impl NyaTermApp {
    pub(in crate::features) fn settle_remote_desktop_restore(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.remote_desktop.restore_pending.clone() else {
            return;
        };
        if self
            .remote_desktop
            .sessions
            .get(&id)
            .is_some_and(|session| {
                matches!(
                    session.state,
                    RemoteDesktopViewState::Connecting | RemoteDesktopViewState::Reconnecting
                )
            })
        {
            return;
        }
        self.remote_desktop.restore_pending = None;
        let Some(window) = self.shell.main_window() else {
            return;
        };
        let app = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = gpui::AnyWindowHandle::from(window).update(cx, |_, window, cx| {
                let _ = app.update(cx, |app, cx| {
                    app.pump_startup_restore_queue_if_ready(window, cx);
                });
            });
        });
    }

    pub(in crate::features) fn prompt_remote_desktop_password(
        &mut self,
        session_id: &str,
        reset_attempts: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.remote_desktop.sessions.get_mut(session_id) {
            session.set_state(RemoteDesktopViewState::Connecting);
        }
        let Some(session) = self.remote_desktop.sessions.get(session_id) else {
            return;
        };
        let token = session.start_token.clone();
        let Some(window) = self.shell.main_window() else {
            return;
        };
        let app = cx.weak_entity();
        let session_id = session_id.to_string();
        cx.defer(move |cx| {
            // Dialog APIs read and update NyaRoot themselves. A typed window
            // update would lease that root for this entire callback.
            let _ = gpui::AnyWindowHandle::from(window).update(cx, |_, window, cx| {
                let _ = app.update(cx, |app, cx| {
                    if !app.remote_desktop.start_matches(&session_id, &token) {
                        return;
                    }
                    use gpui::{ParentElement as _, Styled as _};
                    use nyaterm_ui::{NyaDialogWindowExt as _, NyaInput, NyaInputState};
                    if window.has_active_nya_dialog(cx) {
                        if let Some(session) = app.remote_desktop.sessions.get_mut(&session_id) {
                            session.set_state(RemoteDesktopViewState::Disconnected);
                        }
                        app.settle_remote_desktop_restore(cx);
                        return;
                    }
                    let input = cx.new(|cx| {
                        NyaInputState::new(cx, "").kind(nyaterm_ui::NyaInputKind::Password)
                    });
                    let render_input = input.clone();
                    let cancel_input = input.clone();
                    let cancel_id = session_id.clone();
                    let cancel_token = token.clone();
                    let focus = input.read(cx).focus_handle();
                    app.open_form_dialog(
                        (
                            nyaterm_i18n::t!("sshAuth.missingPassword").to_string(),
                            400.,
                            nyaterm_i18n::t!("common.confirm").to_string(),
                            move |_, _, _| {
                                gpui::div()
                                    .w_full()
                                    .h(gpui::px(36.))
                                    .child(NyaInput::new(&render_input))
                                    .into_any_element()
                            },
                            move |app, _, cx| {
                                if !app.remote_desktop.start_matches(&session_id, &token) {
                                    input.update(cx, |input, cx| input.clear(cx));
                                    return true;
                                }
                                let password = input.read(cx).value(cx);
                                if password.is_empty() {
                                    return false;
                                }
                                input.update(cx, |input, cx| input.clear(cx));
                                if let Some(metadata) = app.session.metadata_mut(&session_id) {
                                    match &mut metadata.launch_config {
                                        crate::models::SessionLaunchConfig::Rdp(config) => {
                                            config.session.password = Some(password.into())
                                        }
                                        crate::models::SessionLaunchConfig::Vnc(config) => {
                                            config.password = Some(password.into())
                                        }
                                        crate::models::SessionLaunchConfig::Spice(config) => {
                                            config.session.password = password.into()
                                        }
                                        _ => return true,
                                    }
                                } else {
                                    return true;
                                }
                                // The target was resolved before opening this prompt.
                                // Rebuilding it here would discard the entered password.
                                app.restart_remote_desktop_runtime(
                                    &session_id,
                                    reset_attempts,
                                    false,
                                    cx,
                                );
                                app.settle_remote_desktop_restore(cx);
                                true
                            },
                            move |app, cx| {
                                cancel_input.update(cx, |input, cx| input.clear(cx));
                                if !app.remote_desktop.start_matches(&cancel_id, &cancel_token) {
                                    return;
                                }
                                if let Some(session) =
                                    app.remote_desktop.sessions.get_mut(&cancel_id)
                                {
                                    session.start_attempt.cancel();
                                    session.set_state(RemoteDesktopViewState::Disconnected);
                                }
                                app.settle_remote_desktop_restore(cx);
                                cx.notify();
                            },
                        ),
                        window,
                        cx,
                    );
                    window.focus(&focus, cx);
                });
            });
        });
    }

    pub(in crate::features) fn schedule_vnc_runtime(
        &mut self,
        config: VncSessionConfig,
        request_id: String,
        attempt: nyaterm_transport::connection_attempt::ConnectionAttempt,
        cx: &mut Context<Self>,
    ) -> String {
        let id = nyaterm_core::uuid();
        self.remote_desktop
            .insert_connecting_for_request(id.clone(), request_id, attempt);
        self.spawn_remote_desktop_helper(&id, crate::models::SessionLaunchConfig::Vnc(config), cx);
        id
    }

    pub(in crate::features) fn retry_rdp_runtime(
        &mut self,
        session_id: &str,
        cx: &mut Context<Self>,
    ) {
        self.recover_remote_desktop(session_id, RemoteDesktopRecovery::Retry, cx);
    }

    pub(in crate::features::remote_desktop) fn recover_remote_desktop(
        &mut self,
        session_id: &str,
        recovery: RemoteDesktopRecovery,
        cx: &mut Context<Self>,
    ) {
        if recovery != RemoteDesktopRecovery::Retry
            && !self.session.metadata(session_id).is_some_and(|metadata| {
                matches!(
                    metadata.launch_config,
                    crate::models::SessionLaunchConfig::Rdp(_)
                )
            })
        {
            return;
        }
        if self.remote_desktop.start_is_pending(session_id) {
            return;
        }
        if self.session.metadata(session_id).is_some_and(|m| {
            matches!(
                m.launch_config,
                crate::models::SessionLaunchConfig::Spice(_)
            )
        }) {
            self.retry_spice_runtime(session_id, cx);
            return;
        }
        self.remote_desktop.renew_start(session_id);
        if let Some(session) = self.remote_desktop.sessions.get_mut(session_id) {
            cancel_rdp_reconnect_schedule(session);
        }
        if self.remote_start_blocked_by_configuration_replacement(cx) {
            return;
        }
        if self.retry_saved_remote_desktop(session_id, true, recovery, false, cx) {
            return;
        }

        if let Some(metadata) = self.session.metadata_mut(session_id) {
            recovery.apply(&mut metadata.launch_config);
        }
        if let Some(crate::models::SessionLaunchConfig::Rdp(config)) = self
            .session
            .metadata(session_id)
            .map(|metadata| &metadata.launch_config)
            && let Err(error) = config.session.backend.validate_config(&config.session)
        {
            self.remote_desktop.insert_failed_session(
                session_id.to_string(),
                error.kind,
                error.message,
            );
            self.settle_remote_desktop_restore(cx);
            cx.notify();
            return;
        }
        self.finish_remote_desktop_recovery(session_id, true, recovery, false, cx);
    }

    /// Rebuild saved targets and routes before retrying; runtime metadata is only
    /// a fallback for genuinely temporary connections.
    ///
    /// `preserve_fullscreen` keeps the detached fullscreen window and the tab in
    /// place while the backend is replaced. Sleep recovery uses it so waking a
    /// fullscreen session does not drop the user back into the workspace.
    fn retry_saved_remote_desktop(
        &mut self,
        session_id: &str,
        reset_attempts: bool,
        recovery: RemoteDesktopRecovery,
        preserve_fullscreen: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(metadata) = self.session.metadata(session_id).cloned() else {
            return false;
        };
        let Some(id) = metadata.source_connection_id.as_ref() else {
            return false;
        };
        let connection = self
            .connection_state
            .connections()
            .iter()
            .find(|connection| &connection.id == id)
            .cloned();
        let result = match connection.as_ref() {
            None => Err(nyaterm_i18n::t!("terminal.savedConnectionDeleted").to_string()),
            Some(connection)
                if !metadata
                    .launch_config
                    .matches_saved_protocol(&connection.config) =>
            {
                Err(nyaterm_i18n::t!("terminal.savedConnectionProtocolChanged").to_string())
            }
            Some(connection) => {
                // Resolve authentication for the selected backend: Builtin's no-auth
                // NLA suppression must not leak into the native system-auth path.
                let mut target = connection.clone();
                if let RemoteDesktopRecovery::RdpBackend(selected) = recovery
                    && let nyaterm_core::ConnectionType::Rdp { backend, .. } = &mut target.config
                {
                    *backend = match selected {
                        RdpBackend::Builtin => "builtin",
                        RdpBackend::Windows => "windows",
                    }
                    .into();
                }
                self.saved_remote_desktop_launch_config(&target, None)
                    .and_then(|mut config| {
                        recovery.apply(&mut config);
                        if let crate::models::SessionLaunchConfig::Rdp(config) = &config {
                            let has_relay = connection.network.as_ref().is_some_and(|network| {
                                network.proxy_id.is_some() || network.proxy_jump_id.is_some()
                            });
                            config
                                .session
                                .backend
                                .validate_config(&config.session)
                                .and_then(|()| config.session.backend.validate_route(has_relay))
                                .map_err(|error| error.to_string())?;
                        }
                        Ok(config)
                    })
            }
        };
        let mut config = match result {
            Ok(config) => config,
            Err(message) => {
                if let Some(session) = self.remote_desktop.sessions.get_mut(session_id) {
                    cancel_rdp_reconnect_schedule(session);
                    session.set_state(RemoteDesktopViewState::Failed);
                    session.error =
                        Some(RdpError::new(RdpErrorKind::Unsupported, message.clone()).into());
                }
                self.shell.set_status(message);
                self.settle_remote_desktop_restore(cx);
                cx.notify();
                return true;
            }
        };
        let connection = connection.expect("validated saved connection");
        self.remote_desktop.routes.remove(session_id);
        match &mut config {
            crate::models::SessionLaunchConfig::Rdp(config) => config.session.relay = None,
            crate::models::SessionLaunchConfig::Vnc(config) => config.relay = None,
            _ => unreachable!("remote desktop protocol"),
        }
        if let Some(metadata) = self.session.metadata_mut(session_id) {
            metadata.launch_config = config;
        }
        if let Some(session) = self.remote_desktop.sessions.get_mut(session_id) {
            session.set_state(RemoteDesktopViewState::Connecting);
            session.reconnect_at = None;
        }
        if connection
            .network
            .as_ref()
            .is_some_and(|network| network.proxy_id.is_some() || network.proxy_jump_id.is_some())
        {
            let session_id = session_id.to_string();
            let session = self
                .remote_desktop
                .sessions
                .get(&session_id)
                .expect("remote desktop state");
            let token = session.start_token.clone();
            let attempt = session.start_attempt.clone();
            self.prepare_remote_route(
                connection,
                attempt,
                move |app, result, cx| {
                    if !app.session.has_session(&session_id)
                        || !app.remote_desktop.start_matches(&session_id, &token)
                    {
                        return;
                    }
                    match result {
                        Ok(route) => {
                            if let Some(metadata) = app.session.metadata_mut(&session_id) {
                                match &mut metadata.launch_config {
                                    crate::models::SessionLaunchConfig::Rdp(config) => {
                                        config.session.relay = Some(route.endpoint.clone().into())
                                    }
                                    crate::models::SessionLaunchConfig::Vnc(config) => {
                                        config.relay = Some(route.endpoint.clone().into())
                                    }
                                    _ => return,
                                }
                            }
                            app.remote_desktop.routes.insert(session_id.clone(), route);
                            app.finish_remote_desktop_recovery(
                                &session_id,
                                reset_attempts,
                                recovery,
                                preserve_fullscreen,
                                cx,
                            );
                        }
                        Err(error) => {
                            app.remote_desktop.insert_failed_session(
                                session_id.clone(),
                                RdpErrorKind::Transport,
                                error.clone(),
                            );
                            app.shell.set_status(error);
                            app.settle_remote_desktop_restore(cx);
                            cx.notify();
                        }
                    }
                },
                cx,
            );
        } else {
            self.finish_remote_desktop_recovery(
                session_id,
                reset_attempts,
                recovery,
                preserve_fullscreen,
                cx,
            );
        }
        true
    }

    fn finish_remote_desktop_recovery(
        &mut self,
        session_id: &str,
        reset_attempts: bool,
        recovery: RemoteDesktopRecovery,
        preserve_fullscreen: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(crate::models::SessionLaunchConfig::Rdp(config)) = self
            .session
            .metadata(session_id)
            .map(|metadata| metadata.launch_config.clone())
            && !self.ensure_rdp_restart_route(session_id, &config.session, cx)
        {
            return;
        }
        if recovery == RemoteDesktopRecovery::RdpPassword
            && !self.rdp_session_auth_disabled(session_id)
            && self.session.metadata(session_id).is_some_and(|metadata| {
                matches!(&metadata.launch_config, crate::models::SessionLaunchConfig::Rdp(config)
                    if config.session.backend == RdpBackend::Builtin)
            })
        {
            // The current target and route have already been validated. Confirmation
            // resumes this exact launch without reloading the rejected saved secret.
            self.prompt_remote_desktop_password(session_id, reset_attempts, cx);
        } else {
            self.restart_remote_desktop_runtime(
                session_id,
                reset_attempts,
                preserve_fullscreen,
                cx,
            );
        }
    }

    fn restart_remote_desktop_runtime(
        &mut self,
        session_id: &str,
        reset_attempts: bool,
        preserve_fullscreen: bool,
        cx: &mut Context<Self>,
    ) {
        if self.session.metadata(session_id).is_some_and(|m| {
            matches!(
                m.launch_config,
                crate::models::SessionLaunchConfig::Spice(_)
            )
        }) {
            self.restart_spice_runtime(session_id, reset_attempts, cx);
            return;
        }
        if self.session.metadata(session_id).is_some_and(|metadata| {
            matches!(
                metadata.launch_config,
                crate::models::SessionLaunchConfig::Vnc(_)
            )
        }) {
            self.restart_vnc_runtime(session_id, reset_attempts, cx);
        } else {
            self.restart_rdp_runtime_with(session_id, reset_attempts, preserve_fullscreen, cx);
        }
    }

    fn ensure_rdp_restart_route(
        &mut self,
        session_id: &str,
        config: &nyaterm_remote_desktop::RdpSessionConfig,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(relay) = &config.relay
            && !self
                .remote_desktop
                .routes
                .get(session_id)
                .is_some_and(|route| {
                    route.endpoint.address == relay.address
                        && route.endpoint.token.expose_secret() == relay.token.expose_secret()
                })
        {
            self.remote_desktop.insert_failed_session(
                session_id.to_string(),
                RdpErrorKind::Transport,
                nyaterm_i18n::t!("remoteDesktop.rdpRouteUnavailable").to_string(),
            );
            self.settle_remote_desktop_restore(cx);
            cx.notify();
            return false;
        }
        true
    }

    pub(super) fn restart_rdp_runtime(
        &mut self,
        session_id: &str,
        reset_attempts: bool,
        cx: &mut Context<Self>,
    ) {
        self.restart_rdp_runtime_with(session_id, reset_attempts, false, cx);
    }

    fn restart_rdp_runtime_with(
        &mut self,
        session_id: &str,
        reset_attempts: bool,
        preserve_fullscreen: bool,
        cx: &mut Context<Self>,
    ) {
        if self.remote_desktop.helper_launches.contains_key(session_id) {
            return;
        }
        if self.remote_start_blocked_by_configuration_replacement(cx) {
            return;
        }

        let Some(metadata) = self.session.metadata(session_id).cloned() else {
            return;
        };
        let mut config = match metadata.launch_config {
            crate::models::SessionLaunchConfig::Rdp(config) => config,
            _ => return,
        };
        config.session.normalize_backend_settings();
        if !self.ensure_rdp_restart_route(session_id, &config.session, cx) {
            return;
        }
        if let Err(error) = config.session.backend.validate_config(&config.session) {
            self.remote_desktop.insert_failed_session(
                session_id.to_string(),
                error.kind,
                error.message,
            );
            self.settle_remote_desktop_restore(cx);
            cx.notify();
            return;
        }
        let mut authentication_disabled = false;
        if config.session.backend == RdpBackend::Builtin
            && config.session.password.is_none()
            && let Some(connection_id) = metadata.source_connection_id.as_deref()
            && let Some(connection) = self
                .connection_state
                .connections()
                .iter()
                .find(|connection| connection.id == connection_id)
        {
            authentication_disabled =
                remote_desktop_authentication_disabled(connection.auth.as_ref());
            config.session.password =
                inline_remote_desktop_password(connection.auth.as_ref()).map(Into::into);
            if config.session.password.is_none()
                && let Some(password_id) = remote_desktop_password_id(connection.auth.as_ref())
            {
                self.request_remote_desktop_restart_password(
                    session_id.to_string(),
                    password_id,
                    reset_attempts,
                    false,
                    cx,
                );
                return;
            }
        }
        // "No authentication" connects with an empty password (and without NLA) instead of
        // asking for one, e.g. for passwordless Windows accounts.
        if config.session.backend == RdpBackend::Builtin
            && config.session.use_nla
            && config.session.password.is_none()
            && !authentication_disabled
        {
            self.prompt_remote_desktop_password(session_id, reset_attempts, cx);
            return;
        }
        let reconnect_attempts = if reset_attempts {
            0
        } else {
            self.remote_desktop
                .sessions
                .get(session_id)
                .map_or(0, |session| session.reconnect_attempts)
        };
        let dynamic_resize_disabled = self
            .remote_desktop
            .sessions
            .get(session_id)
            .is_some_and(|session| session.dynamic_resize_disabled);
        let measured = self
            .remote_desktop
            .sessions
            .get(session_id)
            .map(|session| (session.viewport, session.viewport_scale_factor));
        let route = self.remote_desktop.routes.remove(session_id);
        let start_context = self.remote_desktop.take_start_context(session_id);
        let _ = self.close_rdp_backend(session_id, preserve_fullscreen, cx);
        if let Some(route) = route {
            self.remote_desktop
                .routes
                .insert(session_id.to_string(), route);
        }
        if let Some((request_id, attempt)) = start_context {
            self.remote_desktop.insert_connecting_for_request(
                session_id.to_string(),
                request_id,
                attempt,
            );
        } else {
            self.remote_desktop
                .insert_connecting(session_id.to_string());
        }
        if let Some(session) = self.remote_desktop.sessions.get_mut(session_id) {
            session.reconnect_attempts = reconnect_attempts;
            session.dynamic_resize_disabled = dynamic_resize_disabled;
            // The panel this tab draws into has not changed shape, and the next
            // connect should not have to rediscover it.
            if let Some((viewport, viewport_scale_factor)) = measured {
                session.viewport = viewport;
                session.viewport_scale_factor = viewport_scale_factor;
            }
        }
        self.shell.set_operation(ShellStatus::RdpReconnecting);
        self.begin_rdp_runtime(session_id, config, cx);
    }

    pub(super) fn resolve_vnc_restart_config(
        &self,
        session_id: &str,
    ) -> Option<(VncSessionConfig, Option<String>)> {
        let metadata = self.session.metadata(session_id)?;
        let crate::models::SessionLaunchConfig::Vnc(config) = &metadata.launch_config else {
            return None;
        };
        let mut config = config.clone();
        let mut password_id = None;
        if config.password.is_none()
            && let Some(connection_id) = metadata.source_connection_id.as_deref()
            && let Some(connection) = self.connection_state.connection_by_id(connection_id)
        {
            config.password =
                inline_remote_desktop_password(connection.auth.as_ref()).map(Into::into);
            if config.password.is_none() {
                password_id = remote_desktop_password_id(connection.auth.as_ref());
            }
        }
        Some((config, password_id))
    }

    pub(super) fn restart_vnc_runtime(
        &mut self,
        session_id: &str,
        reset_attempts: bool,
        cx: &mut Context<Self>,
    ) {
        if self.remote_desktop.helper_launches.contains_key(session_id) {
            return;
        }
        if self.remote_start_blocked_by_configuration_replacement(cx) {
            return;
        }

        let Some((config, password_id)) = self.resolve_vnc_restart_config(session_id) else {
            return;
        };
        if let Some(password_id) = password_id {
            self.request_remote_desktop_restart_password(
                session_id.to_string(),
                password_id,
                reset_attempts,
                true,
                cx,
            );
            return;
        }
        if vnc_retry_requires_password(&config) {
            self.prompt_remote_desktop_password(session_id, reset_attempts, cx);
            return;
        }
        let reconnect_attempts = if reset_attempts {
            0
        } else {
            self.remote_desktop
                .sessions
                .get(session_id)
                .map_or(0, |session| session.reconnect_attempts)
        };
        let route = self.remote_desktop.routes.remove(session_id);
        let start_context = self.remote_desktop.take_start_context(session_id);
        let _ = self.close_vnc_runtime(session_id);
        if let Some(route) = route {
            self.remote_desktop
                .routes
                .insert(session_id.to_string(), route);
        }
        if let Some((request_id, attempt)) = start_context {
            self.remote_desktop.insert_connecting_for_request(
                session_id.to_string(),
                request_id,
                attempt,
            );
        } else {
            self.remote_desktop
                .insert_connecting(session_id.to_string());
        }
        if let Some(session) = self.remote_desktop.sessions.get_mut(session_id) {
            session.reconnect_attempts = reconnect_attempts;
        }
        self.spawn_remote_desktop_helper(
            session_id,
            crate::models::SessionLaunchConfig::Vnc(config),
            cx,
        );
        self.shell.set_operation(ShellStatus::VncReconnecting);
    }

    pub(super) fn request_remote_desktop_restart_password(
        &mut self,
        session_id: String,
        password_id: String,
        reset_attempts: bool,
        vnc: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.remote_desktop.sessions.get_mut(&session_id) {
            session.set_state(RemoteDesktopViewState::Connecting);
        }
        let Some(session) = self.remote_desktop.sessions.get(&session_id) else {
            return;
        };
        let token = session.start_token.clone();
        let response_session_id = session_id.clone();
        self.submit_store_request(
            0,
            store_request(StoreDomain::Security, move |store| {
                store.load_decrypted_password_by_id(&password_id)
            }),
            move |this, event, cx| {
                if !this
                    .remote_desktop
                    .start_matches(&response_session_id, &token)
                {
                    return;
                }
                let password = match event.outcome {
                    Ok(Some(entry)) => entry.password.filter(|password| !password.is_empty()),
                    Ok(None) => None,
                    Err(error) => {
                        this.shell
                            .set_operation(ShellStatus::PasswordFailed(error.to_string()));
                        if let Some(session) =
                            this.remote_desktop.sessions.get_mut(&response_session_id)
                        {
                            session.set_state(RemoteDesktopViewState::Failed);
                        }
                        this.settle_remote_desktop_restore(cx);
                        cx.notify();
                        return;
                    }
                };
                let Some(password) = password else {
                    this.prompt_remote_desktop_password(&response_session_id, reset_attempts, cx);
                    cx.notify();
                    return;
                };
                let Some(metadata) = this.session.metadata_mut(&response_session_id) else {
                    return;
                };
                match &mut metadata.launch_config {
                    crate::models::SessionLaunchConfig::Rdp(config) if !vnc => {
                        config.session.password = Some(password.into());
                    }
                    crate::models::SessionLaunchConfig::Vnc(config) if vnc => {
                        config.password = Some(password.into());
                    }
                    crate::models::SessionLaunchConfig::Spice(config) => {
                        config.session.password = password.into();
                    }
                    _ => return,
                }
                if this.is_spice_session(&response_session_id) {
                    this.restart_spice_runtime(&response_session_id, reset_attempts, cx);
                } else if vnc {
                    this.restart_vnc_runtime(&response_session_id, reset_attempts, cx);
                } else {
                    this.restart_rdp_runtime(&response_session_id, reset_attempts, cx);
                }
                cx.notify();
            },
            cx,
        );
    }

    pub(in crate::features) fn close_remote_desktop_runtime(
        &mut self,
        session_id: &str,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        match self
            .session
            .metadata(session_id)
            .map(|metadata| &metadata.launch_config)
        {
            Some(crate::models::SessionLaunchConfig::Spice(_)) => {
                if self.session.active_id() == Some(session_id) {
                    crate::features::remote_desktop::keyboard_capture::set_keyboard_capture(
                        self.remote_desktop.manager.clone(),
                        self.remote_desktop.vnc_manager.clone(),
                        self.remote_desktop.spice_manager.clone(),
                        None,
                    );
                }
                self.release_remote_keys(session_id);
                self.remote_desktop.remove_session(session_id);
                self.remote_desktop
                    .spice_manager
                    .close_detached(session_id)
                    .map_err(|error| anyhow::anyhow!("{:?}", error))
            }
            Some(crate::models::SessionLaunchConfig::Vnc(_)) => self
                .close_vnc_runtime(session_id)
                .map_err(anyhow::Error::from),
            _ => self
                .close_rdp_runtime(session_id, cx)
                .map_err(anyhow::Error::from),
        }
    }

    pub(in crate::features) fn close_rdp_runtime(
        &mut self,
        session_id: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), RdpError> {
        self.close_rdp_backend(session_id, false, cx)
    }

    /// Release the backend while optionally retaining the tab, its viewport and
    /// its fullscreen ownership. Sleep recovery uses this to replace a dead
    /// connection without throwing away the presentation the user is watching.
    fn close_rdp_backend(
        &mut self,
        session_id: &str,
        preserve_session: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), RdpError> {
        if !preserve_session && self.is_remote_desktop_fullscreen(session_id) {
            self.exit_remote_desktop_fullscreen(cx);
        }
        if self.session.active_id() == Some(session_id) {
            crate::features::remote_desktop::keyboard_capture::set_keyboard_capture(
                self.remote_desktop.manager.clone(),
                self.remote_desktop.vnc_manager.clone(),
                self.remote_desktop.spice_manager.clone(),
                None,
            );
            self.release_remote_keys(session_id);
        }
        // ActiveX sessions use their own isolated host, not the IronRDP manager;
        // asking the manager to close one would fail and leave the tab behind.
        #[cfg(windows)]
        let native = self
            .remote_desktop
            .sessions
            .get(session_id)
            .is_some_and(|session| {
                session.native_rdp.is_some() || session.native_rdp_config.is_some()
            });
        if preserve_session {
            // Old pixels belong to an attempt whose start token has been
            // invalidated; the replacement sends a reset before its first frame.
            self.remote_desktop.invalidate_session_textures(session_id);
            if let Some(session) = self.remote_desktop.sessions.get_mut(session_id) {
                session.framebuffer = None;
                session.cursor_shape = None;
                session.texture_dirty = false;
                session.resume_probe_at = None;
                #[cfg(windows)]
                {
                    session.native_rdp = None;
                    session.native_surface_ready = false;
                }
            }
        } else {
            self.remote_desktop.remove_session(session_id);
        }
        #[cfg(windows)]
        if native {
            return Ok(());
        }
        self.remote_desktop.manager.close_detached(session_id)
    }

    pub(in crate::features) fn close_vnc_runtime(
        &mut self,
        session_id: &str,
    ) -> Result<(), VncError> {
        if self.session.active_id() == Some(session_id) {
            crate::features::remote_desktop::keyboard_capture::set_keyboard_capture(
                self.remote_desktop.manager.clone(),
                self.remote_desktop.vnc_manager.clone(),
                self.remote_desktop.spice_manager.clone(),
                None,
            );
            self.release_remote_keys(session_id);
        }
        self.remote_desktop.remove_session(session_id);
        self.remote_desktop.vnc_manager.close_detached(session_id)
    }

    pub(in crate::features::remote_desktop) fn schedule_rdp_reconnect(
        &mut self,
        session_id: &str,
        error: &RdpError,
    ) -> bool {
        if !rdp_error_is_retryable(error.kind) {
            return false;
        }
        let Some(config) =
            self.session
                .metadata(session_id)
                .and_then(|metadata| match &metadata.launch_config {
                    crate::models::SessionLaunchConfig::Rdp(config) => {
                        Some(&config.session.reconnect)
                    }
                    _ => None,
                })
        else {
            return false;
        };
        if !config.enabled {
            return false;
        }
        let Some(session) = self.remote_desktop.sessions.get_mut(session_id) else {
            return false;
        };
        if session.reconnect_attempts >= config.max_attempts {
            return false;
        }
        session.reconnect_attempts += 1;
        let delay = rdp_reconnect_delay(session.reconnect_attempts, rand::random_range(0..250));
        session.reconnect_at = Some(Instant::now() + delay);
        session.set_state(RemoteDesktopViewState::Reconnecting);
        self.shell.set_operation(ShellStatus::RdpRetry {
            delay,
            attempt: session.reconnect_attempts,
            max: config.max_attempts,
        });
        true
    }

    /// Turn a server-side "NLA is mandatory" rejection into a single NLA retry.
    ///
    /// Older helpers classify that message as an authentication failure because it
    /// contains "CredSSP", but no authentication was attempted yet. Only the first
    /// rejection is recovered: flipping `use_nla` in the launch config makes a
    /// second rejection ineligible, so a genuine credential failure still ends
    /// the session instead of looping.
    pub(super) fn retry_rdp_with_nla(&mut self, session_id: &str, cx: &mut Context<Self>) -> bool {
        // Direct recovery must obey the same server requirement as event-driven
        // recovery. TLS, standard security and credential failures are not an
        // invitation to change the requested security protocol.
        if !self
            .remote_desktop
            .sessions
            .get(session_id)
            .and_then(|session| session.error.as_ref())
            .is_some_and(|error| rdp_error_should_retry_with_nla(&error.message))
        {
            return false;
        }
        let Some(metadata) = self.session.metadata(session_id) else {
            return false;
        };
        if let Some(id) = metadata.source_connection_id.as_deref() {
            let saved = self
                .connection_state
                .connection_by_id(id)
                .and_then(|connection| {
                    self.saved_remote_desktop_launch_config(connection, None)
                        .ok()
                });
            // Do not load an edited target's credentials into the failed attempt.
            // Manual recovery rebuilds the current catalog entry and its route.
            if !matches!((&metadata.launch_config, saved),
                (crate::models::SessionLaunchConfig::Rdp(current), Some(crate::models::SessionLaunchConfig::Rdp(saved)))
                if current.session.host == saved.session.host
                    && current.session.port == saved.session.port
                    && current.session.username == saved.session.username
                    && current.session.domain == saved.session.domain)
            {
                return false;
            }
        }
        if self.rdp_session_auth_disabled(session_id) {
            return false;
        }
        {
            let Some(metadata) = self.session.metadata_mut(session_id) else {
                return false;
            };
            let crate::models::SessionLaunchConfig::Rdp(config) = &mut metadata.launch_config
            else {
                return false;
            };
            if config.session.backend != RdpBackend::Builtin || config.session.use_nla {
                return false;
            }
            config.session.use_nla = true;
        }
        if let Some(session) = self.remote_desktop.sessions.get_mut(session_id) {
            session.reconnect_at = None;
        }
        // The restart path reuses the updated launch config and prompts for a
        // password when the connection does not already hold one.
        self.restart_rdp_runtime(session_id, false, cx);
        true
    }

    /// Replace the backend of a session that did not survive a long sleep.
    ///
    /// The tab, its measured viewport and any fullscreen window are retained;
    /// only the connection and its frame history are discarded.
    pub(super) fn rebuild_remote_desktop_after_sleep(
        &mut self,
        session_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(metadata) = self.session.metadata(session_id).cloned() else {
            return;
        };
        // A component acquisition that began before the sleep belongs to the
        // invalidated token. Abandon it so the rebuild is not skipped by the
        // launch-in-progress guard.
        self.remote_desktop.helper_launches.remove(session_id);
        match metadata.launch_config {
            crate::models::SessionLaunchConfig::Spice(_) => {
                self.restart_spice_runtime(session_id, true, cx);
            }
            crate::models::SessionLaunchConfig::Vnc(_) => {
                self.restart_vnc_runtime(session_id, true, cx);
            }
            crate::models::SessionLaunchConfig::Rdp(_) => {
                // A saved connection rebuilds proxy/SSH routes that died with the
                // old network session. Temporary connections keep their metadata.
                if !self.retry_saved_remote_desktop(
                    session_id,
                    true,
                    RemoteDesktopRecovery::Retry,
                    true,
                    cx,
                ) {
                    self.restart_remote_desktop_runtime(session_id, true, true, cx);
                }
            }
            _ => {}
        }
    }

    pub(super) fn schedule_vnc_helper_reconnect(&mut self, session_id: &str) -> bool {
        let Some((enabled, max_attempts)) =
            self.session
                .metadata(session_id)
                .and_then(|metadata| match &metadata.launch_config {
                    crate::models::SessionLaunchConfig::Vnc(config) => {
                        Some((config.reconnect.enabled, config.reconnect.max_attempts))
                    }
                    _ => None,
                })
        else {
            return false;
        };
        let Some(session) = self.remote_desktop.sessions.get_mut(session_id) else {
            return false;
        };
        if !enabled || session.reconnect_attempts >= max_attempts {
            return false;
        }
        session.reconnect_attempts += 1;
        session.reconnect_at = Some(
            Instant::now()
                + rdp_reconnect_delay(session.reconnect_attempts, rand::random_range(0..250)),
        );
        session.set_state(RemoteDesktopViewState::Reconnecting);
        true
    }

    pub(super) fn drive_rdp_reconnects(&mut self, cx: &mut Context<Self>) -> bool {
        let now = Instant::now();
        let due = self
            .remote_desktop
            .sessions
            .iter()
            .filter(|(_, session)| session.reconnect_at.is_some_and(|deadline| now >= deadline))
            .map(|(session_id, _)| session_id.clone())
            .collect::<Vec<_>>();
        for session_id in &due {
            if self.remote_start_blocked_by_configuration_replacement(cx) {
                break;
            }
            // A deadline armed by resume owns an existing fullscreen window.
            let preserve_fullscreen = self
                .remote_desktop
                .sessions
                .get_mut(session_id)
                .is_some_and(|session| std::mem::take(&mut session.resume_reconnect));
            if self.session.metadata(session_id).is_some_and(|m| {
                matches!(
                    m.launch_config,
                    crate::models::SessionLaunchConfig::Spice(_)
                )
            }) {
                self.restart_spice_runtime(session_id, false, cx);
                continue;
            }
            if self.retry_saved_remote_desktop(
                session_id,
                false,
                RemoteDesktopRecovery::Retry,
                preserve_fullscreen,
                cx,
            ) {
                continue;
            }
            if let Some(session) = self.remote_desktop.sessions.get_mut(session_id) {
                session.reconnect_at = None;
            }
            if self.session.metadata(session_id).is_some_and(|metadata| {
                matches!(
                    metadata.launch_config,
                    crate::models::SessionLaunchConfig::Vnc(_)
                )
            }) {
                self.restart_vnc_runtime(session_id, false, cx);
            } else {
                self.restart_rdp_runtime_with(session_id, false, preserve_fullscreen, cx);
            }
        }
        !due.is_empty()
    }
}

/// Only a connection that was lost may be retried automatically.
///
/// A session the server ended -- most often because another connection took it over --
/// ends its replacement for the same reason, so two NyaTerm clients chasing each other
/// never settles and neither side gets a usable desktop. Those arrive as
/// [`RdpErrorKind::Session`] and wait for the view's manual retry instead.
pub(super) fn rdp_error_is_retryable(kind: RdpErrorKind) -> bool {
    matches!(
        kind,
        RdpErrorKind::Timeout
            | RdpErrorKind::ConnectionRefused
            | RdpErrorKind::Tls
            | RdpErrorKind::Transport
    )
}

/// Whether a retry has to ask for a VNC password before it can start.
///
/// `auto` without a password is a working configuration, not a missing one: the
/// helper lets the server select the `None` security type, which is exactly how a
/// passwordless first connection succeeds. Only an explicit `vnc-auth` connection
/// needs a password up front; an `auto` connection asks for one when the server's
/// security selection actually demands credentials, which the helper reports as a
/// fatal authentication error with `password_required` set (see
/// `events::apply_vnc_control_event`).
pub(super) fn vnc_retry_requires_password(config: &VncSessionConfig) -> bool {
    config.password.is_none()
        && config.security.mode == nyaterm_remote_desktop::VncSecurityMode::VncAuth
}

/// Whether prompting for a password can resolve a VNC authentication failure.
///
/// `none` is excluded: a password could never satisfy that policy. A session that
/// already holds a password is also excluded, so a rejected password reports the
/// failure instead of asking for the same credential again.
pub(super) fn vnc_auth_failure_accepts_password_prompt(config: &VncSessionConfig) -> bool {
    config.password.is_none()
        && config.security.mode != nyaterm_remote_desktop::VncSecurityMode::None
}

pub(super) fn rdp_reconnect_delay(attempt: u32, jitter_ms: u64) -> Duration {
    const BACKOFF_SECONDS: [u64; 6] = [1, 2, 4, 8, 15, 30];
    let index = attempt.saturating_sub(1) as usize;
    Duration::from_secs(BACKOFF_SECONDS[index.min(BACKOFF_SECONDS.len() - 1)])
        + Duration::from_millis(jitter_ms.min(249))
}

pub(super) fn cancel_rdp_reconnect_schedule(
    session: &mut crate::features::remote_desktop::state::RemoteDesktopSessionState,
) {
    session.reconnect_attempts = 0;
    session.reconnect_at = None;
}

pub(super) fn clear_rdp_reconnect_after_frame(
    session: &mut crate::features::remote_desktop::state::RemoteDesktopSessionState,
) {
    cancel_rdp_reconnect_schedule(session);
    session.error = None;
}

pub(super) fn remote_desktop_authentication_disabled(
    auth: Option<&nyaterm_core::ConnectionAuth>,
) -> bool {
    auth.is_some_and(|auth| auth.mode == "none")
}

impl NyaTermApp {
    /// Whether a session came from a connection configured with "No authentication".
    /// Used to pick the NLA guidance that matches what the session is allowed to do.
    pub(in crate::features) fn rdp_session_auth_disabled(&self, session_id: &str) -> bool {
        self.session
            .metadata(session_id)
            .and_then(|metadata| metadata.source_connection_id.as_deref())
            .and_then(|connection_id| self.connection_state.connection_by_id(connection_id))
            .is_some_and(|connection| {
                remote_desktop_authentication_disabled(connection.auth.as_ref())
            })
    }
}

pub(super) fn inline_remote_desktop_password(
    auth: Option<&nyaterm_core::ConnectionAuth>,
) -> Option<nyaterm_core::SecretString> {
    let auth = auth?;
    if auth.mode == "none" || auth.uses_account_password() {
        return None;
    }
    if let Some(password) = auth
        .password
        .as_deref()
        .filter(|password| !password.is_empty())
    {
        return (!auth.has_password).then(|| password.to_owned().into());
    }
    None
}

pub(super) fn remote_desktop_password_id(
    auth: Option<&nyaterm_core::ConnectionAuth>,
) -> Option<String> {
    let auth = auth?;
    if auth.mode == "none" {
        return None;
    }
    if auth.uses_account_password()
        && let Some(id) = auth.saved_account_id()
    {
        return Some(id.to_string());
    }
    if auth
        .password
        .as_deref()
        .is_some_and(|password| !password.is_empty() && !auth.has_password)
    {
        return None;
    }
    auth.password_id
        .as_deref()
        .map(str::trim)
        .filter(|password_id| !password_id.is_empty())
        .map(ToString::to_string)
}
