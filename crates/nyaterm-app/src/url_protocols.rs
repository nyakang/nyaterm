//! MSI registration and repair of this installation's legacy user associations.
//! Protocol cleanup checks the current handler before removing it.
mod command;

use std::path::Path;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY, KEY_WRITE,
    REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW,
    RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW, RegSetValueExW,
};

use command::{command, icon, owns_command};

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}
struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0);
        }
    }
}
fn create(root: HKEY, path: &str) -> std::io::Result<Key> {
    let mut key = std::ptr::null_mut();
    let status = unsafe {
        RegCreateKeyExW(
            root,
            wide(path).as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_READ | KEY_WRITE | KEY_WOW64_64KEY,
            std::ptr::null(),
            &mut key,
            std::ptr::null_mut(),
        )
    };
    if status != ERROR_SUCCESS {
        return Err(std::io::Error::from_raw_os_error(status as i32));
    }
    Ok(Key(key))
}
fn set(root: HKEY, path: &str, name: &str, value: &str) -> std::io::Result<()> {
    let key = create(root, path)?;
    let value = wide(value);
    let status = unsafe {
        RegSetValueExW(
            key.0,
            wide(name).as_ptr(),
            0,
            REG_SZ,
            value.as_ptr().cast(),
            (value.len() * 2) as u32,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(std::io::Error::from_raw_os_error(status as i32));
    }
    Ok(())
}
fn get(root: HKEY, path: &str) -> std::io::Result<Option<String>> {
    get_named(root, path, "")
}
fn get_named(root: HKEY, path: &str, name: &str) -> std::io::Result<Option<String>> {
    let mut bytes = 0;
    let status = unsafe {
        RegGetValueW(
            root,
            wide(path).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut bytes,
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if status != ERROR_SUCCESS {
        return Err(std::io::Error::from_raw_os_error(status as i32));
    }
    let mut value = vec![0u16; bytes as usize / 2 + 1];
    let status = unsafe {
        RegGetValueW(
            root,
            wide(path).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            value.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(std::io::Error::from_raw_os_error(status as i32));
    }
    let length = value
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(value.len());
    Ok(Some(String::from_utf16_lossy(&value[..length])))
}
fn register(root: HKEY, scheme: &str, executable: &Path) -> std::io::Result<()> {
    set(root, scheme, "", "URL:NyaTerm Protocol")?;
    set(root, scheme, "URL Protocol", "")?;
    set(
        root,
        &format!("{scheme}\\DefaultIcon"),
        "",
        &icon(executable),
    )?;
    set(
        root,
        &format!("{scheme}\\shell\\open\\command"),
        "",
        &command(executable),
    )
}
fn unregister(root: HKEY, scheme: &str, executable: &Path) -> std::io::Result<()> {
    if !get(root, &format!("{scheme}\\shell\\open\\command"))?
        .is_some_and(|value| owns_command(&value, executable))
    {
        return Ok(());
    }
    let status = unsafe { RegDeleteTreeW(root, wide(scheme).as_ptr()) };
    if status != ERROR_SUCCESS && status != ERROR_FILE_NOT_FOUND {
        return Err(std::io::Error::from_raw_os_error(status as i32));
    }
    Ok(())
}

fn schemes() -> &'static [&'static str] {
    if nyaterm_core::app_identity::AppFlavor::current()
        == nyaterm_core::app_identity::AppFlavor::Stable
    {
        &["nyaterm", "ssh", "mosh", "et", "telnet"]
    } else {
        &["nyaterm-preview"]
    }
}

fn repair_owned_command(root: HKEY, scheme: &str, executable: &Path) -> std::io::Result<bool> {
    let path = format!("{scheme}\\shell\\open\\command");
    let expected = command(executable);
    let Some(existing) = get(root, &path)? else {
        return Ok(false);
    };
    if existing == expected || !owns_command(&existing, executable) {
        return Ok(false);
    }
    set(root, &path, "", &expected)?;
    Ok(true)
}

/// Run before GPUI starts, including after an in-place app update. Only repair
/// existing user handlers owned by this executable; never claim missing schemes
/// or create per-user overrides for machine-wide/other-installation handlers.
pub(crate) fn repair_user_protocols() -> std::io::Result<()> {
    let executable = std::env::current_exe()?;
    for scheme in schemes() {
        if repair_owned_command(
            HKEY_CURRENT_USER,
            &format!("Software\\Classes\\{scheme}"),
            &executable,
        )? {
            notify_associations_changed();
            tracing::info!(scheme, "Repaired legacy URL protocol executable path");
        }
    }
    Ok(())
}

fn notify_associations_changed() {
    unsafe {
        windows_sys::Win32::UI::Shell::SHChangeNotify(
            windows_sys::Win32::UI::Shell::SHCNE_ASSOCCHANGED as i32,
            windows_sys::Win32::UI::Shell::SHCNF_IDLIST,
            std::ptr::null(),
            std::ptr::null(),
        );
    }
}

pub(crate) fn run_if_requested() -> Option<anyhow::Result<()>> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    if args.len() != 1 {
        return None;
    }
    let install = if args[0] == "--register-url-protocols" {
        true
    } else if args[0] == "--unregister-url-protocols" {
        false
    } else {
        return None;
    };
    Some((|| {
        let executable = std::env::current_exe()?;
        let root = create(HKEY_LOCAL_MACHINE, r"Software\Classes")?;
        let schemes = schemes();
        for scheme in schemes {
            if install {
                register(root.0, scheme, &executable)?;
            } else {
                unregister(root.0, scheme, &executable)?;
            }
        }
        let document = if schemes[0] == "nyaterm" {
            "NyaTerm.SpiceConnection"
        } else {
            "NyaTerm.Preview.SpiceConnection"
        };
        if install {
            register_document(root.0, document, &executable)?;
        } else {
            unregister_document(root.0, document, &executable)?;
        }
        notify_associations_changed();
        Ok(())
    })())
}

fn register_document(root: HKEY, document: &str, executable: &Path) -> std::io::Result<()> {
    set(root, document, "", "SPICE connection")?;
    set(
        root,
        &format!("{document}\\DefaultIcon"),
        "",
        &icon(executable),
    )?;
    set(
        root,
        &format!("{document}\\shell\\open\\command"),
        "",
        &command(executable),
    )?;
    // Advertise an alternative without changing .vv's default or UserChoice.
    set(root, r".vv\OpenWithProgids", document, "")
}

fn unregister_document(root: HKEY, document: &str, executable: &Path) -> std::io::Result<()> {
    if !get(root, &format!("{document}\\shell\\open\\command"))?
        .is_some_and(|value| owns_command(&value, executable))
    {
        return Ok(());
    }
    let status = unsafe {
        RegDeleteKeyValueW(
            root,
            wide(r".vv\OpenWithProgids").as_ptr(),
            wide(document).as_ptr(),
        )
    };
    if status != ERROR_SUCCESS && status != ERROR_FILE_NOT_FOUND {
        return Err(std::io::Error::from_raw_os_error(status as i32));
    }
    unregister(root, document, executable)
}

#[cfg(test)]
mod tests {
    use super::{
        command, create, get, get_named, register, register_document, repair_owned_command, set,
        unregister, unregister_document,
    };
    use std::path::Path;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};

    #[test]
    fn startup_repairs_only_existing_handlers_for_this_installation() {
        let path = format!("Software\\NyaTermProtocolTests\\{}", uuid::Uuid::new_v4());
        {
            let root = create(HKEY_CURRENT_USER, &path).unwrap();
            let executable = Path::new(r"C:\NyaTerm\NyaTerm.exe");
            assert!(!repair_owned_command(root.0, "telnet", executable).unwrap());
            assert!(get(root.0, r"telnet\shell\open\command").unwrap().is_none());
            for value in [
                r#""C:\Other\NyaTerm.exe" "%1""#,
                r#""\\?\C:\NyaTerm\NyaTerm.exe" "%1" --local"#,
            ] {
                set(root.0, r"telnet\shell\open\command", "", value).unwrap();
                assert!(!repair_owned_command(root.0, "telnet", executable).unwrap());
                assert_eq!(
                    get(root.0, r"telnet\shell\open\command")
                        .unwrap()
                        .as_deref(),
                    Some(value)
                );
            }
            set(
                root.0,
                r"telnet\shell\open\command",
                "",
                r#""\\?\C:\NyaTerm\NyaTerm.exe" "%1""#,
            )
            .unwrap();
            assert!(repair_owned_command(root.0, "telnet", executable).unwrap());
            assert_eq!(
                get(root.0, r"telnet\shell\open\command").unwrap(),
                Some(command(executable))
            );
            assert!(!repair_owned_command(root.0, "telnet", executable).unwrap());
        }
        unsafe {
            RegDeleteTreeW(HKEY_CURRENT_USER, super::wide(&path).as_ptr());
        }
    }

    #[test]
    fn registration_repairs_verbatim_paths_and_cleanup_accepts_legacy_commands() {
        let path = format!("Software\\NyaTermProtocolTests\\{}", uuid::Uuid::new_v4());
        {
            let root = create(HKEY_CURRENT_USER, &path).unwrap();
            let executable = Path::new(r"\\?\C:\Program Files\NyaTerm\NyaTerm.exe");
            let normal = Path::new(r"C:\Program Files\NyaTerm\NyaTerm.exe");
            let legacy = format!("\"{}\" \"%1\"", executable.display());
            set(root.0, r"telnet\shell\open\command", "", &legacy).unwrap();
            register(root.0, "telnet", executable).unwrap();
            assert_eq!(
                get(root.0, r"telnet\shell\open\command").unwrap(),
                Some(command(normal)),
            );
            assert_eq!(
                get(root.0, r"telnet\DefaultIcon").unwrap().as_deref(),
                Some(r#""C:\Program Files\NyaTerm\NyaTerm.exe",0"#),
            );
            set(root.0, r"telnet\shell\open\command", "", &legacy).unwrap();
            unregister(root.0, "telnet", normal).unwrap();
            assert!(get(root.0, r"telnet\shell\open\command").unwrap().is_none());

            let document = "NyaTerm.SpiceConnection";
            register_document(root.0, document, executable).unwrap();
            set(
                root.0,
                &format!("{document}\\shell\\open\\command"),
                "",
                &legacy,
            )
            .unwrap();
            unregister_document(root.0, document, normal).unwrap();
            assert!(
                get_named(root.0, r".vv\OpenWithProgids", document)
                    .unwrap()
                    .is_none()
            );
            assert!(
                get(root.0, &format!("{document}\\shell\\open\\command"))
                    .unwrap()
                    .is_none()
            );
        }
        unsafe {
            RegDeleteTreeW(HKEY_CURRENT_USER, super::wide(&path).as_ptr());
        }
    }

    #[test]
    fn uninstall_removes_only_handlers_still_owned_by_this_executable() {
        let path = format!("Software\\NyaTermProtocolTests\\{}", uuid::Uuid::new_v4());
        {
            let root = create(HKEY_CURRENT_USER, &path).unwrap();
            let executable = Path::new(r"C:\Program Files\NyaTerm\NyaTerm.exe");
            register(root.0, "ssh", executable).unwrap();
            assert_eq!(
                get(root.0, r"ssh\shell\open\command").unwrap().as_deref(),
                Some(command(executable).as_str())
            );
            set(root.0, r"ssh\shell\open\command", "", "another-handler").unwrap();
            unregister(root.0, "ssh", executable).unwrap();
            assert_eq!(
                get(root.0, r"ssh\shell\open\command").unwrap().as_deref(),
                Some("another-handler")
            );
            register(root.0, "telnet", executable).unwrap();
            unregister(root.0, "telnet", executable).unwrap();
            assert!(get(root.0, r"telnet\shell\open\command").unwrap().is_none());
        }
        unsafe {
            RegDeleteTreeW(HKEY_CURRENT_USER, super::wide(&path).as_ptr());
        }
    }

    #[test]
    fn document_registration_preserves_default_and_other_installations() {
        let path = format!("Software\\NyaTermDocumentTests\\{}", uuid::Uuid::new_v4());
        {
            let root = create(HKEY_CURRENT_USER, &path).unwrap();
            let executable = Path::new(r"C:\Program Files\NyaTerm\NyaTerm.exe");
            let stable = "NyaTerm.SpiceConnection";
            let preview = "NyaTerm.Preview.SpiceConnection";
            set(root.0, ".vv", "", "existing-viewer").unwrap();
            set(root.0, r".vv\OpenWithProgids", "existing-viewer", "").unwrap();
            register_document(root.0, stable, executable).unwrap();
            register_document(root.0, preview, executable).unwrap();
            assert_eq!(
                get(root.0, ".vv").unwrap().as_deref(),
                Some("existing-viewer")
            );
            assert_eq!(
                get_named(root.0, r".vv\OpenWithProgids", stable)
                    .unwrap()
                    .as_deref(),
                Some("")
            );
            set(
                root.0,
                &format!("{preview}\\shell\\open\\command"),
                "",
                "newer-installation",
            )
            .unwrap();
            unregister_document(root.0, preview, executable).unwrap();
            assert_eq!(
                get_named(root.0, r".vv\OpenWithProgids", preview)
                    .unwrap()
                    .as_deref(),
                Some("")
            );
            unregister_document(root.0, stable, executable).unwrap();
            assert!(
                get_named(root.0, r".vv\OpenWithProgids", stable)
                    .unwrap()
                    .is_none()
            );
            assert!(
                get(root.0, &format!("{stable}\\shell\\open\\command"))
                    .unwrap()
                    .is_none()
            );
            assert_eq!(
                get_named(root.0, r".vv\OpenWithProgids", "existing-viewer")
                    .unwrap()
                    .as_deref(),
                Some("")
            );
            assert_eq!(
                get(root.0, ".vv").unwrap().as_deref(),
                Some("existing-viewer")
            );
        }
        unsafe {
            RegDeleteTreeW(HKEY_CURRENT_USER, super::wide(&path).as_ptr());
        }
    }
}
