//! Runtime charset changes for transports with local text editing.

use nyaterm_core::character_encoding::CharacterEncoding;

use crate::session::{ManagedSession, SessionManager};

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TerminalEncodingChangeError {
    #[error("Terminal session is unavailable")]
    Unavailable,
    #[error("This session requires UTF-8")]
    Unsupported,
    #[error("Submit the pending Telnet input before changing encoding")]
    PendingInput,
    #[error("Wait for Telnet automatic login to finish before changing encoding")]
    AutoLogin,
}

impl SessionManager {
    /// Update transport-local editing only. The caller must fence output and
    /// prevent new logical input until its terminal decoders have switched.
    /// Contended transports reject the change without waiting. In particular,
    /// a writer can hold this lock while its local echo waits for source drain.
    pub fn set_terminal_encoding(
        &self,
        session_id: &str,
        encoding: CharacterEncoding,
    ) -> Result<(), TerminalEncodingChangeError> {
        let mut sessions = self
            .sessions
            .try_lock()
            .map_err(|_| TerminalEncodingChangeError::Unavailable)?;
        match sessions
            .get_mut(session_id)
            .ok_or(TerminalEncodingChangeError::Unavailable)?
        {
            ManagedSession::Tcp(tcp) => {
                if !tcp.input.is_idle() {
                    return Err(TerminalEncodingChangeError::PendingInput);
                }
                if let Some(login) = &tcp.auto_login {
                    let login = login
                        .try_lock()
                        .map_err(|_| TerminalEncodingChangeError::Unavailable)?;
                    if !login.allows_encoding_change(&tcp.config) {
                        return Err(TerminalEncodingChangeError::AutoLogin);
                    }
                }
                tcp.config.encoding = encoding.label().to_owned();
            }
            ManagedSession::Mosh(_) | ManagedSession::Adb(_) => {
                return Err(TerminalEncodingChangeError::Unsupported);
            }
            ManagedSession::Ssh(ssh) if !ssh.shell_enabled => {
                return Err(TerminalEncodingChangeError::Unavailable);
            }
            _ => {}
        }
        Ok(())
    }
}
