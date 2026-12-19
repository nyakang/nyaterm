pub(crate) mod external;
pub(crate) mod mstsc;

#[cfg(target_os = "linux")]
pub(crate) mod linux;

#[cfg(all(target_os = "macos", not(test)))]
pub(crate) mod macos;

#[cfg(windows)]
pub(crate) mod windows;

#[cfg(windows)]
pub(crate) mod windows_acl;

/// Whether this build can register NyaTerm for the current user's login.
pub(crate) const fn launch_at_login_supported() -> bool {
    cfg!(windows)
}

/// Register or unregister the current executable for the current user's login.
/// The operation is deliberately kept behind the platform boundary so settings
/// state never needs to know about registry details.
pub(crate) fn set_launch_at_login(enabled: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        return windows::set_launch_at_login(enabled).map_err(|error| error.to_string());
    }

    #[cfg(not(windows))]
    {
        let _ = enabled;
        Err("launch at login is only available on Windows".to_string())
    }
}

/// A process-wide system sleep transition. Session recovery only needs to
/// distinguish a machine that stopped and started again from one that kept
/// running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SystemPowerEvent {
    Suspended,
    Resumed,
}

#[cfg(windows)]
pub(crate) type SystemPowerObserver = windows::SystemPowerObserver;
#[cfg(all(target_os = "macos", not(test)))]
pub(crate) type SystemPowerObserver = macos::SystemPowerObserver;
#[cfg(target_os = "linux")]
pub(crate) type SystemPowerObserver = linux::SystemPowerObserver;
#[cfg(not(any(windows, all(target_os = "macos", not(test)), target_os = "linux")))]
pub(crate) struct SystemPowerObserver;

/// Subscribe to suspend/resume notifications. The observer must be retained for
/// as long as events are wanted; dropping it unregisters.
#[cfg(windows)]
pub(crate) fn observe_system_power() -> Option<(
    SystemPowerObserver,
    futures::channel::mpsc::UnboundedReceiver<SystemPowerEvent>,
)> {
    windows::observe_system_power()
}

#[cfg(all(target_os = "macos", not(test)))]
pub(crate) fn observe_system_power() -> Option<(
    SystemPowerObserver,
    futures::channel::mpsc::UnboundedReceiver<SystemPowerEvent>,
)> {
    macos::observe_system_power()
}

#[cfg(target_os = "linux")]
pub(crate) fn observe_system_power() -> Option<(
    SystemPowerObserver,
    futures::channel::mpsc::UnboundedReceiver<SystemPowerEvent>,
)> {
    linux::observe_system_power()
}

#[cfg(not(any(windows, all(target_os = "macos", not(test)), target_os = "linux")))]
pub(crate) fn observe_system_power() -> Option<(
    SystemPowerObserver,
    futures::channel::mpsc::UnboundedReceiver<SystemPowerEvent>,
)> {
    None
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct WindowMaterialCapabilities {
    pub transparent: bool,
    pub blurred: bool,
}

/// Local client session information, never a property of the remote server.
pub(crate) fn is_remote_session() -> Option<bool> {
    #[cfg(windows)]
    unsafe {
        Some(
            windows_sys::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                windows_sys::Win32::UI::WindowsAndMessaging::SM_REMOTESESSION,
            ) != 0,
        )
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum RendererKind {
    Hardware,
    Software,
    #[default]
    Unknown,
}

impl RendererKind {
    pub(crate) fn from_specs(specs: Option<&gpui::GpuSpecs>) -> Self {
        match specs {
            Some(specs) if specs.is_software_emulated => Self::Software,
            Some(specs) if !specs.device_name.trim().is_empty() => Self::Hardware,
            _ => Self::Unknown,
        }
    }
}

/// Windows reports WARP through the Basic Render Driver without always setting
/// the DXGI software-adapter flag, so the adapter name is part of the check.
pub(crate) fn is_software_renderer(specs: Option<&gpui::GpuSpecs>) -> bool {
    specs.is_some_and(|specs| {
        specs.is_software_emulated
            || specs
                .device_name
                .trim()
                .eq_ignore_ascii_case("Microsoft Basic Render Driver")
    })
}

/// Probe once outside rendering. GPUI exposes no result for applying a material,
/// so these describe known support, not confirmation of the visible effect.
pub(crate) fn window_material_capabilities() -> WindowMaterialCapabilities {
    static CAPABILITIES: std::sync::OnceLock<WindowMaterialCapabilities> =
        std::sync::OnceLock::new();
    *CAPABILITIES.get_or_init(|| {
        #[cfg(windows)]
        {
            windows::window_material_capabilities()
        }
        #[cfg(target_os = "macos")]
        {
            WindowMaterialCapabilities {
                transparent: true,
                blurred: true,
            }
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            WindowMaterialCapabilities {
                transparent: false,
                blurred: false,
            }
        }
    })
}

/// Allow native menus to follow the system theme before creating UI windows.
pub fn init_native_menu_theme() {
    #[cfg(windows)]
    windows::enable_native_menu_dark_mode();
}

/// Installs the process-level system shutdown query used by the Windows
/// shutdown blocker. Other platforms retain their native default behavior.
pub(crate) fn init_system_shutdown(cx: &gpui::App) {
    #[cfg(windows)]
    windows::init_system_shutdown(cx);
}

/// Updates the process-level Windows shutdown blocker and its native reason.
pub(crate) fn set_system_shutdown_blocked(cx: &gpui::App, blocked: bool) {
    #[cfg(windows)]
    windows::set_system_shutdown_blocked(cx, blocked);
}

pub(crate) fn system_shutdown_ending() -> bool {
    #[cfg(windows)]
    {
        return windows::system_shutdown_ending();
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::{RendererKind, is_software_renderer};

    #[test]
    fn renderer_kind_uses_device_flags_and_preserves_unknown() {
        assert_eq!(RendererKind::from_specs(None), RendererKind::Unknown);
        let mut specs = gpui::GpuSpecs::default();
        assert_eq!(
            RendererKind::from_specs(Some(&specs)),
            RendererKind::Unknown
        );
        specs.device_name = "Microsoft Basic Render Driver".into();
        assert_eq!(
            RendererKind::from_specs(Some(&specs)),
            RendererKind::Hardware
        );
        specs.is_software_emulated = true;
        specs.device_name = "arbitrary device name".into();
        assert_eq!(
            RendererKind::from_specs(Some(&specs)),
            RendererKind::Software
        );
    }

    #[test]
    fn basic_render_driver_counts_as_software_even_without_the_flag() {
        let mut specs = gpui::GpuSpecs {
            device_name: "Microsoft Basic Render Driver".into(),
            ..Default::default()
        };
        assert!(is_software_renderer(Some(&specs)));

        specs.device_name = "AMD Radeon RX 580 Series".into();
        assert!(!is_software_renderer(Some(&specs)));
        specs.is_software_emulated = true;
        assert!(is_software_renderer(Some(&specs)));
    }
}
