//! Blocking runtime preflight, called only by a background job.
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    Ready,
    MissingRuntime,
    Incompatible,
}

/// Probe the actual helper and dynamic loader, without opening a page or profile.
/// No credentials or network configuration are passed to this process.
pub fn probe(executable: &Path) -> Availability {
    #[cfg(target_os = "linux")]
    {
        use std::process::{Command, Stdio};
        use std::time::{Duration, Instant};
        let Ok(mut child) = Command::new(executable)
            .arg("--check-runtime")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            return Availability::Incompatible;
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    return match status.code() {
                        Some(0) => Availability::Ready,
                        // The helper reserves 3 for missing GTK/X11; the ELF loader
                        // returns 127 when a required shared library is unavailable.
                        Some(3 | 127) => Availability::MissingRuntime,
                        _ => Availability::Incompatible,
                    };
                }
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Availability::Incompatible;
                }
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = executable;
        Availability::Ready
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::{Availability, probe};
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn probe_distinguishes_missing_runtime_from_incompatible_helpers() {
        let root = std::env::temp_dir().join(format!("nyaterm-runtime-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let helper = root.join("helper");
        for (code, expected) in [
            (0, Availability::Ready),
            (3, Availability::MissingRuntime),
            (127, Availability::MissingRuntime),
            (2, Availability::Incompatible),
            (1, Availability::Incompatible),
        ] {
            std::fs::write(&helper, format!("#!/bin/sh\nexit {code}\n")).unwrap();
            std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o700)).unwrap();
            assert_eq!(probe(&helper), expected);
        }
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(probe(&helper), Availability::Incompatible);
    }
}
