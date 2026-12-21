//! UI-independent runtime SSH authentication messages.

use crate::{SshCredentialPrompt, SshKeyAuthConfig};
use nyaterm_core::SecretString;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SshAuthenticationMethod {
    Password,
    Publickey,
    KeyboardInteractive,
}

/// Untrusted text for display during this hop's authentication only.
#[derive(Default, Clone, PartialEq, Eq, Hash)]
pub struct SshAuthMessages {
    pub banner: String,
    pub instructions: String,
    pub disconnect: String,
}

impl std::fmt::Debug for SshAuthMessages {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SshAuthMessages(<redacted>)")
    }
}

impl SshAuthMessages {
    pub fn is_empty(&self) -> bool {
        self.banner.is_empty() && self.instructions.is_empty() && self.disconnect.is_empty()
    }
}

#[derive(Debug, Clone)]
pub struct SshAuthenticationRequest {
    pub server: SshAuthMessages,
    pub prompt: SshCredentialPrompt,
    pub available_methods: Vec<SshAuthenticationMethod>,
    pub stage: SshAuthenticationStage,
    /// Responses from completed factors that must survive subsequent prompts.
    pub accepted_response_ids: Vec<String>,
    /// Opaque provenance of a runtime-selected key, used when unlocking that key.
    pub key_response_id: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SshAuthenticationStage {
    #[default]
    Primary,
    AdditionalFactor,
}

#[derive(Debug, Clone)]
pub enum SshAuthenticationMaterial {
    Password(SecretString),
    Key(SshKeyAuthConfig),
    KeyPassphrase(SecretString),
}

#[derive(Debug, Clone)]
pub struct SshAuthenticationResponse {
    pub material: SshAuthenticationMaterial,
    pub response_id: Option<String>,
}
