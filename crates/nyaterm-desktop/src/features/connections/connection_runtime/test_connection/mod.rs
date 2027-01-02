mod credentials;
mod errors;
mod runtime;
#[cfg(test)]
mod tests;
mod trust;

use super::helpers::{build_saved_connection_from_editor, validate_editor_account};
use crate::features::NyaTermApp;
use crate::features::session::SshSessionConfigBuildContext;
use crate::models::ConnectionKindTab;
use errors::ConnectionTestError;
use gpui::{Context, Window};
use nyaterm_core::SavedConnection;
use nyaterm_i18n::t;
use nyaterm_transport::connection_attempt::ConnectionAttempt;
use runtime::{helper_available_beside_exe, needed_native_component, run_connection_test};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

/// One connection test is capped so a black-holed host cannot keep the editor
/// busy forever. The worker observes cancellation through `ConnectionAttempt`.
const CONNECTION_TEST_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ConnectionTestSuccess {
    SshAuthenticated,
    SftpAuthenticated,
    EtConnected,
    TcpReachable,
    FtpAuthenticated,
    TelnetAuthenticated,
    VncConnected,
    RdpAuthenticated,
    SpiceConnected,
    SerialOpened,
    AdbDeviceConnected,
    MtpConnected,
}

/// Whether the editor can probe this connection kind.
///
/// Local shells have nothing to dial. Android devices are probed through the
/// local ADB server: the device must be online and authorize a shell command.
pub(in crate::features) fn connection_kind_supports_test(kind: ConnectionKindTab) -> bool {
    matches!(
        kind,
        ConnectionKindTab::Ssh
            | ConnectionKindTab::Sftp
            | ConnectionKindTab::Et
            | ConnectionKindTab::Mosh
            | ConnectionKindTab::Telnet
            | ConnectionKindTab::Serial
            | ConnectionKindTab::Ftp
            | ConnectionKindTab::Rdp
            | ConnectionKindTab::Vnc
            | ConnectionKindTab::Spice
            | ConnectionKindTab::Adb
    )
}

impl NyaTermApp {
    /// Test the current editor draft without saving it.
    ///
    /// The draft is validated with the same rules as Save, then a temporary
    /// connection is opened and closed. Nothing is written to the connection
    /// store and no terminal tab is created.
    pub(in crate::features) fn test_connection_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.connection_state.editor_draft_ref() else {
            return;
        };
        if editor.defaults_mode || !connection_kind_supports_test(editor.kind) {
            self.shell
                .set_status(t!("dialog.testConnectionUnavailable").to_string());
            cx.notify();
            return;
        }
        if self.connection_state.editor_test_in_flight() {
            self.shell
                .set_status(t!("dialog.testingConnection").to_string());
            cx.notify();
            return;
        }

        let built = match build_saved_connection_from_editor(editor).and_then(|built| {
            validate_editor_account(editor, self.security.passwords()).map(|()| built)
        }) {
            Ok(connection) => connection,
            Err(error) => {
                let message = self.connection_editor_validation_message(&error);
                let location = error.location(editor);
                self.reveal_connection_editor_validation(location, message, window, cx);
                cx.notify();
                return;
            }
        };

        if let Some(message) = self.connection_dependency_warning(&built) {
            self.shell.set_status(message);
            cx.notify();
            return;
        }
        let Some((generation, attempt)) = self.connection_state.begin_editor_test() else {
            return;
        };
        let mut context = self.ssh_session_config_build_context();
        context.attempt = attempt.clone();
        context.host_key_prompts = Arc::new(context.host_key_prompts.for_attempt(attempt.clone()));
        context.credential_prompts =
            Arc::new(context.credential_prompts.for_attempt(attempt.clone()));

        self.shell
            .set_status(t!("dialog.testingConnection").to_string());
        cx.notify();

        // Packaged builds install the RDP helper as a native component rather
        // than beside the executable. Resolve that component before the
        // blocking test starts; portable and debug builds find the helper
        // directly beside the executable.
        if let Some(component) = needed_native_component(&built)
            && !helper_available_beside_exe(component)
        {
            let valid_attempt = attempt.clone();
            self.ensure_native_component(
                component,
                move |app| {
                    app.connection_state.editor_test_in_flight() && !valid_attempt.is_cancelled()
                },
                move |app, result, cx| match result {
                    Ok(launch) => app.start_connection_editor_test(
                        generation,
                        built,
                        context,
                        attempt,
                        Some(launch),
                        cx,
                    ),
                    Err(error) => app.finish_connection_editor_test(
                        generation,
                        Ok(Err(error.message.into())),
                        cx,
                    ),
                },
                cx,
            );
            return;
        }

