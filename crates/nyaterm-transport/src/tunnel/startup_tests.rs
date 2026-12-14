#[cfg(unix)]
#[test]
fn stopping_a_tunnel_during_proxy_login_reaps_the_process_and_worker() {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use tokio::sync::oneshot;

    use crate::session_config::{SshProxyConfig, SshSessionConfig};
    use crate::ssh_connection::local_shell_quote;
    use crate::tunnel::{SshTunnelConfig, SshTunnelInfo, SshTunnelMode, run_tunnel_worker};

    for cancel_attempt in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let pid_path = directory.path().join("pid");
        let ssh_config = SshSessionConfig {
            proxy: Some(SshProxyConfig {
                protocol: "proxycommand".into(),
                host: String::new(),
                port: 0,
                command: Some(format!(
                    "printf '%s' \"$$\" > {}; exec sleep 120",
                    local_shell_quote(pid_path.to_str().unwrap())
                )),
                username: None,
                password: None,
            }),
            ..Default::default()
        };
        let attempt = ssh_config.attempt.clone();
        let config = SshTunnelConfig {
            id: "cancel-login".into(),
            ssh_config,
            mode: SshTunnelMode::Dynamic,
            bind_host: "127.0.0.1".into(),
            listen_port: 0,
            target_host: None,
            target_port: None,
        };
        let info = SshTunnelInfo {
            id: config.id.clone(),
            mode: config.mode,
            bind_host: config.bind_host.clone(),
            listen_port: 0,
            target_host: None,
            target_port: None,
        };
        let (shutdown, shutdown_rx) = oneshot::channel();
        let (ready, _ready_rx) = mpsc::channel();
        let (done, done_rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let (tx, _) = tokio::sync::watch::channel(super::SshTunnelStatus::Open);
            run_tunnel_worker(
                config,
                None,
                info,
                shutdown_rx,
                ready,
                None,
                super::StatusPublisher {
                    tx,
                    changed: Box::new(|_| {}),
                },
            );
            done.send(()).unwrap();
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        let pid: libc::pid_t = loop {
            if let Ok(value) = std::fs::read_to_string(&pid_path)
                && let Ok(pid) = value.parse()
            {
                break pid;
            }
            assert!(Instant::now() < deadline, "proxy did not start");
            std::thread::sleep(Duration::from_millis(10));
        };
        if cancel_attempt {
            attempt.cancel();
        } else {
            // This is the same signal sent when the manager's startup wait
            // expires; the worker must observe it before SSH authenticates.
            shutdown.send(()).unwrap();
        }
        done_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        worker.join().unwrap();
        assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
        assert_eq!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(libc::ESRCH)
        );
    }
}
