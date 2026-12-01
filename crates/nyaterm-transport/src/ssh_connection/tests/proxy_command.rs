use std::io::{Read as _, Write as _};
use std::time::Duration;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use crate::session_config::{SshProxyConfig, SshSessionConfig};
use crate::ssh_connection::tests::TestServer;
use crate::ssh_connection::{local_shell_quote, open_authenticated_ssh_handle};
use crate::tunnel::{SshTunnelConfig, SshTunnelManager, SshTunnelMode};

const PEER_TEST: &str = "ssh_connection::tests::proxy_command::proxy_command_peer_process";

fn proxy_config(port: u16, pid_path: &std::path::Path) -> SshProxyConfig {
    SshProxyConfig {
        protocol: "proxycommand".into(),
        host: String::new(),
        port: 0,
        command: Some(format!(
            "exec env NYATERM_TEST_PROXY_PORT={port} NYATERM_TEST_PROXY_PID={} {} --quiet --ignored --exact {PEER_TEST} --nocapture",
            local_shell_quote(pid_path.to_str().unwrap()),
            local_shell_quote(std::env::current_exe().unwrap().to_str().unwrap()),
        )),
        username: None,
        password: None,
    }
}

// Run only as a subprocess: use the test executable itself so tests need no
// installed Python, nc, SSH daemon, credentials or external network service.
#[test]
#[ignore = "ProxyCommand subprocess fixture"]
fn proxy_command_peer_process() {
    let port: u16 = std::env::var("NYATERM_TEST_PROXY_PORT")
        .unwrap()
        .parse()
        .unwrap();
    let pid_path = std::env::var_os("NYATERM_TEST_PROXY_PID").unwrap();
    std::fs::write(pid_path, std::process::id().to_string()).unwrap();
    // This invalid version must never enter the SSH stdout stream.
    eprintln!("SSH-9.0-stderr-must-not-be-parsed");
    println!(
        "\nSign in: https://example.invalid/?state={}\r",
        "x".repeat(4096)
    );
    std::io::stdout().flush().unwrap();
    if port == 0 {
        loop {
            std::thread::park();
        }
    }
    let mut socket = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    let mut outbound = socket.try_clone().unwrap();
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut outbound);
        let _ = outbound.shutdown(std::net::Shutdown::Write);
    });
    // Stdout is line-buffered even when piped. Flush binary SSH packets too,
    // otherwise the fixture can stall until a packet happens to contain LF.
    let mut stdout = std::io::stdout().lock();
    let mut buffer = [0; 8192];
    while let Ok(count) = socket.read(&mut buffer) {
        if count == 0 || stdout.write_all(&buffer[..count]).is_err() || stdout.flush().is_err() {
            break;
        }
    }
}

async fn peer_pid(path: &std::path::Path) -> libc::pid_t {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(pid) = std::fs::read_to_string(path)
                && let Ok(pid) = pid.parse()
            {
                return pid;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap()
}

fn assert_reaped(pid: libc::pid_t) {
    assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
    assert_eq!(
        std::io::Error::last_os_error().raw_os_error(),
        Some(libc::ESRCH)
    );
}

#[tokio::test]
async fn long_proxy_login_url_allows_authentication_and_local_port_forwarding() {
    let mut server = TestServer::start(vec![russh::kex::CURVE25519]).await;
    let directory = tempfile::tempdir().unwrap();
    let pid_path = directory.path().join("pid");
    server.config.proxy = Some(proxy_config(server.config.port, &pid_path));
    let config = SshTunnelConfig {
        id: "proxy-login".into(),
        ssh_config: server.config.clone(),
        mode: SshTunnelMode::Local,
        bind_host: "127.0.0.1".into(),
        listen_port: 0,
        target_host: Some("127.0.0.1".into()),
        target_port: Some(4242),
    };
    let (manager, info) = tokio::time::timeout(
        Duration::from_secs(10),
        tokio::task::spawn_blocking(move || {
            let manager = SshTunnelManager::new();
            let info = manager.open(config).unwrap();
            (manager, info)
        }),
    )
    .await
    .unwrap()
    .unwrap();
    let pid = peer_pid(&pid_path).await;
    let mut forwarded = tokio::net::TcpStream::connect(("127.0.0.1", info.listen_port))
        .await
        .unwrap();
    forwarded.write_all(b"proxy-login-forwarded").await.unwrap();
    let mut reply = [0; 21];
    tokio::time::timeout(Duration::from_secs(5), forwarded.read_exact(&mut reply))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&reply, b"proxy-login-forwarded");
    drop(forwarded);
    tokio::task::spawn_blocking(move || manager.close(&info.id).unwrap())
        .await
        .unwrap();
    assert_reaped(pid);
}

#[tokio::test]
async fn cancellation_and_timeout_reap_proxy_waiting_for_browser_login() {
    for cancelled in [true, false] {
        let directory = tempfile::tempdir().unwrap();
        let pid_path = directory.path().join("pid");
        let config = SshSessionConfig {
            proxy: Some(proxy_config(0, &pid_path)),
            ..Default::default()
        };
        let attempt = config.attempt.clone();
        let connection = tokio::spawn(async move { open_authenticated_ssh_handle(&config).await });
        let pid = peer_pid(&pid_path).await;
        if cancelled {
            attempt.cancel();
            let result = tokio::time::timeout(Duration::from_secs(2), connection)
                .await
                .unwrap()
                .unwrap();
            assert!(result.is_err());
        } else {
            // Dropping the dial future is also how the transport deadline
            // interrupts a pending handshake; its timing is tested virtually.
            connection.abort();
            assert!(matches!(connection.await, Err(error) if error.is_cancelled()));
        }
        assert_reaped(pid);
    }
}

#[tokio::test]
async fn proxy_exit_before_identification_fails_without_waiting_for_login_timeout() {
    let directory = tempfile::tempdir().unwrap();
    let pid_path = directory.path().join("pid");
    let mut proxy = proxy_config(0, &pid_path);
    proxy.command = Some(format!(
        "printf '%s' \"$$\" > {}; exit 17",
        local_shell_quote(pid_path.to_str().unwrap())
    ));
    let config = SshSessionConfig {
        proxy: Some(proxy),
        ..Default::default()
    };
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        open_authenticated_ssh_handle(&config),
    )
    .await
    .unwrap();
    assert!(result.is_err());
    assert_reaped(peer_pid(&pid_path).await);
}
