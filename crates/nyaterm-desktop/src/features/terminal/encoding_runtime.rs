use crate::features::NyaTermApp;
use crate::models::SessionLaunchConfig;
use gpui::{AppContext as _, Context};
use nyaterm_core::character_encoding::CharacterEncoding;
use nyaterm_core::models::ssh_runtime::SshRuntimeMode;
use nyaterm_transport::terminal_encoding::TerminalEncodingChangeError;

#[cfg(test)]
mod tests;

impl NyaTermApp {
    pub(in crate::features) fn terminal_supports_encoding_change(&self, id: &str) -> bool {
        self.session.metadata(id).is_some_and(|metadata| {
            matches!(
                metadata.launch_config,
                SessionLaunchConfig::Local(_)
                    | SessionLaunchConfig::Et(_)
                    | SessionLaunchConfig::Telnet(_)
                    | SessionLaunchConfig::Serial(_)
            ) || matches!(metadata.launch_config, SessionLaunchConfig::Ssh(_))
                && metadata.ssh_runtime_mode() != Some(SshRuntimeMode::Sftp)
        })
    }

    pub(in crate::features) fn terminal_encoding_change_available(&self, id: &str) -> bool {
        self.terminal_supports_encoding_change(id)
            && self.session.input_instance(id).is_some()
            && !self.session.start_reconnect_is_pending(id)
            && !self.session.encoding_change_is_pending(id)
            && self.session_sideband_detectors_idle(id)
            && !self.xymodem_transfer_active(id)
            && !self.trzsz_transfer_active(id)
            && !self.zmodem_owns_terminal_input(id)
    }

    pub(in crate::features) fn request_terminal_encoding_change(
        &mut self,
        id: &str,
        expected_instance: Option<u64>,
        temporary_encoding: Option<CharacterEncoding>,
        cx: &mut Context<Self>,
    ) {
        if expected_instance.is_none()
            || self.session.input_instance(id) != expected_instance
            || !self.terminal_encoding_change_available(id)
        {
            return;
        }
        let Some(metadata) = self.session.metadata(id) else {
            return;
        };
        let encoding = temporary_encoding.map(Ok).unwrap_or_else(|| {
            CharacterEncoding::parse(metadata.launch_config.encoding().unwrap_or("UTF-8"))
        });
        let encoding = match encoding {
            Ok(encoding) => encoding,
            Err(error) => {
                self.shell.set_status(super::encoding_error_text(error));
                cx.notify();
                return;
            }
        };
        if CharacterEncoding::parse(&self.effective_session_encoding(id)) == Ok(encoding) {
            // Removing an override with the same resolved charset must preserve
            // decoder tails, including when the launch label is an alias.
            if let Some(metadata) = self.session.metadata_mut(id) {
                metadata.temporary_encoding = temporary_encoding;
            }
            cx.notify();
            return;
        }
        let Some((token, request)) =
            self.session
                .begin_encoding_change(id, temporary_encoding, encoding)
        else {
            return;
        };
        let id = id.to_owned();
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { request.run() }).await;
            if let Err(error) = result {
                let _ = this.update(cx, |this, cx| {
                    if this.session.cancel_encoding_change(&id, &token) {
                        let key = match error {
                            TerminalEncodingChangeError::PendingInput => {
                                "terminalCtx.encodingPendingInput"
                            }
                            TerminalEncodingChangeError::AutoLogin => {
                                "terminalCtx.encodingAutoLogin"
                            }
                            TerminalEncodingChangeError::Unavailable
                            | TerminalEncodingChangeError::Unsupported => {
                                "terminalCtx.encodingUnavailable"
                            }
                        };
                        this.shell.set_status(nyaterm_i18n::t!(key).to_string());
                        this.sync_session_event_bridge_session_policy(&id);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// Called only after the source fence's preceding output has been submitted.
    pub(in crate::features) fn complete_terminal_encoding_change(
        &mut self,
        id: &str,
        token: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(encoding) = self.session.complete_encoding_change(id, token) {
            if let Some(view) = self.terminal.view.views.get_mut(id) {
                view.set_encoding(encoding.label());
            }
            self.recording
                .writer()
                .change_encoding(id, encoding.label());
            self.terminal.view.frame_pipeline.ensure_session(
                id.to_owned(),
                encoding.label(),
                self.terminal_scrollback_line_limit(),
            );
            self.sync_session_event_bridge_config();
            self.shell.set_status(
                nyaterm_i18n::t!("terminalCtx.encodingChanged", encoding = encoding.label())
                    .to_string(),
            );
            cx.notify();
        }
        self.sync_session_event_bridge_session_policy(id);
    }
}
