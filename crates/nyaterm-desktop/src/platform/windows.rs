use std::ffi::c_void;
use std::path::Path;
use std::sync::Once;

use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows_sys::Win32::System::Power::{
    DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, HPOWERNOTIFY, PowerRegisterSuspendResumeNotification,
    PowerUnregisterSuspendResumeNotification,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WOW64_64KEY, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ,
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DEVICE_NOTIFY_CALLBACK, FLASHW_ALL, FLASHW_STOP, FLASHW_TIMERNOFG, FLASHWINFO,
    FLASHWINFO_FLAGS, FlashWindowEx, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND,
};
use windows_sys::core::{s, w};

use super::SystemPowerEvent;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

struct RegistryKey(HKEY);

impl Drop for RegistryKey {
    fn drop(&mut self) {
        // SAFETY: the handle is returned by a successful registry open/create
        // call and is closed exactly once here.
        unsafe { RegCloseKey(self.0) };
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

fn autostart_value_name() -> String {
    format!(
        "{}.autostart",
        nyaterm_core::app_identity::AppFlavor::current().application_identifier()
    )
}

fn open_run_key(create: bool) -> std::io::Result<Option<RegistryKey>> {
    let mut key = std::ptr::null_mut();
    let access = KEY_READ | KEY_WRITE | KEY_WOW64_64KEY;
    let status = if create {
        // SAFETY: all pointers reference nul-terminated buffers or valid output
        // storage for the duration of the call.
        unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                wide(RUN_KEY).as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                access,
                std::ptr::null(),
                &mut key,
                std::ptr::null_mut(),
            )
        }
    } else {
        // SAFETY: all pointers reference nul-terminated buffers or valid output
        // storage for the duration of the call.
        unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                wide(RUN_KEY).as_ptr(),
                0,
                access,
                &mut key,
            )
        }
    };

    if status == windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND && !create {
        return Ok(None);
    }
    if status != windows_sys::Win32::Foundation::ERROR_SUCCESS {
        return Err(std::io::Error::from_raw_os_error(status as i32));
    }
    Ok(Some(RegistryKey(key)))
}

fn startup_command(executable: &Path) -> String {
    // Windows executable paths cannot contain a double quote, so quoting the
    // complete path is sufficient for the Run key command line.
    format!("\"{}\"", executable.display())
}

fn set_launch_at_login_for(executable: &Path, enabled: bool) -> std::io::Result<()> {
    let value_name = wide(&autostart_value_name());
    if enabled {
        let Some(key) = open_run_key(true)? else {
            return Err(std::io::Error::other("could not open Windows startup key"));
        };
        let value = wide(&startup_command(executable));
        // SAFETY: the registry key and UTF-16 buffers remain valid for the call.
        let status = unsafe {
            RegSetValueExW(
                key.0,
                value_name.as_ptr(),
                0,
                REG_SZ,
                value.as_ptr().cast(),
                (value.len() * std::mem::size_of::<u16>()) as u32,
            )
        };
        if status != windows_sys::Win32::Foundation::ERROR_SUCCESS {
            return Err(std::io::Error::from_raw_os_error(status as i32));
        }
        return Ok(());
    }

    let Some(key) = open_run_key(false)? else {
        return Ok(());
    };
    // SAFETY: the registry key and UTF-16 value name remain valid for the call.
    let status = unsafe { RegDeleteValueW(key.0, value_name.as_ptr()) };
    if status != windows_sys::Win32::Foundation::ERROR_SUCCESS
        && status != windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND
    {
        return Err(std::io::Error::from_raw_os_error(status as i32));
    }
    Ok(())
}

pub(crate) fn set_launch_at_login(enabled: bool) -> std::io::Result<()> {
    let executable = std::env::current_exe()?;
    set_launch_at_login_for(&executable, enabled)
}

#[cfg(test)]
mod autostart_tests {
    use super::{autostart_value_name, startup_command};
    use std::path::Path;

    #[test]
    fn startup_command_quotes_paths_with_spaces() {
        assert_eq!(
            startup_command(Path::new(r"C:\Program Files\NyaTerm\nyaterm.exe")),
            r#""C:\Program Files\NyaTerm\nyaterm.exe""#
        );
    }

    #[test]
    fn autostart_value_name_is_scoped_to_this_application_flavor() {
        assert!(autostart_value_name().ends_with(".autostart"));
        assert!(autostart_value_name().starts_with("com.kang.nyaterm"));
    }
}

