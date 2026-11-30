//! Run against the independent helper with NYATERM_VNC_HELPER set.
//! These fixtures speak only to a loopback server and need no saved credentials.
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use nyaterm_core::plugins::native::NativeLaunch;
use nyaterm_remote_desktop::probe::ProbeError;
use nyaterm_remote_desktop::vnc_helper_probe::probe_vnc_connection_with_launch;
use nyaterm_remote_desktop::{VncSecurityMode, VncSessionConfig};

fn config(port: u16, mode: VncSecurityMode, password: &str) -> VncSessionConfig {
    VncSessionConfig {
        username: String::new(),
        relay: None,
        name: "probe fixture".into(),
        host: "127.0.0.1".into(),
        port,
        password: (!password.is_empty()).then(|| password.to_string().into()),
        security: nyaterm_remote_desktop::VncSecurityConfig { mode },
        display: Default::default(),
        clipboard: Default::default(),
        reconnect: Default::default(),
        shared: true,
        view_only: true,
    }
}

fn launch() -> NativeLaunch {
    let executable = std::env::var_os("NYATERM_VNC_HELPER")
        .expect("set NYATERM_VNC_HELPER")
        .into();
    NativeLaunch {
        executable,
        root: std::env::temp_dir(),
        lease: Arc::new(()),
    }
}

fn serve(mut stream: TcpStream, security: u8, minor: u8) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))?;
    writeln!(stream, "RFB 003.00{minor}")?;
    let mut version = [0; 12];
    stream.read_exact(&mut version)?;
    if minor == 3 {
        stream.write_all(&u32::from(security).to_be_bytes())?;
    } else {
        stream.write_all(&[1, security])?;
        let mut chosen = [0];
        stream.read_exact(&mut chosen)?;
        assert_eq!(chosen, [security]);
    }
    if security == 2 {
        stream.write_all(&[7; 16])?;
        let mut response = [0; 16];
        stream.read_exact(&mut response)?;
        // Fixed challenge/response vector for "secret", not another DES implementation.
        let accepted = response
            == [
                2, 176, 72, 208, 52, 142, 100, 118, 2, 176, 72, 208, 52, 142, 100, 118,
            ];
        if !accepted {
            stream.write_all(&1_u32.to_be_bytes())?;
            if minor == 8 {
                stream.write_all(&12_u32.to_be_bytes())?;
                stream.write_all(b"bad password")?;
            }
            return Ok(());
        }
    }
    if security == 2 || minor == 8 {
        stream.write_all(&0_u32.to_be_bytes())?;
    }
    let mut shared = [0];
    stream.read_exact(&mut shared)?;
    assert_eq!(shared, [1]);
    // ServerInit: 1x1, little-endian true-colour RGB, short name.
    stream.write_all(&[
        0, 1, 0, 1, 32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0,
    ])?;
    stream.write_all(&7_u32.to_be_bytes())?;
    stream.write_all(b"fixture")?;
    // The real helper reports Connected after the first decoded framebuffer.
    stream.write_all(&[0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0])?;
    let mut input = [0; 1024];
    while stream.read(&mut input)? != 0 {}
    Ok(())
}

#[test]
#[ignore = "requires the independently installed NYATERM_VNC_HELPER"]
fn helper_probe_enforces_security_modes_and_authentication() {
    for minor in [3, 7, 8] {
        for (mode, security, password, expected) in [
            (VncSecurityMode::VncAuth, 1, "secret", false),
            (VncSecurityMode::None, 2, "secret", false),
            (VncSecurityMode::None, 1, "secret", true),
            (VncSecurityMode::VncAuth, 2, "secret", true),
            (VncSecurityMode::VncAuth, 2, "wrong", false),
            (VncSecurityMode::Auto, 1, "", true),
            (VncSecurityMode::Auto, 1, "secret", false),
            (VncSecurityMode::Auto, 2, "secret", true),
            (VncSecurityMode::Auto, 16, "secret", false),
            (VncSecurityMode::Auto, 19, "secret", false),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            listener.set_nonblocking(true).unwrap();
            let stop = Arc::new(AtomicBool::new(false));
            let server_stop = stop.clone();
            let server = std::thread::spawn(move || {
                let deadline = Instant::now() + Duration::from_secs(8);
                while Instant::now() < deadline && !server_stop.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let _ = serve(stream, security, minor);
                            return;
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(5))
                        }
                        Err(error) => panic!("fixture accept: {error}"),
                    }
                }
            });
            let result = probe_vnc_connection_with_launch(
                config(port, mode, password),
                Some(launch()),
                Duration::from_secs(5),
                || false,
                |_| panic!("classic authentication has no server-key prompt"),
            );
            stop.store(true, Ordering::Release);
            server.join().unwrap();
            assert_eq!(
                result.is_ok(),
                expected,
                "RFB 3.{minor}, {mode:?}, offered {security}: {result:?}"
            );
        }
    }
}

#[test]
fn cancelled_probe_never_launches_a_helper() {
    let result = probe_vnc_connection_with_launch(
        config(5900, VncSecurityMode::Auto, "secret"),
        None,
        Duration::from_secs(5),
        || true,
        |_| panic!("cancelled"),
    );
    assert!(matches!(result, Err(ProbeError::Cancelled)));
}

#[test]
fn missing_helper_cannot_report_reachability_success() {
    let missing = NativeLaunch {
        executable: std::env::temp_dir()
            .join(format!("missing-vnc-helper-{}", uuid::Uuid::new_v4())),
        root: std::env::temp_dir(),
        lease: Arc::new(()),
    };
    let result = probe_vnc_connection_with_launch(
        config(5900, VncSecurityMode::Auto, "secret"),
        Some(missing),
        Duration::from_secs(5),
        || false,
        |_| Ok(()),
    );
    assert!(matches!(result, Err(ProbeError::Vnc(_))));
}

#[test]
#[ignore = "requires the independently installed NYATERM_VNC_HELPER"]
fn stalled_helper_probe_honours_deadline_and_cancellation() {
    for cancelled in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let start = Instant::now();
        let result = probe_vnc_connection_with_launch(
            config(port, VncSecurityMode::Auto, "secret"),
            Some(launch()),
            Duration::from_millis(250),
            || cancelled && start.elapsed() >= Duration::from_millis(100),
            |_| Ok(()),
        );
        if cancelled {
            assert!(matches!(result, Err(ProbeError::Cancelled)), "{result:?}");
        } else {
            assert!(matches!(result, Err(ProbeError::TimedOut)), "{result:?}");
        }
        assert!(
            start.elapsed() < Duration::from_secs(4),
            "probe teardown exceeded its grace period"
        );
    }
}
