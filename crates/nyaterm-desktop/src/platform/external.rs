//! Opening an address with whatever the desktop has registered for it.
//!
//! Browser connections in external mode go through here instead of a session:
//! the browser outlives this process, so nothing waits for it and nothing
//! tracks it. Every platform passes the URL as a single argument and never
//! through a shell, so an address can never turn into a command.

#[cfg(not(target_os = "windows"))]
use std::process::Command;

/// Hands a URL to the system default browser.
///
/// Returns an error only when the platform launcher itself could not run. A
/// launcher that runs and then finds no browser registered is indistinguishable
/// from one that started a browser without waiting, so this does not block the
/// caller to find out: the caller is the UI thread.
pub(crate) fn open_url(url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt as _;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let wide: Vec<u16> = std::ffi::OsStr::new(url)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let verb: Vec<u16> = "open\0".encode_utf16().collect();
        // The `open` verb goes through the shell's URL association, so the user's
        // own browser, proxy and policy settings all apply.
        let result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                wide.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if result as isize <= 32 {
            return Err(format!(
                "failed to open {url} with the system browser (ShellExecuteW={})",
                result as isize
            ));
        }
        return Ok(());
    }

    #[cfg(target_os = "macos")]
    {
        return spawn_launcher("open", &[], url);
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        match spawn_launcher("xdg-open", &[], url) {
            Ok(()) => Ok(()),
            Err(first) => {
                spawn_launcher("gio", &["open"], url).map_err(|second| format!("{first}; {second}"))
            }
        }
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos", unix)))]
    {
        let _ = url;
        Err("opening a URL is not supported on this platform".to_string())
    }
}

#[cfg(not(target_os = "windows"))]
fn spawn_launcher(program: &str, prefix: &[&str], url: &str) -> Result<(), String> {
    Command::new(program)
        .args(prefix)
        .arg(url)
        .spawn()
        .map(|_child| ())
        .map_err(|error| format!("failed to run {program}: {error}"))
}
