//! Whether this machine can host a WebView2 page at all.
//!
//! The alternative is finding out the hard way: the helper starts, environment
//! creation fails, and the tab shows a fatal error the user can do nothing
//! about. One registry read turns that into "open it in the system browser",
//! which is the only useful answer when the runtime is not installed.
//!
//! Windows 11 ships WebView2 with the system; Windows 10 does not, and a
//! machine that never installed Edge or Teams may genuinely lack it. Asking
//! before spawning is what lets `auto` degrade instead of failing.

/// Client id of the WebView2 Evergreen Runtime under EdgeUpdate.
///
/// Both the machine-wide and the per-user installer register under this id with
/// the product version in `pv`; an empty or missing `pv` means "registered but
/// not installed", which EdgeUpdate leaves behind after an uninstall.
const RUNTIME_CLIENT_ID: &str = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";

/// Whether a WebView2 runtime is installed for this machine or this user.
///
/// `false` on every platform that does not run WebView2: there is nothing to
/// detect there, and nothing to degrade from.
pub fn webview2_runtime_available() -> bool {
    #[cfg(windows)]
    {
        windows_runtime_available()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(windows)]
fn windows_runtime_available() -> bool {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

    // Two layouts, because a 32-bit process sees a redirected view of HKLM: the
    // machine-wide installer lives under WOW6432Node, and the per-user
    // installer (which Edge and Teams use) lives under HKCU without it.
    let machine = format!(
        "SOFTWARE\\WOW6432Node\\Microsoft\\EdgeUpdate\\Clients\\{RUNTIME_CLIENT_ID}"
    );
    let per_user = format!("SOFTWARE\\Microsoft\\EdgeUpdate\\Clients\\{RUNTIME_CLIENT_ID}");
    let installed = read_product_version(HKEY_LOCAL_MACHINE, &machine)
        .or_else(|| read_product_version(HKEY_LOCAL_MACHINE, &per_user))
        .or_else(|| read_product_version(HKEY_CURRENT_USER, &per_user));
    // A version of "0.0.0.0" is what an uninstall leaves behind: the key stays,
    // the runtime does not.
    installed.is_some_and(|version| {
        let version = version.trim();
        !version.is_empty() && version != "0.0.0.0"
    })
}

/// Reads the `pv` value of one EdgeUpdate client key.
#[cfg(windows)]
fn read_product_version(
    root: windows::Win32::System::Registry::HKEY,
    key: &str,
) -> Option<String> {
    use windows::core::{PCWSTR, w};
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{RRF_RT_REG_SZ, RegGetValueW};

    let key: Vec<u16> = key.encode_utf16().chain(std::iter::once(0)).collect();
    let mut buffer = [0u16; 128];
    let mut size = (buffer.len() * std::mem::size_of::<u16>()) as u32;
    let status = unsafe {
        RegGetValueW(
            root,
            PCWSTR(key.as_ptr()),
            w!("pv"),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let length = buffer
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..length]))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_answer_does_not_depend_on_the_runtime_being_installed() {
        // Both answers are legitimate depending on the machine, so the only
        // thing worth asserting is that asking never fails: a probe that could
        // panic would be worse than no probe at all.
        let _ = super::webview2_runtime_available();
    }

    #[cfg(windows)]
    #[test]
    fn a_key_that_does_not_exist_reads_as_missing() {
        use windows::Win32::System::Registry::HKEY_CURRENT_USER;
        assert!(
            super::read_product_version(
                HKEY_CURRENT_USER,
                "SOFTWARE\\NyaTerm\\NoSuchProductKey"
            )
            .is_none()
        );
    }
}
