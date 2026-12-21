//! Update only existing launchers for this executable. Do not resolve links,
//! invoke their targets, or change the user's pinned set.
use nyaterm_core::app_identity::AppFlavor;
use std::{
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Storage::EnhancedStorage::PKEY_AppUserModel_ID,
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READWRITE,
        },
        UI::Shell::{
            FOLDERID_Programs, FOLDERID_UserPinned, IShellLinkW, IsUserAnAdmin, KF_FLAG_DEFAULT,
            PropertiesSystem::IPropertyStore, SHCNE_UPDATEITEM, SHCNF_PATHW, SHChangeNotify,
            SHGetKnownFolderPath, SLGP_RAWPATH, ShellLink,
        },
    },
    core::{GUID, HSTRING, Interface, Result},
};

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

fn folder(id: &GUID) -> Result<PathBuf> {
    unsafe {
        let raw = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)?;
        let path = OsString::from_wide(raw.as_wide());
        CoTaskMemFree(Some(raw.0.cast()));
        Ok(path.into())
    }
}

pub(super) fn refresh(resource: &Path) -> Result<()> {
    // The per-user links must not be loaded by an elevated shell extension host.
    if unsafe { IsUserAnAdmin() }.as_bool() {
        return Ok(());
    }
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    }
    let _apartment = Apartment;
    let exe = std::env::current_exe()?;
    let name = AppFlavor::current().display_name();
    let mut paths = Vec::new();
    if let Ok(programs) = folder(&FOLDERID_Programs) {
        paths.push(programs.join(format!("{name}.lnk")));
        paths.push(programs.join(name).join(format!("{name}.lnk")));
    }
    if let Ok(pins) = folder(&FOLDERID_UserPinned)
        && let Ok(entries) = std::fs::read_dir(pins.join("TaskBar"))
    {
        paths.extend(entries.flatten().map(|entry| entry.path()).filter(|p| {
            p.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"))
                && p.file_stem().is_some_and(|stem| {
                    stem.to_string_lossy()
                        .to_ascii_lowercase()
                        .starts_with("nyaterm")
                })
        }));
    }
    for path in paths {
        if path.symlink_metadata().is_ok_and(|m| m.is_file())
            && update(&path, &exe, resource).is_err()
        {
            tracing::warn!("could not refresh NyaTerm shortcut icon");
        }
    }
    Ok(())
}

fn read_path(buf: &[u16]) -> PathBuf {
    OsString::from_wide(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())]).into()
}

fn matches_path(path: &Path, expected: &Path) -> bool {
    path.as_os_str().eq_ignore_ascii_case(expected.as_os_str())
}

fn update(path: &Path, exe: &Path, resource: &Path) -> Result<()> {
    let file = HSTRING::from(path);
    // All shell interfaces remain on the creating STA and are released before CoUninitialize.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let persist: IPersistFile = link.cast()?;
        persist.Load(&file, STGM_READWRITE)?;
        let mut buf = vec![0u16; 32768];
        link.GetPath(&mut buf, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
        if !matches_path(&read_path(&buf), exe) {
            return Ok(());
        }
        buf.fill(0);
        link.GetArguments(&mut buf)?;
        if buf[0] != 0 {
            return Ok(());
        }
        let mut index = 0;
        buf.fill(0);
        link.GetIconLocation(&mut buf, &mut index)?;
        let old = read_path(&buf);
        let managed = old.parent() == resource.parent()
            && old
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("nyaterm-"));
        if index != 0
            || !(managed
                || old.as_os_str().is_empty()
                || matches_path(&old, exe)
                || matches_path(&old, &exe.with_file_name("icon.ico")))
        {
            return Ok(());
        }
        let properties: IPropertyStore = link.cast()?;
        let id = AppFlavor::current().application_identifier();
        let previous = properties.GetValue(&PKEY_AppUserModel_ID)?.to_string();
        if !previous.is_empty() && previous != id {
            return Ok(());
        }
        if matches_path(&old, resource) && previous == id {
            return Ok(());
        }
        link.SetIconLocation(&HSTRING::from(resource), 0)?;
        super::set_text(&properties, &PKEY_AppUserModel_ID, id)?;
        persist.Save(&file, true)?;
        SHChangeNotify(
            SHCNE_UPDATEITEM,
            SHCNF_PATHW,
            Some(file.as_ptr().cast()),
            None,
        );
    }
    Ok(())
}

#[test]
fn taskbar_icon_shortcut_refresh_preserves_arguments_custom_art_and_other_targets() -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    }
    let _apartment = Apartment;
    let dir = tempfile::tempdir()?;
    let exe = std::env::current_exe()?;
    let old = exe.with_file_name("icon.ico");
    let custom = dir.path().join("custom.ico");
    let resource = dir.path().join("nyaterm-test.ico");
    let other = exe.with_file_name("other.exe");
    for (i, (target, args, icon, expected)) in [
        (&exe, "", &old, &resource),
        (&exe, "--profile test", &old, &old),
        (&exe, "", &custom, &custom),
        (&other, "", &old, &old),
    ]
    .into_iter()
    .enumerate()
    {
        let path = dir.path().join(format!("NyaTerm {i}.lnk"));
        let file = HSTRING::from(path.as_path());
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&HSTRING::from(target.as_path()))?;
            link.SetArguments(&HSTRING::from(args))?;
            link.SetIconLocation(&HSTRING::from(icon.as_path()), 0)?;
            link.cast::<IPersistFile>()?.Save(&file, true)?;
        }
        update(&path, &exe, &resource)?;
        let saved = std::fs::read(&path)?;
        update(&path, &exe, &resource)?;
        assert_eq!(saved, std::fs::read(&path)?);
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.cast::<IPersistFile>()?.Load(&file, STGM_READWRITE)?;
            let mut buf = vec![0u16; 32768];
            let mut index = 0;
            link.GetIconLocation(&mut buf, &mut index)?;
            assert!(matches_path(&read_path(&buf), expected));
            if expected == &resource {
                let store: IPropertyStore = link.cast()?;
                assert_eq!(
                    store.GetValue(&PKEY_AppUserModel_ID)?.to_string(),
                    AppFlavor::current().application_identifier()
                );
            }
        }
    }
    Ok(())
}
