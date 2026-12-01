//! Unix integration fixture; never enabled by application builds.
use nyaterm_core::plugins::native::NativeLaunch;
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

pub fn peer() -> NativeLaunch {
    let directory = Arc::new(tempfile::tempdir().unwrap());
    let executable = directory.path().join("mtp-peer");
    std::fs::write(&executable, include_str!("test_peer.py")).unwrap();
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    NativeLaunch {
        executable,
        root: directory.path().into(),
        lease: directory,
    }
}
