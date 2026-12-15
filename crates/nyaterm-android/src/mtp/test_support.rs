//! Unix integration fixture; never enabled by application builds.
use nyaterm_core::plugins::native::NativeLaunch;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::sync::Arc;

pub fn peer() -> NativeLaunch {
    let directory = Arc::new(tempfile::tempdir().unwrap());
    let executable = directory.path().join("mtp-peer");
    // A concurrent fork can inherit a freshly written script's writer until
    // exec, causing ETXTBSY. A per-peer link keeps __file__ and the client
    // registry key private without opening the executable for writing.
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/mtp/test_peer.py");
    symlink(script, &executable).unwrap();
    NativeLaunch {
        executable,
        root: directory.path().into(),
        lease: directory,
    }
}
