//! Ephemeral profiles have instance identities and cross-process file leases.
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Once};

#[derive(Clone)]
pub struct Profile(Arc<Inner>);
struct Inner {
    path: PathBuf,
    lease: Mutex<Option<File>>,
    running: Mutex<()>,
}
impl Profile {
    /// Allocates an identity only; filesystem operations run in `prepare`.
    pub fn new() -> Self {
        let base = std::env::var_os("LOCALAPPDATA")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        Self(Arc::new(Inner {
            path: base
                .join("NyaTerm")
                .join("browser-v2")
                .join(uuid::Uuid::new_v4().to_string()),
            lease: Mutex::new(None),
            running: Mutex::new(()),
        }))
    }
    pub fn path(&self) -> &Path {
        &self.0.path
    }
    pub(super) fn runtime_guard(&self) -> std::sync::MutexGuard<'_, ()> {
        self.0.running.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub(super) fn prepare(&self) -> std::io::Result<()> {
        let mut lease = self.0.lease.lock().unwrap_or_else(|e| e.into_inner());
        if lease.is_some() {
            return Ok(());
        }
        let base = self.0.path.parent().expect("profile parent");
        std::fs::create_dir_all(base)?;
        // Only v2 profiles carry leases; never sweep legacy directories whose
        // ownership cannot be established (another application may use them).
        static SWEEP: Once = Once::new();
        SWEEP.call_once(|| sweep(base));
        let file = open_lease(&self.0.path)?;
        file.try_lock().map_err(std::io::Error::other)?;
        std::fs::create_dir_all(&self.0.path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&self.0.path, std::fs::Permissions::from_mode(0o700))?;
        }
        *lease = Some(file);
        Ok(())
    }
}
impl Default for Profile {
    fn default() -> Self {
        Self::new()
    }
}
fn open_lease(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path.with_extension("lock"))
}
fn sweep(base: &Path) {
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let Ok(lease) = open_lease(&entry.path()) else {
            continue;
        };
        if lease.try_lock().is_ok() {
            let _ = std::fs::remove_dir_all(entry.path());
            drop(lease);
            let _ = std::fs::remove_file(entry.path().with_extension("lock"));
        }
    }
}
impl Drop for Inner {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        crate::host_macos::release_profile(self.path.clone());
        let path = self.path.clone();
        let lease = self
            .lease
            .get_mut()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        // The last reference includes any retiring helper. Cleanup cannot race
        // its browser children, and never runs in a GPUI update callback.
        let _ = std::thread::Builder::new()
            .name("browser-profile-cleanup".into())
            .spawn(move || {
                let _ = std::fs::remove_dir_all(&path);
                drop(lease);
                let _ = std::fs::remove_file(path.with_extension("lock"));
            });
    }
}

#[cfg(test)]
mod tests {
    use crate::profile::{Profile, sweep};
    #[test]
    fn live_profiles_survive_sweep_and_instances_never_share_paths() {
        let a = Profile::new();
        let b = Profile::new();
        assert_ne!(a.path(), b.path());
        a.prepare().unwrap();
        std::fs::write(a.path().join("cookie"), "private").unwrap();
        sweep(a.path().parent().unwrap());
        assert!(a.path().join("cookie").exists());
    }
}