        self.start_connection_editor_test(generation, built, context, attempt, None, cx);
    }

    fn start_connection_editor_test(
        &mut self,
        generation: u64,
        built: SavedConnection,
        context: SshSessionConfigBuildContext,
        attempt: ConnectionAttempt,
        native_launch: Option<nyaterm_core::plugins::native::NativeLaunch>,
        cx: &mut Context<Self>,
    ) {
        let timeout_attempt = attempt.clone();
        let task = self.blocking_jobs.submit_task("connection-test", move |_| {
            run_connection_test(&built, &context, attempt, native_launch)
        });
        let Ok(task) = task else {
            self.connection_state.finish_editor_test(generation);
            let message = t!("dialog.testConnectionFailed", error = JOB_START_ERROR).to_string();
            self.shell.set_status(message.clone());
            self.notify_operation(
                "connection-test",
                nyaterm_ui::notification::NyaNotificationKind::Error,
                message,
                cx,
            );
            cx.notify();
            return;
        };

        let timed_out = Arc::new(AtomicBool::new(false));
        let timer_fired = timed_out.clone();
        let timer = cx.spawn(async move |_, cx| {
            cx.background_executor()
                .timer(CONNECTION_TEST_TIMEOUT)
                .await;
            timer_fired.store(true, Ordering::Release);
            timeout_attempt.cancel();
        });

        cx.spawn(async move |this, cx| {
            let result = crate::features::runtime_jobs::await_blocking_job(Ok(task)).await;
            drop(timer);
            let result = if timed_out.load(Ordering::Acquire) {
                Ok(Err(ConnectionTestError::TimedOut))
            } else {
                result
            };
            let _ = this.update(cx, |this, cx| {
                this.finish_connection_editor_test(generation, result, cx);
            });
        })
        .detach();
    }

    fn finish_connection_editor_test(
        &mut self,
        generation: u64,
        result: Result<Result<ConnectionTestSuccess, ConnectionTestError>, String>,
        cx: &mut Context<Self>,
    ) {
        if !self.connection_state.finish_editor_test(generation) {
            return;
        }
        let (message, kind) = match result {
            Ok(Ok(ConnectionTestSuccess::EtConnected)) => (
                t!("et.testOk").to_string(),
                nyaterm_ui::notification::NyaNotificationKind::Success,
            ),
            Ok(Ok(ConnectionTestSuccess::SshAuthenticated)) => (
                t!("dialog.testConnectionSshOk").to_string(),
                nyaterm_ui::notification::NyaNotificationKind::Success,
            ),
            Ok(Ok(ConnectionTestSuccess::SftpAuthenticated)) => (
                t!("dialog.testConnectionSftpOk").to_string(),
                nyaterm_ui::notification::NyaNotificationKind::Success,
            ),
            Ok(Ok(ConnectionTestSuccess::TcpReachable)) => (
                t!("dialog.testConnectionTcpOk").to_string(),
                nyaterm_ui::notification::NyaNotificationKind::Success,
            ),
            Ok(Ok(ConnectionTestSuccess::FtpAuthenticated)) => (
                t!("dialog.testConnectionFtpOk").to_string(),
                nyaterm_ui::notification::NyaNotificationKind::Success,
            ),
            Ok(Ok(ConnectionTestSuccess::TelnetAuthenticated)) => (
                t!("dialog.testConnectionTelnetOk").to_string(),
                nyaterm_ui::notification::NyaNotificationKind::Success,
            ),
            Ok(Ok(ConnectionTestSuccess::VncConnected)) => (
                t!("dialog.testConnectionVncOk").to_string(),
                nyaterm_ui::notification::NyaNotificationKind::Success,
            ),
            Ok(Ok(ConnectionTestSuccess::RdpAuthenticated)) => (
                t!("dialog.testConnectionRdpOk").to_string(),
                nyaterm_ui::notification::NyaNotificationKind::Success,
            ),
            Ok(Ok(ConnectionTestSuccess::SpiceConnected)) => (
                t!("dialog.testConnectionSpiceOk").to_string(),
                nyaterm_ui::notification::NyaNotificationKind::Success,
            ),
            Ok(Ok(ConnectionTestSuccess::SerialOpened)) => (
                t!("dialog.testConnectionSerialOk").to_string(),
                nyaterm_ui::notification::NyaNotificationKind::Success,
            ),
            Ok(Ok(ConnectionTestSuccess::MtpConnected)) => (
                t!("android.mtpConnected").to_string(),
                nyaterm_ui::notification::NyaNotificationKind::Success,
            ),
            Ok(Ok(ConnectionTestSuccess::AdbDeviceConnected)) => (
                t!("dialog.testConnectionAdbOk").to_string(),
                nyaterm_ui::notification::NyaNotificationKind::Success,
            ),
            Ok(Err(error)) => {
                let message = match error {
                    ConnectionTestError::TimedOut | ConnectionTestError::Cancelled => {
                        error.message()
                    }
                    _ => t!("dialog.testConnectionFailed", error = error.message()).to_string(),
                };
                (
                    message,
                    nyaterm_ui::notification::NyaNotificationKind::Error,
                )
            }
            Err(error) => (
                t!("dialog.testConnectionFailed", error = error).to_string(),
                nyaterm_ui::notification::NyaNotificationKind::Error,
            ),
        };
        self.shell.set_status(message.clone());
        self.notify_operation("connection-test", kind, message, cx);
        cx.notify();
    }
}

/// Kept separate from scheduler diagnostics, which may contain internal details.
const JOB_START_ERROR: &str = "connection test could not be queued";