static NATIVE_MENU_THEME_INIT: Once = Once::new();
// The hidden HWND and these callbacks all belong to the UI thread. Win32
// messages can arrive with App borrowed, so read only the published snapshot.
#[derive(Default)]
struct ShutdownStatus {
    blocked: std::cell::Cell<bool>,
    ending: std::cell::Cell<bool>,
}

struct WindowsShutdown(std::rc::Rc<ShutdownStatus>);
impl gpui::Global for WindowsShutdown {}

impl ShutdownStatus {
    fn allow(&self, kind: gpui::WindowsShutdownKind) -> bool {
        kind != gpui::WindowsShutdownKind::ShutdownOrRestart
            || !self.blocked.get()
            || self.ending.get()
    }
}

#[cfg(test)]
mod shutdown_status_tests {
    use super::ShutdownStatus;
    use gpui::WindowsShutdownKind;

    #[test]
    fn only_shutdown_and_restart_are_vetoable() {
        let status = ShutdownStatus::default();
        status.blocked.set(true);
        assert!(!status.allow(WindowsShutdownKind::ShutdownOrRestart));
        assert!(status.allow(WindowsShutdownKind::Logoff));
        assert!(status.allow(WindowsShutdownKind::CloseApp));
        assert!(status.allow(WindowsShutdownKind::Critical));
    }

    #[test]
    fn cancellation_preserves_the_published_activity_snapshot() {
        let status = ShutdownStatus::default();
        status.blocked.set(true);
        status.ending.set(false);
        assert!(!status.allow(WindowsShutdownKind::ShutdownOrRestart));
        status.ending.set(true);
        assert!(status.allow(WindowsShutdownKind::ShutdownOrRestart));
        status.blocked.set(false);
        status.ending.set(false);
        assert!(status.allow(WindowsShutdownKind::ShutdownOrRestart));
    }
}

pub(crate) fn init_system_shutdown(cx: &mut gpui::App) {
    let status = std::rc::Rc::new(ShutdownStatus::default());
    cx.set_global(WindowsShutdown(status.clone()));
    let query = status.clone();
    cx.on_windows_shutdown_query(move |kind| query.allow(kind));
    cx.on_system_shutdown_end(move |ending| status.ending.set(ending));
}

pub(crate) fn set_system_shutdown_blocked(cx: &gpui::App, blocked: bool) {
    if let Some(status) = cx.try_global::<WindowsShutdown>()
        && status.0.blocked.replace(blocked) != blocked
    {
        cx.set_system_shutdown_reason(blocked.then_some("NyaTerm has active sessions"));
    }
}

pub(crate) fn system_shutdown_ending(cx: &gpui::App) -> bool {
    cx.try_global::<WindowsShutdown>()
        .is_some_and(|status| status.0.ending.get())
}

pub(crate) fn request_continuous_window_attention(window: &impl HasWindowHandle) -> Option<isize> {
    let hwnd = win32_hwnd(window)?;
    flash_window(hwnd, FLASHW_ALL | FLASHW_TIMERNOFG);
    Some(hwnd)
}

pub(crate) fn cancel_window_attention(hwnd: isize) {
    flash_window(hwnd, FLASHW_STOP);
}

fn win32_hwnd(window: &impl HasWindowHandle) -> Option<isize> {
    let handle = window.window_handle().ok()?;
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return None;
    };
    Some(handle.hwnd.get())
}

fn flash_window(hwnd: isize, flags: FLASHWINFO_FLAGS) {
    let info = FLASHWINFO {
        cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
        hwnd: hwnd as _,
        dwFlags: flags,
        uCount: 0,
        dwTimeout: 0,
    };
    // SAFETY: the HWND is obtained from GPUI's live raw window handle when
    // flashing starts. If shutdown races window destruction, FlashWindowEx is
    // still safe to call with the stale handle; it simply cannot flash it.
    unsafe {
        FlashWindowEx(&info);
    }
}

struct PowerContext {
    sender: UnboundedSender<SystemPowerEvent>,
}

/// Owns a `powrprof` suspend/resume registration for the process lifetime.
pub(crate) struct SystemPowerObserver {
    // The callback parameters must remain addressable: the system reads the
    // context from its own thread later, not while registration is running.
    _parameters: Box<DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS>,
    _context: *mut PowerContext,
    registration: HPOWERNOTIFY,
}

