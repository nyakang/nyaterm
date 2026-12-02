//! Supervisor lifecycle against a silent process, without a WebView runtime.
use nyaterm_browser::{BrowserCommand, BrowserHelper, HelperError, SpawnOptions};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[cfg(unix)]
fn shell() -> PathBuf {
    PathBuf::from("/bin/sh")
}
#[cfg(windows)]
fn shell() -> PathBuf {
    std::env::var_os("COMSPEC").map(PathBuf::from).unwrap()
}
fn spawn_shell(profile: &str) -> BrowserHelper {
    BrowserHelper::spawn(
        &shell(),
        SpawnOptions {
            parent: 0,
            user_data_dir: std::env::temp_dir().join(format!("nyaterm-supervisor-{profile}")),
            proxy: None,
            allow_invalid_certificates: false,
            label: "supervisor probe".into(),
        },
    )
    .unwrap()
}

#[cfg(unix)]
fn process_exists(pid: &str) -> bool {
    #[cfg(target_os = "linux")]
    {
        PathBuf::from(format!("/proc/{pid}")).exists()
    }
    #[cfg(not(target_os = "linux"))]
    {
        std::process::Command::new("kill")
            .args(["-0", pid])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }
}
#[test]
fn shutdown_is_nonblocking_and_the_worker_reaps_before_releasing_its_slot() {
    let mut helper = spawn_shell("shutdown");
    let started = Instant::now();
    helper.shutdown();
    assert!(started.elapsed() < Duration::from_millis(100));
    assert!(matches!(
        helper.send(BrowserCommand::Reload),
        Err(HelperError::Closed)
    ));
    while helper.poll_exit() && started.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!helper.poll_exit(), "shutdown must leave no process behind");
    assert!(helper.is_closed());
}

#[cfg(unix)]
#[test]
fn dropping_a_live_silent_helper_reaps_it_in_the_background() {
    use std::os::unix::fs::PermissionsExt;
    let root = std::env::temp_dir().join(format!("nyaterm-browser-drop-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&root).unwrap();
    let script = root.join("helper");
    let pid_file = root.join("pid");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\necho $$ > '{}'\nexec sleep 60\n",
            pid_file.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
    let helper = BrowserHelper::spawn(
        &script,
        SpawnOptions {
            parent: 0,
            user_data_dir: root.join("profile"),
            proxy: None,
            allow_invalid_certificates: false,
            label: "probe".into(),
        },
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !pid_file.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let pid = std::fs::read_to_string(&pid_file).unwrap();
    assert!(process_exists(pid.trim()));
    let started = Instant::now();
    drop(helper);
    assert!(started.elapsed() < Duration::from_millis(100));
    while process_exists(pid.trim()) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        !process_exists(pid.trim()),
        "worker must reap even if UI stops polling"
    );
    std::fs::remove_dir_all(root).unwrap();
}
