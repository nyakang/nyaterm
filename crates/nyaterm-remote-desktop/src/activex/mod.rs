//! Native system-host policy and session models. No IPC or COM dependency.

use serde::{Deserialize, Serialize};

use crate::{RdpBackend, RdpError, RdpErrorKind, RdpSessionConfig};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeRdpRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub scale_percent: u32,
}

impl NativeRdpRect {
    pub fn validate(self) -> Result<(), RdpError> {
        if !(1..=16384).contains(&self.width)
            || !(1..=16384).contains(&self.height)
            || !(100..=500).contains(&self.scale_percent)
        {
            return Err(RdpError::new(
                RdpErrorKind::Protocol,
                "Invalid ActiveX viewport",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NativeRdpConnectionEvent {
    /// The transport connected and the remote surface is operable. Authentication
    /// may still be pending: servers such as xrdp complete the login inside the
    /// remote session and never raise OnLoginComplete. Observers that must only
    /// treat a session as logged in wait for [`NativeRdpConnectionEvent::Connected`].
    SurfaceReady,
    /// The interactive surface settled without a login event. Display updates
    /// are ready, but authentication probes must not treat this as success.
    SurfaceUsable,
    /// A login was reported complete (OnLoginComplete / successful reconnect).
    Connected,
    Reconnecting,
    Disconnected(NativeRdpDisconnectInfo),
    Failed(RdpError),
    /// Ctrl+Shift+Alt+F11 was pressed while the RDP child window had focus.
    ToggleFullscreen,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeRdpDisconnectInfo {
    pub basic_reason: Option<u32>,
    pub extended_reason: Option<u32>,
    pub description: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeRdpSessionDetails {
    /// None until probed; false means the last display update exhausted retries.
    #[serde(default)]
    pub dynamic_resize_available: Option<bool>,
    pub version: Option<String>,
    pub cipher_strength: Option<u32>,
    pub status_text: Option<String>,
    pub desktop_width: Option<u32>,
    pub desktop_height: Option<u32>,
    pub color_depth: Option<u32>,
}

pub fn validate_start(config: &RdpSessionConfig, rect: NativeRdpRect) -> Result<(), RdpError> {
    if config.backend != RdpBackend::Windows {
        return Err(RdpError::new(
            RdpErrorKind::Unsupported,
            "The ActiveX host requires the Windows backend",
        ));
    }
    config.backend.validate_config(config)?;
    rect.validate()
}

#[cfg(test)]
mod tests;