unsafe extern "system" fn power_callback(
    context: *const c_void,
    event_type: u32,
    _setting: *const c_void,
) -> u32 {
    // SAFETY: the context always points at the PowerContext the observer owns.
    let Some(context) = (unsafe { context.cast::<PowerContext>().as_ref() }) else {
        return 0;
    };
    let event = match event_type {
        PBT_APMSUSPEND => Some(SystemPowerEvent::Suspended),
        PBT_APMRESUMESUSPEND | PBT_APMRESUMEAUTOMATIC => Some(SystemPowerEvent::Resumed),
        _ => None,
    };
    if let Some(event) = event {
        let _ = context.sender.unbounded_send(event);
    }
    0
}

pub(crate) fn observe_system_power()
-> Option<(SystemPowerObserver, UnboundedReceiver<SystemPowerEvent>)> {
    let (sender, receiver) = unbounded();
    let mut parameters = Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
        Callback: Some(power_callback),
        Context: std::ptr::null_mut(),
    });
    let context = Box::into_raw(Box::new(PowerContext { sender }));
    parameters.Context = context.cast();
    let mut registration: *mut c_void = std::ptr::null_mut();
    // SAFETY: the parameters box and context outlive the registration; the
    // callback only reads its own channel sender.
    let status = unsafe {
        PowerRegisterSuspendResumeNotification(
            DEVICE_NOTIFY_CALLBACK,
            &*parameters as *const _ as HANDLE,
            &mut registration,
        )
    };
    if status != 0 || registration.is_null() {
        // Nothing is registered, so no system thread can observe this context.
        unsafe { drop(Box::from_raw(context)) };
        return None;
    }
    Some((
        SystemPowerObserver {
            _parameters: parameters,
            _context: context,
            registration: registration as HPOWERNOTIFY,
        },
        receiver,
    ))
}

impl Drop for SystemPowerObserver {
    fn drop(&mut self) {
        // SAFETY: this is the handle returned by the matching registration.
        unsafe { PowerUnregisterSuspendResumeNotification(self.registration) };
        // A system thread may still be unwinding from power_callback after
        // unregistration returns, so the context is deliberately leaked rather
        // than freed underneath it.
    }
}

pub(super) fn window_material_capabilities() -> super::WindowMaterialCapabilities {
    let composition_disabled = std::env::var("GPUI_DISABLE_DIRECT_COMPOSITION")
        .is_ok_and(|value| value == "true" || value == "1");
    let build = windows_version()
        .and_then(|version| (version.dwMajorVersion >= 10).then_some(version.dwBuildNumber));
    // This matches GPUI's dynamically loaded entry point; application code never
    // calls it or duplicates the backend's native material implementation.
    let accent_api_available = unsafe {
        let module = GetModuleHandleW(w!("user32.dll"));
        !module.is_null() && GetProcAddress(module, s!("SetWindowCompositionAttribute")).is_some()
    };
    let supported = window_material_supported(build, composition_disabled, accent_api_available);
    super::WindowMaterialCapabilities {
        transparent: supported,
        blurred: supported,
    }
}

fn window_material_supported(
    build: Option<u32>,
    composition_disabled: bool,
    accent_api_available: bool,
) -> bool {
    build.is_some_and(|build| build >= 17763) && !composition_disabled && accent_api_available
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DarkMenuApi {
    Legacy,
    PreferredAppMode,
}

impl DarkMenuApi {
    fn for_version(major: u32, minor: u32, build: u32) -> Option<Self> {
        if major != 10 || minor != 0 || build < 17763 {
            None
        } else if build < 18362 {
            Some(Self::Legacy)
        } else {
            Some(Self::PreferredAppMode)
        }
    }
}

fn windows_version() -> Option<OSVERSIONINFOW> {
    // RtlGetVersion reports the actual OS version without depending on the
    // executable's supportedOS manifest, which GetVersionEx would require.
    type RtlGetVersion = unsafe extern "system" fn(*mut OSVERSIONINFOW) -> i32;
    let mut version = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: ntdll is loaded for the lifetime of every Windows process. Its
    // documented export takes this sized OSVERSIONINFOW structure and returns NTSTATUS.
    unsafe {
        let module = GetModuleHandleW(w!("ntdll.dll"));
        if module.is_null() {
            return None;
        }
        let procedure = GetProcAddress(module, s!("RtlGetVersion"))?;
        let get_version: RtlGetVersion = std::mem::transmute(procedure);
        (get_version(&mut version) >= 0).then_some(version)
    }
}

pub(super) fn enable_native_menu_dark_mode() {
    NATIVE_MENU_THEME_INIT.call_once(|| {
        let Some(version) = windows_version() else {
            return;
        };
        let Some(api) = DarkMenuApi::for_version(
            version.dwMajorVersion,
            version.dwMinorVersion,
            version.dwBuildNumber,
        ) else {
            return;
        };

        // These uxtheme exports are undocumented. Match Tao's build guards:
        // ordinal 135 changed ABI in Windows 10 1903, so never call it before
        // selecting the signature for the actual OS version.
        // SAFETY: the DLL comes only from System32; every export is checked
        // before use and called with the signature for the supported build.
        unsafe {
            let module = LoadLibraryExW(
                w!("uxtheme.dll"),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if module.is_null() {
                return;
            }
            // Keep this module reference for the process lifetime: unloading
            // uxtheme here could discard the process-wide menu theme policy.
            let Some(procedure) = GetProcAddress(module, 135_usize as *const u8) else {
                return;
            };
            match api {
                DarkMenuApi::Legacy => {
                    type AllowDarkModeForApp = unsafe extern "system" fn(bool) -> bool;
                    let allow_dark: AllowDarkModeForApp = std::mem::transmute(procedure);
                    allow_dark(true);
                }
                DarkMenuApi::PreferredAppMode => {
                    // PreferredAppMode::AllowDark permits system-controlled
                    // dark menus; ForceDark would override the user's theme.
                    type SetPreferredAppMode = unsafe extern "system" fn(i32) -> i32;
                    let set_mode: SetPreferredAppMode = std::mem::transmute(procedure);
                    set_mode(1);
                }
            }
            if let Some(procedure) = GetProcAddress(module, 104_usize as *const u8) {
                type RefreshImmersiveColorPolicyState = unsafe extern "system" fn();
                let refresh: RefreshImmersiveColorPolicyState = std::mem::transmute(procedure);
                refresh();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows_sys::core::w;

    use super::{DarkMenuApi, enable_native_menu_dark_mode, windows_version};

    #[test]
    fn native_window_material_requires_supported_build_composition_and_accent_api() {
        for (build, disabled, api, expected) in [
            (None, false, true, false),
            (Some(17762), false, true, false),
            (Some(17763), false, true, true),
            (Some(19045), false, true, true),
            (Some(22621), false, true, true),
            (Some(22621), true, true, false),
            (Some(22621), false, false, false),
        ] {
            assert_eq!(
                super::window_material_supported(build, disabled, api),
                expected
            );
        }
    }

    #[test]
    fn native_menu_api_uses_actual_windows_build_to_select_ordinal_135_abi() {
        for (major, minor, build, expected) in [
            (6, 3, 9600, None),
            (10, 0, 17134, None),
            (10, 0, 17762, None),
            (10, 0, 17763, Some(DarkMenuApi::Legacy)),
            (10, 0, 18361, Some(DarkMenuApi::Legacy)),
            (10, 0, 18362, Some(DarkMenuApi::PreferredAppMode)),
            (10, 0, 19045, Some(DarkMenuApi::PreferredAppMode)),
            (10, 0, 26100, Some(DarkMenuApi::PreferredAppMode)),
            (11, 0, 26100, None),
        ] {
            assert_eq!(DarkMenuApi::for_version(major, minor, build), expected);
        }
    }

    #[test]
    fn native_menu_initialization_enables_process_dark_mode_and_is_idempotent() {
        let version = windows_version().expect("actual Windows version");
        if DarkMenuApi::for_version(
            version.dwMajorVersion,
            version.dwMinorVersion,
            version.dwBuildNumber,
        )
        .is_none()
        {
            // Unsupported systems intentionally retain the native light menu.
            enable_native_menu_dark_mode();
            return;
        }
        enable_native_menu_dark_mode();
        enable_native_menu_dark_mode();
        // SAFETY: initialization keeps uxtheme loaded. Ordinal 137 is
        // IsDarkModeAllowedForApp on the supported Windows builds above.
        unsafe {
            let module = GetModuleHandleW(w!("uxtheme.dll"));
            assert!(!module.is_null());
            let procedure =
                GetProcAddress(module, 137_usize as *const u8).expect("IsDarkModeAllowedForApp");
            let is_allowed: unsafe extern "system" fn() -> bool = std::mem::transmute(procedure);
            assert!(
                is_allowed(),
                "native menus must be allowed to follow the system dark theme"
            );
        }
    }
}
